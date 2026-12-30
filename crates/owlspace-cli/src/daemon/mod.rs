//! Local multi-profile daemon and its private control protocol.

mod auto_connect;
mod carrier;
pub(crate) mod folders;
pub mod ipc;
mod orchestrator;
mod pinning;
mod profile;
mod report;
mod runtime;
mod skills;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Mutex, MutexGuard, watch},
    task::JoinSet,
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::{ProfileAlias, StateError, StateHome};
use ipc::{Request, Response};
use profile::{Prepared, Running, load_failure};
pub use runtime::accounts::{login_local_account, prepare_local_account, register_local_account};
use runtime::qualification::{Inventory, InventoryState};
/// Refresh local runtime search directories for this process.
///
/// # Errors
/// Rejects an invalid or inaccessible local configuration.
pub fn refresh_runtime_search(home: &StateHome) -> Result<(), StateError> {
    runtime::toolchain::refresh(home.config()?.runtime_search_dirs);
    Ok(())
}

pub use runtime::qualification::{discover as discover_harnesses, qualify as qualify_harness};

#[cfg(windows)]
#[doc(hidden)]
/// Run the private ConPTY subprocess inside the parent daemon's Job Object.
/// # Errors
/// Returns an error if the PTY or its child cannot start.
pub fn pty_helper(args: Vec<std::ffi::OsString>) -> io::Result<()> {
    runtime::pty_helper(args)
}

