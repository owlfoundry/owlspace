//! Command-line entrypoints for the local daemon and installation lifecycle.

pub(crate) mod manifest;

pub(crate) mod service;

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use clap::{Args, Subcommand};
use owlspace_cli::{
    daemon::{
        self, DaemonError, ProfileCondition, ReloadDisposition,
        ipc::{self, ProfileRemoval, Request, Response},
    },
    state::{ProfileAlias, StateError, StateHome, verify_regular_file},
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Failure, Result, scope::Context};
use service::Service;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub(super) struct Daemon {
    #[arg(long, hide = true)]
    service_root: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<DaemonCommand>,
}

#[derive(Subcommand)]
enum DaemonCommand {
    /// Register and start the per-user service.
    Install,
    /// Drain and deregister the per-user service, retaining local state.
    Uninstall,
    /// Start the registered service and verify compatible IPC readiness.
    Start,
    /// Drain the daemon and verify that it stopped.
    Stop {
        /// Stop immediately; pending deliveries remain in the ledger for recovery.
        #[arg(long)]
        force: bool,
    },
    /// Drain the daemon, then restart the registered service.
    Restart,
    /// Query live local daemon state over private IPC.
    Status,
    /// Show recent local daemon lifecycle events.
    Logs {
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u16).range(1..=256))]
        lines: u16,
    },
    /// Validate and reload profiles in the running daemon.
    Reload,
}

pub(super) async fn run(args: Daemon) -> Result {
    let Some(command) = args.command else {
        let managed = args.service_root.is_some();
        let home = if let Some(root) = args.service_root {
            StateHome::open_service_root(root)?
        } else {
            StateHome::discover()?
        };
        tokio::select! {
            result = daemon::run_with_mode(home.clone(), managed) => result?,
            () = crate::upgrade::background(&home, managed) => unreachable!("background runs until daemon exit"),
        }
        return Ok(json!({"state": "stopped"}));
    };
    let home = match command {
        DaemonCommand::Install => StateHome::discover()?,
        _ => StateHome::discover_read_only()?,
    };
    match command {
        DaemonCommand::Status => status(&home).await,
        DaemonCommand::Logs { lines } => {
            Ok(json!({"events": daemon::recent_logs(&home, usize::from(lines))?}))
        }
        DaemonCommand::Reload => match ipc::call(
            &home,
            &Request::Reload {
                cancel_removal: None,
            },
        )
        .await?
        {
            Some(Response::Reload { profiles }) => {
                let blocked = profiles.iter().any(|p| {
                    matches!(
                        p.disposition,
                        ReloadDisposition::Preserved | ReloadDisposition::Blocked
                    )
                });
                let data = json!({"profiles": profiles});
                if blocked {
                    return Err(Failure::new(3, "reload_partial", "Some profiles could not be reloaded; active configurations were preserved.").with_data(data));
                }
                Ok(data)
            }
            Some(response) => Err(control_failure(&response)),
            None => Err(Failure::new(
                3,
                "daemon_unavailable",
                "The Machine daemon is not running.",
            )),
        },
        command => {
            let service = Service::new(&home)?;
            match command {
                DaemonCommand::Install => {
                    service.install(&executable()?).await?;
                    status(&home).await
                }
                DaemonCommand::Uninstall => {
                    service.uninstall().await?;
                    Ok(json!({"state": "unregistered"}))
                }
                DaemonCommand::Start => {
                    service.start().await?;
                    status(&home).await
                }
                DaemonCommand::Stop { force } => {
                    let disposition = service.stop(force).await?;
                    Ok(json!({"state": "not_running", "disposition": disposition}))
                }
                DaemonCommand::Restart => {
                    service.stop(false).await?;
                    service.start().await?;
                    status(&home).await
                }
                _ => unreachable!("handled control-only commands"),
            }
        }
    }
}

pub(super) async fn status(home: &StateHome) -> Result {
    match ipc::call(home, &Request::Status {}).await? {
        Some(Response::Status { daemon }) => {
            let mut payload = serde_json::to_value(daemon).map_err(|_| {
                Failure::new(1, "daemon_ipc_failed", "Cannot encode daemon status.")
            })?;
            payload["state"] = json!("running");
            Ok(payload)
        }
        Some(response) => Err(control_failure(&response)),
        None => Ok(
            json!({"state": "not_running", "reason": "daemon_unavailable", "next_action": "Start the daemon with owlspace daemon or owlspace daemon start."}),
        ),
    }
}

pub(super) async fn request_reload(home: &StateHome, alias: &ProfileAlias) -> &'static str {
    match ipc::call(
        home,
        &Request::Reload {
            cancel_removal: None,
        },
    )
    .await
    {
        Ok(Some(Response::Reload { profiles }))
            if profiles.iter().any(|p| {
                p.alias == *alias && matches!(p.disposition, ReloadDisposition::Scheduled)
            }) =>
        {
            "scheduled"
        }
        Ok(None) => "not_running",
        _ => "pending",
    }
}

