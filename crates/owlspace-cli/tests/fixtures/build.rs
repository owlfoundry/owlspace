use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::OnceLock,
    time::Duration,
};

#[cfg(windows)]
use process_wrap::tokio::{CommandWrap, JobObject, KillOnDrop};
use tokio::process::Command;

pub fn output(
    program: impl AsRef<OsStr>,
    deadline: Duration,
    configure: impl FnOnce(&mut Command),
) -> Output {
    // Unit tests also call the build fixture from inside their Tokio runtime.
    std::thread::scope(|scope| {
        let mut command = Command::new(program);
        configure(&mut command);
        scope
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(command_output(command, deadline))
            })
            .join()
            .unwrap()
    })
}

pub async fn command_output(mut command: Command, deadline: Duration) -> Output {
    let diagnostic = command
        .as_std()
        .get_program()
        .to_string_lossy()
        .into_owned();
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    let output = {
        let mut command = CommandWrap::from(command);
        command.wrap(KillOnDrop).wrap(JobObject);
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("spawn {diagnostic}: {error}"));
        Box::into_pin(child.wait_with_output())
    };
    #[cfg(not(windows))]
    let output = command.kill_on_drop(true).output();
    tokio::time::timeout(deadline, output)
        .await
        .unwrap_or_else(|_| panic!("{diagnostic} did not exit within {deadline:?}"))
        .unwrap_or_else(|error| panic!("collect {diagnostic}: {error}"))
}

/// Build the std-only counterpart with the test toolchain, not a platform shell.
#[allow(dead_code, reason = "the upgrade suite only uses the process fixture")]
pub fn native(source: &Path) -> &'static Path {
    static FIXTURE: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    &FIXTURE
        .get_or_init(|| {
            let directory = tempfile::tempdir().unwrap();
            let binary = directory
                .path()
                .join(format!("native-fixture{}", env::consts::EXE_SUFFIX));
            let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let output = output(rustc, Duration::from_secs(30), |command| {
                command
                    .arg("--edition=2024")
                    .arg(source)
                    .arg("-o")
                    .arg(&binary);
            });
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            (directory, binary)
        })
        .1
}
