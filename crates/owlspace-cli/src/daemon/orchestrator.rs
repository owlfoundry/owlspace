use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use ::time::OffsetDateTime;
use owlspace_client::{AgentCredential, OwlSpaceClient, WorkspaceClient};
use owlspace_types::{
    fleet::{BoundProject, DeliveryPurpose, WorkspaceDirectoryMode, supports_isolated_runtime},
    ws::{MachineWsFrame, WAKEUP_WIRE_VERSION, WakeupOffer, WakeupRefusalReason, WakeupRoute},
};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch},
    task::JoinSet,
    time,
};
use uuid::Uuid;

use crate::state::{
    AccountSelection, AgentKey, Attempt, AttemptKey, AttemptPlan, CredentialIdentity,
    DeliveryLedger, Evidence, Profile, ProfileAlias, ProfileState, ScopeKey, StateError,
    StateResult, ThreadMap, ThreadScope, integrations::IntegrationSelection,
};

use super::{
    carrier::{Offer, Reply},
    pinning,
    profile::{Applied, Epochs, Refresh},
    report::Settings,
    runtime::{MultiRootSupport, RuntimeAdapter},
};

mod job;
use job::{Control, Job, Live};

const OUTSTANDING: usize = 16;
const CONTROLS: usize = 4;
const PROFILE_EXECUTIONS: usize = 8;
const RUNTIME_EXECUTIONS: usize = 4;
const RECOVERY_INTERVAL: Duration = Duration::from_secs(3);

const ADMISSION_WAIT: Duration = Duration::from_secs(10);
// Allow the carrier to flush the receipt within its 15-second write budget.
const RECEIPT_WRITE_WAIT: Duration = Duration::from_secs(20);
const WAITING_PER_PROFILE: usize = 2;

static GLOBAL_RECEIPTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(64)));
static GLOBAL_CONTROLS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(16)));
static GLOBAL_EXECUTIONS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(16)));

pub(super) fn runtime_execution_limit(requested: Option<u32>) -> usize {
    requested
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(RUNTIME_EXECUTIONS)
        .clamp(1, PROFILE_EXECUTIONS)
}

pub(super) struct Context {
    pub profile: Profile,
    pub state: ProfileState,
    pub serial: Arc<Mutex<()>>,
    pub alias: ProfileAlias,
    pub settings: watch::Receiver<Settings>,
    pub applied: watch::Receiver<Applied>,
    pub refresh: watch::Sender<Refresh>,
    pub epochs: watch::Receiver<Epochs>,
    pub draining: Arc<Mutex<bool>>,
    pub stop: watch::Receiver<bool>,
    pub observed_usage: super::runtime::accounts::observed::Observed,
    pub session_options: super::runtime::options::Observed,
}

type AgentClient = WorkspaceClient<AgentCredential>;

struct ExecutionBinding {
    version: i64,
    project: Option<BoundProject>,
    limit: usize,
    mode: WorkspaceDirectoryMode,
    account: AccountSelection,
    connecting: bool,
}

impl Context {
    fn inventory_ready(&self) -> bool {
        self.settings.borrow().inventory.observed().is_some()
    }

    fn is_draining(&self) -> bool {
        self.draining.lock().map_or(true, |draining| *draining)
    }

    // Linearize durable admission and synchronous runtime startup with drain.
    fn admit<T>(&self, action: impl FnOnce() -> T) -> Option<T> {
        let draining = self.draining.lock().ok()?;
        (!*draining).then(action)
    }

    fn update_ledger<T>(
        &self,
        update: impl FnOnce(&mut DeliveryLedger) -> StateResult<T>,
    ) -> StateResult<T> {
        let _guard = self.serial.lock().map_err(|_| StateError::InvalidState)?;
        self.state.update_ledger(update)
    }

    fn update_threads<T>(
        &self,
        update: impl FnOnce(&mut ThreadMap) -> StateResult<T>,
    ) -> StateResult<T> {
        let _guard = self.serial.lock().map_err(|_| StateError::InvalidState)?;
        self.state.update_threads(update)
    }

