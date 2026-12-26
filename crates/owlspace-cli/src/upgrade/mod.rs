//! Credential-free release discovery and the local upgrade transaction.

mod archive;
mod background;
mod release;
mod swap;

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{ExitCode, Stdio},
    time::Duration,
};

use clap::{Args, ValueEnum};
use owlspace_cli::{
    daemon::ipc::{self, Request, Response},
    state::{
        AvailableUpdate as Update, CredentialIdentity, ProfileAlias, StateError, StateHome,
        UpgradeLock, UpgradeMode as Mode, UpgradePhase, UpgradeSettings as Settings,
        UpgradeSource as Source, UpgradeState, UpgradeTransaction,
    },
};
use owlspace_client::MachineCredential;
use semver::Version;
use serde_json::json;
use tokio::{
    process::Command,
    time::{self, Instant},
};
use uuid::Uuid;

use crate::{
    Failure, Result,
    daemon_command::{self, Installation, service::Service},
    scope::Context,
};

pub(super) use background::background;
#[cfg(any(windows, test))]
pub(crate) fn image_hash(path: &Path) -> Result<Option<[u8; 32]>> {
    swap::image_hash(path).map_err(Failure::from)
}

const LOCAL_WAIT: Duration = Duration::from_secs(15);

#[derive(Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent public and internal upgrade options"
)]
pub(super) struct Upgrade {
    /// Verify and report release metadata without replacing the executable.
    #[arg(long)]
    check: bool,
    /// Select a download source. An explicit --base-url in the same command takes precedence.
    #[arg(long, value_enum)]
    source: Option<SourceArg>,
    /// Use an explicit HTTPS release mirror.
    #[arg(long)]
    base_url: Option<String>,
    /// Inspect or persist the local global update policy without contacting a release source.
    #[arg(long, conflicts_with_all = ["check", "force", "helper", "self_check", "post_check", "post_sync", "automatic", "record_installed_source", "apply_install_defaults", "state_root"])]
    configure: bool,
    /// Set the background update policy.
    #[arg(long, value_enum, requires = "configure")]
    mode: Option<Mode>,
    /// Remove the configured mirror.
    #[arg(long, requires = "configure", conflicts_with = "base_url")]
    clear_base_url: bool,
    #[arg(long, hide = true, conflicts_with_all = ["check", "force", "helper", "self_check", "post_check", "post_sync", "automatic", "record_installed_source", "state_root"])]
    apply_install_defaults: bool,
    #[arg(
        long = "auto-upgrade",
        hide = true,
        requires = "apply_install_defaults"
    )]
    enable_auto: bool,
    /// Allow replacing a package-managed executable. Verification and drain still apply.
    #[arg(long)]
    force: bool,
    #[arg(long, hide = true)]
    helper: bool,
    #[arg(long, hide = true, conflicts_with_all = ["helper", "check", "source", "base_url", "force", "post_check", "automatic"])]
    self_check: bool,
    #[arg(long, hide = true, conflicts_with_all = ["helper", "check", "source", "base_url", "force", "automatic"])]
    post_check: bool,
    #[arg(long, hide = true, conflicts_with_all = ["helper", "check", "source", "base_url", "force", "self_check", "post_check", "automatic"])]
    post_sync: bool,
    #[arg(long, hide = true, requires = "state_root", conflicts_with_all = ["helper", "check", "source", "base_url", "force"])]
    automatic: Option<Uuid>,
    #[arg(long, hide = true, value_enum, conflicts_with_all = ["check", "source", "base_url", "force", "helper", "self_check", "post_check", "post_sync", "automatic", "state_root"])]
    record_installed_source: Option<InstalledSourceArg>,
    #[arg(long, hide = true)]
    state_root: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum SourceArg {
    Auto,
    Cdn,
    Github,
}

#[derive(Clone, Copy, ValueEnum)]
enum InstalledSourceArg {
    Cdn,
    Github,
}

