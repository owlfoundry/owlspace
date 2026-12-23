//! Transactional Kanban workflow. HTTP adapters authenticate human callers and send
//! the returned Inbox hints after commit; Agents present a live credential here.

use std::{collections::BTreeSet, future::Future, pin::Pin};

use sqlx::{Acquire, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
    },
    dispatch::{Initiator, ObserverEffects},
    events::WorkspaceEventInput,
    jobs::JobRunner,
};

mod activity;
mod artifacts;
pub(crate) mod attachments;
mod attention;
mod boards;
mod cards;
mod comments;
mod dispatch;
pub use dispatch::DispatchReceipt;
pub(crate) use dispatch::{
    DeliveryEffects, claim_delivery_work, fail_delivery_work, refresh_delivery_work,
};
pub mod links;
pub(crate) mod organization;
pub(crate) mod views;
mod workflow;
pub(crate) use workflow::UNSATISFIED_PREREQUISITES;
pub(crate) use workflow::fence_direct_account_claims;

pub(crate) use artifacts::artifact_rows;
pub use artifacts::{Artifact, ArtifactChange, ArtifactTarget};
pub(crate) use attention::Idempotency;
pub use attention::{Follow, Notify, NotifyLimit, NotifyResult};
pub use boards::{
    AssignedAgentAttention, BoardChange, BoardFields, ColumnChange, ColumnFields, Retirement,
};
pub(crate) use cards::{
    ARCHIVE_THRESHOLD, ARCHIVE_WORKSPACE_JOIN, CARD_JOINS, LIVE_CARD, auto_archive_card,
    auto_archive_predicate, card_page, find_card, find_card_with_archived,
    resolve_discussion_cards,
};
pub use cards::{
    Assignment, Card, CardAction, CardChange, CardFields, CardOrganization, CardUpdate, NewCard,
    Priority, Selection,
};
pub use comments::{
    AgentMention, Comment, CommentAttachment, CommentAttachmentInfo, CommentContent, CommentCursor,
    CommentEdit, CommentLink, CommentLinks, CommentPage, CommentPreview, CommentTarget,
    CommentUpload,
};
pub(crate) use comments::{
    attachment_rows, comment_card_bytes, comment_detail, comment_link_rows, comment_links,
    comment_page_limit, comment_rows, comment_upload_prefix, file_error as comment_file_error,
};
pub use organization::{
    DefinitionChange, DefinitionMutation, Label, LabelFields, Milestone, MilestoneFields,
    MilestoneStatus, MutationReceipt,
};