    fn client(&self, workspace: Uuid, agent: Uuid) -> StateResult<AgentClient> {
        let secret = self
            .state
            .credentials_for(&self.profile)
            .get(CredentialIdentity::Agent {
                workspace_id: workspace,
                agent_id: agent,
            })?;
        Ok(OwlSpaceClient::new(self.profile.origin())?.workspace_agent(
            self.profile.organization_id,
            workspace,
            AgentCredential::new(secret.expose())?,
        ))
    }

    fn epoch(&self, workspace: Uuid) -> Option<i64> {
        self.epochs
            .borrow()
            .get(&workspace)
            .and_then(|status| *status.borrow())
    }

    fn integration(
        &self,
        offer: &WakeupOffer,
    ) -> Option<(IntegrationSelection, Box<dyn RuntimeAdapter>)> {
        let manifest = self
            .state
            .integration(
                &self.alias,
                self.profile.installation_id,
                offer.workspace_id,
                offer.target_agent_id,
            )
            .local_selection()
            .ok()?;
        let snapshot = self.state.synced_agents().ok()??;
        if self.applied.borrow().version != Some(snapshot.binding_version) {
            return None;
        }
        let key = AgentKey {
            workspace_id: offer.workspace_id,
            agent_id: offer.target_agent_id,
        };
        let settings = self.settings.borrow();
        let remote = snapshot.configs.get(key)?;
        settings.select(key, Some(remote), manifest).1
    }

    fn auto_connect_preparing(&self, workspace_id: Uuid, agent_id: Uuid) -> bool {
        self.state
            .integration(
                &self.alias,
                self.profile.installation_id,
                workspace_id,
                agent_id,
            )
            .auto_connect_preparing()
            .unwrap_or(false)
    }

    // Verify the same snapshot that the Profile loop has published as applied.
    fn binding(&self, offer: &WakeupOffer) -> Option<ExecutionBinding> {
        let version = self.applied.borrow().version?;
        let snapshot = self.state.synced_agents().ok()??;
        if version != snapshot.binding_version
            || pinning::expected_binding(offer).is_some_and(|expected| version < expected)
        {
            return None;
        }
        let key = AgentKey {
            workspace_id: offer.workspace_id,
            agent_id: offer.target_agent_id,
        };
        let remote = snapshot.configs.get(key)?;
        let settings = self.settings.borrow();
        let local_limit = settings
            .overrides
            .get(key)
            .and_then(|config| config.max_concurrent_turns);
        let limit = runtime_execution_limit(local_limit.or(remote.max_concurrent_turns));
        let mode = settings
            .overrides
            .get(key)
            .and_then(|config| config.workspace_directory_mode)
            .or(remote.workspace_directory_mode)
            .unwrap_or_default();
        let project = if let WakeupRoute::Project { project_id, .. } = &offer.route {
            snapshot
                .workspace_routes
                .get(&offer.workspace_id)?
                .projects
                .iter()
                .find(|project| project.project_id == *project_id)
                .cloned()
        } else {
            None
        };
        Some(ExecutionBinding {
            version,
            project,
            limit,
            mode,
            account: snapshot.account(key),
            connecting: snapshot.connecting(key),
        })
    }

    fn project_current(&self, plan: &AttemptPlan, binding: &ExecutionBinding) -> bool {
        let cwd = &plan.pin.cwd;
        if binding.mode != plan.pin.mode || pinning::canonical_dir(cwd).as_ref() != Some(cwd) {
            return false;
        }
        if plan.pin.mode == WorkspaceDirectoryMode::Isolated
            && self
                .state
                .isolated_workspace(
                    plan.offer.machine_id,
                    plan.offer.workspace_id,
                    plan.offer.target_agent_id,
                    false,
                )
                .as_ref()
                .ok()
                != Some(cwd)
        {
            return false;
        }
        match (&plan.pin.project, &binding.project) {
            (Some(pin), Some(definition)) => {
                pinning::project(
                    definition,
                    &self.settings.borrow().directories.content.directories,
                    plan.offer.require_project_root == Some(true),
                )
                .as_ref()
                    == Ok(pin)
                    && (plan.pin.mode == WorkspaceDirectoryMode::Isolated
                        || pin
                            .roots
                            .get(&pin.primary_root_id)
                            .is_none_or(|primary| primary == cwd))
            }
            (None, None) => matches!(plan.offer.route, WakeupRoute::Greenfield),
            _ => false,
        }
    }

