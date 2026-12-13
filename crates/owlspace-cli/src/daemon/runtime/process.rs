use std::{io, time::Duration};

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
    child: tokio::process::Child,
    #[cfg(unix)]
    group: Pid,
    #[cfg(unix)]
    reaped: bool,
    #[cfg(unix)]
    may_signal: bool,
    #[cfg(windows)]
    child: Box<dyn ChildWrapper>,
}

impl Tree {
    pub(super) fn spawn(command: Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            let mut command = command;
            command.as_std_mut().process_group(0);
            command.kill_on_drop(true);
            let child = command.spawn()?;
            // 0 and 1 have special signal semantics. No PID from disk is used here.
            let group = child
                .id()
                .and_then(|pid| i32::try_from(pid).ok())
                .filter(|&pid| pid > 1)
                .and_then(Pid::from_raw)
                .ok_or(io::ErrorKind::InvalidData)?;
            Ok(Self {
                child,
                group,
                reaped: false,
                may_signal: true,
            })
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

    // Only poll before escalation when all writers have closed. Once Tokio reaps
    // the leader its numeric identity is not an authority to signal anything.
    pub(super) fn exited(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => {
                #[cfg(unix)]
                {
                    self.reaped = true;
                    self.may_signal = false;
                }
                true
            }
            Ok(None) => false,
            Err(_) => {
                #[cfg(unix)]
                {
                    self.may_signal = false;
                }
                false
            }
        }
    }

    pub(super) async fn finish(&mut self, exited: bool) -> bool {
        #[cfg(unix)]
        {
            // Keep the leader unreaped across both signals, even if TERM already
            // ended it: remaining descendants may still need KILL.
            if !exited && self.may_signal {
                let _ = kill_process_group(self.group, Signal::TERM);
                time::sleep(Duration::from_millis(150)).await;
                let _ = kill_process_group(self.group, Signal::KILL);
                self.may_signal = false;
                self.reaped = matches!(time::timeout(REAP, self.child.wait()).await, Ok(Ok(_)));
            }
            if !self.reaped {
                return false;
            }
            let until = Instant::now() + REAP;
            loop {
                match test_kill_process_group(self.group) {
                    Err(Errno::SRCH) => return true,
                    Ok(()) | Err(Errno::PERM) if Instant::now() < until => {
                        time::sleep(Duration::from_millis(20)).await;
                    }
                    _ => return false,
                }
            }
        }
        #[cfg(windows)]
        {
            if !exited {
                let _ = self.child.start_kill();
            }
            // JobObjectChild::wait checks the Job's ActiveProcesses after reaping
            // the leader. A leader exit or the stop request itself is not proof.
            matches!(time::timeout(REAP, self.child.wait()).await, Ok(Ok(_)))
        }
    }
}

#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        if self.may_signal && self.child.id().is_some() {
            let _ = kill_process_group(self.group, Signal::KILL);
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
