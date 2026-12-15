//! Bounded subprocess collection for tests. The child must not leave its process group/job.

use std::{
    io,
    process::{Output, Stdio},
    time::Duration,
};

#[cfg(windows)]
use process_wrap::tokio::{CommandWrap, JobObject, KillOnDrop};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    process::Command,
    time::timeout,
};

#[cfg(unix)]
struct ProcessGroup(Option<rustix::process::Pid>);

#[cfg(unix)]
impl ProcessGroup {
    fn kill(&mut self) -> io::Result<()> {
        let Some(pid) = self.0.take() else {
            return Ok(());
        };
        match rustix::process::kill_process_group(pid, rustix::process::Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(unix)]
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

pub async fn collect(
    mut command: Command,
    deadline: Duration,
    input: Option<&[u8]>,
) -> io::Result<Output> {
    let program = command
        .as_std()
        .get_program()
        .to_string_lossy()
        .into_owned();
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    let (mut child, mut group) = {
        let child = command.process_group(0).kill_on_drop(true).spawn()?;
        let id = child.id().unwrap();
        let group = ProcessGroup(rustix::process::Pid::from_raw(i32::try_from(id).unwrap()));
        (child, group)
    };
    #[cfg(windows)]
    let mut child = {
        let mut wrapped = CommandWrap::from(command);
        wrapped.wrap(KillOnDrop).wrap(JobObject);
        wrapped.spawn()?
    };

    #[cfg(unix)]
    let (stdin, stdout, stderr) = (&mut child.stdin, &mut child.stdout, &mut child.stderr);
    #[cfg(windows)]
    let mut stdout = child.stdout().take().unwrap();
    #[cfg(windows)]
    let mut stderr = child.stderr().take().unwrap();
    #[cfg(windows)]
    let stdin = child.stdin().take();
    #[cfg(unix)]
    let (stdin, mut stdout, mut stderr) =
        (stdin.take(), stdout.take().unwrap(), stderr.take().unwrap());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = timeout(deadline, async {
        let input = async {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                stdin.write_all(input).await?;
            }
            Ok(())
        };
        tokio::try_join!(
            input,
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err)
        )?;
        // Keep the Unix leader unreaped until the pipes are finished. Its PID
        // pins the numeric group ID while failure/cancellation may still kill it.
        child.wait().await
    })
    .await;
    if let Ok(Ok(status)) = result {
        #[cfg(unix)]
        {
            group.0 = None;
        }
        return Ok(Output {
            status,
            stdout: out,
            stderr: err,
        });
    }

    #[cfg(unix)]
    let kill = group.kill();
    #[cfg(windows)]
    let kill = child.start_kill();
    // Continue draining after the kill to retain output written just before the deadline.
    let cleanup = timeout(Duration::from_secs(2), async {
        tokio::join!(
            child.wait(),
            stdout.read_to_end(&mut out),
            stderr.read_to_end(&mut err)
        )
    })
    .await;
    let (kind, reason) = match result {
        Ok(Err(error)) => (error.kind(), format!("collection failed: {error}")),
        Err(_) => (io::ErrorKind::TimedOut, format!("exceeded {deadline:?}")),
        Ok(Ok(_)) => unreachable!(),
    };
    Err(io::Error::new(
        kind,
        format!(
            "{program}: {reason}; process group/job kill={kill:?}, reap/drain={cleanup:?}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        ),
    ))
}
