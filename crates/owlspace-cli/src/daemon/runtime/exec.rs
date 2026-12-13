use std::{env, ffi::OsStr, io, path::Path, process::Stdio, time::Duration};

use owlspace_types::dispatch::DeliveryOutcome;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout, Command as ProcessCommand},
    sync::{mpsc, oneshot},
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::integrations::IntegrationExec;

use super::{
    ActiveInvocation, Command, Event, InvocationRef, PinnedTurn, RuntimeAdapter, SteerResult,
    StopEvidence, TurnInput, TurnOutcome, process::Tree,
};

const MAX_INPUT: usize = 256 * 1024;
const MAX_EVENT: usize = 16 * 1024;
const WRITE: Duration = Duration::from_millis(500);
const GRACE: Duration = Duration::from_millis(200);
const START: Duration = Duration::from_secs(30);
const STEER: Duration = Duration::from_secs(3);

type Ack = oneshot::Sender<SteerResult>;

pub(in crate::daemon) struct Exec(pub IntegrationExec);

impl Exec {
    fn fingerprint(&self, program: &Path) -> io::Result<String> {
        let canonical = program.canonicalize()?;
        let fields = std::iter::once(canonical.as_os_str().as_encoded_bytes())
            .chain(self.0.args.iter().map(String::as_bytes));
        let mut hash = Sha256::new();
        for field in fields {
            hash.update((field.len() as u64).to_le_bytes());
            hash.update(field);
        }
        Ok(hex::encode(hash.finalize()))
    }

    fn executable(&self) -> Option<std::path::PathBuf> {
        let name = Path::new(&self.0.executable);
        if name.is_absolute() {
            return executable(name.to_path_buf());
        }
        if name.components().count() != 1 {
            return None;
        }
        let paths = env::var_os("PATH")?;
        env::split_paths(&paths)
            .filter(|path| path.is_absolute())
            .find_map(|dir| executable(dir.join(name)))
    }
}

fn executable(path: std::path::PathBuf) -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    let path = match path.extension() {
        None => path.with_extension("exe"),
        Some(ext) if ext.eq_ignore_ascii_case("exe") => path,
        _ => return None,
    };
    let meta = path.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    meta.is_file().then_some(path)
}

impl RuntimeAdapter for Exec {
    fn probe(&self) -> Option<String> {
        self.fingerprint(&self.executable()?).ok()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let program = self.executable().ok_or(io::ErrorKind::NotFound)?;
        if self.fingerprint(&program)? != turn.runtime_identity {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let input_id = turn.input.input_id;
        let initial = encode(&WireInput::Turn {
            turn: &turn.input,
            invocation: &turn.invocation,
        })?;
        let mut command = ProcessCommand::new(program);
        command
            .args(&self.0.args)
            .current_dir(turn.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, _) in env::vars_os() {
            if owlspace_key(&key) {
                command.env_remove(key);
            }
        }
        let tree = Tree::spawn(command)?;
        let (commands, rx) = mpsc::channel(4);
        let (tx, events) = mpsc::channel(8);
        tokio::spawn(own(tree, initial, input_id, rx, tx));
        Ok(ActiveInvocation {
            invocation: turn.invocation,
            commands,
            events,
        })
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        // The exec protocol has no external journal or same-ID replay guarantee.
        SteerResult::Unknown
    }
}

fn owlspace_key(key: &OsStr) -> bool {
    key.as_encoded_bytes()
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"OWLSPACE_"))
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WireInput<'a> {
    Turn {
        #[serde(flatten)]
        turn: &'a TurnInput,
        invocation: &'a InvocationRef,
    },
    Steer {
        #[serde(flatten)]
        turn: &'a TurnInput,
    },
    Stop,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WireEvent {
    Running {
        #[serde(default)]
        steer: bool,
        input_id: Option<Uuid>,
    },
    Adopted {
        native_thread_id: String,
    },
    SteerAck {
        input_id: Uuid,
        incorporated: bool,
    },
    Result {
        outcome: DeliveryOutcome,
        summary: Option<String>,
        native_thread_id: Option<String>,
    },
    Intervention {
        reason: String,
    },
}

fn encode(value: &WireInput<'_>) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(value)?;
    if bytes.len() >= MAX_INPUT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    bytes.push(b'\n');
    Ok(bytes)
}

async fn write(stdin: &mut ChildStdin, bytes: &[u8]) -> bool {
    matches!(
        time::timeout(WRITE, stdin.write_all(bytes)).await,
        Ok(Ok(()))
    )
}

// Keep partially read lines across cancelled select branches. `read_until` has
// no size bound; `read_line` is not cancellation-safe.
async fn line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    pending: &mut Vec<u8>,
) -> io::Result<Option<WireEvent>> {
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return if pending.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let n = end.map_or(chunk.len(), |end| end + 1);
        if pending.len() + n > MAX_EVENT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        pending.extend_from_slice(&chunk[..n]);
        reader.consume(n);
        if end.is_some() {
            let item = serde_json::from_slice(pending);
            pending.clear();
            return Ok(Some(item?));
        }
    }
}

