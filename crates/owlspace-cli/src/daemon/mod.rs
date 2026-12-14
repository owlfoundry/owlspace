//! Local multi-profile daemon and its private control protocol.

mod carrier;
pub mod ipc;
mod orchestrator;
mod pinning;
mod profile;
mod projects;
mod report;
mod runtime;
mod skills;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{Mutex, watch},
    task::JoinSet,
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::{ProfileAlias, StateError, StateHome};
use ipc::{Request, Response};
use profile::{Prepared, Running, load_failure};
use runtime::qualification::Inventory;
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
        let roots = self.home.config()?.scan_roots;
        let candidates = self.home.daemon_profile_candidates()?;
        let inventory = if candidates.is_empty() {
            Inventory::default()
        } else {
            Inventory::load(&self.home).await
        };
        let mut present = BTreeSet::new();
        let mut outcomes = Vec::new();
        let revalidation_deadline = Instant::now() + Duration::from_secs(10);
        for alias in candidates {
            let key = alias.as_str().to_owned();
            match Prepared::load(&self.home, &alias, &roots, inventory.clone()) {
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

    async fn drain_profile(
        &mut self,
        alias: &ProfileAlias,
        installation_id: Uuid,
        operation_id: Uuid,
    ) -> Response {
        let key = alias.as_str();
        let Ok(state) = self.home.profile(alias) else {
            return Response::ProfileChanged;
        };
        if !state
            .profile()
            .is_ok_and(|p| p.installation_id == installation_id)
        {
            return Response::ProfileChanged;
        }
        let current = self.profiles.get(key);
        if current.is_some_and(|current| current.installation_id != installation_id) {
            return Response::ProfileChanged;
        }
        if let Some(current) = current {
            current.draining.store(true, Ordering::Release);
        }
        if let Some(failure) =
            wait_until(DRAIN_WINDOW, || Ok(!state.ledger()?.has_pending_recovery())).await
        {
            if let Some(current) = current {
                current.draining.store(false, Ordering::Release);
            }
            return failure;
        }
        if state
            .mark_drained(installation_id, operation_id, true)
            .is_err()
        {
            if let Some(current) = current {
                current.draining.store(false, Ordering::Release);
            }
            return Response::InvalidState;
        }
        self.blocked.insert(
            key.to_owned(),
            ProfileStatus::new(alias.clone(), ProfileCondition::Draining),
        );
        if let Some(previous) = self.profiles.remove(key) {
            previous.stop().await;
        }
        Response::Drained
    }

    async fn stop(&mut self, force: bool, upgrade: Option<bool>) -> Response {
        self.stopping = true;
        for profile in self.profiles.values() {
            profile.draining.store(true, Ordering::Release);
        }
        if !force {
            let live: Vec<_> = self.profiles.values().map(|p| &p.state).collect();
            let window = if upgrade == Some(true) {
                Duration::ZERO
            } else {
                DRAIN_WINDOW
            };
            let failure = wait_until(window, || {
                self.home.daemon_drain_idle(&live, upgrade.is_some())
            })
            .await;
            if let Some(failure) = failure {
                for profile in self.profiles.values() {
                    profile.draining.store(false, Ordering::Release);
                }
                self.stopping = false;
                let _ = self.home.log_daemon("stop_deferred_recovery");
                return failure;
            }
        }
        let mut stops = JoinSet::new();
        for (_, profile) in std::mem::take(&mut self.profiles) {
            stops.spawn(profile.stop());
        }
        while stops.join_next().await.is_some() {}
        let _ = self.home.log_daemon(if force {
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

    async fn handle(&mut self, request: Request) -> Response {
        if self.stopping {
            return Response::Stopping;
        }
        match request {
            Request::Status {} => Response::Status {
                daemon: self.status(),
            },
            Request::Reload { cancel_removal } => {
                if let Some(removal) = cancel_removal
                    && self
                        .home
                        .profile(&removal.alias)
                        .and_then(|state| {
                            state.mark_drained(removal.installation_id, removal.operation_id, false)
                        })
                        .is_err()
                {
                    return Response::ProfileChanged;
                }
                match self.reload().await {
                    Ok(profiles) => Response::Reload { profiles },
                    Err(_) => Response::InvalidState,
                }
            }
            Request::DrainProfile {
                alias,
                installation_id,
                operation_id,
            } => {
                self.drain_profile(&alias, installation_id, operation_id)
                    .await
            }
            Request::DeliveryInputFetched(fetch) => {
                if self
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
            Request::Stop {} => self.stop(false, None).await,
            Request::StopForce {} => self.stop(true, None).await,
            Request::StopForUpgrade {
                generation,
                automatic,
            } => {
                if generation != self.generation || (automatic && !self.service_managed) {
                    return Response::DaemonChanged;
                }
                self.stop(false, Some(automatic)).await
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
    let _lock = home.daemon_lock()?;
    let mut endpoint = ipc::Endpoint::bind(&home)?;
    let _ = home.log_daemon("daemon_started");
    let mut supervisor = Supervisor {
        home,
        generation: Uuid::new_v4(),
        profiles: BTreeMap::new(),
        blocked: BTreeMap::new(),
        stopping: false,
        service_managed,
    };
    if supervisor.reload().await.is_err() {
        eprintln!("owlspace daemon: local configuration could not be loaded");
    }
    let supervisor = Arc::new(Mutex::new(supervisor));
    let (shutdown, mut stop) = watch::channel(false);
    let mut connections = JoinSet::new();
    let mut signals = Signals::new()?;
    let mut inventory_refresh = time::interval(inventory_refresh_interval());
    inventory_refresh.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    inventory_refresh.tick().await;
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            result = endpoint.accept(), if connections.len() < MAX_CONNECTIONS => {
                let stream = result?;
                connections.spawn(serve(stream, Arc::clone(&supervisor), shutdown.clone()));
            }
            _ = connections.join_next(), if !connections.is_empty() => (),
            _ = inventory_refresh.tick() => {
                let owner = supervisor.lock().await;
                if !owner.profiles.is_empty() {
                    let inventory = Inventory::load(&owner.home).await;
                    for profile in owner.profiles.values() {
                        profile.refresh_inventory(&inventory);
                    }
                }
            }
            result = signals.next() => {
                result?;
                let response = supervisor.lock().await.handle(Request::Stop {}).await;
                if matches!(response, Response::Stopped { .. }) { break; }
                eprintln!("owlspace daemon: graceful stop deferred; delivery recovery is pending or unreadable");
            }
        }
    }
    connections.shutdown().await;
    Ok(())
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
) {
    let Ok(request) = ipc::recv(&mut stream).await else {
        return;
    };
    let response = supervisor.lock().await.handle(request).await;
    let _ = ipc::reply(&mut stream, &response).await;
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