    fn account_ready(&self, account: AccountSelection, harness: &str) -> bool {
        if account.managed && account.slot_id.is_none() {
            return false;
        }
        account.slot_id.is_none_or(|slot| {
            self.state
                .runtime_account(slot)
                .is_ok_and(|account| account.provider.harness() == harness)
        })
    }

    fn execution_binding(
        &self,
        plan: &AttemptPlan,
        adapter: &dyn RuntimeAdapter,
    ) -> Option<ExecutionBinding> {
        let binding = self.binding(&plan.offer)?;
        let (selection, resolved) = self.integration(&plan.offer)?;
        (binding.account == plan.account
            && self.account_ready(binding.account, &selection.harness)
            && binding.mode == plan.pin.mode
            && selection.harness == plan.adapter
            && selection.channel == plan.channel
            && resolved.probe()? == plan.runtime_identity
            && adapter.probe()? == plan.runtime_identity)
            .then_some(binding)
    }

    fn revalidate(&self, plan: &AttemptPlan, adapter: &dyn RuntimeAdapter) -> Option<i64> {
        let binding = self.execution_binding(plan, adapter)?;
        self.project_current(plan, &binding)
            .then_some(binding.version)
    }
}

#[derive(Clone)]
struct Limits {
    profile: Arc<Semaphore>,
    receipts: Arc<Semaphore>,
    controls: Arc<Semaphore>,
    runtime: Arc<Semaphore>,
}

struct Execution {
    _profile: OwnedSemaphorePermit,
    _global: OwnedSemaphorePermit,
    _runtime: OwnedSemaphorePermit,
}

impl Limits {
    fn new() -> Self {
        Self {
            profile: Arc::new(Semaphore::new(PROFILE_EXECUTIONS)),
            receipts: Arc::new(Semaphore::new(OUTSTANDING)),
            controls: Arc::new(Semaphore::new(CONTROLS)),
            runtime: Arc::new(Semaphore::new(PROFILE_EXECUTIONS)),
        }
    }

    fn receipt(&self) -> Option<Permits> {
        Permits::try_take(&self.receipts, &GLOBAL_RECEIPTS)
    }

    fn control(&self) -> Option<Permits> {
        Permits::try_take(&self.controls, &GLOBAL_CONTROLS)
    }

    fn required_runtime_slots(limit: usize) -> u32 {
        // Reserve enough slots to check the limit atomically, then retain one.
        u32::try_from(PROFILE_EXECUTIONS + 1 - limit).expect("bounded runtime limit")
    }

    fn try_runtime(&self, limit: usize) -> Option<OwnedSemaphorePermit> {
        self.runtime
            .clone()
            .try_acquire_many_owned(Self::required_runtime_slots(limit))
            .ok()?
            .split(1)
    }

    async fn wait_execution(&self, limit: usize) -> Option<Execution> {
        let runtime = self
            .runtime
            .clone()
            .acquire_many_owned(Self::required_runtime_slots(limit))
            .await
            .ok()?
            .split(1)?;
        Some(Execution {
            _runtime: runtime,
            _profile: self.profile.clone().acquire_owned().await.ok()?,
            _global: GLOBAL_EXECUTIONS.clone().acquire_owned().await.ok()?,
        })
    }
}

struct Permits {
    _profile: OwnedSemaphorePermit,
    _global: OwnedSemaphorePermit,
}

impl Permits {
    fn try_take(local: &Arc<Semaphore>, global: &Arc<Semaphore>) -> Option<Self> {
        Some(Self {
            _profile: local.clone().try_acquire_owned().ok()?,
            _global: global.clone().try_acquire_owned().ok()?,
        })
    }
}

enum Reservation {
    New,
    Reserved(OwnedSemaphorePermit),
    WaitExpired,
}

struct Registration {
    plan: AttemptPlan,
    scope: Option<ThreadScope>,
    control: mpsc::Sender<Control>,
    live: watch::Receiver<Option<Live>>,
    executing: Arc<AtomicBool>,
    holds_lane: bool,
}

#[derive(Clone)]
struct Blocker {
    key: AttemptKey,
    control: mpsc::Sender<Control>,
}

struct Engine {
    context: Arc<Context>,
    limits: Limits,
    jobs: JoinSet<()>,
    task_ids: HashMap<tokio::task::Id, Uuid>,
    active: HashMap<Uuid, Registration>,
    reserved: JoinSet<(Offer, Reservation)>,
    waiting: HashSet<Uuid>,
}