pub(super) async fn daemon_manages(home: &StateHome, alias: &ProfileAlias) -> Result<bool> {
    match ipc::call(home, &Request::Status {}).await? {
        None => Ok(false),
        Some(Response::Status { daemon }) => Ok(daemon.profiles.iter().any(|p| {
            p.alias == *alias
                && !matches!(
                    p.condition,
                    ProfileCondition::Invalid
                        | ProfileCondition::CredentialUnavailable
                        | ProfileCondition::Revoked
                        | ProfileCondition::Draining
                )
        })),
        Some(response) => Err(control_failure(&response)),
    }
}

pub(super) async fn remove_profile(
    home: &StateHome,
    alias: &ProfileAlias,
    installation_id: Uuid,
    purge_data: bool,
) -> Result<()> {
    let operation_id = Uuid::new_v4();
    let request = Request::DrainProfile {
        alias: alias.clone(),
        installation_id,
        operation_id,
    };
    match ipc::call(home, &request).await? {
        None => {
            home.remove_stopped_profile(alias, installation_id, purge_data)?;
        }
        Some(Response::Drained) => {
            if let Err(error) =
                home.remove_drained_profile(alias, installation_id, operation_id, purge_data)
            {
                let cancel = Request::Reload {
                    cancel_removal: Some(ProfileRemoval {
                        alias: alias.clone(),
                        installation_id,
                        operation_id,
                    }),
                };
                let resumed = matches!(ipc::call(home, &cancel).await,
                    Ok(Some(Response::Reload { profiles })) if profiles.iter().any(|p| p.alias == *alias && matches!(p.disposition, ReloadDisposition::Scheduled)));
                return Err(Failure::from(error).with_data(
                    json!({"daemon_reload": if resumed { "scheduled" } else { "pending" }}),
                ));
            }
            request_reload(home, alias).await;
        }
        Some(response) => return Err(control_failure(&response)),
    }
    Ok(())
}

pub(crate) fn control_failure(response: &Response) -> Failure {
    match response {
        Response::RecoveryPending => StateError::ProfileRecoveryPending.into(),
        Response::LedgerUnreadable => StateError::ProfileLedgerUnreadable.into(),
        Response::ProfileChanged => Failure::new(
            3,
            "profile_changed",
            "The local daemon profile identity changed before drain. Inspect status and retry.",
        ),
        Response::InvalidState => Failure::new(
            3,
            "reload_failed",
            "The daemon could not read local profile configuration.",
        ),
        Response::Stopping => Failure::new(3, "daemon_stopping", "The local daemon is stopping."),
        Response::DaemonChanged => Failure::new(
            3,
            "upgrade_daemon_changed",
            "The daemon changed before drain.",
        ),
        _ => DaemonError::IpcProtocol.into(),
    }
}

impl From<DaemonError> for Failure {
    fn from(error: DaemonError) -> Self {
        match error {
            DaemonError::State(error) => error.into(),
            DaemonError::IpcUnknown => Self::new(4, "unknown_commit", error.to_string()).with_next(
                "Inspect daemon status and local profile state before retrying the operation.",
            ),
            DaemonError::IpcVersion => Self::new(3, "daemon_ipc_incompatible", error.to_string()),
            _ => Self::new(3, "daemon_ipc_failed", error.to_string()),
        }
    }
}

