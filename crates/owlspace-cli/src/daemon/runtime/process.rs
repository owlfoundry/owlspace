use std::{io, process::Stdio, time::Duration};

use tokio::{
    process::{ChildStderr, ChildStdin, ChildStdout, Command},
    time::{self},
};

#[cfg(unix)]
use tokio::time::Instant;

#[cfg(unix)]
use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process_group, test_kill_process_group},
};

#[cfg(windows)]
use process_wrap::tokio::{ChildWrapper, CommandWrap, JobObject, KillOnDrop};

const REAP: Duration = Duration::from_secs(2);

pub(super) struct Tree {
    #[cfg(unix)]
    group: Group,
    #[cfg(unix)]
    child: tokio::process::Child,
    #[cfg(windows)]
    child: Box<dyn ChildWrapper>,
}

impl Tree {
    pub(super) fn spawn(command: Command, pipes: bool) -> io::Result<Self> {
        #[cfg(unix)]
        let (mut command, witness) = {
            use std::os::unix::process::CommandExt;

            let original = command.into_std();
            require_executable(original.get_program())?;
            let witness = Witness::open()?;
            let target = std::iter::once(original.get_program()).chain(original.get_args());
            let argv = witness.argv(target);
            let mut wrapped = Command::new(&argv[0]);
            wrapped.args(&argv[1..]);
            if let Some(cwd) = original.get_current_dir() {
                wrapped.current_dir(cwd);
            }
            for (key, value) in original.get_envs() {
                if let Some(value) = value {
                    wrapped.env(key, value);
                } else {
                    wrapped.env_remove(key);
                }
            }
            wrapped.as_std_mut().process_group(0);
            wrapped.kill_on_drop(true);
            (wrapped, witness)
        };
        #[cfg(windows)]
        let mut command = command;
        let redirect = if pipes { Stdio::piped } else { Stdio::null };
        command
            .stdin(redirect())
            .stdout(redirect())
            .stderr(redirect());
        #[cfg(unix)]
        {
            let child = command.spawn()?;
            let group = Group::new(child.id(), witness)?;
            Ok(Self { group, child })
        }
        #[cfg(windows)]
        {
            let mut command = CommandWrap::from(command);
            command.wrap(KillOnDrop).wrap(JobObject);
            Ok(Self {
                child: command.spawn()?,
            })
        }
    }

    pub(super) fn leader(&self) -> Option<u32> {
        self.child.id()
    }

    pub(super) fn pipes(&mut self) -> (ChildStdin, ChildStdout, ChildStderr) {
        #[cfg(unix)]
        let (stdin, stdout, stderr) = (
            &mut self.child.stdin,
            &mut self.child.stdout,
            &mut self.child.stderr,
        );
        #[cfg(windows)]
        return (
            self.child.stdin().take().expect("piped stdin"),
            self.child.stdout().take().expect("piped stdout"),
            self.child.stderr().take().expect("piped stderr"),
        );
        #[cfg(unix)]
        (
            stdin.take().expect("piped stdin"),
            stdout.take().expect("piped stdout"),
            stderr.take().expect("piped stderr"),
        )
    }

    pub(super) async fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        self.child.wait().await
    }

    pub(super) async fn wait_success(&mut self) -> io::Result<bool> {
        Ok(self.wait().await?.success())
    }

    pub(super) async fn finish(&mut self) -> bool {
        #[cfg(unix)]
        {
            self.group.escalate().await;
            matches!(time::timeout(REAP, self.child.wait()).await, Ok(Ok(_)))
                && self.group.confirm().await
        }
        #[cfg(windows)]
        {
            let _ = self.child.start_kill();
            // JobObjectChild::wait checks the Job's ActiveProcesses after reaping
            // the leader. A leader exit or the stop request itself is not proof.
            matches!(time::timeout(REAP, self.child.wait()).await, Ok(Ok(_)))
        }
    }
}

#[cfg(unix)]
pub(super) fn require_executable(program: &std::ffi::OsStr) -> io::Result<()> {
    use rustix::fs::{Access, AtFlags, CWD, accessat};

    // Preserve synchronous launch errors before asking a shell to exec.
    let path = std::path::Path::new(program);
    if !path.is_absolute() || !path.metadata()?.is_file() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    accessat(CWD, path, Access::EXEC_OK, AtFlags::EACCESS)?;
    Ok(())
}

// A private FIFO lets only the target child open the inherited descriptor. The
// shell exec preserves the group leader's identity. Opening it inside the child
// works for portable-pty, which otherwise closes descriptors above stderr.
#[cfg(unix)]
pub(super) struct Witness {
    _directory: tempfile::TempDir,
    path: std::path::PathBuf,
    read: std::os::fd::OwnedFd,
}

#[cfg(unix)]
impl Witness {
    pub(super) fn open() -> io::Result<Self> {
        use rustix::fs::{Mode, OFlags, open};
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let path = directory.path().canonicalize()?.join("writers");
        #[cfg(not(target_os = "macos"))]
        rustix::fs::mkfifoat(rustix::fs::CWD, &path, Mode::RUSR | Mode::WUSR)?;
        #[cfg(target_os = "macos")]
        if !std::process::Command::new("/usr/bin/mkfifo")
            .args(["-m", "600"])
            .arg(&path)
            .status()?
            .success()
        {
            return Err(io::Error::other(
                "could not create the runtime writer witness",
            ));
        }
        let read = open(
            &path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        Ok(Self {
            _directory: directory,
            path,
            read,
        })
    }

    pub(super) fn argv<S: Into<std::ffi::OsString>>(
        &self,
        target: impl IntoIterator<Item = S>,
    ) -> Vec<std::ffi::OsString> {
        let mut argv = vec![
            "/bin/sh".into(),
            "-c".into(),
            r#"exec 9>"$1" || exit 126; shift; exec "$@""#.into(),
            "owlspace-runtime".into(),
            self.path.clone().into_os_string(),
        ];
        argv.extend(target.into_iter().map(Into::into));
        argv
    }

    fn closed(&self) -> bool {
        matches!(rustix::io::read(&self.read, &mut [0u8; 1][..]), Ok(0))
    }
}

#[cfg(unix)]
pub(super) struct Group {
    id: Pid,
    signalable: bool,
    witness: Witness,
}

#[cfg(unix)]
impl Group {
    pub(super) fn new(pid: Option<u32>, witness: Witness) -> io::Result<Self> {
        // 0 and 1 have special signal semantics. No PID from disk is used here.
        let id = pid
            .and_then(|pid| i32::try_from(pid).ok())
            .filter(|&pid| pid > 1)
            .and_then(Pid::from_raw)
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(Self {
            id,
            signalable: true,
            witness,
        })
    }

    pub(super) async fn escalate(&mut self) {
        // Hold the original leader unreaped across both group signals, even if
        // it exited or the protocol pipes closed first.
        let _ = kill_process_group(self.id, Signal::TERM);
        time::sleep(Duration::from_millis(150)).await;
        let _ = kill_process_group(self.id, Signal::KILL);
        self.signalable = false;
    }

    pub(super) async fn confirm(&self) -> bool {
        // ESRCH only covers the original group. A detached writer that merely
        // redirects its standard streams still holds the inherited witness.
        // No numeric group is signalled after the leader may have been reaped.
        let until = Instant::now() + REAP;
        loop {
            let empty = test_kill_process_group(self.id) == Err(Errno::SRCH);
            if empty && self.witness.closed() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        if self.signalable {
            let _ = kill_process_group(self.id, Signal::KILL);
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