pub(super) async fn run(
    context: Context,
    mut offers: mpsc::Receiver<Offer>,
    mut stop: watch::Receiver<bool>,
) {
    let mut engine = Engine::new(Arc::new(context));
    let mut settings = engine.context.settings.clone();
    let mut awaiting_inventory = !engine.context.inventory_ready();
    let mut tick = time::interval(RECOVERY_INTERVAL);
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = stop.changed() => break,
            Some(result) = engine.jobs.join_next_with_id(), if !engine.jobs.is_empty() => {
                let id = result.map_or_else(|error| error.id(), |(id, ())| id);
                if let Some(delivery) = engine.task_ids.remove(&id) { engine.active.remove(&delivery); }
            },
            Some(Ok((offer, reservation))) = engine.reserved.join_next(), if !engine.reserved.is_empty() => {
                engine.waiting.remove(&offer.envelope.delivery_id);
                engine.admit(offer, reservation);
            },
            _ = settings.wait_for(|settings| settings.inventory.observed().is_some()), if awaiting_inventory => {
                awaiting_inventory = false;
                engine.recover();
            },
            offer = offers.recv() => match offer {
                Some(offer) => engine.admit(offer, Reservation::New),
                None => break,
            },
            _ = tick.tick() => engine.recover(),
        }
    }
    // Jobs share the shutdown watch and verify native cleanup before releasing
    // their execution slots. Unfinished ledger work survives this Profile.
    engine.reserved.shutdown().await;
    while engine.jobs.join_next().await.is_some() {}
}

