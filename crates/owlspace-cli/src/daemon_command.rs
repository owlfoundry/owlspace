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
    state::{
        DaemonStartupGuard, Profile, ProfileAlias, StateError, StateHome, UpgradeReplacementGuard,
        verify_regular_file,
    },
};
use owlspace_types::runtime_accounts::RuntimeAccountProvider;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Failure, Result, scope::Context};
use service::Service;

const PWA_REVOCATION: &str = "In each deployment's PWA, open Machines, select the Machine in its Organization, and revoke its credential.";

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
    /// Configure account management and label native slots for an enrolled local profile.
    RuntimeAccounts {
        #[arg(long)]
        profile: ProfileAlias,
        #[arg(value_enum)]
        mode: RuntimeAccountsMode,
        /// Slot UUID or eight-character suffix shown in Machine details.
        #[arg(long, required_if_eq_any([("mode", "label"), ("mode", "login"), ("mode", "register"), ("mode", "unregister")]))]
        slot: Option<String>,
        /// Local alias shown only to the Machine owner (letters, digits, spaces, - and _).
        #[arg(long, required_if_eq("mode", "label"), requires("slot"))]
        name: Option<String>,
        /// Native harness to install into a new, private slot.
        #[arg(long, required_if_eq("mode", "prepare"), value_parser = parse_local_provider)]
        provider: Option<RuntimeAccountProvider>,
        /// `MiniMax` Code login region (`cn` or `global`).
        #[arg(long, value_parser = ["cn", "global"])]
        region: Option<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum RuntimeAccountsMode {
    Enable,
    Disable,
    Label,
    Prepare,
    Login,
    Register,
    Unregister,
}

fn parse_local_provider(value: &str) -> std::result::Result<RuntimeAccountProvider, String> {
    RuntimeAccountProvider::LOCAL_REGISTRATION
        .into_iter()
        .find(|provider| provider.harness() == value)
        .ok_or_else(|| {
            format!(
                "Supported local providers: {}",
                RuntimeAccountProvider::LOCAL_REGISTRATION
                    .map(RuntimeAccountProvider::harness)
                    .join(", ")
            )
        })
}

#[allow(clippy::too_many_lines)]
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
        DaemonCommand::RuntimeAccounts {
            profile,
            mode,
            slot,
            name,
            provider,
            region,
        } => {
            runtime_accounts(
                &home,
                &profile,
                mode,
                slot.as_deref(),
                name.as_deref(),
                provider,
                region.as_deref(),
            )
            .await
        }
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
                    let mut data = status(&home).await?;
                    check_linger(&mut data).await;
                    Ok(data)
                }
                DaemonCommand::Uninstall => {
                    let (registered, _guard) = service.prepare_uninstall(None).await?;
                    service.unregister(registered).await?;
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

async fn runtime_accounts(
    home: &StateHome,
    profile: &ProfileAlias,
    mode: RuntimeAccountsMode,
    slot: Option<&str>,
    name: Option<&str>,
    provider: Option<RuntimeAccountProvider>,
    region: Option<&str>,
) -> Result {
    daemon::refresh_runtime_search(home)?;
    let state = home.profile(profile)?;
    let parse_slot = || state.resolve_runtime_account_slot(slot.ok_or(StateError::InvalidState)?);
    let mut result = match mode {
        RuntimeAccountsMode::Prepare => {
            let provider = provider.ok_or(StateError::InvalidState)?;
            let (id, home) = daemon::prepare_local_account(&state, provider).await?;
            return Ok(
                json!({"profile":profile,"slot_id":id,"provider":provider,"native_home":home}),
            );
        }
        RuntimeAccountsMode::Login => {
            let slot = parse_slot()?;
            daemon::login_local_account(&state, slot, region).await?;
            return Ok(json!({"profile":profile,"slot_id":slot,"state":"login_exited"}));
        }
        RuntimeAccountsMode::Unregister => {
            let slot = parse_slot()?;
            state.unregister_runtime_account(slot)?;
            json!({"profile":profile,"slot_id":slot,"state":"unregistered_locally"})
        }
        RuntimeAccountsMode::Register => {
            let slot = parse_slot()?;
            let provider = daemon::register_local_account(&state, slot).await?;
            json!({"profile":profile,"slot_id":slot,"provider":provider,"state":"registered_locally"})
        }
        RuntimeAccountsMode::Label => {
            let (Some(slot), Some(name)) = (slot, name) else {
                return Err(StateError::InvalidState.into());
            };
            let id = state.set_runtime_account_alias(slot, name)?;
            json!({"profile": profile, "slot_id": id, "alias": name})
        }
        RuntimeAccountsMode::Enable | RuntimeAccountsMode::Disable => {
            let enabled = matches!(mode, RuntimeAccountsMode::Enable);
            state.set_runtime_accounts(enabled)?;
            json!({"profile": profile, "runtime_accounts_enabled": enabled})
        }
    };
    result["daemon_reload"] = json!(request_reload(home, profile).await);
    Ok(result)
}

pub(super) async fn check_linger(data: &mut Value) {
    if service::linger_disabled().await {
        data["linger"] = json!({"state": "disabled", "next_action": service::LINGER_HINT});
    }
}

pub(super) fn print_linger_hint(data: &Value) {
    if let Some(hint) = data["linger"]["next_action"].as_str() {
        eprintln!("{hint}");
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
    if parts
        .windows(3)
        .any(|part| part[0] == ".cargo" && part[1] == "bin")
    {
        return Installation::Managed("Cargo (cargo uninstall owlspace-cli)");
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
    let default = default_path()?;
    let exe = installed_executable()?;
    let kind = installation(&exe, &default);
    let target = match kind {
        Installation::Managed(_) => {
            "Deregister the OwlSpace user service; its executable belongs to the package manager."
        }
        Installation::Standalone => {
            "Remove the standalone OwlSpace executable and deregister its user service."
        }
        Installation::Unknown => {
            return Err(Failure::new(
                3,
                "installation_unknown",
                "The executable is not at a known installation path and was kept.",
            )
            .with_next(
                "Use your package manager or remove it manually after owlspace daemon uninstall.",
            ));
        }
    };
    let data_scope = if purge_data {
        "Purge local profile data? Project directories and external runtimes are kept."
    } else {
        "Proceed? Profiles and data are kept."
    };
    context.confirm(&format!("{target} {data_scope}"))?;

    let journal = home.lock_upgrade_if_present()?;
    let _replacement = UpgradeReplacementGuard::acquire(&exe)?;
    if installed_executable()? != exe || installation(&exe, &default) != kind {
        return Err(Failure::new(
            3,
            "installation_unknown",
            "The OwlSpace installation changed before removal. Inspect it and retry.",
        ));
    }
    let upgrade = home.upgrade()?.unwrap_or_default();
    if upgrade.interrupted_swap.is_some() {
        return Err(crate::upgrade::interrupted());
    }
    let foreground = (kind == Installation::Standalone).then_some(exe.as_path());
    let service = Service::new(&home)?;
    let (registered, guard) = service.prepare_uninstall(foreground).await?;
    if journal.is_none() && guard.is_some() {
        return Err(Failure::new(
            3,
            "local_state_changed",
            "The OwlSpace state root was initialized during uninstall. Retry to lock its upgrade journal.",
        ));
    }
    let prepared_purge = if purge_data {
        guard
            .as_ref()
            .map(DaemonStartupGuard::prepare_purge)
            .transpose()?
    } else {
        None
    };
    service.unregister(registered).await?;
    let affected = if let Some(prepared) = prepared_purge {
        Some(prepared.purge_data()?)
    } else if purge_data {
        Some(Vec::new())
    } else {
        // A damaged profile cannot authorize a purge, but should not block a removal
        // that keeps all profile data. Null reports an inventory we could not verify.
        inventory_profiles(&home).ok()
    };
    let mut result = json!({
        "local_profiles": if purge_data { "purged" } else { "preserved" },
        "affected_profiles": affected.map(affected_profile_report),
        "remote_revocation": "not_attempted",
        "pwa_revocation": PWA_REVOCATION,
        "completion": purge_data.then_some("Removed locally; server revocation unverified"),
    });
    if let Installation::Managed(manager) = kind {
        result["state"] = json!("package_managed");
        result["binary_removed"] = json!(false);
        result["next_action"] = json!(format!("Remove OwlSpace using {manager}."));
        return Ok(result);
    }

    result["state"] = json!(remove_binary(&default)?);
    result["next_action"] = json!(PWA_REVOCATION);
    #[cfg(windows)]
    if !remove_verified_backup(
        &default.with_extension("exe.old"),
        upgrade.previous_binary_sha256,
    ) {
        result["previous_binary"] =
            json!("retained: owlspace.exe.old is unverified or still in use");
    }
    Ok(result)
}

fn affected_profile_report(profiles: Vec<(ProfileAlias, Profile)>) -> Vec<Value> {
    profiles
        .into_iter()
        .map(|(alias, profile)| {
            json!({
                "alias": alias,
                "origin": profile.origin(),
                "organization_id": profile.organization_id,
                "machine_id": profile.machine_id,
            })
        })
        .collect()
}

fn inventory_profiles(home: &StateHome) -> Result<Vec<(ProfileAlias, Profile)>> {
    home.profiles()?
        .into_iter()
        .map(|alias| {
            let profile = home.profile(&alias)?.profile()?;
            Ok((alias, profile))
        })
        .collect()
}

fn installed_executable() -> Result<PathBuf> {
    executable()?.canonicalize().map_err(|_| {
        Failure::new(
            3,
            "installation_unknown",
            "Cannot resolve the installed OwlSpace executable.",
        )
    })
}

// Only a backup whose bytes match the journal can be removed. Missing is success.
#[cfg(any(windows, test))]
fn remove_verified_backup(path: &Path, previous: Option<[u8; 32]>) -> bool {
    match crate::upgrade::image_hash(path) {
        Ok(None) => true,
        Ok(Some(hash)) if Some(hash) == previous => fs::remove_file(path).is_ok(),
        _ => false,
    }
}

#[cfg(unix)]
fn remove_binary(path: &Path) -> Result<&'static str> {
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
fn remove_binary(path: &Path) -> Result<&'static str> {
    const SCRIPT: &str = "$ErrorActionPreference='Stop'; try { Wait-Process -Id ([int]$env:OWLSPACE_REMOVE_PID) -Timeout 20 -ErrorAction Stop } catch { if (Get-Process -Id ([int]$env:OWLSPACE_REMOVE_PID) -ErrorAction SilentlyContinue) { exit 1 } }; $item=Get-Item -LiteralPath $env:OWLSPACE_REMOVE_TOMBSTONE; if (!$item.PSIsContainer -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0 -and (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash -eq $env:OWLSPACE_REMOVE_SHA) { Remove-Item -LiteralPath $item.FullName }";
    schedule_binary_removal(path, |tombstone, hash| {
        std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("OWLSPACE_REMOVE_PID", std::process::id().to_string())
            .env("OWLSPACE_REMOVE_TOMBSTONE", tombstone)
            .env("OWLSPACE_REMOVE_SHA", hex::encode(hash))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    })?;
    Ok("binary_removal_scheduled")
}

#[cfg(any(windows, test))]
fn schedule_binary_removal(
    path: &Path,
    schedule: impl FnOnce(&Path, [u8; 32]) -> std::io::Result<()>,
) -> Result<()> {
    let failure = |message| Failure::new(3, "uninstall_failed", message);
    let hash = crate::upgrade::image_hash(path)
        .ok()
        .flatten()
        .ok_or_else(|| failure("Cannot identify the installed executable."))?;
    let tombstone = path.with_file_name(format!(".owlspace-uninstall-{}.exe", Uuid::new_v4()));
    // Windows lets us rename the running image on the same volume. Detach the
    // installation path while the caller still holds its replacement lock.
    fs::rename(path, &tombstone)
        .map_err(|_| failure("Cannot detach the standalone executable."))?;
    if schedule(&tombstone, hash).is_err() {
        if matches!(fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
            && fs::rename(&tombstone, path).is_ok()
        {
            return Err(failure(
                "Cannot schedule deletion of the standalone executable; its original path was restored.",
            ));
        }
        return Err(Failure::new(
            3,
            "uninstall_failed",
            format!(
                "Cannot schedule deletion or restore the original path; inspect the retained image at {}.",
                tombstone.display()
            ),
        ));
    }
    Ok(())
}

#[test]
fn delayed_binary_removal_only_owns_the_detached_image() {
    let temp = tempfile::tempdir().unwrap();
    let installed = temp.path().join("owlspace.exe");
    let image = b"original executable";
    fs::write(&installed, image).unwrap();
    let mut queued = None;
    schedule_binary_removal(&installed, |tombstone, hash| {
        queued = Some((tombstone.to_owned(), hash));
        Ok(())
    })
    .unwrap_or_else(|failure| panic!("{}", failure.message));
    let (tombstone, hash) = queued.unwrap();
    assert_ne!(tombstone, installed);
    assert_eq!(tombstone.parent(), installed.parent());
    assert!(!installed.exists());
    // Simulate reinstalling the exact same executable before delayed cleanup.
    fs::write(&installed, image).unwrap();
    assert!(remove_verified_backup(&tombstone, Some(hash)));
    assert!(!tombstone.exists());
    assert_eq!(fs::read(&installed).unwrap(), image);
}

#[test]
fn failed_binary_removal_schedule_restores_the_original_path() {
    let temp = tempfile::tempdir().unwrap();
    let installed = temp.path().join("owlspace.exe");
    fs::write(&installed, b"old executable").unwrap();
    let error = schedule_binary_removal(&installed, |tombstone, _| {
        assert!(tombstone.exists());
        assert!(!installed.exists());
        Err(std::io::ErrorKind::NotFound.into())
    })
    .err()
    .unwrap();
    assert_eq!(error.reason, "uninstall_failed");
    assert_eq!(fs::read(&installed).unwrap(), b"old executable");
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn previous_binary_is_removed_only_when_its_sha_matches() {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("owlspace.exe.old");
    fs::write(&old, b"actual old binary").unwrap();
    assert!(!remove_verified_backup(&old, None));
    assert!(!remove_verified_backup(
        &old,
        Some(Sha256::digest(b"other").into())
    ));
    assert!(old.exists());
    let hash = Sha256::digest(b"actual old binary").into();
    #[cfg(unix)]
    {
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&old, &link).unwrap();
        assert!(!remove_verified_backup(&link, Some(hash)));
    }
    assert!(remove_verified_backup(&old, Some(hash)));
    assert!(!old.exists());
    assert!(remove_verified_backup(&old, None));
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

#[cfg(test)]
#[test]
fn prepare_accepts_each_supported_provider_harness_name() {
    use clap::Parser;

    for (argument, expected) in [
        ("codex", RuntimeAccountProvider::Codex),
        ("kimi-code", RuntimeAccountProvider::KimiCode),
        ("claude", RuntimeAccountProvider::Claude),
        ("minimax-code", RuntimeAccountProvider::MiniMaxCode),
        ("grok-build", RuntimeAccountProvider::GrokBuild),
        ("qwen-code", RuntimeAccountProvider::QwenCode),
        ("opencode", RuntimeAccountProvider::OpenCode),
    ] {
        let parsed = crate::Cli::try_parse_from([
            "owlspace",
            "daemon",
            "runtime-accounts",
            "--profile",
            "fixture",
            "prepare",
            "--provider",
            argument,
        ])
        .unwrap();
        assert!(matches!(parsed.command,
            crate::Command::Daemon(Daemon { command: Some(DaemonCommand::RuntimeAccounts { provider: Some(value), .. }), .. }) if value == expected
        ));
    }
}
