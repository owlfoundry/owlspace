use std::{io, path::Path, process::Stdio, time::Duration};

use owlspace_types::dispatch::DeliveryOutcome;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout, Command as ProcessCommand},
    sync::{mpsc, oneshot},
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::integrations::IntegrationExec;

use super::{
    ActiveInvocation, Command, Event, FIRST_ACTIVITY_TIMEOUT, InvocationRef, PinnedTurn,
    RuntimeAdapter, STEER_TIMEOUT, SteerResult, StopEvidence, TurnInput, TurnOutcome,
    native::{executable, scrub_with_home, skill_env},
    process::Tree,
    stdio::{self, WRITE},
};

const MAX_INPUT: usize = 256 * 1024;
const MAX_EVENT: usize = 16 * 1024;
const GRACE: Duration = Duration::from_secs(2);
const DRAIN: Duration = Duration::from_secs(5);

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
}

impl RuntimeAdapter for Exec {
    fn turn_input_budget(&self) -> usize {
        // Reserve space for the frame tag, invocation ID, and terminating newline.
        MAX_INPUT - 128
    }

    fn probe(&self) -> Option<String> {
        self.fingerprint(&executable(&self.0.executable)?).ok()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let program = executable(&self.0.executable).ok_or(io::ErrorKind::NotFound)?;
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
        scrub_with_home(&mut command, turn.state_root.as_deref());
        skill_env(&mut command, &turn.input.skills);
        let tree = Tree::spawn(command)?;
        let (commands, rx) = mpsc::channel(4);
        let (tx, events) = mpsc::channel(8);
        let personal_skills_mounted = turn.input.skills.personal_dir.is_some();
        tokio::spawn(async move {
            let _cache_lock = turn.input.skills.cache_lock;
            own(tree, initial, input_id, rx, tx).await;
        });
        Ok(ActiveInvocation {
            invocation: turn.invocation,
            personal_skills_mounted,
            commands,
            events,
        })
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        // The exec protocol has no external journal or same-ID replay guarantee.
        SteerResult::Unknown
    }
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
    stdio::encode(value, MAX_INPUT)
}

async fn write(stdin: &mut ChildStdin, bytes: &[u8]) -> bool {
    matches!(
        time::timeout(WRITE, stdin.write_all(bytes)).await,
        Ok(Ok(()))
    )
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
    if write(&mut stdin, &initial).await {
        let start_by = Instant::now() + FIRST_ACTIVITY_TIMEOUT;
        loop {
            tokio::select! {
                command = Command::recv(&mut commands) => match command {
                    Some(Command::Steer(input, reply)) => {
                        if wait_ack.is_some() { let _ = reply.send(SteerResult::Unknown); }
                        else if !steer { let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival); }
                        else if let Ok(bytes) = encode(&WireInput::Steer { turn: &input }) {
                            if !write(&mut stdin, &bytes).await {
                                let _ = reply.send(SteerResult::Unknown);
                                break;
                            }
                            wait_ack = Some((input.input_id, reply, Instant::now() + STEER_TIMEOUT));
                        } else { let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival); }
                    }
                    Some(Command::Stop(_)) | None => { outcome = TurnOutcome::Interrupted; break; }
                },
                item = stdio::line::<_, WireEvent>(&mut stdout, &mut pending, MAX_EVENT) => match item {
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
            None => time::timeout(DRAIN, drain).await.unwrap_or(false),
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