impl Engine {
    fn new(context: Arc<Context>) -> Self {
        Self {
            context,
            limits: Limits::new(),
            jobs: JoinSet::new(),
            task_ids: HashMap::new(),
            active: HashMap::new(),
            reserved: JoinSet::new(),
            waiting: HashSet::new(),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "serialize admission through durable receipt"
    )]
    fn admit(
        &mut self,
        Offer {
            envelope,
            epoch,
            reply,
        }: Offer,
        reservation: Reservation,
    ) {
        let key = attempt_key(&envelope);
        // A failed write cannot prove non-acceptance. Consult the exact durable
        // attempt before refusing, including on duplicates and while draining.
        let Ok(ledger) = self.context.state.ledger() else {
            return;
        };
        let send = |frame| {
            let _ = reply.try_send(Reply {
                frame,
                written: None,
            });
        };
        if let Some(receipt) = ledger.attempt(key) {
            if receipt.agent_id == envelope.target_agent_id {
                send(receipt_frame(key));
            }
            return;
        }
        let refusal = |reason, blocker| send(refuse(key, reason, blocker));
        if self.context.epoch(key.workspace_id) != Some(epoch) {
            return;
        }
        if self.active.contains_key(&key.delivery_id)
            || self.waiting.contains(&key.delivery_id)
            || ledger
                .recoverable()
                .any(|(prior, _)| prior.delivery_id == key.delivery_id)
        {
            return;
        }
        if self.context.is_draining() {
            return refusal(WakeupRefusalReason::Draining, None);
        }
        if ledger.at_unresolved_capacity() || matches!(reservation, Reservation::WaitExpired) {
            return refusal(WakeupRefusalReason::Capacity, None);
        }
        let expected = pinning::expected_binding(&envelope);
        if envelope.wire_version != WAKEUP_WIRE_VERSION
            || expected.is_some_and(|version| version < 0)
            || matches!(envelope.route, WakeupRoute::Managed)
            || envelope.claim_by <= OffsetDateTime::now_utc()
            || (envelope.channel_id.is_some() && envelope.thread_epoch.is_none())
        {
            return refusal(WakeupRefusalReason::Incompatible, None);
        }
        if !self.context.inventory_ready() {
            if self.waiting.len() >= WAITING_PER_PROFILE {
                return refusal(WakeupRefusalReason::Capacity, None);
            }
            let mut settings = self.context.settings.clone();
            self.reserve(
                Offer {
                    envelope,
                    epoch,
                    reply,
                },
                async move {
                    if settings
                        .wait_for(|settings| settings.inventory.observed().is_some())
                        .await
                        .is_ok()
                    {
                        Reservation::New
                    } else {
                        Reservation::WaitExpired
                    }
                },
            );
            return;
        }
        if let Some(expected) = expected
            && self
                .context
                .applied
                .borrow()
                .version
                .is_none_or(|version| version < expected)
        {
            if self.waiting.len() >= WAITING_PER_PROFILE {
                return refusal(WakeupRefusalReason::Capacity, None);
            }
            let ticket = Refresh::trigger(&self.context.refresh, Some(expected));
            let mut applied = self.context.applied.clone();
            self.reserve(
                Offer {
                    envelope,
                    epoch,
                    reply,
                },
                async move {
                    if applied
                        .wait_for(|value| {
                            value.ticket >= ticket
                                && value.version.is_some_and(|version| version >= expected)
                        })
                        .await
                        .is_ok()
                    {
                        Reservation::New
                    } else {
                        Reservation::WaitExpired
                    }
                },
            );
            return;
        }
        let Some(binding) = self.context.binding(&envelope) else {
            return refusal(WakeupRefusalReason::Capacity, None);
        };
        if binding.connecting
            || self
                .context
                .auto_connect_preparing(key.workspace_id, envelope.target_agent_id)
        {
            return refusal(WakeupRefusalReason::Capacity, None);
        }
        let ExecutionBinding {
            version,
            project,
            limit,
            mode,
            account,
            ..
        } = binding;
        let Some((selection, adapter)) = self.context.integration(&envelope) else {
            let reason = if self
                .context
                .binding(&envelope)
                .is_some_and(|binding| binding.version == version)
            {
                WakeupRefusalReason::Incompatible
            } else {
                WakeupRefusalReason::Capacity
            };
            return refusal(reason, None);
        };
        if !self.context.account_ready(account, &selection.harness) {
            return refusal(WakeupRefusalReason::Incompatible, None);
        }
        let Some(runtime_identity) = adapter.probe() else {
            return refusal(WakeupRefusalReason::Incompatible, None);
        };
        let Ok(client) = self
            .context
            .client(key.workspace_id, envelope.target_agent_id)
        else {
            return refusal(WakeupRefusalReason::Incompatible, None);
        };
        if mode == WorkspaceDirectoryMode::Isolated
            && !supports_isolated_runtime(&selection.harness, Some(&selection.channel))
        {
            return refusal(WakeupRefusalReason::Incompatible, None);
        }
        let project_pin = if expected.is_some() {
            let Some(project) = project else {
                return refusal(WakeupRefusalReason::Capacity, None);
            };
            match pinning::project(
                &project,
                &self
                    .context
                    .settings
                    .borrow()
                    .directories
                    .content
                    .directories,
                envelope.require_project_root == Some(true),
            ) {
                Ok(pin) => Some(pin),
                Err(root_id) => {
                    eprintln!(
                        "project_root_unavailable: project={} root={root_id}",
                        project.project_id
                    );
                    return refusal(WakeupRefusalReason::ProjectRootsUnavailable, None);
                }
            }
        } else {
            None
        };
        let Some(pin) = pinning::route(&self.context.state, &envelope, project_pin, mode) else {
            return refusal(WakeupRefusalReason::Incompatible, None);
        };
        if pin.is_multi_root() && adapter.multi_root_support() == MultiRootSupport::Unsupported {
            return refusal(WakeupRefusalReason::MultiRootUnsupported, None);
        }
        let Some(receipt) = self.limits.receipt() else {
            return refusal(WakeupRefusalReason::Capacity, None);
        };
        let plan = AttemptPlan {
            offer: *envelope,
            pin,
            applied_binding_version: version,
            adapter: selection.harness,
            channel: selection.channel,
            runtime_identity,
            account,
        };
        let (execution, control, blocker) = match self.capacity(&plan, &ledger, limit) {
            Ok(Capacity::Control(permit, blocker)) => (None, Some(permit), Some(blocker)),
            Ok(Capacity::Execution(local, runtime)) => {
                if let Reservation::Reserved(global) = reservation {
                    (
                        Some(Execution {
                            _profile: local,
                            _global: global,
                            _runtime: runtime,
                        }),
                        None,
                        None,
                    )
                } else {
                    drop((local, runtime));
                    if self.waiting.len() >= WAITING_PER_PROFILE {
                        return refusal(WakeupRefusalReason::Capacity, None);
                    }
                    self.reserve(
                        Offer {
                            envelope: Box::new(plan.offer),
                            epoch,
                            reply,
                        },
                        async {
                            GLOBAL_EXECUTIONS
                                .clone()
                                .acquire_owned()
                                .await
                                .map_or(Reservation::WaitExpired, Reservation::Reserved)
                        },
                    );
                    return;
                }
            }
            Err((reason, blocker)) => return refusal(reason, blocker),
        };
        let Some(observed) = self.receipt(key, &plan, &reply) else {
            return;
        };
        self.launch(
            key,
            plan,
            Some(adapter),
            client,
            receipt,
            execution,
            control,
            blocker,
            Some(observed),
        );
    }