pub(crate) fn executable() -> Result<PathBuf> {
    env::current_exe().map_err(|_| {
        Failure::new(
            3,
            "installation_unknown",
            "Cannot locate the current OwlSpace executable.",
        )
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Installation {
    Standalone,
    Managed(&'static str),
    Unknown,
}

pub(crate) fn installation(exe: &Path, standalone: &Path) -> Installation {
    let parts: Vec<_> = exe
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    if parts
        .iter()
        .any(|p| matches!(p.as_str(), "cellar" | "caskroom" | "homebrew"))
    {
        return Installation::Managed("Homebrew");
    }
    if parts.iter().any(|p| p == "scoop") {
        return Installation::Managed("Scoop");
    }
    if parts
        .iter()
        .any(|p| matches!(p.as_str(), "winget" | "windowsapps"))
    {
        return Installation::Managed("WinGet or Microsoft Store");
    }
    if parts.iter().any(|p| p == "chocolatey") {
        return Installation::Managed("Chocolatey");
    }
    let display = exe.to_string_lossy();
    if display.starts_with("/nix/store/") {
        return Installation::Managed("Nix");
    }
    if display.starts_with("/usr/bin/") || display.starts_with("/bin/") {
        return Installation::Managed("your system package manager");
    }
    if fs::symlink_metadata(standalone).is_ok_and(|metadata| verify_regular_file(&metadata).is_ok())
        && standalone.canonicalize().is_ok_and(|path| path == exe)
    {
        Installation::Standalone
    } else {
        Installation::Unknown
    }
}

pub(crate) fn default_path() -> Result<PathBuf> {
    if cfg!(windows) {
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| {
                Failure::new(
                    3,
                    "installation_unknown",
                    "Cannot locate the standalone installation directory.",
                )
            })?;
        Ok(base.join("Programs/OwlSpace/owlspace.exe"))
    } else {
        Ok(service::user_home()?.join(".local/bin/owlspace"))
    }
}

pub(super) async fn uninstall(context: &Context<'_>, purge_data: bool) -> Result<Value> {
    let home = StateHome::discover_read_only()?;
    let exe = executable()?;
    let default = default_path()?;
    let kind = installation(
        &exe.canonicalize().unwrap_or_else(|_| exe.clone()),
        &default,
    );
    if let Installation::Managed(manager) = kind {
        return Ok(
            json!({"state": "package_managed", "next_action": format!("Remove OwlSpace using {manager}."), "binary_removed": false}),
        );
    }
    if kind == Installation::Unknown {
        return Err(Failure::new(3, "installation_unknown", "The running executable is not at a known standalone installation path. It was kept.")
            .with_next("Use the original package manager or remove the binary manually after owlspace daemon uninstall."));
    }
    // Never follow a symlink to a path owned by a package manager or an unrelated installation.
    let metadata = fs::symlink_metadata(&default).map_err(|_| {
        Failure::new(
            3,
            "installation_unknown",
            "The standalone installation cannot be inspected.",
        )
    })?;
    if verify_regular_file(&metadata).is_err() {
        return Err(Failure::new(
            3,
            "installation_unknown",
            "The standalone executable is not a regular file.",
        ));
    }
    context.confirm(if purge_data { "Remove the standalone OwlSpace installation and purge local profile data? Project directories and external runtimes are kept." }
        else { "Remove the standalone OwlSpace executable and service? Profiles and data are kept." })?;
    Service::new(&home)?.uninstall().await?;
    if purge_data {
        home.purge_stopped_data()?;
    }
    let binary = remove_binary(default)?;
    Ok(
        json!({"state": binary, "local_profiles": if purge_data { "purged" } else { "preserved" }, "remote_revocation": "not_attempted", "next_action": if purge_data { Some("Revoke obsolete remote credentials in the PWA.") } else { None } }),
    )
}

#[cfg(unix)]
fn remove_binary(path: PathBuf) -> Result<&'static str> {
    fs::remove_file(path).map_err(|_| {
        Failure::new(
            3,
            "uninstall_failed",
            "Cannot remove the standalone executable.",
        )
    })?;
    Ok("removed")
}

#[cfg(windows)]
fn remove_binary(path: PathBuf) -> Result<&'static str> {
    use sha2::{Digest, Sha256};
    let bytes = fs::read(&path).map_err(|_| {
        Failure::new(
            3,
            "uninstall_failed",
            "Cannot identify the installed executable.",
        )
    })?;
    let hash = hex::encode(Sha256::digest(bytes));
    // A running Windows executable cannot be deleted. Remove this exact image after exit.
    let script = "$ErrorActionPreference='Stop'; try { Wait-Process -Id ([int]$env:OWLSPACE_REMOVE_PID) -Timeout 20 -ErrorAction Stop } catch { if (Get-Process -Id ([int]$env:OWLSPACE_REMOVE_PID) -ErrorAction SilentlyContinue) { exit 1 } }; $item=Get-Item -LiteralPath $env:OWLSPACE_REMOVE_BIN; if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0 -and (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash -eq $env:OWLSPACE_REMOVE_SHA) { Remove-Item -LiteralPath $item.FullName }";
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("OWLSPACE_REMOVE_PID", std::process::id().to_string())
        .env("OWLSPACE_REMOVE_BIN", path)
        .env("OWLSPACE_REMOVE_SHA", hash)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| {
            Failure::new(
                3,
                "uninstall_failed",
                "Cannot schedule deletion of the standalone executable.",
            )
        })?;
    Ok("binary_removal_scheduled")
}

#[test]
fn only_known_standalone_binary_is_deletable() {
    let scratch = tempfile::tempdir().unwrap();
    let standalone = scratch.path().canonicalize().unwrap().join("owlspace");
    fs::write(&standalone, b"installed").unwrap();
    assert_eq!(
        installation(&standalone, &standalone),
        Installation::Standalone
    );
    assert_eq!(
        installation(
            Path::new("/opt/homebrew/Cellar/owlspace/bin/owlspace"),
            &standalone
        ),
        Installation::Managed("Homebrew")
    );
    #[cfg(unix)]
    assert_eq!(
        installation(Path::new("/usr/bin/owlspace"), &standalone),
        Installation::Managed("your system package manager")
    );
    assert_eq!(
        installation(Path::new("/download/bin/owlspace"), &standalone),
        Installation::Unknown
    );
}