#[derive(Debug, thiserror::Error)]
pub enum KanbanError {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Credential(#[from] AuthError),
    #[error("Kanban resource not found")]
    NotFound,
    #[error("stale revision (current: {current})")]
    Revision { current: i64 },
    #[error("revision conflict (current: {current})")]
    DetailRevision { current: i64 },
    #[error("auto-archive policy has changed")]
    PolicyConflict { current: Option<i32> },
    #[error("saved view default has changed")]
    ViewDefaultConflict { current: Option<Uuid> },
    #[error("label name already exists")]
    LabelNameTaken,
    #[error("stale or mismatched work fence")]
    RunFence,
    #[error("stale or mismatched blocking gate")]
    GateFence,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("Agent notify burst limit exceeded")]
    NotifyBurstLimit,
    #[error(transparent)]
    File(#[from] crate::files::FileError),
    #[error("Kanban database operation failed")]
    Database(#[from] sqlx::Error),
}

impl From<crate::idempotency::Error> for KanbanError {
    fn from(error: crate::idempotency::Error) -> Self {
        match error {
            crate::idempotency::Error::Authority(error) => error.into(),
            crate::idempotency::Error::Database(error) => error.into(),
            crate::idempotency::Error::Invalid(reason) => Self::Invalid(reason),
        }
    }
}

type Result<T> = std::result::Result<T, KanbanError>;

pub use crate::auth::Caller;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Category {
    Backlog,
    Ready,
    Active,
    Review,
    Blocked,
    Done,
    Cancelled,
}

impl Category {
    const fn terminal(self) -> bool {
        matches!(self, Self::Done | Self::Cancelled)
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Ready => "ready",
            Self::Active => "active",
            Self::Review => "review",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }
}

macro_rules! dto_enum {
    ($wire:ident, $domain:ident: $($variant:ident),+ $(,)?) => {
        impl From<owlspace_types::kanban::$wire> for $domain {
            fn from(value: owlspace_types::kanban::$wire) -> Self {
                match value { $(owlspace_types::kanban::$wire::$variant => Self::$variant),+ }
            }
        }
        impl From<$domain> for owlspace_types::kanban::$wire {
            fn from(value: $domain) -> Self {
                match value { $($domain::$variant => Self::$variant),+ }
            }
        }
    };
}

dto_enum!(ColumnCategory, Category: Backlog, Ready, Active, Review, Blocked, Done, Cancelled);
dto_enum!(Priority, Priority: None, Low, Medium, High, Urgent);
dto_enum!(MilestoneStatus, MilestoneStatus: Planned, Active, Completed, Cancelled);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Revision {
    pub id: Uuid,
    pub expected: i64,
}

impl Revision {
    fn check(self, current: i64) -> Result<()> {
        if self.expected != current {
            return Err(KanbanError::Revision { current });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Location {
    pub board: Revision,
    pub column: Revision,
}

pub enum Command {
    CreateBoard(BoardFields),
    Board(BoardChange),
    Column(ColumnChange),
    CreateCard(NewCard),
    Card(CardChange),
}

#[derive(Debug)]
pub struct Committed {
    pub id: Uuid,
    pub revision: i64,
    pub card: Option<Card>,
    pub(crate) effective_loop_guard: Option<crate::dispatch::EffectiveGuard>,
    pub card_number: Option<i64>,
    pub run_fence: Option<Uuid>,
    pub gate_id: Option<Uuid>,
    pub source_id: Uuid,
    pub hint_recipients: BTreeSet<Uuid>,
    pub next_wake_at: Option<time::OffsetDateTime>,
    scope: WorkspaceScope,
}

impl Committed {
    /// Best-effort wake hints are emitted only after the workflow has committed.
    pub async fn hint(&self, jobs: &JobRunner) {
        for recipient in &self.hint_recipients {
            crate::inbox::hint(jobs, self.scope, *recipient).await;
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Eligibility {
    pub card_id: Uuid,
    pub generation: i64,
    pub execution_agent_id: Option<Uuid>,
    pub event_id: Uuid,
}

/// Source events and ready-eligibility changes available to an in-transaction observer.
pub struct WorkflowChanges<'a> {
    pub scope: WorkspaceScope,
    pub source_id: Uuid,
    pub events: &'a [WorkspaceEventInput],
    pub eligible: &'a [Eligibility],
    pub agent_mentions: &'a [AgentMention],
    pub actor: Initiator,
    pub authorizer: crate::authority::Authorizer,
    pub direct_card: Option<Uuid>,
    /// Latest source object and event ID for substantive feedback.
    pub substantive_input: Option<(Uuid, Uuid)>,
    pub card_route_changed: bool,
}

/// Optional in-transaction owner of future dispatch effects. Implementations must
/// not perform network I/O or write Inbox/replay rows ahead of the workflow.
pub trait WorkflowObserver: Send + Sync {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<ObserverEffects>> + Send + 'a>>;
}

#[derive(Debug)]
pub struct CardDetail {
    pub card: Card,
    pub linked_discussions: Vec<crate::channels::LinkedDiscussion>,
    pub source_channel_message: Option<(Uuid, Uuid)>,
}

pub struct Kanban<'a> {
    auth: &'a AuthService,
    observer: Option<&'a dyn WorkflowObserver>,
    dispatch: &'a crate::dispatch::DispatchObserver,
}

impl<'a> Kanban<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self {
            auth,
            observer: Some(&crate::dispatch::PRODUCTION),
            dispatch: &crate::dispatch::PRODUCTION,
        }
    }

    #[must_use]
    pub const fn with_observer(mut self, observer: &'a dyn WorkflowObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Inject a dispatch policy for both automatic and explicit Card admission.
    #[must_use]
    pub const fn with_dispatch(mut self, observer: &'a crate::dispatch::DispatchObserver) -> Self {
        self.dispatch = observer;
        self.observer = Some(observer);
        self
    }

    /// Read a Card and its currently visible Channel discussions in one snapshot.
    ///
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn get_card(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        reference: links::CardReference,
    ) -> Result<CardDetail> {
        let mut tx = if let Caller::Managed(managed) = caller {
            managed.begin_read(self.auth, scope).await?
        } else {
            self.auth.begin_read().await?
        };
        let reader = self.discussion_reader(&mut tx, scope, caller).await?;
        let card = find_card(&mut tx, scope, reference).await?;
        let linked_discussions =
            crate::channels::links::discussions(&mut tx, scope, card.id, reader).await?;
        let source_channel_message = linked_discussions
            .iter()
            .find(|d| d.created_from_message)
            .map(|d| (d.channel_id, d.message_id));
        tx.commit().await?;
        Ok(CardDetail {
            card,
            linked_discussions,
            source_channel_message,
        })
    }

    pub(crate) async fn discussion_reader(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<crate::channels::Reader> {
        use crate::channels::{ChannelError, Channels};
        Channels::new(self.auth)
            .resolve(tx, scope, caller, WorkspaceAction::Read)
            .await
            .map_err(|error| match error {
                ChannelError::Authority(error) => error.into(),
                ChannelError::Credential(error) => error.into(),
                ChannelError::Database(error) => error.into(),
                _ => KanbanError::NotFound,
            })
    }

    /// Apply one revision-fenced workflow operation and commit its durable projections.
    ///
    /// # Errors
    /// Rolls back on denied or stale authority, conflicting revisions or fences,
    /// invalid transitions, or storage failures.
    pub async fn apply(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        command: Command,
    ) -> Result<Committed> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let targets = match &command {
            Command::Card(change) => Some(DispatchAccounts::for_change(change)),
            _ => None,
        };
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, targets.as_ref())
            .await?;
        let card_read = matches!(command, Command::CreateCard(_) | Command::Card(_))
            && self.can_read(&mut tx, scope, caller).await?;
        if let Command::CreateCard(new) = &command {
            match (new.source_channel_id, new.source_message_id) {
                (None, None) => (),
                (Some(channel), Some(message)) => {
                    let reader = self.discussion_reader(&mut tx, scope, caller).await?;
                    if !crate::channels::links::readable_source(
                        &mut tx, scope, channel, message, reader,
                    )
                    .await?
                    {
                        return Err(KanbanError::NotFound);
                    }
                }
                _ => {
                    return Err(KanbanError::Invalid(
                        "source Channel and message must be supplied together",
                    ));
                }
            }
        }
        let board_policy = matches!(command, Command::Board(_));
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        let (id, revision, card, run_fence, gate_id) = match command {
            Command::CreateBoard(fields) => {
                let (id, revision) = op.create_board(fields).await?;
                (id, revision, None, None, None)
            }
            Command::Board(change) => {
                let (id, revision) = op.change_board(change).await?;
                (id, revision, None, None, None)
            }
            Command::Column(change) => {
                let (id, revision) = op.change_column(change).await?;
                (id, revision, None, None, None)
            }
            Command::CreateCard(fields) => {
                let card = op.create_card(fields).await?;
                (card.id, card.revision, Some(card), None, None)
            }
            Command::Card(change) => {
                let (card, run_fence, gate_id) = op.change_card(change).await?;
                (card.id, card.revision, Some(card), run_fence, gate_id)
            }
        };
        op.direct_card = card.as_ref().map(|card| card.id);
        op.authorize_eligibility(caller).await?;
        let source_id = op.source;
        let (hint_recipients, replay) = op.flush(self.observer).await?;
        let next_wake_at = replay.next_wake_at;
        let effective_loop_guard = if board_policy {
            Some(crate::dispatch::effective_guard(&mut tx, scope, Some(id), None).await?)
        } else {
            None
        };
        if let Caller::Managed(managed) = caller {
            managed
                .authorize_in(&mut tx, scope, WorkspaceAction::Write)
                .await?;
        }
        tx.commit().await?;
        replay.committed(scope);
        Ok(Committed {
            id,
            revision,
            card_number: card.as_ref().map(|card| card.card_number),
            card: card.filter(|_| card_read),
            effective_loop_guard,
            run_fence,
            gate_id,
            source_id,
            hint_recipients,
            next_wake_at,
            scope,
        })
    }

    async fn authorize_mutation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        targets: Option<&DispatchAccounts>,
    ) -> Result<Actor> {
        self.authorize_write(tx, scope, caller, targets, true).await
    }

    async fn authorize_write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        targets: Option<&DispatchAccounts>,
        check_org_write: bool,
    ) -> Result<Actor> {
        self.authorize_locked(
            tx,
            scope,
            caller,
            WorkspaceAction::Write,
            targets,
            check_org_write.into(),
        )
        .await
    }

    async fn authorize_locked(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
        targets: Option<&DispatchAccounts>,
        org_write: crate::authority::OrganizationWrite,
    ) -> Result<Actor> {
        let owners = match caller {
            Caller::Managed(managed) => managed.account_locks(tx, scope).await?,
            Caller::Human(human) => vec![human.account_id],
            Caller::Session(session) => vec![session.account_id()],
            Caller::Delegated(bearer, surface) => vec![
                self.auth
                    .delegated_identity(tx, bearer, surface, scope, action)
                    .await?
                    .account_id,
            ],
            Caller::Agent(bearer) => vec![
                self.auth
                    .agent_identity(tx, bearer, scope, action)
                    .await?
                    .owner_account_id,
            ],
        };
        let admission = loop {
            let mut locks = tx.begin().await?;
            let mut accounts = match targets {
                Some(targets) => targets.owners(&mut locks, scope).await?,
                None => Vec::new(),
            };
            accounts.extend(&owners);
            lock_accounts(&mut locks, &accounts).await?;
            if org_write == crate::authority::OrganizationWrite::Active
                && !matches!(caller, Caller::Managed(_))
            {
                self.resolve_actor(&mut locks, scope, caller, action)
                    .await?;
            }
            let admission = org_write
                .lock(self.auth.authority(), &mut locks, scope.organization_id)
                .await;
            lock_workspace(&mut locks, scope).await?;
            // Retry the lock phase if another Workspace writer changed the selected
            // target or the downstream set since preflight. A savepoint rollback
            // releases the account and Workspace locks acquired on this attempt.
            if let Some(targets) = targets
                && targets
                    .owners(&mut locks, scope)
                    .await?
                    .iter()
                    .any(|id| !accounts.contains(id))
            {
                locks.rollback().await?;
                continue;
            }
            locks.commit().await?;
            break admission;
        };
        let actor = self.resolve_actor(tx, scope, caller, action).await?;
        admission?;
        Ok(actor)
    }

    async fn can_read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<bool> {
        match self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await
        {
            Ok(_) => Ok(true),
            Err(
                KanbanError::Authority(AuthorityError::Denied)
                | KanbanError::Credential(AuthError::Authority(AuthorityError::Denied)),
            ) => Ok(false),
            Err(err) => Err(err),
        }
    }

    async fn resolve_actor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
    ) -> Result<Actor> {
        Ok(match caller {
            Caller::Managed(managed) => {
                let access = managed.authorize_in(tx, scope, action).await?;
                Actor {
                    kind: ActorKind::Agent,
                    account: None,
                    principal: Some(access.agent),
                    human: None,
                    managed_access: Some(access),
                }
            }
            Caller::Human(human) => self.authorize_human(tx, scope, human, action).await?,
            Caller::Session(session) => {
                let human = self.auth.recheck_caller(tx, session).await?;
                self.authorize_human(tx, scope, human, action).await?
            }
            Caller::Delegated(bearer, surface) => {
                let human = self
                    .auth
                    .delegated_identity(tx, bearer, surface, scope, action)
                    .await?;
                Actor::from_human(human)
            }
            Caller::Agent(bearer) => {
                let agent = self.auth.agent_identity(tx, bearer, scope, action).await?;
                Actor {
                    kind: ActorKind::Agent,
                    account: None,
                    principal: Some(agent.principal_id),
                    human: None,
                    managed_access: None,
                }
            }
        })
    }