    fn reserve(&mut self, offer: Offer, ready: impl Future<Output = Reservation> + Send + 'static) {
        self.waiting.insert(offer.envelope.delivery_id);
        self.reserved.spawn(async move {
            let remaining = Duration::try_from(offer.envelope.claim_by - OffsetDateTime::now_utc())
                .unwrap_or_default();
            let reservation = time::timeout(remaining.min(ADMISSION_WAIT), ready)
                .await
                .unwrap_or(Reservation::WaitExpired);
            (offer, reservation)
        });
    }

    fn receipt(
        &self,
        key: AttemptKey,
        plan: &AttemptPlan,
        reply: &mpsc::Sender<Reply>,
    ) -> Option<oneshot::Receiver<bool>> {
        let claim_by = plan
            .offer
            .claim_by
            .format(&::time::format_description::well_known::Rfc3339)
            .ok()?;
        let mut attempt = Attempt::receipt(plan.offer.target_agent_id, claim_by);
        attempt.plan = Some(plan.clone());
        let written = self.context.admit(|| {
            self.context
                .update_ledger(|ledger| ledger.record_receipt(key, attempt))
        });
        let Some(written) = written else {
            let _ = reply.try_send(Reply {
                frame: refuse(key, WakeupRefusalReason::Draining, None),
                written: None,
            });
            return None;
        };
        if written.is_err()
            && self.context.state.ledger().ok().and_then(|ledger| {
                ledger
                    .attempt(key)
                    .map(|attempt| attempt.plan.as_ref() == Some(plan))
            }) != Some(true)
        {
            return None;
        }
        let (written, observed) = oneshot::channel();
        reply
            .try_send(Reply {
                frame: receipt_frame(key),
                written: Some(written),
            })
            .ok()?;
        Some(observed)
    }

    fn capacity(
        &self,
        plan: &AttemptPlan,
        ledger: &DeliveryLedger,
        limit: usize,
    ) -> Result<Capacity, Refusal> {
        let scope = pinning::scope(&plan.offer);
        if let Some(scope) = scope
            && let Some((&delivery, running)) = self.active.iter().find(|(_, running)| {
                running.scope.is_some_and(|other| scope.same_lane(other))
                    && running.executing.load(Ordering::Acquire)
            })
        {
            let live = *running.live.borrow();
            let same_pin = running.plan.same_session_workspace(plan)
                && running.plan.adapter == plan.adapter
                && running.plan.channel == plan.channel
                && running.plan.runtime_identity == plan.runtime_identity
                && running.plan.account == plan.account;
            let eligible = same_pin
                && match scope.scope {
                    ScopeKey::Card { .. } => {
                        plan.offer.purpose == DeliveryPurpose::Attention
                            && running.plan.offer.purpose == DeliveryPurpose::Work
                    }
                    ScopeKey::Channel { .. } => {
                        running.scope == Some(scope) && live.is_some_and(|live| live.can_steer)
                    }
                };
            if eligible
                && live.is_some_and(|live| {
                    live.running && live.lease_until > OffsetDateTime::now_utc()
                })
                && !self.active.values().any(|registered| {
                    registered.holds_lane
                        && !registered.executing.load(Ordering::Acquire)
                        && registered.scope.is_some_and(|other| scope.same_lane(other))
                })
                && let Some(control) = self.limits.control()
            {
                return Ok(Capacity::Control(
                    control,
                    Blocker {
                        key: attempt_key(&running.plan.offer),
                        control: running.control.clone(),
                    },
                ));
            }
            if matches!(scope.scope, ScopeKey::Channel { .. })
                && let Some(live) = live.filter(|live| live.lease_until > OffsetDateTime::now_utc())
            {
                return Err((WakeupRefusalReason::Deferred, Some((delivery, live.claim))));
            }
            return Err((WakeupRefusalReason::Capacity, None));
        }
        if scope.is_some_and(|scope| {
            self.active
                .values()
                .any(|job| job.holds_lane && job.scope.is_some_and(|other| scope.same_lane(other)))
        }) {
            return Err((WakeupRefusalReason::Capacity, None));
        }
        if plan.offer.purpose == DeliveryPurpose::Attention
            && scope.is_some_and(|scope| {
                matches!(scope.scope, ScopeKey::Card { .. })
                    && ledger.recoverable().any(|(_, attempt)| {
                        attempt
                            .lease_until
                            .is_some_and(|until| until > OffsetDateTime::now_utc())
                            && attempt.plan.as_ref().is_some_and(|work| {
                                work.offer.purpose == DeliveryPurpose::Work
                                    && pinning::scope(&work.offer) == Some(scope)
                            })
                    })
            })
        {
            // An isolated invocation still owns its Card fence until Core
            // settles its outcome or the lease expires.
            return Err((WakeupRefusalReason::Capacity, None));
        }
        let runtime = self
            .limits
            .try_runtime(limit)
            .ok_or((WakeupRefusalReason::Capacity, None))?;
        let local = self
            .limits
            .profile
            .clone()
            .try_acquire_owned()
            .map_err(|_| (WakeupRefusalReason::Capacity, None))?;
        Ok(Capacity::Execution(local, runtime))
    }

