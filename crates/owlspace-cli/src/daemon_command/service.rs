use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use owlspace_cli::{
    daemon::{
        DaemonError,
        ipc::{self, Request, Response},
    },
    state::{DaemonStartupGuard, StateHome},
};
use sha2::{Digest, Sha256};
use tokio::{
    process::Command,
    time::{self, Instant},
};

use crate::{Failure, Result};

use super::{
    control_failure,
    manifest::{LAUNCHD_LABEL, Platform, manifest, scheduler_xml_bytes},
};

const WAIT: Duration = Duration::from_secs(12);
const UNIT: &str = "owlspace.service";
pub(super) const LINGER_HINT: &str = "For the daemon to start before login on a headless Linux host, run loginctl enable-linger \"$USER\".";

#[cfg(target_os = "linux")]
pub(super) async fn linger_disabled() -> bool {
    let uid = rustix::process::geteuid().as_raw().to_string();
    let mut command = Command::new("loginctl");
    command
        .args(["show-user", &uid, "-p", "Linger", "--value"])
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    time::timeout(Duration::from_millis(500), command.output())
        .await
        .is_ok_and(|result| {
            result.is_ok_and(|output| {
                output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "no"
            })
        })
}

#[cfg(not(target_os = "linux"))]
#[expect(clippy::unused_async, reason = "only Linux has logind")]
pub(super) async fn linger_disabled() -> bool {
    false
}

pub(crate) struct Service<'a> {
    home: &'a StateHome,
    root: PathBuf,
    path: Option<PathBuf>,
    recorded: bool,
    owner: String,
}