    async fn authorize_human(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        human: HumanCaller,
        action: WorkspaceAction,
    ) -> Result<Actor> {
        let human = self
            .auth
            .authority()
            .authorizer()
            .workspace(tx, human, scope, action)
            .await?;
        Ok(Actor::from_human(human))
    }

    fn operation<'op, 'tx>(
        &self,
        tx: &'op mut Transaction<'tx, Postgres>,
        scope: WorkspaceScope,
        actor: Actor,
    ) -> Operation<'op, 'tx> {
        Operation::new(tx, scope, actor, self.auth.authority().authorizer())
    }
}

impl<'op, 'tx> Operation<'op, 'tx> {
    fn with_replay_ttl(mut self, ttl: time::Duration) -> Self {
        self.replay_ttl = ttl;
        self
    }

    fn new(
        tx: &'op mut Transaction<'tx, Postgres>,
        scope: WorkspaceScope,
        actor: Actor,
        authz: crate::authority::Authorizer,
    ) -> Self {
        Self {
            tx,
            scope,
            actor,
            authz,
            source: Uuid::new_v4(),
            events: Vec::new(),
            replay_ttl: crate::events::DEFAULT_REPLAY_TTL,
            cross_board: false,
            notices: Vec::new(),
            resolved: Vec::new(),
            eligible: Vec::new(),
            agent_mentions: Vec::new(),
            relabeled_cards: Vec::new(),
            direct_card: None,
            substantive_input: None,
            card_route_changed: false,
        }
    }
}