    fn recover(&mut self) {
        let Ok(ledger) = self.context.state.ledger() else {
            return;
        };
        if ledger.needs_maintenance(OffsetDateTime::now_utc()) {
            let _ = self.context.update_ledger(|_| Ok(()));
        }
        let draining = self.context.is_draining();
        let warmed = self.context.inventory_ready();
        for (key, attempt) in ledger.recoverable() {
            if draining && !attempt.blocks_drain() {
                continue;
            }
            let pending = attempt.pending_outcome().is_some();
            if !warmed
                && !draining
                && attempt.plan.is_some()
                && !pending
                && attempt.evidence != Evidence::ClaimUnknown
            {
                continue;
            }
            if self
                .task_ids
                .values()
                .any(|delivery| *delivery == key.delivery_id)
                || self.context.epoch(key.workspace_id).is_none()
            {
                continue;
            }
            let Ok(client) = self.context.client(key.workspace_id, attempt.agent_id) else {
                continue;
            };
            let Some(receipt) = self.limits.receipt() else {
                break;
            };
            let Some(plan) = attempt.plan.clone() else {
                // Legacy receipts did not pin the actual cwd or runtime. They may
                // be reconciled or replayed to Core, but cannot launch new work.
                self.launch_legacy(key, client, receipt);
                continue;
            };
            if draining || !warmed || pending {
                self.launch(key, plan, None, client, receipt, None, None, None, None);
                continue;
            }
            let limit = self
                .context
                .binding(&plan.offer)
                .map_or(RUNTIME_EXECUTIONS, |binding| binding.limit);
            let adapter = self
                .context
                .integration(&plan.offer)
                .and_then(|(selection, adapter)| {
                    (selection.harness == plan.adapter
                        && selection.channel == plan.channel
                        && adapter.probe().as_deref() == Some(&plan.runtime_identity))
                    .then_some(adapter)
                });
            let capacity = if attempt.invocation_ref.is_some() {
                Some((None, None, None))
            } else {
                match self.capacity(&plan, &ledger, limit) {
                    Ok(Capacity::Control(control, blocker)) => {
                        Some((None, Some(control), Some(blocker)))
                    }
                    Ok(Capacity::Execution(local, runtime)) => GLOBAL_EXECUTIONS
                        .clone()
                        .try_acquire_owned()
                        .ok()
                        .map(|global| {
                            (
                                Some(Execution {
                                    _profile: local,
                                    _global: global,
                                    _runtime: runtime,
                                }),
                                None,
                                None,
                            )
                        }),
                    Err(_) => None,
                }
            };
            if let Some((execution, control, blocker)) = capacity {
                self.launch(
                    key, plan, adapter, client, receipt, execution, control, blocker, None,
                );
            }
        }
    }

