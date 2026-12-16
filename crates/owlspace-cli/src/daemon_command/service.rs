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
    state::StateHome,
};
use sha2::{Digest, Sha256};
use tokio::{
    process::Command,
    time::{self, Instant},
};

use crate::{Failure, Result};

use super::{
    control_failure,
    manifest::{Platform, manifest},
};

const WAIT: Duration = Duration::from_secs(12);
const UNIT: &str = "owlspace.service";
const LABEL: &str = "app.owlspace.daemon";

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
            let exists = checked("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference='Stop'; if (Get-ScheduledTask | Where-Object TaskName -eq '{name}') {{ 'present' }}")]).await?;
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
            write_manifest(path, &text)?;
            self.home.record_service_registration(Some(path))?;
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "daemon-reload"]).await?;
                checked("systemctl", &["--user", "enable", UNIT]).await?;
            }
            Platform::Launchd => {
                if !registered || !self.launchd_loaded().await? {
                    self.bootstrap().await?;
                }
            }
            Platform::Scheduler => {
                let file = tempfile::Builder::new()
                    .suffix(".xml")
                    .tempfile_in(self.home.run_dir())
                    .map_err(|_| failure("Cannot stage the user task XML."))?;
                (&file)
                    .write_all(text.as_bytes())
                    .map_err(|_| failure("Cannot write the user task XML."))?;
                checked(
                    "schtasks.exe",
                    &[
                        "/Create",
                        "/TN",
                        &task_name()?,
                        "/XML",
                        path_str(file.path())?,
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
                Some(Response::Status { .. })
            )
        {
            return Ok(());
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "start", UNIT]).await?;
            }
            Platform::Launchd => {
                if self.launchd_loaded().await? {
                    checked("launchctl", &["kickstart", &launchd_service()?]).await?;
                } else {
                    self.bootstrap().await?;
                }
            }
            Platform::Scheduler => {
                checked("schtasks.exe", &["/Run", "/TN", &task_name()?]).await?;
            }
        }
        let deadline = Instant::now() + WAIT;
        loop {
            if self.active().await?
                && matches!(
                    ipc::call(self.home, &Request::Status {}).await?,
                    Some(Response::Status { .. })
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
        let registered = self.registered().await?;
        let request = if force {
            Request::StopForce {}
        } else {
            Request::Stop {}
        };
        let response = ipc::call(self.home, &request).await;
        let (disposition, stop_started) = match response {
            Ok(Some(Response::Stopped { .. })) => {
                (if force { "stop_unknown" } else { "drained" }, true)
            }
            Ok(Some(response)) => return Err(control_failure(&response)),
            Ok(None) if registered && self.active().await? => {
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
            if down && (!registered || !self.active().await?) {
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

    pub(super) async fn uninstall(&self) -> Result<()> {
        let registered = self.registered().await?;
        self.stop(false).await?;
        if !registered {
            self.home.clear_service_registration()?;
            return Ok(());
        }
        match Platform::CURRENT {
            Platform::Systemd => {
                checked("systemctl", &["--user", "disable", UNIT]).await?;
            }
            Platform::Launchd => {
                if self.launchd_loaded().await? {
                    checked("launchctl", &["bootout", &launchd_service()?]).await?;
                }
            }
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
            Platform::Launchd => {
                let result = output("launchctl", &["print", &launchd_service()?]).await?;
                Ok(result.status.success()
                    && String::from_utf8_lossy(&result.stdout)
                        .lines()
                        .any(|line| line.trim_start().starts_with("pid = ")))
            }
            Platform::Scheduler => {
                let name = task_name()?;
                let ps = format!(
                    "$ErrorActionPreference='Stop'; (Get-ScheduledTask -TaskName '{name}').State.ToString()"
                );
                let result = checked(
                    "powershell.exe",
                    &["-NoProfile", "-NonInteractive", "-Command", &ps],
                )
                .await?;
                match String::from_utf8_lossy(&result.stdout).trim() {
                    "Queued" | "Running" => Ok(true),
                    "Ready" | "Disabled" => Ok(false),
                    _ => Err(failure("Unrecognized Task Scheduler service state.")),
                }
            }
        }
    }

    async fn launchd_loaded(&self) -> Result<bool> {
        Ok(output("launchctl", &["print", &launchd_service()?])
            .await?
            .status
            .success())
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
            Platform::Launchd => {
                checked("launchctl", &["kill", "SIGKILL", &launchd_service()?]).await?;
            }
            Platform::Scheduler => {
                checked("schtasks.exe", &["/End", "/TN", &task_name()?]).await?;
            }
        }
        Ok(())
    }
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
fn launchd_domain() -> Result<String> {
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
    Ok(format!("{}/{LABEL}", launchd_domain()?))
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