#[derive(Clone, Copy)]
enum ActorKind {
    Member,
    Agent,
    System,
}

#[derive(Clone, Copy)]
struct Actor {
    kind: ActorKind,
    account: Option<Uuid>,
    principal: Option<Uuid>,
    human: Option<Uuid>,
    managed_access: Option<crate::dispatch::ToolAccess>,
}

impl Actor {
    const SYSTEM: Self = Self {
        kind: ActorKind::System,
        account: None,
        principal: None,
        human: None,
        managed_access: None,
    };

    const fn from_human(human: crate::authority::AuthorizedHuman) -> Self {
        Self {
            kind: ActorKind::Member,
            account: if human.principal_id.is_none() {
                Some(human.account_id)
            } else {
                None
            },
            principal: human.principal_id,
            human: Some(human.account_id),
            managed_access: None,
        }
    }

    const fn kind(self) -> &'static str {
        match self.kind {
            ActorKind::Member => "member",
            ActorKind::Agent => "agent",
            ActorKind::System => "system",
        }
    }

    const fn initiator(self) -> Initiator {
        match (self.human, self.principal, self.kind) {
            (Some(account), principal, ActorKind::Member) => {
                Initiator::Human { account, principal }
            }
            (_, Some(id), ActorKind::Agent) => match self.managed_access {
                Some(access) => Initiator::Managed {
                    agent: id,
                    authorizer: access.authorizer,
                },
                None => Initiator::Agent(id),
            },
            _ => Initiator::System,
        }
    }

    fn agent(self) -> Option<Uuid> {
        self.principal
            .filter(|_| matches!(self.kind, ActorKind::Agent))
    }
}

