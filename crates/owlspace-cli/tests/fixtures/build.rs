use std::{
    env,
    ffi::OsStr,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    process::Output,
    sync::OnceLock,
    time::Duration,
};

use sha2::{Digest as _, Sha256};
use tokio::process::Command;

use super::test_process;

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

pub async fn command_output(command: Command, deadline: Duration) -> Output {
    test_process::collect(command, deadline, None)
        .await
        .unwrap()
}

/// Cache the std-only native fixture per source/toolchain in the Cargo profile, not per libtest.
#[allow(dead_code, reason = "the upgrade suite only uses the process fixture")]
pub fn native(source: &Path) -> &'static Path {
    static FIXTURE: OnceLock<PathBuf> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        if let Some(binary) = env::var_os("OWLSPACE_NATIVE_FIXTURE_BIN").map(PathBuf::from) {
            assert!(
                binary.is_file(),
                "precompiled native fixture is missing: {}",
                binary.display()
            );
            return binary;
        }
        let executable = env::current_exe().unwrap();
        // New Cargo layouts can place each target in a separate build/*/out.
        let profile = executable
            .ancestors()
            .skip(1)
            .find(|candidate| candidate.join(".cargo-lock").is_file())
            .expect("native tests run from a Cargo profile or use OWLSPACE_NATIVE_FIXTURE_BIN");
        let directory = profile.join("owlspace-test-fixtures");
        fs::create_dir_all(&directory).unwrap();
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let deadline = Duration::from_secs(30);
        let toolchain = output(&rustc, deadline, |cmd| {
            cmd.arg("-vV");
        });
        assert!(toolchain.status.success(), "rustc -vV failed");
        let mut digest = Sha256::new();
        digest.update(toolchain.stdout);
        digest.update(fs::read(source).unwrap());
        let key = hex::encode(digest.finalize());
        let binary = directory.join(format!("native-{key}{}", env::consts::EXE_SUFFIX));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(format!("{key}.lock")))
            .unwrap();
        lock.lock().unwrap();
        if !binary.is_file() {
            let temporary = tempfile::tempdir_in(&directory).unwrap();
            let build = temporary
                .path()
                .join(format!("native{}", env::consts::EXE_SUFFIX));
            let compiled = output(rustc, deadline, |command| {
                command
                    .arg("--edition=2024")
                    .arg(source)
                    .arg("-o")
                    .arg(&build);
            });
            assert!(
                compiled.status.success(),
                "{}",
                String::from_utf8_lossy(&compiled.stderr)
            );
            fs::rename(build, &binary).unwrap();
        }
        binary
    })
}
