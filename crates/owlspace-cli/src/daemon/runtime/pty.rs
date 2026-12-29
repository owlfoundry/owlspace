#[cfg(unix)]
use std::time::Duration;
use std::{ffi::OsString, io, path::Path};

#[cfg(unix)]
use super::process::{Group, Witness, require_executable};
use crate::state::skills::MaterializedSkills;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
#[cfg(unix)]
use tokio::sync::oneshot;
use tokio::{process::Command, time};
use uuid::Uuid;

use super::{
    ActiveInvocation, FIRST_ACTIVITY_TIMEOUT, PinnedTurn, StopEvidence, TurnInput, TurnOutcome,
    fetch::FetchNotice,
    native::{Driver, intervention, owlspace_key, skill_paths},
};

pub(super) fn launch_prompt(input: &TurnInput) -> String {
    format!(
        "Fetch and handle the claimed OwlSpace delivery by running: {}\n{}\n{}",
        input.input_locator(),
        input.channel_read_hint(),
        input.context_access()
    )
}

pub(super) fn start(
    mut command: Command,
    turn: PinnedTurn,
    session: Uuid,
) -> io::Result<ActiveInvocation> {
    command.arg("--").arg(launch_prompt(&turn.input));
    let mut args = vec![command.as_std().get_program().to_owned()];
    args.extend(command.as_std().get_args().map(OsString::from));
    let child_path = command.as_std().get_envs().find_map(|(key, value)| {
        (key == "PATH")
            .then_some(value)
            .flatten()
            .map(OsString::from)
    });
    let (notice, fetched) = FetchNotice::register(&turn)?;
    let (active, mut driver) = Driver::open(&turn);
    let mut pty = OwnedPty::open(
        args,
        &turn.cwd,
        turn.state_root.as_deref(),
        &turn.input.skills,
        child_path.as_deref(),
    )?;
    tokio::spawn(async move {
        let mut started = false;
        let start = time::sleep(FIRST_ACTIVITY_TIMEOUT);
        tokio::pin!(start, fetched);
        let outcome = loop {
            tokio::select! {
                () = driver.stop() => break TurnOutcome::Interrupted,
                observed = &mut fetched, if !started => {
                    if observed.is_err() || driver.adopt(session.to_string()).is_err() || driver.running(&turn.input, false).is_err() {
                        break TurnOutcome::Uncertain;
                    }
                    started = true;
                }
                () = &mut start, if !started => break intervention("claude_pty_fetch_unconfirmed"),
                () = pty.exit() => break if started { TurnOutcome::Uncertain } else { intervention("claude_pty_intervention_required") },
            }
        };
        drop(notice);
        driver.finish(outcome, pty.stop().await).await;
    });
    Ok(active)
}

struct Terminal {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    #[cfg(unix)]
    drain: oneshot::Receiver<io::Result<()>>,
}

impl Terminal {
    fn open(
        #[cfg_attr(not(windows), allow(unused_mut))] mut args: Vec<OsString>,
        cwd: &Path,
        state_root: Option<&Path>,
        skills: &MaterializedSkills,
        child_path: Option<&std::ffi::OsStr>,
    ) -> io::Result<Self> {
        #[cfg(windows)]
        let cwd_buf = normalize_win32_path(cwd);
        #[cfg(windows)]
        let cwd = cwd_buf.as_path();
        #[cfg(windows)]
        if let Some(program) = args.first_mut() {
            *program = normalize_win32_path(Path::new(program)).into_os_string();
        }
        let mut command = CommandBuilder::from_argv(args);
        command.cwd(cwd);
        for (key, _) in std::env::vars_os() {
            if owlspace_key(&key) {
                command.env_remove(key);
            }
        }
        if let Some(root) = state_root {
            command.env("OWLSPACE_HOME", root);
        }
        if let Some(path) = child_path {
            command.env("PATH", path);
        }
        for (key, dir) in skill_paths(skills) {
            if let Some(dir) = dir {
                command.env(key, dir);
            }
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 28,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)?;
        let mut reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        #[cfg(unix)]
        let (tx, drain) = oneshot::channel();
        std::thread::Builder::new()
            .name("owlspace-pty-drain".into())
            .spawn(move || {
                // A fixed-size discard buffer; PTY text is never parsed, logged, or retained.
                let mut bytes = [0u8; 8192];
                let eof = loop {
                    match reader.read(&mut bytes) {
                        Ok(0) => break Ok(()),
                        Ok(_) => (),
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
                        #[cfg(unix)]
                        Err(e)
                            if e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) =>
                        {
                            break Ok(());
                        }
                        Err(e) => break Err(e),
                    }
                };
                #[cfg(unix)]
                let _ = tx.send(eof);
                #[cfg(not(unix))]
                let _ = eof;
            })?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(io::Error::other)?;
        drop(pair.slave);
        Ok(Self {
            child,
            _master: pair.master,
            #[cfg(unix)]
            drain,
        })
    }
}