impl<'a> Service<'a> {
    pub(crate) fn new(home: &'a StateHome) -> Result<Self> {
        let run = home.run_dir();
        let root = run
            .parent()
            .ok_or_else(|| failure("Missing local state root."))?
            .to_owned();
        let owner = format!(
            "OwlSpace user daemon [{}]",
            hex::encode(Sha256::digest(root.as_os_str().as_encoded_bytes()))
        );
        let path = match Platform::CURRENT {
            Platform::Systemd => {
                let config = env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute());
                Some(
                    config
                        .map_or_else(|| user_home().map(|p| p.join(".config")), Ok)?
                        .join("systemd/user")
                        .join(UNIT),
                )
            }
            Platform::Launchd => {
                Some(user_home()?.join("Library/LaunchAgents/app.owlspace.daemon.plist"))
            }
            Platform::Scheduler => None,
        };
        let recorded = if path.is_some() {
            home.service_manifest()?
        } else {
            None
        };
        if recorded.as_ref().is_some_and(|p| {
            !p.is_absolute()
                || p.file_name() != path.as_ref().and_then(|default| default.file_name())
        }) {
            return Err(failure(
                "Invalid path in the recorded OwlSpace user service registration.",
            ));
        }
        let has_record = recorded.is_some();
        let path = recorded.or(path);
        Ok(Self {
            home,
            root,
            path,
            recorded: has_record,
            owner,
        })
    }

    pub(crate) async fn registered(&self) -> Result<bool> {
        let contents = if let Some(path) = &self.path {
            match fs::symlink_metadata(path) {
                Ok(meta) if meta.is_file() && meta.len() <= 64 * 1024 => (),
                Ok(_) => {
                    return Err(failure(
                        "The service registration path is not a regular OwlSpace manifest.",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound && self.recorded => {
                    return Err(failure(
                        "The installed service manifest is missing; inspect the user supervisor before retrying.",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(_) => return Err(failure("Cannot inspect the service registration.")),
            }
            fs::read_to_string(path)
                .map_err(|_| failure("Cannot read the service registration."))?
        } else {
            let name = task_name()?;
            let exists = checked("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference='Stop'; if (Get-ScheduledTask -TaskPath '\\' | Where-Object TaskName -eq '{name}') {{ 'present' }}")]).await?;
            if !String::from_utf8_lossy(&exists.stdout)
                .lines()
                .any(|line| line.trim() == "present")
            {
                return Ok(false);
            }
            let result = checked("schtasks.exe", &["/Query", "/TN", &name, "/XML"]).await?;
            String::from_utf8_lossy(&result.stdout).replace('\0', "")
        };
        if !contents.contains(&self.owner) {
            return Err(failure(
                "The existing user service belongs to a different OwlSpace state root or is not OwlSpace-owned.",
            ));
        }
        Ok(true)
    }

    pub(super) async fn install(&self, exe: &Path) -> Result<()> {
        let registered = self.registered().await?;
        let sid = if cfg!(windows) { sid()? } else { String::new() };
        let text = manifest(Platform::CURRENT, exe, &self.root, &self.owner, &sid)?;
        if let Some(path) = &self.path {
            if matches!(Platform::CURRENT, Platform::Launchd) {
                let changed = !registered
                    || fs::read_to_string(path)
                        .map_err(|_| failure("Cannot read the service registration."))?
                        != text;
                if changed {
                    if self.launchd_state().await?.is_some() {
                        if !registered {
                            return Err(failure(
                                "A LaunchAgent with the OwlSpace label is loaded without its owned manifest.",
                            ));
                        }
                        self.stop_registered_for_change().await?;
                    }
                    // Leave the previous plist in place until bootout succeeds.
                    write_manifest(path, &text)?;
                }
            } else {
                write_manifest(path, &text)?;
            }
            self.home.record_service_registration(Some(path))?;
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "daemon-reload"]).await?;
                checked("systemctl", &["--user", "enable", UNIT]).await?;
            }
            Platform::Launchd => (),
            Platform::Scheduler => {
                let xml_path = stage_scheduler_xml(&self.home.run_dir(), &text)?;
                checked(
                    "schtasks.exe",
                    &[
                        "/Create",
                        "/TN",
                        &task_name()?,
                        "/XML",
                        path_str(&xml_path)?,
                        "/F",
                    ],
                )
                .await?;
                self.home.record_service_registration(None)?;
            }
        }
        self.start().await
    }

    pub(crate) async fn start(&self) -> Result<()> {
        if !self.registered().await? {
            return Err(failure(
                "Install the OwlSpace user service before starting it.",
            ));
        }
        if self.active().await?
            && matches!(
                ipc::call(self.home, &Request::Status {}).await?,
                Some(Response::Status { daemon }) if daemon.service_managed
            )
        {
            return Ok(());
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "start", UNIT]).await?;
            }
            Platform::Launchd => {
                if self.launchd_state().await?.is_some() {
                    checked("launchctl", &["kickstart", &launchd_service()?]).await?;
                } else {
                    self.bootstrap().await?;
                }
            }
            Platform::Scheduler => {
                let name = task_name()?;
                checked("schtasks.exe", &["/Change", "/TN", &name, "/ENABLE"]).await?;
                checked("schtasks.exe", &["/Run", "/TN", &name]).await?;
            }
        }
        let deadline = Instant::now() + WAIT;
        loop {
            if self.active().await?
                && matches!(
                    ipc::call(self.home, &Request::Status {}).await?,
                    Some(Response::Status { daemon }) if daemon.service_managed
                )
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(failure(
                    "The user service did not confirm compatible daemon IPC readiness.",
                ));
            }
            time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(super) async fn stop(&self, force: bool) -> Result<&'static str> {
        let request = if force {
            Request::StopForce {}
        } else {
            Request::Stop {}
        };
        self.stop_with(&request, force, self.registered().await?)
            .await
    }

    async fn stop_with(
        &self,
        request: &Request,
        force: bool,
        registered: bool,
    ) -> Result<&'static str> {
        let response = ipc::call(self.home, request).await;
        let (disposition, stop_started) = match response {
            Ok(Some(Response::Stopped { .. })) => {
                (if force { "stop_unknown" } else { "drained" }, true)
            }
            Ok(Some(response)) => return Err(control_failure(&response)),
            Ok(None) if registered && self.active().await? && !self.awaiting_restart().await? => {
                if !force {
                    return Err(failure(
                        "The supervisor reports an active daemon without compatible IPC; refusing to bypass drain.",
                    ));
                }
                self.force_supervisor_stop().await?;
                ("stop_unknown", true)
            }
            Err(DaemonError::IpcVersion) if force && registered && self.active().await? => {
                // Version negotiation rejected the request before sending StopForce.
                self.force_supervisor_stop().await?;
                ("stop_unknown", true)
            }
            Ok(None) => ("not_running", false),
            Err(error) => return Err(error.into()),
        };
        let deadline = Instant::now() + WAIT;
        loop {
            let down = match ipc::call(self.home, &Request::Status {}).await {
                Ok(status) => status.is_none(),
                // After acknowledging stop, the daemon may close a connection
                // during its handshake. Recheck; a reset isn't proof of shutdown.
                Err(DaemonError::IpcVersion) if stop_started => false,
                Err(DaemonError::Io(error))
                    if stop_started
                        && matches!(
                            error.kind(),
                            io::ErrorKind::ConnectionReset
                                | io::ErrorKind::BrokenPipe
                                | io::ErrorKind::UnexpectedEof
                        ) =>
                {
                    false
                }
                Err(error) => return Err(error.into()),
            };
            if down && (!registered || !self.active().await? || self.awaiting_restart().await?) {
                if registered {
                    self.cancel_restart().await?;
                    if self.active().await?
                        || ipc::call(self.home, &Request::Status {}).await?.is_some()
                    {
                        return Err(failure(
                            "Daemon stop was not confirmed after canceling supervisor retries.",
                        ));
                    }
                }
                return Ok(disposition);
            }
            if Instant::now() >= deadline {
                return Err(failure(
                    "Daemon stop was not confirmed by IPC and the user supervisor.",
                ));
            }
            time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(super) async fn prepare_uninstall(
        &self,
        foreground_exe: Option<&Path>,
    ) -> Result<(bool, Option<DaemonStartupGuard>)> {
        let registered = self.registered().await?;
        if registered {
            self.stop_registered_for_change().await?;
        }
        if let Some(exe) = foreground_exe
            && let Some(Response::Status { daemon }) =
                ipc::call(self.home, &Request::Status {}).await?
            && !daemon.service_managed
            && daemon
                .executable
                .and_then(|path| path.canonicalize().ok())
                .as_deref()
                == Some(exe)
        {
            self.stop_with(
                &Request::StopForUpgrade {
                    generation: daemon.generation,
                    automatic: false,
                },
                false,
                false,
            )
            .await?;
        }
        let guard = self.home.guard_daemon_startup_if_present(registered)?;
        Ok((registered, guard))
    }

    pub(super) async fn unregister(&self, registered: bool) -> Result<()> {
        if self.registered().await? != registered {
            return Err(failure(
                "The user service registration changed during uninstall. Retry after inspecting it.",
            ));
        }
        if !registered {
            self.home.clear_service_registration()?;
            return Ok(());
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "disable", UNIT]).await?;
            }
            Platform::Launchd => (),
            Platform::Scheduler => {
                checked("schtasks.exe", &["/Delete", "/TN", &task_name()?, "/F"]).await?;
            }
        }
        if let Some(path) = &self.path {
            fs::remove_file(path)
                .map_err(|_| failure("Cannot remove the OwlSpace user service manifest."))?;
        }
        if matches!(Platform::CURRENT, Platform::Systemd) {
            checked("systemctl", &["--user", "daemon-reload"]).await?;
        }
        if self.path.is_none() && self.registered().await? {
            return Err(failure("The user service is still registered."));
        }
        self.home.clear_service_registration()?;
        Ok(())
    }

    async fn stop_registered_for_change(&self) -> Result<()> {
        match ipc::call(self.home, &Request::Status {}).await? {
            Some(Response::Status { daemon }) if daemon.service_managed => {
                self.stop_with(
                    &Request::StopForUpgrade {
                        generation: daemon.generation,
                        automatic: false,
                    },
                    false,
                    true,
                )
                .await?;
            }
            Some(Response::Status { .. }) | None => {
                if self.active().await? && !self.awaiting_restart().await? {
                    return Err(failure(
                        "The supervisor reports an active daemon without compatible service IPC; refusing to bypass drain.",
                    ));
                }
                self.cancel_restart().await?;
                if self.active().await? {
                    return Err(failure(
                        "The supervisor reports an active service after canceling retries.",
                    ));
                }
            }
            Some(response) => return Err(control_failure(&response)),
        }
        Ok(())
    }

    pub(crate) async fn active(&self) -> Result<bool> {
        match Platform::CURRENT {
            Platform::Systemd => {
                let result = checked(
                    "systemctl",
                    &["--user", "show", "--property=ActiveState", "--value", UNIT],
                )
                .await?;
                match String::from_utf8_lossy(&result.stdout).trim() {
                    "inactive" | "failed" => Ok(false),
                    "active" | "activating" | "reloading" | "deactivating" => Ok(true),
                    _ => Err(failure("Unrecognized systemd service state.")),
                }
            }
            Platform::Launchd => Ok(self.launchd_state().await?.unwrap_or(false)),
            Platform::Scheduler => match scheduler_state().await?.as_str() {
                "Queued" | "Running" => Ok(true),
                "Ready" | "Disabled" => Ok(false),
                _ => Err(failure("Unrecognized Task Scheduler service state.")),
            },
        }
    }

    async fn launchd_state(&self) -> Result<Option<bool>> {
        let result = output("launchctl", &["print", &launchd_service()?]).await?;
        launchd_state(&result)
    }

    async fn awaiting_restart(&self) -> Result<bool> {
        match Platform::CURRENT {
            Platform::Systemd => {
                let result = checked(
                    "systemctl",
                    &["--user", "show", "--property=SubState", "--value", UNIT],
                )
                .await?;
                Ok(String::from_utf8_lossy(&result.stdout).trim() == "auto-restart")
            }
            Platform::Scheduler => Ok(scheduler_state().await? == "Queued"),
            Platform::Launchd => Ok(false), // Active already distinguishes loaded from running.
        }
    }

    async fn cancel_restart(&self) -> Result<()> {
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "stop", UNIT]).await?;
            }
            Platform::Launchd => {
                if self.launchd_state().await?.is_some() {
                    checked("launchctl", &["bootout", &launchd_service()?]).await?;
                }
            }
            Platform::Scheduler => {
                checked(
                    "schtasks.exe",
                    &["/Change", "/TN", &task_name()?, "/DISABLE"],
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn bootstrap(&self) -> Result<()> {
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| failure("Missing LaunchAgent manifest."))?;
        checked(
            "launchctl",
            &["bootstrap", &launchd_domain()?, path_str(path)?],
        )
        .await?;
        Ok(())
    }

    async fn force_supervisor_stop(&self) -> Result<()> {
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "stop", UNIT]).await?;
            }
            Platform::Launchd => self.cancel_restart().await?,
            Platform::Scheduler => {
                self.cancel_restart().await?;
                checked("schtasks.exe", &["/End", "/TN", &task_name()?]).await?;
            }
        }
        Ok(())
    }
}