const DRAIN_WINDOW: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error(transparent)]
    State(#[from] StateError),
    #[error("local daemon I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("local daemon control timed out")]
    IpcTimeout,
    #[error("local daemon control returned an invalid protocol message")]
    IpcProtocol,
    #[error("local daemon uses an incompatible IPC version")]
    IpcVersion,
    #[error("local control may have executed; inspect daemon state before retrying")]
    IpcUnknown,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileCondition {
    Connecting,
    NoBindings,
    Attached,
    RefreshPending,
    Draining,
    Revoked,
    Invalid,
    CredentialUnavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CarrierStatus {
    pub workspace_id: Uuid,
    /// The positive Core-issued epoch once the local Gateway transport responds.
    pub epoch: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileStatus {
    pub alias: ProfileAlias,
    pub condition: ProfileCondition,
    pub binding_version: Option<i64>,
    pub carriers: Vec<CarrierStatus>,
    pub unavailable_agents: usize,
    #[serde(skip)]
    empty_reads: u32,
}

impl ProfileStatus {
    fn new(alias: ProfileAlias, condition: ProfileCondition) -> Self {
        Self {
            alias,
            condition,
            binding_version: None,
            carriers: Vec::new(),
            unavailable_agents: 0,
            empty_reads: 0,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub pid: u32,
    pub generation: Uuid,
    #[serde(default)]
    pub service_managed: bool,
    #[serde(default)]
    pub executable: Option<std::path::PathBuf>,
    pub profiles: Vec<ProfileStatus>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadDisposition {
    Scheduled,
    Preserved,
    Blocked,
    Drained,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProfileOutcome {
    pub alias: ProfileAlias,
    pub disposition: ReloadDisposition,
    pub condition: ProfileCondition,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopDisposition {
    Drained,
    StopUnknown,
}

struct Supervisor {
    home: StateHome,
    generation: Uuid,
    profiles: BTreeMap<String, Running>,
    blocked: BTreeMap<String, ProfileStatus>,
    inventory: InventoryState,
    stopping: bool,
    service_managed: bool,
}

impl Supervisor {
    fn status(&self) -> DaemonStatus {
        let mut profiles: Vec<_> = self
            .profiles
            .values()
            .map(Running::status)
            .chain(self.blocked.values().cloned())
            .collect();
        profiles.sort_unstable_by(|a, b| a.alias.as_str().cmp(b.alias.as_str()));
        DaemonStatus {
            pid: std::process::id(),
            generation: self.generation,
            service_managed: self.service_managed,
            executable: std::env::current_exe().ok(),
            profiles,
        }
    }

    async fn reload(&mut self) -> Result<Vec<ProfileOutcome>, StateError> {
        let config = self.home.config()?;
        runtime::toolchain::refresh(config.runtime_search_dirs);
        let roots = config.scan_roots;
        let candidates = self.home.daemon_profile_candidates()?;
        let mut present = BTreeSet::new();
        let mut outcomes = Vec::new();
        let revalidation_deadline = Instant::now() + Duration::from_secs(10);
        for alias in candidates {
            let key = alias.as_str().to_owned();
            match Prepared::load(&self.home, &alias, &roots, self.inventory.clone()).await {
                Ok(prepared) => {
                    present.insert(key.clone());
                    self.blocked.remove(&key);
                    let condition = if let Some(current) = self.profiles.get(&key)
                        && current.same_credential(&prepared)
                        && current.status().condition != ProfileCondition::Revoked
                    {
                        current.reload(prepared);
                        current.status().condition
                    } else {
                        if self.profiles.contains_key(&key)
                            && !prepared.reachable(revalidation_deadline).await
                        {
                            outcomes.push(ProfileOutcome {
                                alias,
                                disposition: ReloadDisposition::Preserved,
                                condition: ProfileCondition::RefreshPending,
                            });
                            continue;
                        }
                        if let Some(previous) = self.profiles.remove(&key) {
                            previous.stop().await;
                        }
                        self.profiles.insert(
                            key,
                            Running::start(alias.clone(), self.generation, prepared),
                        );
                        ProfileCondition::Connecting
                    };
                    outcomes.push(ProfileOutcome {
                        alias,
                        disposition: ReloadDisposition::Scheduled,
                        condition,
                    });
                }
                Err(StateError::ProfileMissing) => (),
                Err(StateError::ProfileDrained) => {
                    present.insert(key.clone());
                    self.blocked.insert(
                        key,
                        ProfileStatus::new(alias.clone(), ProfileCondition::Draining),
                    );
                    outcomes.push(ProfileOutcome {
                        alias,
                        disposition: ReloadDisposition::Drained,
                        condition: ProfileCondition::Draining,
                    });
                }
                Err(error) => {
                    present.insert(key.clone());
                    let condition = load_failure(&error);
                    let disposition = if self.profiles.contains_key(&key) {
                        ReloadDisposition::Preserved
                    } else {
                        self.blocked
                            .insert(key, ProfileStatus::new(alias.clone(), condition));
                        ReloadDisposition::Blocked
                    };
                    outcomes.push(ProfileOutcome {
                        alias,
                        disposition,
                        condition,
                    });
                }
            }
        }
        self.blocked.retain(|alias, _| present.contains(alias));
        let removed: Vec<_> = self
            .profiles
            .keys()
            .filter(|alias| !present.contains(*alias))
            .cloned()
            .collect();
        for alias in removed {
            if let Some(previous) = self.profiles.remove(&alias) {
                previous.stop().await;
            }
        }
        let _ = self.home.log_daemon("profiles_reloaded");
        Ok(outcomes)
    }

    async fn drain_profile<'a>(
        shared: &'a Mutex<Self>,
        mut owner: MutexGuard<'a, Self>,
        alias: &ProfileAlias,
        installation_id: Uuid,
        operation_id: Uuid,
    ) -> Response {
        let key = alias.as_str();
        let Ok(state) = owner.home.profile(alias) else {
            return Response::ProfileChanged;
        };
        if !state
            .profile()
            .is_ok_and(|p| p.installation_id == installation_id)
            || owner
                .profiles
                .get(key)
                .is_some_and(|p| p.installation_id != installation_id)
        {
            return Response::ProfileChanged;
        }
        if let Some(current) = owner.profiles.get(key) {
            current.set_draining(true);
        }
        owner.stopping = true;
        drop(owner);

        let failure =
            wait_until(DRAIN_WINDOW, || Ok(!state.ledger()?.has_pending_recovery())).await;
        let mut owner = shared.lock().await;
        let failure = failure.or_else(|| {
            state
                .mark_drained(installation_id, operation_id, true)
                .err()
                .map(|_| Response::InvalidState)
        });
        if let Some(failure) = failure {
            if let Some(current) = owner.profiles.get(key) {
                current.set_draining(false);
            }
            owner.stopping = false;
            return failure;
        }
        owner.blocked.insert(
            key.to_owned(),
            ProfileStatus::new(alias.clone(), ProfileCondition::Draining),
        );
        let removed = owner.profiles.remove(key);
        drop(owner);
        if let Some(profile) = removed {
            profile.stop().await;
        }
        shared.lock().await.stopping = false;
        Response::Drained
    }

    async fn stop<'a>(
        shared: &'a Mutex<Self>,
        mut owner: MutexGuard<'a, Self>,
        force: bool,
        window: Duration,
    ) -> Response {
        owner.stopping = true;
        for profile in owner.profiles.values() {
            profile.set_draining(true);
        }
        let live: Vec<_> = owner.profiles.values().map(|p| p.state.clone()).collect();
        let home = owner.home.clone();
        drop(owner);

        // The closed admission flags and durable ledgers are the drain fence.
        // Keep the control mutex free so running PTYs can report fenced input.
        let failure = if force {
            None
        } else {
            let live: Vec<_> = live.iter().collect();
            wait_until(window, || home.daemon_drain_idle(&live)).await
        };
        let mut owner = shared.lock().await;
        if let Some(failure) = failure {
            for profile in owner.profiles.values() {
                profile.set_draining(false);
            }
            owner.stopping = false;
            let _ = home.log_daemon("stop_deferred_recovery");
            return failure;
        }
        let profiles = std::mem::take(&mut owner.profiles);
        drop(owner);
        let mut stops = JoinSet::new();
        for (_, profile) in profiles {
            stops.spawn(profile.stop());
        }
        while stops.join_next().await.is_some() {}
        let _ = home.log_daemon(if force {
            "stop_unknown"
        } else {
            "daemon_stopped"
        });
        Response::Stopped {
            disposition: if force {
                StopDisposition::StopUnknown
            } else {
                StopDisposition::Drained
            },
        }
    }

    async fn handle(shared: &Mutex<Self>, request: Request) -> Response {
        let mut owner = shared.lock().await;
        if owner.stopping
            && !matches!(
                request,
                Request::Status {} | Request::DeliveryInputFetched(_)
            )
        {
            return Response::Stopping;
        }
        match request {
            Request::Status {} => Response::Status {
                daemon: owner.status(),
            },
            Request::Reload { cancel_removal } => {
                if let Some(removal) = cancel_removal
                    && owner
                        .home
                        .profile(&removal.alias)
                        .and_then(|state| {
                            state.mark_drained(removal.installation_id, removal.operation_id, false)
                        })
                        .is_err()
                {
                    return Response::ProfileChanged;
                }
                match owner.reload().await {
                    Ok(profiles) => Response::Reload { profiles },
                    Err(_) => Response::InvalidState,
                }
            }
            Request::DrainProfile {
                alias,
                installation_id,
                operation_id,
            } => Self::drain_profile(shared, owner, &alias, installation_id, operation_id).await,
            Request::DeliveryInputFetched(fetch) => {
                if owner
                    .profiles
                    .get(fetch.alias.as_str())
                    .is_some_and(|profile| profile.accepts_fetch(&fetch))
                    && runtime::observed_fetch(&fetch)
                {
                    Response::FetchObserved
                } else {
                    Response::ProfileChanged
                }
            }
            Request::Stop {} => Self::stop(shared, owner, false, DRAIN_WINDOW).await,
            Request::StopForce {} => Self::stop(shared, owner, true, Duration::ZERO).await,
            Request::StopForUpgrade {
                generation,
                automatic,
            } => {
                if generation != owner.generation || (automatic && !owner.service_managed) {
                    return Response::DaemonChanged;
                }
                let window = if automatic {
                    Duration::ZERO
                } else {
                    DRAIN_WINDOW
                };
                Self::stop(shared, owner, false, window).await
            }
        }
    }
}

async fn wait_until(
    window: Duration,
    mut is_idle: impl FnMut() -> Result<bool, StateError>,
) -> Option<Response> {
    let end = Instant::now() + window;
    loop {
        match is_idle() {
            Err(_) => return Some(Response::LedgerUnreadable),
            Ok(true) => return None,
            Ok(false) if Instant::now() >= end => return Some(Response::RecoveryPending),
            Ok(false) => time::sleep(Duration::from_millis(100)).await,
        }
    }
}

/// Run the local daemon until stopped. No client is constructed for an unconfigured daemon.
/// # Errors
/// Returns an error if the daemon lock or private control endpoint cannot be acquired.
pub async fn run(home: StateHome) -> Result<(), DaemonError> {
    run_with_mode(home, false).await
}

/// Run the daemon as a foreground process or as a registered user service.
/// # Errors
/// Returns an error if the daemon lock, signal handlers, or private IPC cannot be acquired.
pub async fn run_with_mode(home: StateHome, service_managed: bool) -> Result<(), DaemonError> {
    let _guard = home.guard_daemon_startup()?;
    let endpoint = ipc::Endpoint::bind(&home)?;
    let _ = home.log_daemon("daemon_started");
    let mut supervisor = Supervisor {
        home,
        generation: Uuid::new_v4(),
        profiles: BTreeMap::new(),
        blocked: BTreeMap::new(),
        inventory: InventoryState::Unprobed,
        stopping: false,
        service_managed,
    };
    if supervisor.reload().await.is_err() {
        eprintln!("owlspace daemon: local configuration could not be loaded");
    }
    run_ipc(endpoint, Arc::new(Mutex::new(supervisor))).await
}

async fn run_ipc(
    mut endpoint: ipc::Endpoint,
    supervisor: Arc<Mutex<Supervisor>>,
) -> Result<(), DaemonError> {
    let (shutdown, mut stop) = watch::channel(false);
    let mut connections = JoinSet::new();
    let mut signals = Signals::new()?;
    let (refresh_inventory, changes) = watch::channel(());
    let mut signal_stop = JoinSet::new();
    let mut inventory_worker = JoinSet::new();
    inventory_worker.spawn(observe_inventory(Arc::clone(&supervisor), changes));
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            result = endpoint.accept(), if connections.len() < MAX_CONNECTIONS => {
                let stream = result?;
                connections.spawn(serve(stream, Arc::clone(&supervisor), shutdown.clone(), refresh_inventory.clone()));
            }
            _ = connections.join_next(), if !connections.is_empty() => (),
            _ = signal_stop.join_next(), if !signal_stop.is_empty() => (),
            result = signals.next(), if signal_stop.is_empty() => {
                result?;
                let owner = Arc::clone(&supervisor);
                let shutdown = shutdown.clone();
                signal_stop.spawn(async move {
                    if matches!(Supervisor::handle(&owner, Request::Stop {}).await, Response::Stopped { .. }) {
                        shutdown.send_replace(true);
                    } else {
                        eprintln!("owlspace daemon: graceful stop deferred; delivery recovery is pending or unreadable");
                    }
                });
            }
        }
    }
    inventory_worker.shutdown().await;
    connections.shutdown().await;
    Ok(())
}

async fn observe_inventory(supervisor: Arc<Mutex<Supervisor>>, mut changes: watch::Receiver<()>) {
    let mut interval = time::interval(inventory_refresh_interval());
    interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = interval.tick() => {},
            change = changes.changed() => if change.is_err() { break; },
        }
        refresh_inventory_with(
            &supervisor,
            |home| async move { Inventory::load(&home).await },
        )
        .await;
    }
}

async fn refresh_inventory_with<F: std::future::Future<Output = Inventory>>(
    supervisor: &Mutex<Supervisor>,
    probe: impl FnOnce(StateHome) -> F,
) {
    let home = {
        let owner = supervisor.lock().await;
        if owner.profiles.is_empty() {
            return;
        }
        owner.home.clone()
    };
    let inventory = probe(home).await;
    let mut owner = supervisor.lock().await;
    for profile in owner.profiles.values() {
        profile.refresh_inventory(&inventory);
    }
    owner.inventory = InventoryState::Probed(inventory);
}

fn inventory_refresh_interval() -> Duration {
    // The PG integration suite drives a real daemon without waiting five minutes.
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var("OWLSPACE_TEST_INVENTORY_INTERVAL_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|millis| (100..=300_000).contains(millis))
    {
        return Duration::from_millis(millis);
    }
    Duration::from_secs(300)
}

async fn serve(
    mut stream: ipc::Stream,
    supervisor: Arc<Mutex<Supervisor>>,
    shutdown: watch::Sender<bool>,
    refresh_inventory: watch::Sender<()>,
) {
    let Ok(request) = ipc::recv(&mut stream).await else {
        return;
    };
    let response = Supervisor::handle(&supervisor, request).await;
    let _ = ipc::reply(&mut stream, &response).await;
    if matches!(response, Response::Reload { .. }) {
        refresh_inventory.send_replace(());
    }
    if matches!(response, Response::Stopped { .. }) {
        shutdown.send_replace(true);
    }
}

struct Signals {
    #[cfg(unix)]
    term: tokio::signal::unix::Signal,
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(windows)]
    interrupt: tokio::signal::windows::CtrlC,
}

impl Signals {
    fn new() -> io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Self {
                term: signal(SignalKind::terminate())?,
                interrupt: signal(SignalKind::interrupt())?,
            })
        }
        #[cfg(windows)]
        {
            Ok(Self {
                interrupt: tokio::signal::windows::ctrl_c()?,
            })
        }
    }

    async fn next(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            tokio::select! { _ = self.term.recv() => (), _ = self.interrupt.recv() => () }
            Ok(())
        }
        #[cfg(windows)]
        {
            self.interrupt.recv().await;
            Ok(())
        }
    }
}