    fn launch_legacy(&mut self, key: AttemptKey, client: AgentClient, receipt: Permits) {
        // Legacy recovery is rare. Hold the one task entry until it finishes, using
        // its actual key rather than generating a new outcome or input identity.
        if self.jobs.len() >= OUTSTANDING {
            return;
        }
        let context = self.context.clone();
        let task = self.jobs.spawn(async move {
            let _receipt = receipt;
            job::legacy(&context, key, &client).await;
        });
        self.task_ids.insert(task.id(), key.delivery_id);
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(
        &mut self,
        key: AttemptKey,
        plan: AttemptPlan,
        adapter: Option<Box<dyn RuntimeAdapter>>,
        client: AgentClient,
        receipt: Permits,
        execution: Option<Execution>,
        control: Option<Permits>,
        blocker: Option<Blocker>,
        receipt_written: Option<oneshot::Receiver<bool>>,
    ) {
        let (control_tx, controls) = mpsc::channel(1);
        let (live, live_rx) = watch::channel(None);
        let executing = Arc::new(AtomicBool::new(execution.is_some()));
        let holds_lane = execution.is_some() || control.is_some();
        self.active.insert(
            key.delivery_id,
            Registration {
                scope: pinning::scope(&plan.offer),
                executing: executing.clone(),
                holds_lane,
                plan: plan.clone(),
                control: control_tx,
                live: live_rx,
            },
        );
        let job = Job {
            key,
            plan,
            adapter,
            client,
            context: self.context.clone(),
            limits: self.limits.clone(),
            executing,
            live,
            controls,
            blocker,
            execution,
        };
        let task = self.jobs.spawn(async move {
            let (_receipt, _control_slot) = (receipt, control);
            let recover = receipt_written.is_none();
            if let Some(written) = receipt_written
                && !matches!(
                    time::timeout(RECEIPT_WRITE_WAIT, written).await,
                    Ok(Ok(true))
                )
            {
                return;
            }
            Box::pin(job.run(recover)).await;
        });
        self.task_ids.insert(task.id(), key.delivery_id);
    }
}

enum Capacity {
    Execution(OwnedSemaphorePermit, OwnedSemaphorePermit),
    Control(Permits, Blocker),
}
type Refusal = (WakeupRefusalReason, Option<(Uuid, Uuid)>);

fn attempt_key(offer: &WakeupOffer) -> AttemptKey {
    AttemptKey {
        workspace_id: offer.workspace_id,
        delivery_id: offer.delivery_id,
        attempt_generation: offer.attempt_generation,
    }
}

fn receipt_frame(key: AttemptKey) -> MachineWsFrame {
    MachineWsFrame::Receipt {
        delivery_id: key.delivery_id,
        attempt_generation: key.attempt_generation,
    }
}

fn refuse(
    key: AttemptKey,
    reason: WakeupRefusalReason,
    blocker: Option<(Uuid, Uuid)>,
) -> MachineWsFrame {
    MachineWsFrame::NotAccepted {
        delivery_id: key.delivery_id,
        attempt_generation: key.attempt_generation,
        reason,
        confirmed_incompatible: (reason == WakeupRefusalReason::Incompatible).then_some(true),
        blocker_delivery_id: blocker.map(|(delivery, _)| delivery),
        blocker_claim_generation: blocker.map(|(_, claim)| claim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saturated_runtime_preserves_control_capacity_and_queues_promotion() {
        let limits = Limits::new();
        let first = limits.try_runtime(2).unwrap();
        let second = limits.try_runtime(2).unwrap();
        assert!(limits.try_runtime(2).is_none());
        assert!(limits.control().is_some());
        assert!(limits.receipt().is_some());
        let promoted = limits.wait_execution(2);
        tokio::pin!(promoted);
        assert!(
            time::timeout(Duration::from_millis(10), &mut promoted)
                .await
                .is_err()
        );
        drop(second);
        let promoted = time::timeout(Duration::from_secs(1), promoted)
            .await
            .unwrap()
            .unwrap();
        assert!(limits.try_runtime(2).is_none());
        drop((promoted, first));
        assert!(limits.try_runtime(2).is_some());
    }
}

#[cfg(all(test, unix))]
mod startup_tests;