async fn own(
    mut tree: Tree,
    initial: Vec<u8>,
    input_id: Uuid,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
) {
    let (mut stdin, stdout, mut stderr) = tree.pipes();
    let mut stdout = BufReader::new(stdout);
    let mut pending = Vec::new();
    // Reuse a bounded scratch buffer and never publish runtime stderr.
    let mut stderr_buffer = [0u8; 4096];
    let mut stderr_end = None;
    let mut running = false;
    let mut steer = false;
    let mut wait_ack = None::<(Uuid, Ack, Instant)>;
    let mut outcome = TurnOutcome::Uncertain;
    let start_by = Instant::now() + START;
    if write(&mut stdin, &initial).await {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Steer(input, reply)) => {
                        if wait_ack.is_some() { let _ = reply.send(SteerResult::Unknown); }
                        else if !steer { let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival); }
                        else if let Ok(bytes) = encode(&WireInput::Steer { turn: &input }) {
                            if !write(&mut stdin, &bytes).await {
                                let _ = reply.send(SteerResult::Unknown);
                                break;
                            }
                            wait_ack = Some((input.input_id, reply, Instant::now() + STEER));
                        } else { let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival); }
                    }
                    Some(Command::Stop) | None => { outcome = TurnOutcome::Interrupted; break; }
                },
                item = line(&mut stdout, &mut pending) => match item {
                    Ok(Some(WireEvent::Running { steer: supported, input_id: confirmed_input })) if !running => {
                        if confirmed_input.is_some_and(|confirmed| confirmed != input_id) { break; }
                        running = true;
                        steer = supported;
                        if events.try_send(Event::Running { steer, confirmed_input }).is_err() { break; }
                    }
                    Ok(Some(WireEvent::Adopted { native_thread_id })) if !native_thread_id.is_empty() => {
                        if events.try_send(Event::Adopted { native_thread_id }).is_err() { break; }
                    }
                    Ok(Some(WireEvent::SteerAck { input_id, incorporated })) => {
                        if wait_ack.as_ref().is_some_and(|(expected, ..)| *expected == input_id)
                            && let Some((_, reply, _)) = wait_ack.take()
                        {
                            let _ = reply.send(if incorporated { SteerResult::Incorporated(input_id) } else { SteerResult::NotIncorporatedNoLateArrival });
                        }
                    }
                    Ok(Some(WireEvent::Result { outcome: result, summary, native_thread_id })) if running => {
                        if let Some(native_thread_id) = native_thread_id.filter(|id| !id.is_empty())
                            && events.try_send(Event::Adopted { native_thread_id }).is_err() { break; }
                        outcome = TurnOutcome::ExplicitResult { outcome: result, summary };
                        break;
                    }
                    Ok(Some(WireEvent::Intervention { reason })) => { outcome = TurnOutcome::Intervention { reason }; break; }
                    Ok(Some(_)) => (),
                    _ => break,
                },
                read = stderr.read(&mut stderr_buffer), if stderr_end.is_none() => match read {
                    Ok(0) => stderr_end = Some(true),
                    Err(_) => stderr_end = Some(false),
                    Ok(_) => (),
                },
                () = time::sleep_until(start_by), if !running => break,
                () = ack_deadline(wait_ack.as_ref()), if wait_ack.is_some() => {
                    if let Some((_, reply, _)) = wait_ack.take() { let _ = reply.send(SteerResult::Unknown); }
                }
            }
        }
    }
    if let Some((_, reply, _)) = wait_ack {
        let _ = reply.send(SteerResult::Unknown);
    }
    if matches!(outcome, TurnOutcome::Interrupted)
        && let Ok(bytes) = encode(&WireInput::Stop)
    {
        let _ = write(&mut stdin, &bytes).await;
    }
    drop(stdin);

    let stop = drain_tree(&mut tree, &mut stdout, &mut stderr, stderr_end).await;
    let _ = time::timeout(WRITE, events.send(Event::Finished { outcome, stop })).await;
}

pub(super) async fn drain_tree(
    tree: &mut Tree,
    stdout: &mut BufReader<ChildStdout>,
    stderr: &mut ChildStderr,
    stderr_end: Option<bool>,
) -> StopEvidence {
    // Read both pipes concurrently throughout graceful and forced cleanup.
    let mut pipes_done = None;
    let mut drain = std::pin::pin!(async {
        let mut sink = tokio::io::sink();
        let (out, err) = tokio::join!(tokio::io::copy(stdout, &mut sink), async {
            match stderr_end {
                Some(true) => Ok(0),
                Some(false) => Err(io::ErrorKind::BrokenPipe.into()),
                None => tokio::io::copy(stderr, &mut tokio::io::sink()).await,
            }
        });
        out.is_ok() && err.is_ok()
    });
    let exited = match time::timeout(GRACE, drain.as_mut()).await {
        Ok(eof) => {
            pipes_done = Some(eof);
            eof && tree.exited()
        }
        Err(_) => false,
    };
    let (gone, eof) = tokio::join!(tree.finish(exited), async {
        match pipes_done {
            Some(eof) => eof,
            None => time::timeout(Duration::from_secs(2), drain)
                .await
                .unwrap_or(false),
        }
    });
    if gone && eof {
        StopEvidence::Quiescent
    } else {
        StopEvidence::Unknown
    }
}

async fn ack_deadline(pending: Option<&(Uuid, Ack, Instant)>) {
    if let Some((_, _, at)) = pending {
        time::sleep_until(*at).await;
    }
}
