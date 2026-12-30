use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use owlspace_client::{MachineClient, MachineCredential, OwlSpaceClient};
use owlspace_types::fleet::MachineBindingSnapshot;
use sha2::{Digest, Sha256};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::{
    AgentKey, CredentialIdentity, Profile, ProfileAlias, ProfileState, StateError, StateHome,
    StateResult,
};

use super::{
    CarrierStatus, ProfileCondition, ProfileStatus,
    auto_connect::Reconciler,
    carrier::{Carrier, unauthorized},
    folders, orchestrator,
    report::{self, Report, Settings},
    runtime::qualification::{Inventory, InventoryState},
};

const MAX_BACKOFF: Duration = Duration::from_secs(60);
const EMPTY_BACKOFF_LIMIT: u64 = 900;

fn no_bindings_delay(consecutive_empty: u32) -> Duration {
    Duration::from_secs((1u64 << consecutive_empty.min(10)).min(EMPTY_BACKOFF_LIMIT))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Refresh {
    ticket: u64,
    max_pending_version: i64,
    pub(super) connection_generation: u64,
}

impl Refresh {
    pub(super) fn trigger(sender: &watch::Sender<Self>, version: Option<i64>) -> u64 {
        sender.send_if_modified(|state| {
            if version.is_some_and(|v| v <= state.max_pending_version) {
                return false;
            }
            if let Some(version) = version {
                state.max_pending_version = version;
            }
            state.ticket += 1;
            true
        });
        sender.borrow().ticket
    }

    pub(super) fn on_connect(sender: &watch::Sender<Self>) -> u64 {
        sender.send_modify(|state| {
            state.ticket += 1;
            state.connection_generation += 1;
        });
        sender.borrow().ticket
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Applied {
    pub version: Option<i64>,
    pub ticket: u64,
}

pub(super) struct Prepared {
    pub identity: Profile,
    state: ProfileState,
    credential: [u8; 32],
    machine: MachineClient,
    settings: Settings,
    stored_version: i64,
}

impl Prepared {
    pub(super) async fn load(
        home: &StateHome,
        alias: &ProfileAlias,
        roots: &[PathBuf],
        inventory: InventoryState,
    ) -> StateResult<Self> {
        let state = home.profile(alias)?;
        let identity = state.profile()?;
        if state.drain_owner(identity.installation_id)?.is_some() {
            return Err(StateError::ProfileDrained);
        }
        let secret = state
            .credentials_for(&identity)
            .get(CredentialIdentity::Machine)?;
        let credential = Sha256::digest(secret.expose().as_bytes()).into();
        let machine = OwlSpaceClient::new(identity.origin())?
            .machine(MachineCredential::new(secret.expose())?);
        let settings = Settings {
            overrides: state.local_agents()?.unwrap_or_default(),
            directories: folders::discover(
                state.folders()?,
                roots.to_vec(),
                home.root().join("workspaces"),
            )
            .await,
            inventory,
        };
        let stored_version = state
            .synced_agents()?
            .map_or(0, |snapshot| snapshot.binding_version);
        state.ledger()?;
        Ok(Self {
            identity,
            state,
            credential,
            machine,
            settings,
            stored_version,
        })
    }
    pub(super) async fn reachable(&self, deadline: Instant) -> bool {
        if Instant::now() >= deadline {
            return false;
        }
        matches!(time::timeout_at(deadline, self.machine.get_bindings()).await,
            Ok(Ok(snapshot)) if snapshot.organization_id == self.identity.organization_id
                && snapshot.machine_id == self.identity.machine_id
                && snapshot.binding_version >= self.stored_version)
    }
}

struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Worker {
    task: Task,
    epoch: watch::Receiver<Option<super::carrier::CarrierLink>>,
}

type Workers = BTreeMap<Uuid, Worker>;
pub(super) type Epochs = BTreeMap<Uuid, watch::Receiver<Option<super::carrier::CarrierLink>>>;

pub(super) struct Running {
    pub installation_id: Uuid,
    pub state: ProfileState,
    pub draining: Arc<Mutex<bool>>,
    task: Task,
    identity: Profile,
    credential: [u8; 32],
    epochs: watch::Receiver<Epochs>,
    settings: watch::Sender<Settings>,
    refresh: watch::Sender<Refresh>,
    stop: watch::Sender<bool>,
    status: watch::Receiver<ProfileStatus>,
}

impl Running {
    pub(super) fn set_draining(&self, value: bool) {
        *self
            .draining
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }

    #[cfg(all(test, unix))]
    pub(super) fn set_test_epochs(&mut self, epochs: watch::Receiver<Epochs>) {
        self.epochs = epochs;
    }

    pub(super) fn accepts_fetch(&self, fetch: &super::ipc::DeliveryInputFetched) -> bool {
        fetch.installation_id == self.installation_id
            && self
                .epochs
                .borrow()
                .get(&fetch.workspace_id)
                .is_some_and(|epoch| {
                    epoch
                        .borrow()
                        .as_ref()
                        .is_some_and(|link| link.epoch == fetch.carrier_epoch)
                })
    }

    pub(super) fn start(alias: ProfileAlias, generation: Uuid, prepared: Prepared) -> Self {
        let state = prepared.state.clone();
        let installation_id = prepared.identity.installation_id;
        let (stop, stop_rx) = watch::channel(false);
        let (settings, updates) = watch::channel(prepared.settings.clone());
        let (refresh, triggers) = watch::channel(Refresh::default());
        let (applied, applied_rx) = watch::channel(Applied::default());
        let (revoked, revoke) = watch::channel(false);
        let (reports, report_rx) = watch::channel(None);
        let (claim_snapshots, claim_rx) = watch::channel(None);
        let (stop_claims, claims_stop) = watch::channel(false);
        let claims = Task(tokio::spawn(
            Reconciler {
                machine: prepared.machine.clone(),
                state: state.clone(),
                profile: prepared.identity.clone(),
                alias: alias.clone(),
                refresh: refresh.clone(),
            }
            .run(claim_rx, claims_stop),
        ));
        let draining = Arc::new(Mutex::new(false));
        let (offers, incoming) = mpsc::channel(32);
        let carrier = Carrier {
            machine: prepared.machine.clone(),
            machine_id: prepared.identity.machine_id,
            generation,
            refresh: refresh.clone(),
            applied: applied_rx.clone(),
            revoked: revoked.clone(),
            offers,
        };
        let identity = prepared.identity.clone();
        let credential = prepared.credential;
        let (epoch_tx, epochs) = watch::channel(Epochs::new());
        let (status_tx, status) = watch::channel(ProfileStatus::new(
            alias.clone(),
            ProfileCondition::Connecting,
        ));
        let (stop_deliveries, delivery_stop) = watch::channel(false);
        let serial = Arc::new(Mutex::new(()));
        let observed_usage = super::runtime::accounts::observed::Observed::default();
        let session_options = super::runtime::options::Observed::default();
        let delivery = orchestrator::Context {
            profile: identity.clone(),
            state: state.clone(),
            serial: serial.clone(),
            alias: alias.clone(),
            settings: updates.clone(),
            applied: applied_rx,
            refresh: refresh.clone(),
            epochs: epochs.clone(),
            draining: draining.clone(),
            stop: delivery_stop.clone(),
            observed_usage: observed_usage.clone(),
            session_options: session_options.clone(),
        };
        let deliveries = Task(tokio::spawn(orchestrator::run(
            delivery,
            incoming,
            delivery_stop,
        )));
        let task = ProfileLoop {
            alias,
            prepared,
            updates,
            applied,
            carrier,
            stop: stop_rx,
            triggers,
            revoke,
            revoked,
            reports,
            report_rx,
            claim_snapshots,
            stop_claims,
            claims,
            snapshot: None,
            status: status_tx,
            epochs: epoch_tx,
            workers: Workers::new(),
            deliveries,
            stop_deliveries,
            serial,
            observed_usage,
            session_options: session_options.subscribe(),
            option_preview: None,
        };
        Self {
            installation_id,
            state,
            draining,
            task: Task(tokio::spawn(task.run())),
            identity,
            credential,
            epochs,
            settings,
            refresh,
            stop,
            status,
        }
    }

    pub(super) fn status(&self) -> ProfileStatus {
        let mut status = self.status.borrow().clone();
        status.carriers = self
            .epochs
            .borrow()
            .iter()
            .map(|(&workspace_id, epoch)| CarrierStatus {
                workspace_id,
                epoch: epoch.borrow().as_ref().map(|link| link.epoch),
            })
            .collect();
        if self.draining.lock().map_or(true, |draining| *draining) {
            status.condition = ProfileCondition::Draining;
        }
        status
    }

    pub(super) fn reload(&self, prepared: Prepared) {
        self.settings.send_replace(prepared.settings);
        Refresh::trigger(&self.refresh, None);
    }

    pub(super) fn refresh_inventory(&self, inventory: &Inventory) {
        self.settings.send_if_modified(|settings| {
            if settings.inventory.observed() == Some(inventory) {
                return false;
            }
            settings.inventory = InventoryState::Probed(inventory.clone());
            true
        });
    }

    pub(super) fn same_credential(&self, prepared: &Prepared) -> bool {
        self.installation_id == prepared.identity.installation_id
            && self.identity.machine_id == prepared.identity.machine_id
            && self.identity.organization_id == prepared.identity.organization_id
            && self.identity.origin() == prepared.identity.origin()
            && self.credential == prepared.credential
    }

    pub(super) async fn stop(mut self) {
        self.stop.send_replace(true);
        let _ = (&mut self.task.0).await;
    }
}

struct ProfileLoop {
    alias: ProfileAlias,
    prepared: Prepared,
    updates: watch::Receiver<Settings>,
    applied: watch::Sender<Applied>,
    carrier: Carrier,
    stop: watch::Receiver<bool>,
    triggers: watch::Receiver<Refresh>,
    revoke: watch::Receiver<bool>,
    revoked: watch::Sender<bool>,
    reports: watch::Sender<Option<Arc<Report>>>,
    report_rx: watch::Receiver<Option<Arc<Report>>>,
    claim_snapshots: watch::Sender<Option<Arc<MachineBindingSnapshot>>>,
    stop_claims: watch::Sender<bool>,
    claims: Task,
    snapshot: Option<Arc<MachineBindingSnapshot>>,
    status: watch::Sender<ProfileStatus>,
    workers: Workers,
    epochs: watch::Sender<Epochs>,
    deliveries: Task,
    stop_deliveries: watch::Sender<bool>,
    serial: Arc<Mutex<()>>,
    observed_usage: super::runtime::accounts::observed::Observed,
    session_options: watch::Receiver<super::runtime::options::Snapshots>,
    option_preview: Option<(Uuid, Task)>,
}

impl ProfileLoop {
    async fn run(mut self) {
        let machine = self.prepared.machine.clone();
        let mut account_reporter = Task(tokio::spawn(super::runtime::accounts::publish(
            machine.clone(),
            self.prepared.state.clone(),
            self.report_rx.clone(),
            self.triggers.clone(),
            self.observed_usage.clone(),
        )));
        let mut reporter = Task(tokio::spawn(report::publish(
            machine,
            self.report_rx.clone(),
            self.revoked.clone(),
        )));
        let result = self.coordinate().await;
        self.stop_deliveries.send_replace(true);
        self.stop_claims.send_replace(true);
        let _ = (&mut self.deliveries.0).await;
        let _ = (&mut self.claims.0).await;
        // The control command may remove credentials and state as soon as this task returns.
        account_reporter.0.abort();
        let _ = (&mut account_reporter.0).await;
        reporter.0.abort();
        let _ = (&mut reporter.0).await;
        self.replace_workers(&BTreeSet::new()).await;
        self.status.send_modify(|status| {
            status.condition = result;
            status.carriers.clear();
        });
    }

    async fn coordinate(&mut self) -> ProfileCondition {
        let mut next = Some(Instant::now());
        let mut backoff = Duration::from_secs(1);
        let mut minimum = self.prepared.stored_version;
        loop {
            tokio::select! {
                biased;
                _ = self.stop.changed() => return ProfileCondition::Draining,
                _ = self.revoke.changed() => return ProfileCondition::Revoked,
                _ = self.triggers.changed() => { next = Some(Instant::now()); }
                _ = self.updates.changed() => self.report_runtime(),
                _ = self.session_options.changed() => self.report_runtime(),
                () = deadline(next) => {
                    let wanted = *self.triggers.borrow_and_update();
                    let machine = self.prepared.machine.clone();
                    let fetch = machine.get_bindings();
                    tokio::pin!(fetch);
                    let result = loop {
                        tokio::select! {
                            biased;
                            _ = self.stop.changed() => return ProfileCondition::Draining,
                            _ = self.revoke.changed() => return ProfileCondition::Revoked,
                            _ = self.updates.changed() => self.report_runtime(),
                _ = self.session_options.changed() => self.report_runtime(),
                            result = &mut fetch => break result,
                        }
                    };
                    if result.as_ref().is_err_and(unauthorized) { return ProfileCondition::Revoked; }
                    let version = match result {
                        Ok(snapshot) if snapshot.binding_version >= minimum => self.apply(snapshot, wanted.ticket).await,
                        _ => None,
                    };
                    let current = *self.triggers.borrow();
                    if let Some(version) = version { minimum = version; }
                    if version.is_some_and(|v| v >= current.max_pending_version) {
                        backoff = Duration::from_secs(1);
                        next = if current.ticket != wanted.ticket { Some(Instant::now()) }
                            else if self.workers.is_empty() { Some(Instant::now() + backoff) }
                            else { None };
                        if self.workers.is_empty() && current.ticket == wanted.ticket {
                            // A valid empty snapshot is not a reason to run fixed high-frequency polls.
                            next = Some(Instant::now() + self.empty_delay());
                        }
                    } else {
                        self.status.send_modify(|status| status.condition = ProfileCondition::RefreshPending);
                        next = Some(Instant::now() + backoff);
                        backoff = (backoff * 2).min(MAX_BACKOFF);
                    }
                }
            }
        }
    }

    fn empty_delay(&mut self) -> Duration {
        let count = self.status.borrow().empty_reads;
        let delay = no_bindings_delay(count);
        self.status
            .send_modify(|status| status.empty_reads = count.saturating_add(1));
        delay
    }

    async fn apply(&mut self, snapshot: MachineBindingSnapshot, ticket: u64) -> Option<i64> {
        let identity = &self.prepared.identity;
        if snapshot.organization_id != identity.organization_id
            || snapshot.machine_id != identity.machine_id
        {
            return None;
        }
        let attached: BTreeSet<_> = snapshot
            .bindings
            .iter()
            .map(|binding| binding.workspace_id)
            .collect();
        if attached.len() != snapshot.bindings.len()
            || snapshot.bindings.iter().any(|binding| {
                binding
                    .agents
                    .iter()
                    .map(|agent| agent.agent_id)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != binding.agents.len()
            })
        {
            return None;
        }
        let version = snapshot.binding_version;
        {
            let _guard = self.serial.lock().ok()?;
            if !self
                .prepared
                .state
                .sync_agents_pinned(&snapshot, Some(identity.installation_id))
                .ok()?
                && self
                    .prepared
                    .state
                    .synced_agents()
                    .ok()?
                    .is_some_and(|existing| existing.binding_version > version)
            {
                return None;
            }
        }
        let binding_changed = self.applied.borrow().version != Some(version);
        let changed = binding_changed
            || self.applied.borrow().ticket != ticket
            || self.updates.has_changed().unwrap_or(false);
        self.replace_workers(&attached).await;
        // No await between publishing the locally applied version and scheduling reports.
        self.applied.send_replace(Applied {
            version: Some(version),
            ticket,
        });
        self.status.send_modify(|status| {
            status.binding_version = Some(version);
            status.condition = if attached.is_empty() {
                ProfileCondition::NoBindings
            } else {
                status.empty_reads = 0;
                ProfileCondition::Attached
            };
        });
        self.preview_options(snapshot.runtime_option_catalog_request);
        let snapshot = Arc::new(snapshot);
        if binding_changed {
            self.claim_snapshots.send_replace(Some(snapshot.clone()));
        }
        self.snapshot = Some(snapshot);
        if changed {
            self.report_runtime();
        }
        Some(version)
    }

    fn preview_options(
        &mut self,
        request: Option<owlspace_types::fleet::RuntimeOptionCatalogRequest>,
    ) {
        let Some(request) = request else { return };
        if self
            .option_preview
            .as_ref()
            .is_some_and(|(prior, task)| *prior == request.request_id || !task.0.is_finished())
        {
            return;
        }
        let Some(inventory) = self.updates.borrow().inventory.observed().cloned() else {
            return;
        };
        let machine = self.prepared.machine.clone();
        self.option_preview = Some((
            request.request_id,
            Task(tokio::spawn(async move {
                let options = super::runtime::options::preview(request.harness, &inventory).await;
                let report = owlspace_types::fleet::ReportRuntimeOptionCatalog {
                    request_id: request.request_id,
                    options,
                };
                let _ = time::timeout(
                    Duration::from_secs(5),
                    machine.put_runtime_option_catalog(&report),
                )
                .await;
            })),
        ));
    }

    fn report_runtime(&mut self) {
        self.preview_options(
            self.snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.runtime_option_catalog_request),
        );
        // Settings can change while bindings are unchanged or Core's binding GET
        // is stalled. Publish against the last snapshot we actually applied.
        let settings = self.updates.borrow_and_update().clone();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let report = settings.report(
            snapshot,
            &self.session_options.borrow_and_update(),
            |key: AgentKey| {
                self.prepared
                    .state
                    .integration(
                        &self.alias,
                        self.prepared.identity.installation_id,
                        key.workspace_id,
                        key.agent_id,
                    )
                    .local_selection()
                    .ok()
                    .flatten()
            },
            |key| {
                self.prepared.state.runtime_accounts_configured()
                    && self
                        .prepared
                        .state
                        .credentials_for(&self.prepared.identity)
                        .get(crate::state::CredentialIdentity::Agent {
                            workspace_id: key.workspace_id,
                            agent_id: key.agent_id,
                        })
                        .is_ok()
            },
            |key| {
                self.prepared
                    .state
                    .integration(
                        &self.alias,
                        self.prepared.identity.installation_id,
                        key.workspace_id,
                        key.agent_id,
                    )
                    .has_pending_auto_connect()
                    .unwrap_or(true)
            },
        );
        self.status
            .send_modify(|status| status.unavailable_agents = report.unavailable);
        self.reports.send_replace(Some(Arc::new(report)));
    }

    async fn replace_workers(&mut self, desired: &BTreeSet<Uuid>) {
        let removed: Vec<_> = self
            .workers
            .keys()
            .copied()
            .filter(|id| !desired.contains(id))
            .collect();
        for id in removed {
            if let Some(mut worker) = self.workers.remove(&id) {
                worker.task.0.abort();
                let _ = (&mut worker.task.0).await;
            }
        }
        for &workspace in desired {
            self.workers.entry(workspace).or_insert_with(|| {
                let (status, epoch) = watch::channel(None);
                Worker {
                    task: Task(tokio::spawn(self.carrier.clone().run(workspace, status))),
                    epoch,
                }
            });
        }
        self.epochs.send_replace(
            self.workers
                .iter()
                .map(|(&id, worker)| (id, worker.epoch.clone()))
                .collect(),
        );
    }
}

async fn deadline(at: Option<Instant>) {
    match at {
        Some(at) => time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

pub(super) fn load_failure(error: &StateError) -> ProfileCondition {
    match error {
        StateError::CredentialMissing
        | StateError::CredentialStoreUnavailable
        | StateError::CredentialStoreFailed => ProfileCondition::CredentialUnavailable,
        _ => ProfileCondition::Invalid,
    }
}

#[tokio::test(start_paused = true)]
async fn empty_profile_after_warmup_waits_fifteen_minutes() {
    assert_eq!(
        (0..5)
            .map(|n| no_bindings_delay(n).as_secs())
            .collect::<Vec<_>>(),
        [1, 2, 4, 8, 16]
    );
    assert_eq!(no_bindings_delay(9), Duration::from_secs(512));
    let started = Instant::now();
    deadline(Some(started + no_bindings_delay(u32::MAX))).await;
    assert_eq!(started.elapsed(), Duration::from_mins(15));
}