fn stage_scheduler_xml(dir: &Path, text: &str) -> Result<tempfile::TempPath> {
    let mut file = tempfile::Builder::new()
        .suffix(".xml")
        .tempfile_in(dir)
        .map_err(|_| failure("Cannot stage the user task XML."))?;
    file.write_all(&scheduler_xml_bytes(text))
        .map_err(|_| failure("Cannot write the user task XML."))?;
    // schtasks needs the writer closed. TempPath keeps cleanup on both success and error.
    Ok(file.into_temp_path())
}

fn write_manifest(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| failure("Invalid service manifest path."))?;
    fs::create_dir_all(parent).map_err(|_| failure("Cannot create the user service directory."))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)
        .map_err(|_| failure("Cannot stage the user service manifest."))?;
    file.write_all(contents.as_bytes())
        .map_err(|_| failure("Cannot write the user service manifest."))?;
    file.persist(path)
        .map_err(|_| failure("Cannot install the user service manifest."))?;
    Ok(())
}

pub(super) fn user_home() -> Result<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| failure("Cannot locate the OS user's home directory."))
}

fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| failure("The service path is not Unicode."))
}

#[cfg_attr(
    unix,
    expect(
        clippy::unnecessary_wraps,
        reason = "launchd is unavailable on Windows"
    )
)]
pub(crate) fn launchd_domain() -> Result<String> {
    #[cfg(unix)]
    {
        Ok(format!("gui/{}", rustix::process::geteuid().as_raw()))
    }
    #[cfg(not(unix))]
    {
        Err(failure("launchd is unavailable on this platform."))
    }
}