struct Operation<'a, 'tx> {
    tx: &'a mut Transaction<'tx, Postgres>,
    scope: WorkspaceScope,
    actor: Actor,
    authz: crate::authority::Authorizer,
    source: Uuid,
    events: Vec<WorkspaceEventInput>,
    replay_ttl: time::Duration,
    cross_board: bool,
    notices: Vec<crate::inbox::NotificationInput>,
    resolved: Vec<Uuid>,
    eligible: Vec<Eligibility>,
    agent_mentions: Vec<AgentMention>,
    relabeled_cards: Vec<cards::RelabeledCard>,
    direct_card: Option<Uuid>,
    substantive_input: Option<(Uuid, Uuid)>,
    card_route_changed: bool,
}

// The supplied destination is only a hint for lock planning. The command still checks
// Card, Board and Column revisions under the Workspace fence before applying the move.
macro_rules! terminal_crossing {
    ($board:literal, $column:literal) => {
        concat!("EXISTS (SELECT 1 FROM columns source JOIN columns target
            ON (target.organization_id,target.workspace_id,target.board_id,target.id)=
               (c.organization_id,c.workspace_id,", $board, ",", $column, ")
            WHERE (source.organization_id,source.workspace_id,source.board_id,source.id)=
               (c.organization_id,c.workspace_id,c.board_id,c.column_id)
              AND (source.category IN ('done','cancelled')) <> (target.category IN ('done','cancelled')))")
    };
}
use terminal_crossing;