#[cfg(unix)]
struct OwnedPty {
    group: Group,
    terminal: Terminal,
    drained: Option<bool>,
}

#[cfg(unix)]
impl OwnedPty {
    fn open(
        args: Vec<OsString>,
        cwd: &Path,
        state_root: Option<&Path>,
        skills: &MaterializedSkills,
        child_path: Option<&std::ffi::OsStr>,
    ) -> io::Result<Self> {
        require_executable(args.first().ok_or(io::ErrorKind::InvalidInput)?)?;
        let witness = Witness::open()?;
        let terminal = Terminal::open(witness.argv(args), cwd, state_root, skills, child_path)?;
        // portable-pty makes this child the session and process group leader.
        let group = Group::new(terminal.child.process_id(), witness)?;
        Ok(Self {
            terminal,
            group,
            drained: None,
        })
    }

    async fn exit(&mut self) {
        // PTY closure triggers owned cleanup; do not reap the session leader
        // before addressing remaining members of its process group.
        self.drained = Some(matches!((&mut self.terminal.drain).await, Ok(Ok(()))));
    }

    async fn stop(mut self) -> StopEvidence {
        self.group.escalate().await;
        let reaped = time::timeout(Duration::from_secs(2), async {
            loop {
                if self.terminal.child.try_wait()?.is_some() {
                    return Ok::<_, io::Error>(());
                }
                time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        let stopped = matches!(reaped, Ok(Ok(()))) && self.group.confirm().await;
        let drained = if let Some(drained) = self.drained {
            drained
        } else {
            matches!(
                time::timeout(Duration::from_secs(2), &mut self.terminal.drain).await,
                Ok(Ok(Ok(())))
            )
        };
        if stopped && drained {
            StopEvidence::Quiescent
        } else {
            StopEvidence::Unknown
        }
    }
}

#[cfg(windows)]
fn normalize_win32_path(path: &std::path::Path) -> std::path::PathBuf {
    if let Some(raw) = path.to_str()
        && let Some(rest) = raw.strip_prefix(r"\\?\")
    {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return std::path::PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

#[cfg(windows)]
struct OwnedPty(super::stdio::Stdio);

#[cfg(windows)]
impl OwnedPty {
    fn open(
        args: Vec<OsString>,
        cwd: &Path,
        state_root: Option<&Path>,
        skills: &MaterializedSkills,
        child_path: Option<&std::ffi::OsStr>,
    ) -> io::Result<Self> {
        let mut helper = Command::new(std::env::current_exe()?);
        helper
            .arg("__pty-helper")
            .args(args)
            .current_dir(normalize_win32_path(cwd));
        super::native::scrub_with_home(&mut helper, state_root);
        if let Some(path) = child_path {
            helper.env("PATH", path);
        }
        super::native::skill_env(&mut helper, skills);
        Ok(Self(super::stdio::Stdio::spawn(helper)?))
    }

    async fn exit(&mut self) {
        // The private helper emits no terminal output on its protocol pipe.
        let _ = self.0.next::<serde_json::Value>().await;
    }

    async fn stop(self) -> StopEvidence {
        self.0.finish().await
    }
}

#[cfg(windows)]
pub(in crate::daemon) fn helper(args: Vec<OsString>) -> io::Result<()> {
    if args.is_empty() || !Path::new(&args[0]).is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let state_root = std::env::var_os("OWLSPACE_HOME").map(std::path::PathBuf::from);
    // The parent launched this process suspended, assigned it to the Job, and
    // resumed it before ConPTY calls CreateProcessW. Descendants inherit the Job.
    let skills = MaterializedSkills {
        organization_dir: std::env::var_os(super::native::ORGANIZATION_SKILLS_ENV).map(Into::into),
        workspace_dir: std::env::var_os(super::native::WORKSPACE_SKILLS_ENV).map(Into::into),
        personal_dir: std::env::var_os(super::native::PERSONAL_SKILLS_ENV).map(Into::into),
        ..MaterializedSkills::default()
    };
    let mut terminal = Terminal::open(
        args,
        &std::env::current_dir()?,
        state_root.as_deref(),
        &skills,
        std::env::var_os("PATH").as_deref(),
    )?;
    terminal.child.wait()?;
    Ok(())
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn normal_unix_pty_exit_keeps_quiescence_evidence() {
    let cwd = tempfile::tempdir().unwrap();
    let mut pty = OwnedPty::open(
        vec!["/bin/sh".into(), "-c".into(), "exit 0".into()],
        cwd.path(),
        None,
        &MaterializedSkills::default(),
        None,
    )
    .unwrap();
    time::timeout(Duration::from_secs(3), pty.exit())
        .await
        .unwrap();
    assert_eq!(pty.stop().await, StopEvidence::Quiescent);
}