fn launchd_service() -> Result<String> {
    Ok(format!("{}/{LAUNCHD_LABEL}", launchd_domain()?))
}

fn launchd_state(output: &Output) -> Result<Option<bool>> {
    if output.status.success() {
        return Ok(Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.trim_start().starts_with("pid = ")),
        ));
    }
    let message = String::from_utf8_lossy(&output.stderr);
    if matches!(output.status.code(), Some(3 | 113))
        && (message.contains("Could not find service") || message.contains("Could not find domain"))
    {
        return Ok(None);
    }
    Err(failure(
        "Cannot determine whether the OwlSpace LaunchAgent is loaded.",
    ))
}

async fn scheduler_state() -> Result<String> {
    let name = task_name()?;
    let ps = format!(
        "$ErrorActionPreference='Stop'; (Get-ScheduledTask -TaskPath '\\' -TaskName '{name}').State.ToString()"
    );
    let result = checked(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-Command", &ps],
    )
    .await?;
    Ok(String::from_utf8_lossy(&result.stdout).trim().into())
}

#[cfg(windows)]
fn sid() -> Result<String> {
    claude_ide_windows::current_user_sid()
        .map_err(|_| failure("Cannot resolve the current user's Windows SID."))
}

#[cfg(not(windows))]
fn sid() -> Result<String> {
    Err(failure("Task Scheduler is unavailable on this platform."))
}