struct DispatchAccounts {
    card: links::CardReference,
    agents: Vec<Uuid>,
    downstream: bool,
    move_to: Option<Location>,
}

impl DispatchAccounts {
    fn direct(card: links::CardReference, agents: impl IntoIterator<Item = Uuid>) -> Self {
        Self {
            card,
            agents: agents.into_iter().collect(),
            downstream: false,
            move_to: None,
        }
    }

    fn for_change(change: &CardChange) -> Self {
        let mut result = Self::direct(links::CardReference::Id(change.card.id), []);
        match &change.action {
            CardAction::Claim { agent_id } => result.agents.extend(*agent_id),
            CardAction::Assign(assignment) => {
                result.agents.extend(&assignment.add);
                if let Selection::Select(agent) = assignment.execution {
                    result.agents.push(agent);
                }
            }
            CardAction::ReplaceAssignees {
                principal_ids,
                execution,
            } => {
                result.agents.extend(principal_ids);
                if let Selection::Select(agent) = execution {
                    result.agents.push(*agent);
                }
            }
            CardAction::Move { to, .. } => result.move_to = Some(*to),
            CardAction::Reopen => result.downstream = true,
            CardAction::ResolveGate { destination, .. } => {
                result.downstream = destination.terminal();
            }
            _ => (),
        }
        result
    }

    async fn owners(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> std::result::Result<Vec<Uuid>, sqlx::Error> {
        let (id, number) = self.card.lookup();
        sqlx::query_scalar(concat!("WITH direct AS (SELECT c.id, ($6 OR (", terminal_crossing!("$7", "$8"), ")) AS downstream
              FROM cards c WHERE (organization_id,workspace_id)=($1,$2) AND (id=$3 OR card_number=$4)),
            affected AS (SELECT id FROM direct UNION ALL SELECT d.card_id FROM card_dependencies d JOIN direct p ON p.id=d.prerequisite_id
              WHERE (d.organization_id,d.workspace_id)=($1,$2) AND p.downstream),
            selected AS (SELECT c.execution_agent_id AS target, c.execution_authorizer_account_id AS account,
              c.execution_authorizer_principal_id AS principal FROM cards c JOIN affected a ON a.id=c.id
              WHERE (c.organization_id,c.workspace_id)=($1,$2))
            SELECT a.owner_account_id FROM agents a WHERE (a.organization_id,a.workspace_id)=($1,$2)
              AND a.owner_account_id IS NOT NULL
              AND (a.id=ANY($5) OR a.id IN (SELECT target FROM selected) OR a.id IN (SELECT principal FROM selected))
            UNION SELECT account FROM selected WHERE account IS NOT NULL
            UNION SELECT m.account_id FROM selected s JOIN principals p ON (p.organization_id,p.workspace_id,p.id)=($1,$2,s.principal)
              JOIN members m ON (m.organization_id,m.workspace_id,m.id)=($1,$2,p.member_id)"))
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(number).bind(&self.agents).bind(self.downstream)
            .bind(self.move_to.map(|to| to.board.id)).bind(self.move_to.map(|to| to.column.id)).fetch_all(db).await
    }
}