impl From<SourceArg> for Source {
    fn from(value: SourceArg) -> Self {
        match value {
            SourceArg::Auto => Self::Auto,
            SourceArg::Cdn => Self::Cdn,
            SourceArg::Github => Self::Github,
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("Upgrade mirrors must use HTTPS (HTTP is allowed only for explicit loopback mirrors).")]
    MirrorUrl,
    #[error("The release source could not be reached.")]
    Unreachable,
    #[error("The credential-free release request failed.")]
    Request,
    #[error("The release source returned HTTP {0}.")]
    Response(u16),
    #[error("The release manifest is invalid or missing this platform's asset.")]
    Manifest,
    #[error("The manifest, SHA256SUMS and archive SHA-256 do not match.")]
    Checksum,
    #[error("The release exceeded the permitted size.")]
    TooLarge,
    #[error("The release archive does not contain exactly the expected regular executable.")]
    Archive,
    #[error("The installed OwlSpace executable cannot be identified safely.")]
    Installation,
    #[error("The candidate binary failed local verification.")]
    Candidate,
    #[error("The previous executable is still in use or its ownership cannot be confirmed.")]
    BackupBusy,
    #[error("An interrupted executable replacement needs local recovery.")]
    Interrupted,
    #[error("Local upgrade I/O failed ({0}).")]
    Io(#[from] io::Error),
    #[error("{error}")]
    ReleaseVersion { version: Version, error: Box<Self> },
}

impl Error {
    fn at_version(self, version: &Version) -> Self {
        Self::ReleaseVersion {
            version: version.clone(),
            error: Box::new(self),
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::MirrorUrl => Self::input("upgrade_source_invalid", error.to_string()),
            Error::Interrupted => interrupted(),
            Error::BackupBusy | Error::Installation => {
                Self::new(3, "upgrade_installation_blocked", error.to_string())
            }
            Error::ReleaseVersion { error, .. } => Self::from(*error),
            _ => Self::new(1, "upgrade_failed", error.to_string()),
        }
    }
}

impl Upgrade {
    pub(super) fn needs_helper(&self) -> bool {
        !(self.helper
            || self.check
            || self.configure
            || self.apply_install_defaults
            || self.self_check
            || self.post_check
            || self.post_sync
            || self.automatic.is_some()
            || self.record_installed_source.is_some())
    }
}

pub(super) async fn run_helper(command_line: Vec<OsString>, json_output: bool) -> ExitCode {
    let result = async {
        let exe = daemon_command::executable()?;
        let mut args: Vec<_> = command_line.into_iter().skip(1).collect();
        let separator = args
            .iter()
            .position(|arg| arg == "--")
            .unwrap_or(args.len());
        args.insert(separator, "--helper".into());
        let status = Command::new(exe)
            .args(args)
            .status()
            .await
            .map_err(Error::from)?;
        status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .map(ExitCode::from)
            .ok_or_else(interrupted)
    }
    .await;
    result.unwrap_or_else(|failure| {
        crate::display(
            &crate::Scope::default(),
            crate::Output::for_command(json_output, false, None),
            Err(failure),
            None,
        )
    })
}

pub(super) async fn run(args: Upgrade, context: &Context<'_>) -> Result {
    if let Some(source) = args.record_installed_source {
        return record_installed_source(&StateHome::discover()?, source);
    }
    if args.configure || args.apply_install_defaults {
        return configure(&StateHome::discover()?, args);
    }
    if args.post_sync {
        let home = args
            .state_root
            .map_or_else(StateHome::discover_read_only, StateHome::read_only)?;
        return crate::integrate::sync_all_profiles(&home);
    }
    if args.self_check || args.post_check {
        let home = args
            .state_root
            .map_or_else(StateHome::discover_read_only, StateHome::read_only)?;
        if args.post_check {
            home.migrate_upgrade_state()?;
        }
        verify_local(&home)?;
        return Ok(
            json!({"state": "verified", "version": current_version(), "ipc_protocol_version": ipc::VERSION}),
        );
    }
    if let Some(job) = args.automatic {
        let result = async {
            let home = StateHome::open_service_root(args.state_root.ok_or(Error::Installation)?)?;
            attempt(&home, &Operation::Background { apply: true }).await
        }
        .await;
        // On launchd bootout can terminate this worker. Commit and report any
        // failure before the last supervisor operation.
        #[cfg(target_os = "macos")]
        if let Err(failure) = &result {
            eprintln!("owlspace upgrade: {}", failure.message);
        }
        background::remove_job(job).await;
        return result;
    }
    let home = if let Some(root) = args.state_root {
        StateHome::open(root)?
    } else {
        StateHome::discover()?
    };
    attempt(
        &home,
        &Operation::Manual {
            source: args.source.map(Source::from),
            base_url: args.base_url,
            check: args.check,
            force: args.force,
            context,
        },
    )
    .await
}

fn configure(home: &StateHome, args: Upgrade) -> Result {
    let source = args.source.map(Source::from);
    if args.apply_install_defaults && source == Some(Source::Auto) {
        return Err(Failure::input(
            "upgrade_source_invalid",
            "Install defaults require cdn or github as the source.",
        ));
    }
    if let Some(base) = &args.base_url {
        release::valid_mirror(base, !args.apply_install_defaults)?;
    }
    let upgrade = home.lock_upgrade()?;
    if args.apply_install_defaults {
        let mut state = home.upgrade()?.unwrap_or_default();
        let provenance = source.filter(|_| args.base_url.is_none());
        home.update_config(|config| {
            let settings = &mut config.upgrade;
            settings.mode = settings.mode.or(args.enable_auto.then_some(Mode::Auto));
            if settings.source.is_none() && settings.base_url.is_none() {
                if args.base_url.is_some() {
                    settings.base_url = args.base_url;
                } else if state.installed_source.is_none() {
                    // A legacy source recorded before config supported explicit
                    // policies already supplies the default for this install.
                    settings.source = source;
                }
            }
        })?;
        if let Some(source) = provenance.filter(|_| state.installed_source.is_none()) {
            state.installed_source = Some(source);
            upgrade.save(&state)?;
        }
    } else if args.mode.is_some()
        || source.is_some()
        || args.clear_base_url
        || args.base_url.is_some()
    {
        home.update_config(|config| {
            let settings = &mut config.upgrade;
            settings.mode = args.mode.or(settings.mode);
            settings.source = source.or(settings.source);
            if args.clear_base_url || args.base_url.is_some() {
                settings.base_url = args.base_url;
            }
        })?;
    }
    status(home)
}

fn record_installed_source(home: &StateHome, source: InstalledSourceArg) -> Result {
    let source = match source {
        InstalledSourceArg::Cdn => Source::Cdn,
        InstalledSourceArg::Github => Source::Github,
    };
    let lock = home.lock_upgrade()?;
    let mut state = home.upgrade()?.unwrap_or_default();
    if state.installed_source != Some(source) {
        state.installed_source = Some(source);
        lock.save(&state)?;
    }
    Ok(json!({"state": "source_recorded", "source": source}))
}

enum Operation<'a, 'b> {
    Background {
        apply: bool,
    },
    Manual {
        source: Option<Source>,
        base_url: Option<String>,
        check: bool,
        force: bool,
        context: &'a Context<'b>,
    },
}

impl Operation<'_, '_> {
    fn has_explicit_source(&self) -> bool {
        matches!(
            self,
            Self::Manual {
                source: Some(_),
                ..
            } | Self::Manual {
                base_url: Some(_),
                ..
            }
        )
    }

    fn overrides_source(&self) -> bool {
        matches!(
            self,
            Self::Manual {
                source: Some(Source::Cdn | Source::Github),
                ..
            } | Self::Manual {
                base_url: Some(_),
                ..
            }
        )
    }

    fn endpoint(
        &self,
        settings: &Settings,
        installed_source: Option<Source>,
    ) -> std::result::Result<release::Endpoint, Error> {
        match self {
            Operation::Manual {
                source, base_url, ..
            } if self.overrides_source() => {
                // One-shot flags select the endpoint only for this invocation.
                let overrides = Settings {
                    mode: settings.mode,
                    source: source.or(settings.source),
                    base_url: base_url.clone(),
                };
                release::Endpoint::route(&overrides, installed_source)
            }
            _ => release::Endpoint::route(settings, installed_source),
        }
    }
}

fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo provides a valid version")
}

fn classify(exe: &Path) -> Installation {
    let default = daemon_command::default_path().ok();
    daemon_command::installation(exe, default.as_deref().unwrap_or_else(|| Path::new("")))
}

fn effective_mode(configured: Mode, eligible: bool, installed: &Version, update: &Update) -> Mode {
    if configured == Mode::Auto
        && (!eligible
            || update.breaking
            || !update.version.pre.is_empty()
            || update
                .min_from
                .as_ref()
                .is_some_and(|floor| installed < floor))
    {
        Mode::Notify
    } else {
        configured
    }
}

fn want_archive(
    current: &Version,
    update: &Update,
    mode: Mode,
    automatic: bool,
    eligible: bool,
    check: bool,
    failed: Option<&Version>,
) -> bool {
    update.version > *current
        && if automatic {
            effective_mode(mode, eligible, current, update) == Mode::Auto
                && failed != Some(&update.version)
        } else {
            !check
        }
}

pub(super) fn interrupted() -> Failure {
    Failure::new(4, "upgrade_interrupted", Error::Interrupted.to_string())
        .with_next("Run owlspace upgrade again to recover. If owlspace.exe is missing, run recover.exe from the .owlspace-upgrade-* directory next to it, or restore owlspace.exe.old first.")
}

pub(super) fn status(home: &StateHome) -> Result<serde_json::Value> {
    let settings = home.config()?.upgrade;
    let state = home.upgrade()?.unwrap_or_default();
    let interrupted_swap = state.interrupted_swap.map(|tx| json!({
        "phase": tx.phase, "version": tx.version, "executable": tx.executable,
        "recovery_binary": if cfg!(windows) { swap::stage_dir(&tx.executable, tx.id).ok().map(|dir| dir.join("recover.exe")) } else { None },
    }));
    let mode = settings.mode();
    let route = release::Endpoint::route(&settings, state.installed_source);
    let current_source = route
        .as_ref()
        .is_ok_and(|route| state.checked_source.as_ref() == Some(&route.identity()));
    Ok(json!({
        "mode": mode, "source": settings.source(),
        "resolved_source": route.as_ref().ok().map(release::Endpoint::description),
        "override_configured": settings.base_url.is_some(),
        "effective_mode": if mode == Mode::Auto && current_source { state.effective_mode.unwrap_or(mode) } else { mode },
        "available": if current_source { state.available } else { None },
        "failed_version": state.failed_version,
        "interrupted_swap": interrupted_swap,
    }))
}

async fn attempt(home: &StateHome, operation: &Operation<'_, '_>) -> Result {
    let automatic = matches!(operation, Operation::Background { .. });
    // An independently launched worker may arrive after a stop or purge.
    // Read policy and profiles under the same root lock used by uninstall.
    let lock = home.lock_upgrade()?;
    let settings = home.config()?.upgrade;
    let mode = settings.mode();
    if automatic && (mode == Mode::Off || home.profiles()?.is_empty()) {
        return Ok(json!({"state": "offline"}));
    }
    let mut state = home.upgrade()?.unwrap_or_default();
    let exe = daemon_command::executable()?
        .canonicalize()
        .map_err(Error::from)?;
    if let Some(tx) = state.interrupted_swap.clone() {
        if let Operation::Manual {
            check: false,
            context,
            ..
        } = operation
        {
            validate_recovery_binary(&exe, &tx)?;
            context.confirm("Recover the interrupted OwlSpace upgrade?")?;
            let _replacement = lock.lock_replacement(&tx.executable)?;
            return finish(home, &lock, &mut state, tx, false, true).await;
        }
        return Err(interrupted().with_data(status(home)?));
    }
    let kind = classify(&exe);
    if let Operation::Manual {
        check: false,
        force: false,
        ..
    } = operation
        && let Installation::Managed(manager) = kind
    {
        return Err(Failure::new(
            3,
            "upgrade_package_managed",
            format!(
                "Upgrade OwlSpace using {manager}. Pass --force only to replace its executable directly."
            ),
        ));
    }
    let worker = matches!(operation, Operation::Background { apply: true });
    if worker && (kind != Installation::Standalone || !service_eligible(home, &exe).await) {
        return Ok(json!({"state": "offline"}));
    }
    let eligible = mode == Mode::Auto && worker;
    // Acquire before selecting the candidate and hold through backup, drain,
    // replacement and verification. Check-only operations cannot replace it.
    let _replacement = (eligible || matches!(operation, Operation::Manual { check: false, .. }))
        .then(|| lock.lock_replacement(&exe))
        .transpose()?;
    let endpoint = operation.endpoint(&settings, state.installed_source)?;
    let identity = endpoint.identity();
    let follows_policy = release::Endpoint::route(&settings, state.installed_source)
        .is_ok_and(|route| route.identity() == identity);
    let current = current_version();
    let check = matches!(operation, Operation::Manual { check: true, .. });
    let fetch = release::fetch(&endpoint, |update| {
        want_archive(
            &current,
            update,
            mode,
            automatic,
            eligible,
            check,
            state.failed_version.as_ref(),
        )
    })
    .await;
    let fetched = match fetch {
        Ok(fetched) => fetched,
        Err(error) if follows_policy => return fail_release(error, &current, &lock, &mut state),
        Err(error) => return Err(error.into()),
    };
    if follows_policy {
        if state.checked_source.as_ref() != Some(&identity) {
            state.effective_mode = None;
        }
        state.checked_source = Some(identity);
        state.available = (fetched.update.version > current).then(|| fetched.update.clone());
        if automatic {
            state.effective_mode = Some(effective_mode(mode, eligible, &current, &fetched.update));
        }
        lock.save(&state)?;
    }
    if fetched.archive.is_none() {
        return Ok(check_result(&current, &fetched.update, &state));
    }
    apply(
        home,
        operation,
        &lock,
        &mut state,
        exe,
        fetched,
        follows_policy,
    )
    .await
}

fn check_result(current: &Version, update: &Update, state: &UpgradeState) -> serde_json::Value {
    let release = &update.version;
    let available = (release > current).then_some(update);
    let result = match release.cmp(current) {
        std::cmp::Ordering::Greater => "available",
        std::cmp::Ordering::Equal => "up_to_date",
        std::cmp::Ordering::Less => "ahead",
    };
    json!({"state": result, "current_version": current, "available": available,
        "release_version": release, "failed_version": state.failed_version})
}

pub(super) fn warn_multiple_origins(home: &StateHome, added: &ProfileAlias, origin: &str) {
    let Ok(aliases) = home.profiles() else { return };
    if !aliases.iter().any(|alias| {
        alias != added
            && home
                .profile(alias)
                .and_then(|state| state.profile())
                .is_ok_and(|profile| profile.origin() != origin)
    }) {
        return;
    }
    let Ok(config) = home.config() else { return };
    let installed = home
        .upgrade()
        .ok()
        .flatten()
        .and_then(|state| state.installed_source);
    let mode = config
        .upgrade
        .mode()
        .to_possible_value()
        .expect("every mode is public");
    let route = release::Endpoint::route(&config.upgrade, installed);
    let source = route
        .as_ref()
        .map_or("invalid configured source", release::Endpoint::description);
    eprintln!(
        "OwlSpace profiles share one CLI update policy: mode={}, source={source}. To change it, run owlspace upgrade --configure --mode notify or --mode off.",
        mode.get_name()
    );
}

fn fail_release(
    error: Error,
    current: &Version,
    lock: &UpgradeLock<'_>,
    state: &mut UpgradeState,
) -> Result {
    if let Error::ReleaseVersion { version, .. } = &error
        && version > current
    {
        state.failed_version = Some(version.clone());
        lock.save(state)?;
    }
    Err(error.into())
}

async fn service_eligible(home: &StateHome, exe: &Path) -> bool {
    let Ok(service) = Service::new(home) else {
        return false;
    };
    service.registered().await.unwrap_or(false)
        && service.active().await.unwrap_or(false)
        && matches!(ipc::call(home, &Request::Status {}).await, Ok(Some(Response::Status { daemon })) if daemon.service_managed && same_exe(daemon.executable.as_deref(), exe))
}

async fn apply(
    home: &StateHome,
    operation: &Operation<'_, '_>,
    lock: &UpgradeLock<'_>,
    state: &mut UpgradeState,
    exe: PathBuf,
    mut fetched: release::Fetched,
    follows_policy: bool,
) -> Result {
    let automatic = matches!(operation, Operation::Background { .. });
    let input = fetched.archive.take().ok_or(Error::Archive)?;
    let service = Service::new(home).ok();
    // The integration fixture performs a real executable swap in an isolated state
    // root; it has no Windows Task Scheduler registration. Release builds always probe.
    #[cfg(all(windows, debug_assertions))]
    let service = if matches!(operation, Operation::Manual { .. })
        && std::env::var("OWLSPACE_TEST_UPGRADE_NO_WINDOWS_SERVICE").as_deref() == Ok("1")
    {
        None
    } else {
        service
    };
    if let Operation::Manual { context, .. } = operation {
        context.confirm(&format!(
            "Replace the OwlSpace executable with version {}?",
            fetched.update.version
        ))?;
    }
    if exe
        .file_name()
        .is_none_or(|name| name != archive::EXECUTABLE)
    {
        return Err(Error::Installation.into());
    }
    // Recheck the live daemon identity after network I/O and before the journal commits a drain.
    let daemon = live_daemon(home, &exe).await?;
    if automatic
        && (!daemon.as_ref().is_some_and(|entry| entry.service_managed)
            || !service_eligible(home, &exe).await)
    {
        state.effective_mode = Some(Mode::Notify);
        lock.save(state)?;
        return Ok(json!({"state":"available", "available": state.available}));
    }
    if daemon.is_none()
        && let Some(service) = &service
        && service.registered().await?
        && service.active().await?
    {
        return Err(Failure::new(
            3,
            "upgrade_daemon_unavailable",
            "The service is active without compatible IPC; the executable was kept.",
        ));
    }
    let staged = match stage(home, &exe, &fetched.update.version, &fetched.wrapper, input).await {
        Ok(candidate) => candidate,
        Err(error) if follows_policy => {
            state.failed_version = Some(fetched.update.version);
            lock.save(state)?;
            return Err(error.into());
        }
        Err(error) => return Err(error.into()),
    };
    let tx = UpgradeTransaction {
        id: staged.id,
        phase: UpgradePhase::Prepared,
        executable: exe,
        version: fetched.update.version,
        previous_version: current_version(),
        installed_source: if operation.has_explicit_source() {
            state.installed_source
        } else {
            fetched.installed_source
        },
        off_policy: !follows_policy,
        old_sha256: staged.old_hash,
        new_sha256: staged.new_hash,
        restart_service: daemon.as_ref().is_some_and(|entry| entry.service_managed),
        daemon_generation: daemon.map(|entry| entry.generation),
    };
    prepare_backup(&tx, state.previous_binary_sha256)?;
    state.interrupted_swap = Some(tx.clone());
    lock.save(state)?;
    staged.directory.keep();
    finish(home, lock, state, tx, automatic, false).await
}

struct Staged {
    id: Uuid,
    directory: OwnedStage,
    old_hash: [u8; 32],
    new_hash: [u8; 32],
}

struct OwnedStage(Option<PathBuf>);

impl OwnedStage {
    fn keep(mut self) {
        self.0.take();
    }
}

impl Drop for OwnedStage {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

async fn stage(
    home: &StateHome,
    exe: &Path,
    version: &Version,
    wrapper: &str,
    input: fs::File,
) -> std::result::Result<Staged, Error> {
    let id = Uuid::new_v4();
    let dir = swap::stage_dir(exe, id)?;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut mkdir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        mkdir.mode(0o700);
    }
    mkdir.create(&dir)?;
    let directory = OwnedStage(Some(dir.clone()));
    let candidate = dir.join(archive::EXECUTABLE);
    archive::extract(input, wrapper, &candidate)?;
    let old_hash = swap::image_hash(exe)?.ok_or(Error::Installation)?;
    let new_hash = swap::image_hash(&candidate)?.ok_or(Error::Candidate)?;
    if old_hash == new_hash {
        return Err(Error::Candidate);
    }
    verify_candidate(&candidate, home, version).await?;
    if cfg!(windows) {
        // Remains runnable if a crash occurs during the two-rename window.
        let recovery = dir.join("recover.exe");
        fs::copy(exe, &recovery)?;
        if swap::image_hash(&recovery)? != Some(old_hash) {
            return Err(Error::Installation);
        }
        fs::OpenOptions::new()
            .write(true)
            .open(recovery)?
            .sync_all()?;
    }
    swap::sync_parent(&dir)?;
    Ok(Staged {
        id,
        directory,
        old_hash,
        new_hash,
    })
}

fn prepare_backup(
    tx: &UpgradeTransaction,
    previous: Option<[u8; 32]>,
) -> std::result::Result<(), Error> {
    if cfg!(windows) {
        let path = swap::backup(tx)?;
        if let Some(hash) = swap::image_hash(&path)? {
            if Some(hash) != previous {
                return Err(Error::BackupBusy);
            }
            fs::remove_file(path).map_err(|_| Error::BackupBusy)?;
        }
    }
    Ok(())
}

fn same_exe(observed: Option<&Path>, expected: &Path) -> bool {
    observed
        .and_then(|path| path.canonicalize().ok())
        .is_some_and(|path| path == expected)
}

async fn live_daemon(
    home: &StateHome,
    exe: &Path,
) -> Result<Option<owlspace_cli::daemon::DaemonStatus>> {
    match ipc::call(home, &Request::Status {}).await? {
        Some(Response::Status { daemon }) if same_exe(daemon.executable.as_deref(), exe) => {
            Ok(Some(daemon))
        }
        Some(Response::Status { .. }) => Err(Failure::new(
            3,
            "upgrade_installation_mismatch",
            "The running daemon uses a different or unidentified executable.",
        )),
        Some(response) => Err(daemon_command::control_failure(&response)),
        None => Ok(None),
    }
}

fn validate_recovery_binary(exe: &Path, tx: &UpgradeTransaction) -> Result<()> {
    if exe == tx.executable
        || (cfg!(windows)
            && exe == swap::stage_dir(&tx.executable, tx.id)?.join("recover.exe")
            && swap::image_hash(exe)? == Some(tx.old_sha256))
    {
        Ok(())
    } else {
        Err(interrupted())
    }
}

async fn finish(
    home: &StateHome,
    lock: &UpgradeLock<'_>,
    state: &mut UpgradeState,
    mut tx: UpgradeTransaction,
    automatic: bool,
    recovering: bool,
) -> Result {
    if tx.phase == UpgradePhase::Prepared && recovering {
        // Prepared means replacement has not started. Clear the transaction and
        // restore the service if a prior drain stopped it before the process died.
        if tx.restart_service {
            Service::new(home)?
                .start()
                .await
                .map_err(|_| interrupted())?;
        }
        clear(lock, state, &tx)?;
        return Ok(json!({"state": "recovered", "version": current_version()}));
    }
    if tx.phase == UpgradePhase::Swapping
        && swap::image_hash(&tx.executable).ok().flatten() == Some(tx.new_sha256)
    {
        // Replacement committed before the journal advanced. A supervisor may
        // already have started the new image; do not drain that generation.
        swap::sync_parent(&tx.executable).map_err(|_| interrupted())?;
        tx.phase = UpgradePhase::Verifying;
        state.interrupted_swap = Some(tx.clone());
        lock.save(state).map_err(|_| interrupted())?;
    }
    let guard = if tx.phase == UpgradePhase::Verifying {
        None
    } else {
        let drain = drain(home, &tx, automatic).await;
        let guard = match drain {
            Ok(guard) => guard,
            Err(failure) if tx.phase == UpgradePhase::Prepared && failure.exit != 4 => {
                clear(lock, state, &tx)?;
                if automatic && failure.reason == "upgrade_busy" {
                    return Ok(json!({"state":"busy", "available":state.available}));
                }
                return Err(failure);
            }
            Err(_) => return Err(interrupted()),
        };
        tx.phase = UpgradePhase::Swapping;
        state.interrupted_swap = Some(tx.clone());
        lock.save(state).map_err(|_| interrupted())?;
        if let Err(error) = swap::replace(&tx) {
            drop(guard);
            if swap::image_hash(&tx.executable).ok().flatten() != Some(tx.old_sha256) {
                return Err(interrupted());
            }
            if tx.restart_service {
                Service::new(home)?
                    .start()
                    .await
                    .map_err(|_| interrupted())?;
            }
            if !tx.off_policy && !matches!(error, Error::BackupBusy) {
                state.failed_version = Some(tx.version.clone());
            }
            clear(lock, state, &tx)?;
            return Err(error.into());
        }
        tx.phase = UpgradePhase::Verifying;
        state.interrupted_swap = Some(tx.clone());
        lock.save(state).map_err(|_| interrupted())?;
        Some(guard)
    };
    // Once replacement is visible, recovery completes forward verification. A
    // new binary may have migrated state, so do not silently downgrade it.
    if swap::image_hash(&tx.executable).ok().flatten() != Some(tx.new_sha256)
        || verify_after_swap(home, &tx, guard).await.is_err()
    {
        if !tx.off_policy {
            state.failed_version = Some(tx.version.clone());
            lock.save(state).map_err(|_| interrupted())?;
        }
        return Err(interrupted().with_data(status(home)?));
    }
    let version = tx.version.clone();
    state.previous_version = Some(tx.previous_version.clone());
    state.previous_binary_sha256 = Some(tx.old_sha256);
    state.installed_source = tx.installed_source;
    state.version = Some(version.clone());
    state.available = None;
    state.effective_mode = None;
    if !tx.off_policy
        || state
            .failed_version
            .as_ref()
            .is_some_and(|failed| *failed <= version)
    {
        state.failed_version = None;
    }
    clear(lock, state, &tx)?;
    if cfg!(windows) {
        let _ = fs::remove_file(swap::backup(&tx)?);
    }
    Ok(json!({"state": "upgraded", "version": version, "service_restarted": tx.restart_service}))
}

fn clear(lock: &UpgradeLock<'_>, state: &mut UpgradeState, tx: &UpgradeTransaction) -> Result<()> {
    state.interrupted_swap = None;
    lock.save(state).map_err(|_| interrupted())?;
    let _ = fs::remove_dir_all(swap::stage_dir(&tx.executable, tx.id)?);
    Ok(())
}

async fn drain(
    home: &StateHome,
    tx: &UpgradeTransaction,
    automatic: bool,
) -> Result<owlspace_cli::state::DaemonStartupGuard> {
    // A previously managed daemon still uses the account lock if its older
    // supervisor registration predates the local service record.
    let managed_home = if tx.restart_service {
        let run = home.run_dir();
        let root = run.parent().ok_or(Error::Installation)?;
        Some(StateHome::open_service_root(root.to_owned())?)
    } else {
        None
    };
    let home = managed_home.as_ref().unwrap_or(home);
    let live = live_daemon(home, &tx.executable).await?;
    if let Some(daemon) = &live {
        if Some(daemon.generation) != tx.daemon_generation {
            return Err(Failure::new(
                3,
                "upgrade_daemon_changed",
                "The daemon changed before drain.",
            ));
        }
        match ipc::call(
            home,
            &Request::StopForUpgrade {
                generation: daemon.generation,
                automatic,
            },
        )
        .await?
        {
            Some(Response::Stopped { .. }) => (),
            Some(Response::RecoveryPending) => {
                return Err(Failure::new(
                    3,
                    "upgrade_busy",
                    "The daemon has active invocations; upgrade deferred.",
                ));
            }
            Some(response) => return Err(daemon_command::control_failure(&response)),
            None => return Err(interrupted()),
        }
    } else if automatic {
        return Err(Failure::new(
            3,
            "upgrade_daemon_changed",
            "The managed daemon stopped before drain.",
        ));
    }
    let service = if tx.restart_service {
        Some(Service::new(home).map_err(|_| interrupted())?)
    } else {
        None
    };
    let deadline = Instant::now() + LOCAL_WAIT;
    loop {
        let down = if let Some(service) = &service {
            !service.active().await.map_err(|_| interrupted())?
        } else {
            true
        };
        if down {
            match home.guard_daemon_startup() {
                Ok(guard) => {
                    if live.is_none() && !home.stopped_daemon_upgrade_idle()? {
                        return Err(Failure::new(
                            3,
                            "upgrade_busy",
                            "The stopped daemon has unsettled claims; reconcile them before upgrading.",
                        ));
                    }
                    return Ok(guard);
                }
                Err(StateError::Locked) => (),
                Err(_) => return Err(interrupted()),
            }
        }
        if Instant::now() >= deadline {
            return Err(interrupted());
        }
        time::sleep(Duration::from_millis(100)).await;
    }
}

fn verify_local(home: &StateHome) -> Result<()> {
    home.config()?;
    home.upgrade()?;
    for alias in home.profiles()? {
        let profile = home.profile(&alias)?;
        let secret = profile.credentials()?.get(CredentialIdentity::Machine)?;
        MachineCredential::new(secret.expose())?;
        profile.ledger()?;
        profile.local_agents()?;
        profile.synced_agents()?;
        profile.threads()?;
        profile.projects()?;
    }
    Ok(())
}

async fn run_verify(
    exe: &Path,
    args: &[&str],
    home: &StateHome,
) -> std::result::Result<Vec<u8>, Error> {
    use tokio::io::AsyncReadExt as _;
    const MAX_REPORT: u64 = 16 * 1024;
    let mut process = Command::new(exe)
        .args(args)
        .env(
            "OWLSPACE_HOME",
            home.run_dir().parent().ok_or(Error::Installation)?,
        )
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    time::timeout(LOCAL_WAIT, async {
        let mut report = Vec::new();
        process
            .stdout
            .take()
            .ok_or(Error::Candidate)?
            .take(MAX_REPORT + 1)
            .read_to_end(&mut report)
            .await?;
        if report.len() as u64 > MAX_REPORT || !process.wait().await?.success() {
            return Err(Error::Candidate);
        }
        Ok(report)
    })
    .await
    .map_err(|_| Error::Candidate)?
}

async fn verify_candidate(
    exe: &Path,
    home: &StateHome,
    version: &Version,
) -> std::result::Result<(), Error> {
    let output = run_verify(exe, &["--version"], home).await?;
    if String::from_utf8_lossy(&output).trim() != format!("owlspace {version}") {
        return Err(Error::Candidate);
    }
    check_verification_report(exe, home, version, "--self-check").await
}

async fn check_verification_report(
    exe: &Path,
    home: &StateHome,
    version: &Version,
    flag: &str,
) -> std::result::Result<(), Error> {
    let output = run_verify(exe, &["upgrade", flag, "--json"], home).await?;
    let report: serde_json::Value =
        serde_json::from_slice(&output).map_err(|_| Error::Candidate)?;
    if report["schema_version"] != 1
        || report["data"]["state"] != "verified"
        || report["data"]["ipc_protocol_version"] != ipc::VERSION
        || report["data"]["version"] != version.to_string()
    {
        return Err(Error::Candidate);
    }
    Ok(())
}

async fn verify_after_swap(
    home: &StateHome,
    tx: &UpgradeTransaction,
    guard: Option<owlspace_cli::state::DaemonStartupGuard>,
) -> Result<()> {
    check_verification_report(&tx.executable, home, &tx.version, "--post-check").await?;
    drop(guard);
    if tx.restart_service {
        Service::new(home)?.start().await?;
        if !live_daemon(home, &tx.executable)
            .await?
            .is_some_and(|daemon| {
                daemon.service_managed && Some(daemon.generation) != tx.daemon_generation
            })
        {
            return Err(interrupted());
        }
    }
    // The updater still runs the previous image. Only the promoted binary has
    // the newly embedded Skill, and a failed local refresh cannot fail verification.
    match run_verify(&tx.executable, &["upgrade", "--post-sync", "--json"], home).await {
        Ok(bytes) => {
            if let Ok(report) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if report["data"]["skill_drifted"] == true {
                    eprintln!(
                        "Preserved modified integration assets (skill_drifted); inspect owlspace status."
                    );
                }
                if report["data"]["warnings"]
                    .as_u64()
                    .is_some_and(|count| count != 0)
                {
                    eprintln!(
                        "Could not sync some integration assets; inspect owlspace status for details."
                    );
                }
            }
        }
        Err(_) => eprintln!(
            "Post-upgrade integration sync did not complete; use owlspace status or integrate sync."
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