/// Read bounded, redacted daemon lifecycle events directly from the private state directory.
/// # Errors
/// Rejects unsafe paths or invalid, incompatible state.
pub fn recent_logs(home: &StateHome, lines: usize) -> Result<Vec<String>, DaemonError> {
    let mut log = home.daemon_log()?;
    log.drain(..log.len().saturating_sub(lines));
    Ok(log)
}

#[cfg(all(test, unix))]
async fn supervisor_fixture() -> (tempfile::TempDir, Supervisor, tokio::net::TcpListener) {
    let tmp = tempfile::tempdir().unwrap();
    let home = StateHome::open(tmp.path().canonicalize().unwrap().join("state")).unwrap();
    let core = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let alias = "test-profile".parse().unwrap();
    let secret = || crate::state::Secret::new("fixture-only".into());
    home.create_trial_profile(
        &alias,
        &format!("http://{}", core.local_addr().unwrap()),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        secret(),
    )
    .unwrap();
    home.profile(&alias)
        .unwrap()
        .credentials()
        .unwrap()
        .put(crate::state::CredentialIdentity::Machine, secret())
        .unwrap();
    let mut owner = Supervisor {
        home,
        generation: Uuid::new_v4(),
        profiles: BTreeMap::new(),
        blocked: BTreeMap::new(),
        inventory: InventoryState::Unprobed,
        stopping: false,
        service_managed: false,
    };
    owner.reload().await.unwrap();
    assert_eq!(owner.profiles.len(), 1);
    (tmp, owner, core)
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn slow_inventory_probe_leaves_the_fetched_input_ipc_path_responsive() {
    let (_tmp, owner, _core) = supervisor_fixture().await;
    let home = owner.home.clone();
    let owner = Arc::new(Mutex::new(owner));
    let (entered, in_probe) = tokio::sync::oneshot::channel();
    let (release, blocked) = tokio::sync::oneshot::channel();
    let probe = tokio::spawn({
        let owner = owner.clone();
        async move {
            refresh_inventory_with(&owner, |_| async {
                entered.send(()).unwrap();
                blocked.await.unwrap();
                Inventory::default()
            })
            .await;
        }
    });
    in_probe.await.unwrap();
    let mut endpoint = ipc::Endpoint::bind(&home).unwrap();
    let serving = tokio::spawn(async move {
        let (shutdown, _) = watch::channel(false);
        let (refresh, _) = watch::channel(());
        let stream = endpoint.accept().await.unwrap();
        serve(stream, owner, shutdown, refresh).await;
    });
    let fetched = Request::DeliveryInputFetched(ipc::DeliveryInputFetched {
        alias: "test-profile".parse().unwrap(),
        installation_id: Uuid::nil(),
        workspace_id: Uuid::nil(),
        agent_id: Uuid::nil(),
        delivery_id: Uuid::nil(),
        attempt_generation: 1,
        claim_generation: Uuid::nil(),
        carrier_epoch: 1,
    });
    // The invalid tuple deliberately returns an immediate typed rejection. A
    // probe holding the Supervisor lock would stall the same IPC round trip.
    assert!(matches!(
        time::timeout(Duration::from_secs(2), ipc::call(&home, &fetched))
            .await
            .unwrap()
            .unwrap(),
        Some(Response::ProfileChanged)
    ));
    release.send(()).unwrap();
    serving.await.unwrap();
    probe.await.unwrap();
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn stopping_daemon_observes_fetched_input_for_a_live_pty_fence() {
    use crate::state::{Attempt, AttemptKey, Evidence};

    let (_tmp, mut owner, _core) = supervisor_fixture().await;
    let home = owner.home.clone();
    let alias: ProfileAlias = "test-profile".parse().unwrap();
    let profile = owner.profiles.get_mut(alias.as_str()).unwrap();
    let key = AttemptKey {
        workspace_id: Uuid::new_v4(),
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
    };
    let (_epoch, epoch) = crate::daemon::carrier::test_link(2);
    let (_epochs, epochs) = watch::channel([(key.workspace_id, epoch)].into());
    profile.set_test_epochs(epochs);
    let state = profile.state.clone();
    let fetched = ipc::DeliveryInputFetched {
        alias,
        installation_id: profile.installation_id,
        workspace_id: key.workspace_id,
        agent_id: Uuid::new_v4(),
        delivery_id: key.delivery_id,
        attempt_generation: key.attempt_generation,
        claim_generation: Uuid::new_v4(),
        carrier_epoch: 2,
    };
    state
        .update_ledger(|ledger| {
            ledger.record_receipt(
                key,
                Attempt::receipt(fetched.agent_id, "2030-01-01T00:00:00Z".to_owned()),
            )?;
            ledger.set_evidence(key, Evidence::Claimed)
        })
        .unwrap();
    let (_notice, verified) =
        runtime::FetchNotice::register_fence(Uuid::new_v4(), &fetched).unwrap();
    let endpoint = ipc::Endpoint::bind(&home).unwrap();
    let server = tokio::spawn(run_ipc(endpoint, Arc::new(Mutex::new(owner))));
    let stopping = tokio::spawn({
        let home = home.clone();
        async move { ipc::call(&home, &Request::Stop {}).await.unwrap() }
    });
    time::timeout(Duration::from_secs(2), async {
        loop {
            let status = ipc::call(&home, &Request::Status {}).await.unwrap();
            if matches!(status, Some(Response::Status{ daemon }) if daemon.profiles[0].condition == ProfileCondition::Draining) {
                break;
            }
            time::sleep(Duration::from_millis(10)).await;
        }
        assert!(matches!(ipc::call(&home, &Request::Reload { cancel_removal: None }).await.unwrap(), Some(Response::Stopping)));
        let mut wrong_epoch = fetched.clone();
        wrong_epoch.carrier_epoch -= 1;
        assert!(matches!(ipc::call(&home, &Request::DeliveryInputFetched(wrong_epoch)).await.unwrap(), Some(Response::ProfileChanged)));
        assert!(matches!(ipc::call(&home, &Request::DeliveryInputFetched(fetched)).await.unwrap(), Some(Response::FetchObserved)));
        verified.await.unwrap();
    }).await.unwrap();
    assert!(!stopping.is_finished());
    state.update_ledger(|ledger| ledger.settle(key)).unwrap();
    assert!(matches!(
        stopping.await.unwrap(),
        Some(Response::Stopped {
            disposition: StopDisposition::Drained
        })
    ));
    server.await.unwrap().unwrap();
}
