//! Transactional Kanban workflow. HTTP adapters authenticate human callers and send
//! the returned Inbox hints after commit; Agents present a live credential here.

use std::{collections::BTreeSet, future::Future, pin::Pin};

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, PatRequestSurface, VerifiedSession},
    authority::{
        AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
    },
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
pub mod links;
pub(crate) mod organization;
pub(crate) mod views;
mod workflow;

pub(crate) use artifacts::artifact_rows;
pub use artifacts::{Artifact, ArtifactChange, ArtifactTarget};
pub(crate) use attention::Idempotency;
pub use attention::{Follow, Notify, NotifyLimit, NotifyResult};
pub use boards::{
    AssignedAgentAttention, BoardChange, BoardFields, ColumnChange, ColumnFields, Retirement,
};
pub(crate) use cards::{
    ARCHIVE_WORKSPACE_JOIN, CARD_JOINS, LIVE_CARD, auto_archive_card, auto_archive_predicate,
    find_card, find_card_with_archived, resolve_discussion_cards,
};
pub use cards::{
    Assignment, Card, CardAction, CardChange, CardFields, CardOrganization, CardUpdate, NewCard,
    Priority, Selection,
};
pub use comments::{
    AgentMention, Comment, CommentAttachment, CommentAttachmentInfo, CommentContent, CommentEdit,
    CommentLink, CommentLinks, CommentTarget, CommentUpload,
};
pub(crate) use comments::{
    attachment_rows, comment_link_rows, comment_rows, comment_upload_prefix,
    file_error as comment_file_error,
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

type Result<T> = std::result::Result<T, KanbanError>;

#[derive(Clone, Copy)]
pub enum Caller<'a> {
    Human(HumanCaller),
    Agent(&'a str),
    Session(&'a VerifiedSession),
    Pat(&'a str),
}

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
    pub card_number: Option<i64>,
    pub run_fence: Option<Uuid>,
    pub gate_id: Option<Uuid>,
    pub source_id: Uuid,
    pub hint_recipients: BTreeSet<Uuid>,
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
}

/// Optional in-transaction owner of future dispatch effects. Implementations must
/// not perform network I/O or write Inbox/replay rows ahead of the workflow.
pub trait WorkflowObserver: Send + Sync {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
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
}

impl<'a> Kanban<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self {
            auth,
            observer: None,
        }
    }

    #[must_use]
    pub const fn with_observer(mut self, observer: &'a dyn WorkflowObserver) -> Self {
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
        let mut tx = self.auth.begin_read().await?;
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
        use crate::channels::{Caller as ChannelCaller, ChannelError, Channels};
        let caller = match caller {
            Caller::Human(human) => ChannelCaller::Human(human),
            Caller::Session(session) => ChannelCaller::Session(session),
            Caller::Pat(bearer) => ChannelCaller::Pat(bearer, PatRequestSurface::Machine),
            Caller::Agent(bearer) => ChannelCaller::Agent(bearer),
        };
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
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, Some(&command))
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
        let mut op = self.operation(&mut tx, scope, actor);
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
        let source_id = op.source;
        let hint_recipients = op.flush(self.observer).await?;
        tx.commit().await?;
        Ok(Committed {
            id,
            revision,
            card_number: card.as_ref().map(|card| card.card_number),
            card: card.filter(|_| card_read),
            run_fence,
            gate_id,
            source_id,
            hint_recipients,
            scope,
        })
    }

    async fn authorize_mutation(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        command: Option<&Command>,
    ) -> Result<Actor> {
        self.authorize_write(tx, scope, caller, command, true).await
    }

    async fn authorize_write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        command: Option<&Command>,
        check_org_write: bool,
    ) -> Result<Actor> {
        self.authorize_locked(
            tx,
            scope,
            caller,
            WorkspaceAction::Write,
            command,
            check_org_write,
        )
        .await
    }

    async fn authorize_locked(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
        command: Option<&Command>,
        check_org_write: bool,
    ) -> Result<Actor> {
        let owner = match caller {
            Caller::Human(human) => human.account_id,
            Caller::Session(session) => session.account_id(),
            Caller::Pat(bearer) => {
                self.auth
                    .file_pat_identity(tx, bearer, PatRequestSurface::Machine, scope, action)
                    .await?
                    .account_id
            }
            Caller::Agent(bearer) => {
                self.auth
                    .agent_identity(tx, bearer, scope, action)
                    .await?
                    .owner_account_id
            }
        };
        let mut accounts = vec![owner];
        // Target ownership is immutable. Discover it only to sort account locks;
        // report a missing target after the human's Workspace authorization.
        let missing_claimant = if let (
            Caller::Human(_) | Caller::Session(_) | Caller::Pat(_),
            Some(Command::Card(CardChange {
                action: CardAction::Claim { agent_id: Some(id) },
                ..
            })),
        ) = (caller, command)
        {
            let target_owner: Option<Uuid> = sqlx::query_scalar(
                "SELECT owner_account_id FROM agents WHERE (organization_id, workspace_id, id) = ($1,$2,$3)",
            ).bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_optional(&mut **tx).await?;
            accounts.extend(target_owner);
            target_owner.is_none()
        } else {
            false
        };
        lock_accounts(tx, &accounts).await?;
        let admission = if check_org_write {
            self.resolve_actor(tx, scope, caller, action).await?;
            self.auth
                .authority()
                .check_write_access(tx, scope.organization_id)
                .await
        } else {
            Ok(())
        };
        lock_workspace(tx, scope).await?;
        let actor = self.resolve_actor(tx, scope, caller, action).await?;
        admission?;
        if missing_claimant {
            return Err(KanbanError::NotFound);
        }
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
            Caller::Human(human) => self.authorize_human(tx, scope, human, action).await?,
            Caller::Session(session) => {
                let human = self.auth.recheck_caller(tx, session, None).await?;
                self.authorize_human(tx, scope, human, action).await?
            }
            Caller::Pat(bearer) => {
                let human = self
                    .auth
                    .file_pat_identity(tx, bearer, PatRequestSurface::Machine, scope, action)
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
            notices: Vec::new(),
            resolved: Vec::new(),
            eligible: Vec::new(),
            agent_mentions: Vec::new(),
            relabeled_cards: Vec::new(),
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
}

impl Actor {
    const SYSTEM: Self = Self {
        kind: ActorKind::System,
        account: None,
        principal: None,
        human: None,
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
        }
    }

    const fn kind(self) -> &'static str {
        match self.kind {
            ActorKind::Member => "member",
            ActorKind::Agent => "agent",
            ActorKind::System => "system",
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
    notices: Vec<crate::inbox::NotificationInput>,
    resolved: Vec<Uuid>,
    eligible: Vec<Eligibility>,
    agent_mentions: Vec<AgentMention>,
    relabeled_cards: Vec<cards::RelabeledCard>,
}