fn task_name() -> Result<String> {
    Ok(format!("OwlSpaceDaemon-{}", sid()?))
}

async fn output(program: &str, args: &[&str]) -> Result<Output> {
    let mut command = Command::new(program);
    command
        .args(args)
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    time::timeout(WAIT, command.output())
        .await
        .map_err(|_| failure("The user service manager timed out; inspect it before retrying."))?
        .map_err(|_| {
            failure(&format!(
                "Could not run {program}; the user service manager may be unavailable."
            ))
        })
}

async fn checked(program: &str, args: &[&str]) -> Result<Output> {
    let result = output(program, args).await?;
    if !result.status.success() {
        return Err(failure(&format!(
            "{program} rejected the user-service operation. Check the user session and service registration."
        )));
    }
    Ok(result)
}

fn failure(message: &str) -> Failure {
    Failure::new(3, "user_service_failed", message)
}

#[cfg(all(test, unix))]
#[test]
fn launchd_print_separates_backoff_absence_and_query_failure() {
    use std::{os::unix::process::ExitStatusExt as _, process::ExitStatus};

    let inspect = |code, stdout: &str, stderr: &str| {
        launchd_state(&Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        })
        .map_err(|error| error.message)
    };
    assert_eq!(inspect(0, "\tpid = 42\n", "").unwrap(), Some(true));
    assert_eq!(inspect(0, "\tstate = waiting\n", "").unwrap(), Some(false));
    assert_eq!(inspect(113, "", "Could not find service").unwrap(), None);
    assert!(inspect(113, "", "Operation not permitted").is_err());
    assert!(inspect(1, "", "Could not find service").is_err());
}

#[test]
fn staged_scheduler_xml_is_closed_and_removed_on_drop() {
    const TEXT: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<Task>工具 &amp; 🦉</Task>";
    let dir = tempfile::tempdir().unwrap();
    let xml_path =
        stage_scheduler_xml(dir.path(), TEXT).unwrap_or_else(|error| panic!("{}", error.message));
    let path = xml_path.to_path_buf();
    assert_eq!(path.parent(), Some(dir.path()));
    assert_eq!(
        path.extension().and_then(std::ffi::OsStr::to_str),
        Some("xml")
    );

    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // An open writer would make this exclusive open fail with a sharing violation.
        options.share_mode(0);
    }
    let mut bytes = Vec::new();
    {
        use std::io::Read as _;
        options
            .open(&path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
    }
    let payload = bytes.strip_prefix(&[0xff, 0xfe]).expect("UTF-16LE BOM");
    let (units, remainder) = payload.as_chunks::<2>();
    assert_eq!(remainder, [] as [u8; 0]);
    let units: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), TEXT);
    drop(xml_path);
    assert_eq!(
        fs::symlink_metadata(path).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}
