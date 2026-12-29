//! Transactional Channel and Agent DM services. Channel history is separate from replay.

use std::{future::Future, pin::Pin};

use sqlx::{
    PgConnection, Postgres, Transaction, Type,
    postgres::{PgHasArrayType, PgTypeInfo},
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
    },
    dispatch::ObserverEffects,
    jobs::JobRunner,
    kanban::comment_file_error,
};

mod access;
mod attachments;
pub(crate) mod links;
pub(crate) mod management;
mod posting;
mod rate_limit;
pub use rate_limit::ViewerPostingRateLimit;
mod timeline;
pub(crate) use posting::PostingReader;
mod visibility;

pub use attachments::{MessageEdit, MessageTarget, MessageUpload};
pub use links::{LinkLocation, LinkSource, LinkedCard, LinkedDiscussion};

pub(crate) use management::tag_key;
pub(crate) use visibility::{Reader, read_sql, visible_humans};

#[derive(Debug, thiserror::Error)]
pub enum ChannelError {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Credential(#[from] AuthError),
    #[error("Channel resource not found")]
    NotFound,
    #[error("stale revision (current: {current})")]
    Revision { current: i64 },
    #[error("revision conflict (current: {current})")]
    DetailRevision { current: i64 },
    #[error("stale thread epoch (current: {current})")]
    ThreadEpoch { current: i64 },
    #[error("{0}")]
    Invalid(&'static str),
    #[error(transparent)]
    File(#[from] crate::files::FileError),
    #[error("Channel database operation failed")]
    Database(#[from] sqlx::Error),
}

type Result<T> = std::result::Result<T, ChannelError>;

pub use crate::auth::Caller;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Kind {
    Public,
    Private,
    Dm,
    HumanDm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum CreationPolicy {
    MembersAndAdmins,
    AdminsOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type, Default)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum PostingPolicy {
    #[default]
    AllMembers,
    WritersOnly,
    ManagersOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Role {
    Manager,
    Member,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Participant {
    Human(Uuid),
    Agent(Uuid),
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Channel {
    pub id: Uuid,
    pub kind: Kind,
    pub name: Option<String>,
    pub topic: String,
    pub tags: Vec<String>,
    pub instructions: String,
    pub project_id: Option<Uuid>,
    pub is_default: bool,
    pub default_response_agent_id: Option<Uuid>,
    pub default_response_revision: Option<i64>,
    pub posting_policy: Option<PostingPolicy>,
    pub thread_epoch: i64,
    pub revision: i64,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
    pub dm_user_account_id: Option<Uuid>,
    pub dm_agent_id: Option<Uuid>,
    #[sqlx(default)]
    pub dm_agent_name: Option<String>,
    #[sqlx(default)]
    pub dm_agent_removed: Option<bool>,
    pub human_low_account_id: Option<Uuid>,
    pub human_high_account_id: Option<Uuid>,
    pub archived_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, sqlx::FromRow)]
#[allow(clippy::struct_excessive_bools)] // Independent flags from the authorized read projection.
pub struct ChannelSummary {
    #[sqlx(flatten)]
    pub channel: Channel,
    pub has_unread: bool,
    pub has_unread_mention: bool,
    pub dm_hidden: bool,
    pub last_message_seq: i64,
    pub has_management_role: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Encode, sqlx::Decode)]
#[sqlx(rename_all = "snake_case")]
pub enum EntryKind {
    Message,
    ContextDivider,
}

impl Type<Postgres> for EntryKind {
    fn type_info() -> PgTypeInfo {
        // Use the built-in OID rather than resolving `text` through the catalog on each new connection.
        <str as Type<Postgres>>::type_info()
    }
}

impl PgHasArrayType for EntryKind {
    fn array_type_info() -> PgTypeInfo {
        <&str as PgHasArrayType>::array_type_info()
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Message {
    pub reply_to_message_id: Option<Uuid>,
    pub default_response_revision: Option<i64>,
    pub id: Uuid,
    pub channel_id: Uuid,
    pub seq: i64,
    pub entry_kind: EntryKind,
    pub thread_epoch: i64,
    pub author_account_id: Option<Uuid>,
    pub author_principal_id: Option<Uuid>,
    pub body: String,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    pub edited_by_account_id: Option<Uuid>,
    pub edited_by_principal_id: Option<Uuid>,
    pub revision: i64,
    pub deleted_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
    #[sqlx(skip)]
    pub linked_cards: Vec<LinkedCard>,
    #[sqlx(skip)]
    pub link_locations: Vec<LinkLocation>,
}

pub(crate) type ProjectedMessage = (Message, owlspace_types::discussion::BodyProjection, bool);

/// Selects the newest page or an exclusive sequence boundary.
#[derive(Debug, Clone, Copy)]
pub enum HistoryWindow {
    Latest,
    Before(i64),
    After(i64),
    FromMessage(Uuid),
}

impl HistoryWindow {
    pub(crate) const fn backwards(self) -> bool {
        !matches!(self, Self::After(_))
    }
}

pub(crate) struct HistorySlice {
    pub channel: Channel,
    pub messages: Vec<ProjectedMessage>,
    pub window: HistoryWindow,
    pub continuation: bool,
    pub earlier: bool,
    pub first_unread_seq: Option<i64>,
    pub mentions: Option<crate::dispatch::MentionOutcomes>,
}

#[derive(Debug, Clone, Copy, sqlx::FromRow)]
pub struct Membership {
    pub account_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub role: Role,
}

#[derive(Default)]
pub struct ChannelFields {
    pub default_response_agent_id: Option<Option<Uuid>>,
    pub name: String,
    pub topic: String,
    pub instructions: String,
    pub project_id: Option<Uuid>,
    pub posting_policy: PostingPolicy,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
}

#[derive(Clone, Default, serde::Serialize)]
pub struct Content {
    // Omission preserves fingerprints for writes made before replies were supported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<Uuid>,
    pub body: String,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    pub card_ids: Option<Vec<Uuid>>,
    pub card_numbers: Option<Vec<i64>>,
}

enum Destination {
    Channel(Uuid),
    Member(Uuid),
}

pub enum Command {
    Settings {
        expected_revision: i64,
        fields: ChannelFields,
    },
    SettingsWithTags {
        expected_revision: i64,
        fields: ChannelFields,
        tags: Vec<String>,
    },
    SetMetadata {
        expected_revision: i64,
        name: Option<String>,
        tags: Option<Vec<String>>,
    },
    SetProject {
        expected_revision: i64,
        project_id: Option<Uuid>,
    },
    MakePrivate {
        expected_revision: i64,
    },
    Archive {
        expected_revision: i64,
    },
    SetMember {
        participant: Participant,
        role: Role,
    },
    RemoveMember(Participant),
    Append {
        expected_thread_epoch: i64,
        content: Content,
    },
    Edit {
        message_id: Uuid,
        expected_revision: i64,
        content: Content,
    },
    Delete {
        message_id: Uuid,
        expected_revision: i64,
    },
    DeleteAttachment {
        message_id: Uuid,
        attachment_id: Uuid,
        expected_revision: i64,
    },
    Reset {
        expected_thread_epoch: i64,
    },
}

impl Command {
    fn returns_settings(&self) -> bool {
        matches!(
            self,
            Command::Settings { .. }
                | Command::SettingsWithTags { .. }
                | Command::SetMetadata { .. }
                | Command::SetProject { .. }
                | Command::MakePrivate { .. }
                | Command::Archive { .. }
        )
    }

    fn message_input(&self) -> Option<(MessageTarget, &Content)> {
        match self {
            Self::Append {
                expected_thread_epoch,
                content,
            } => Some((
                MessageTarget::Append {
                    expected_thread_epoch: *expected_thread_epoch,
                },
                content,
            )),
            Self::Edit {
                message_id,
                expected_revision,
                content,
            } => Some((
                MessageTarget::Edit {
                    message_id: *message_id,
                    expected_revision: *expected_revision,
                },
                content,
            )),
            _ => None,
        }
    }

    const fn is_delete(&self) -> bool {
        matches!(self, Self::Delete { .. } | Self::DeleteAttachment { .. })
    }

    const fn allows_public_write_only(&self) -> bool {
        matches!(
            self,
            Self::Delete { .. } | Self::Append { .. } | Self::Edit { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Channel,
    Appended,
    DmReply,
    Edited,
    Deleted,
    Reset,
}

/// Inputs for future attention and Loop Guard effects; no synthetic replay event is produced.
pub struct ChannelDelta<'a> {
    pub scope: WorkspaceScope,
    pub source_id: Uuid,
    pub change: Change,
    pub channel: &'a Channel,
    pub message: Option<&'a Message>,
    pub new_agent_mentions: &'a [Uuid],
    pub actor: Participant,
    pub(crate) managed_authorizer: Option<(Option<Uuid>, Option<Uuid>)>,
    pub viewer: bool,
    pub authorizer: crate::authority::Authorizer,
    pub can_read: bool,
}

/// Run attention projections on the mutation transaction, before Inbox writes and commit.
/// Implementations must not perform network I/O.
pub trait ChannelObserver: Send + Sync {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        delta: ChannelDelta<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<ObserverEffects>> + Send + 'a>>;
}

#[derive(Debug)]
pub struct Committed {
    pub channel_id: Uuid,
    pub message_id: Option<Uuid>,
    /// The revision of the affected message, or of the Channel for a settings operation.
    pub revision: i64,
    /// Write-only Agents get a receipt without Channel or message projections.
    pub channel: Option<Channel>,
    pub(crate) effective_loop_guard: Option<crate::dispatch::EffectiveGuard>,
    pub message: Option<Message>,
    scope: WorkspaceScope,
    changed: bool,
    inbox: Vec<Uuid>,
    removed_private_human: Option<Uuid>,
    pub next_wake_at: Option<time::OffsetDateTime>,
}

impl Committed {
    async fn project_guard(&mut self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        if self
            .channel
            .as_ref()
            .is_some_and(|channel| matches!(channel.kind, Kind::Public | Kind::Private))
        {
            self.effective_loop_guard = Some(
                crate::dispatch::effective_guard(tx, self.scope, None, Some(self.channel_id))
                    .await?,
            );
        }
        Ok(())
    }

    /// Best-effort, generic Browser hints. Resolve current recipients after commit.
    pub async fn hint(&self, jobs: &JobRunner, auth: &AuthService) {
        if self.changed
            && let Err(error) = jobs
                .push_channel_hints(auth, self.scope, self.channel_id, &self.inbox)
                .await
        {
            tracing::warn!(%error, "could not publish Channel invalidation");
        }
        // The channel-authorized recipient set no longer includes this account.
        if let Some(account) = self.removed_private_human
            && let Err(error) = jobs
                .push_account_hint(self.scope, account, "channels")
                .await
        {
            tracing::warn!(%error, "could not publish Channel access invalidation");
        }
    }
}

pub struct Channels<'a> {
    auth: &'a AuthService,
    observer: Option<&'a dyn ChannelObserver>,
    link_scope: Option<crate::kanban::links::CardLinkScope<'a>>,
}

impl<'a> Channels<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self {
            auth,
            observer: Some(&crate::dispatch::PRODUCTION),
            link_scope: None,
        }
    }

    #[must_use]
    pub const fn with_observer(mut self, observer: &'a dyn ChannelObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    /// Supply the trusted canonical URL scope for this Workspace's message writes.
    #[must_use]
    pub const fn with_link_scope(mut self, scope: crate::kanban::links::CardLinkScope<'a>) -> Self {
        self.link_scope = Some(scope);
        self
    }

    /// Create a public or private Channel and commit its creator as manager.
    ///
    /// # Errors
    /// Returns an authority, validation or database error.
    pub async fn create(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        kind: Kind,
        fields: ChannelFields,
    ) -> Result<Committed> {
        self.create_with_tags(scope, caller, kind, fields, Vec::new())
            .await
    }

    pub(crate) async fn create_with_tags(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        kind: Kind,
        fields: ChannelFields,
        tags: Vec<String>,
    ) -> Result<Committed> {
        let mut tx = self.auth.begin().await?;
        let actor = self
            .lock_actor(
                &mut tx,
                scope,
                caller,
                WorkspaceAction::Write,
                (&[], fields.default_response_agent_id.flatten().as_slice()),
                true,
            )
            .await?;
        let responder = fields.default_response_agent_id.flatten();
        if let Some(agent) = responder {
            self.check_target(&mut tx, scope, caller, actor, agent)
                .await?;
        }
        let channel = management::create(&mut tx, scope, actor, kind, fields, tags).await?;
        if let Some(agent) = responder {
            Operation {
                scope,
                auth: self,
                caller,
                actor,
            }
            .select_responder(&mut tx, &channel, agent)
            .await?;
        }
        self.commit(tx, scope, actor, Mutation::channel(channel), true)
            .await
    }

    /// Open the caller's canonical Agent DM, creating it only with live exchange authority.
    /// An existing DM remains openable for reading after exchange authority is lost.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn open_dm(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        agent_id: Uuid,
    ) -> Result<Committed> {
        self.open_or_send_dm(scope, caller, agent_id, None).await
    }

    /// Open the canonical private conversation between two rostered humans.
    pub(crate) async fn open_human_dm(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        peer: Uuid,
    ) -> Result<Committed> {
        let mut tx = self.auth.begin().await?;
        let account = self
            .human_caller(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?
            .account_id;
        if peer == account {
            return Err(ChannelError::Invalid("cannot open a DM with yourself"));
        }
        let (low, high) = (account.min(peer), account.max(peer));
        lock_accounts(&mut tx, &[low, high]).await?;
        // The participant locks serialize creation of this pair. Check policy only for
        // a new DM and before taking the Workspace authority lock.
        let existing = management::find_human_dm(&mut tx, scope, low, high).await?;
        let quota = if existing.is_none() {
            self.auth
                .authority()
                .ensure_org_active(&mut tx, scope.organization_id)
                .await
        } else {
            Ok(())
        };
        lock_workspace(&mut tx, scope).await?;
        let actor = self
            .resolve(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        if !self.rostered(&mut tx, scope, account).await? {
            return Err(AuthorityError::Denied.into());
        }
        if !self.rostered(&mut tx, scope, peer).await? {
            return Err(if existing.is_some() {
                AuthorityError::Denied.into()
            } else {
                ChannelError::NotFound
            });
        }
        let result = if let Some(channel) = existing {
            Committed {
                channel_id: channel.id,
                message_id: None,
                revision: channel.revision,
                channel: Some(channel),
                effective_loop_guard: None,
                message: None,
                scope,
                changed: false,
                inbox: Vec::new(),
                removed_private_human: None,
                next_wake_at: None,
            }
        } else {
            quota?;
            let channel = management::create_human_dm(&mut tx, scope, low, high).await?;
            self.project(&mut tx, scope, actor, Mutation::channel(channel), true)
                .await?
        };
        tx.commit().await?;
        Ok(result)
    }

    /// Send to the canonical DM, creating it atomically with the first message if needed.
    ///
    /// # Errors
    /// Rejects denied exchange, stale epochs, invalid mentions, or database failures.
    pub async fn send_dm(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        agent_id: Uuid,
        expected_thread_epoch: i64,
        content: Content,
    ) -> Result<Committed> {
        self.open_or_send_dm(
            scope,
            caller,
            agent_id,
            Some((expected_thread_epoch, content)),
        )
        .await
    }

    async fn open_or_send_dm(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        agent_id: Uuid,
        send: Option<(i64, Content)>,
    ) -> Result<Committed> {
        let mut tx = self.auth.begin().await?;
        let action = if send.is_some() {
            WorkspaceAction::Write
        } else {
            WorkspaceAction::Read
        };
        let account = self
            .human_caller(&mut tx, scope, caller, action)
            .await?
            .account_id;
        let mut accounts = vec![account];
        let mut agents = vec![agent_id];
        if let Some((_, content)) = &send {
            accounts.extend(&content.mentioned_account_ids);
            agents.extend(&content.mentioned_agent_ids);
        }
        self.extend_target_accounts(&mut tx, scope, &agents, &mut accounts)
            .await?;
        lock_accounts(&mut tx, &accounts).await?;
        let quota = if send.is_some()
            || management::find_dm(&mut tx, scope, account, agent_id)
                .await?
                .is_none()
        {
            self.auth
                .authority()
                .ensure_org_active(&mut tx, scope.organization_id)
                .await
        } else {
            Ok(())
        };
        lock_workspace(&mut tx, scope).await?;
        let actor = self.resolve(&mut tx, scope, caller, action).await?;
        if actor.kind == "viewer" {
            return Err(AuthorityError::Denied.into());
        }
        let channel =
            if let Some(channel) = management::find_dm(&mut tx, scope, account, agent_id).await? {
                if send.is_none() {
                    tx.commit().await?;
                    return Ok(Committed {
                        channel_id: channel.id,
                        message_id: None,
                        revision: channel.revision,
                        channel: Some(channel),
                        effective_loop_guard: None,
                        message: None,
                        scope,
                        changed: false,
                        inbox: Vec::new(),
                        removed_private_human: None,
                        next_wake_at: None,
                    });
                }
                quota?;
                channel
            } else {
                if send.is_none() {
                    self.resolve(&mut tx, scope, caller, WorkspaceAction::Write)
                        .await?;
                }
                quota?;
                self.check_target(&mut tx, scope, caller, actor, agent_id)
                    .await?;
                management::create_dm(&mut tx, scope, account, agent_id).await?
            };
        let mutation = if let Some((epoch, content)) = send {
            Operation {
                scope,
                auth: self,
                caller,
                actor,
            }
            .append(&mut tx, channel, epoch, content)
            .await?
        } else {
            Mutation::channel(channel)
        };
        self.commit(tx, scope, actor, mutation, true).await
    }

    /// Apply a Channel command under the Workspace authority lock.
    ///
    /// # Errors
    /// Rejects unauthorized, stale, or invalid mutations and propagates database errors.
    pub async fn apply(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        command: Command,
    ) -> Result<Committed> {
        self.apply_command(scope, caller, channel_id, command, None)
            .await
    }

    pub(crate) async fn apply_command(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        command: Command,
        idempotency_key: Option<&str>,
    ) -> Result<Committed> {
        self.apply_to(
            scope,
            caller,
            Destination::Channel(channel_id),
            command,
            idempotency_key,
        )
        .await
    }

    /// Address a member as the authenticated Agent. Resolve the canonical Channel before
    /// computing the fingerprint so replay works through either addressing form.
    pub(crate) async fn send_dm_to_member(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        account: Uuid,
        content: Content,
        key: &str,
    ) -> Result<Committed> {
        self.apply_to(
            scope,
            caller,
            Destination::Member(account),
            Command::Append {
                expected_thread_epoch: 1,
                content,
            },
            Some(key),
        )
        .await
    }

    async fn lock_destination(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        destination: Destination,
        command: &Command,
    ) -> Result<(
        Transaction<'_, Postgres>,
        Uuid,
        Reader,
        std::result::Result<(), AuthorityError>,
    )> {
        match destination {
            Destination::Channel(id) => loop {
                let mut tx = self.auth.begin().await?;
                if let Some((actor, quota)) = self
                    .lock_command(&mut tx, scope, caller, id, command)
                    .await?
                {
                    return Ok((tx, id, actor, quota));
                }
                tx.rollback().await?;
            },
            Destination::Member(account) => {
                let mut transaction = self.auth.begin().await?;
                let tx = &mut transaction;
                let Caller::Agent(_) = caller else {
                    return Err(AuthorityError::Denied.into());
                };
                let Command::Append { content, .. } = command else {
                    unreachable!()
                };
                let mut accounts = content.mentioned_account_ids.clone();
                accounts.push(account);
                let actor = self
                    .lock_actor(
                        tx,
                        scope,
                        caller,
                        WorkspaceAction::Write,
                        (&accounts, &content.mentioned_agent_ids),
                        true,
                    )
                    .await?;
                let agent = actor.agent_id().ok_or(AuthorityError::Denied)?;
                let channel =
                    if let Some(channel) = management::find_dm(tx, scope, account, agent).await? {
                        channel
                    } else {
                        if !self.rostered(tx, scope, account).await? {
                            return Err(AuthorityError::Denied.into());
                        }
                        self.require_dm_exchange(tx, scope, account, agent).await?;
                        management::create_dm(tx, scope, account, agent).await?
                    };
                Ok((transaction, channel.id, actor, Ok(())))
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "keep authorization, replay, and mutation in transaction order"
    )]
    async fn apply_to(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        destination: Destination,
        command: Command,
        idempotency_key: Option<&str>,
    ) -> Result<Committed> {
        if matches!(caller, Caller::Managed(_))
            && !matches!(&command, Command::Append { .. } | Command::Edit { .. })
        {
            return Err(AuthorityError::Denied.into());
        }
        let delete = command.is_delete();
        let (mut tx, channel_id, actor, quota) = self
            .lock_destination(scope, caller, destination, &command)
            .await?;
        let (channel, can_read) = self
            .mutation_channel(
                &mut tx,
                scope,
                caller,
                actor,
                channel_id,
                command.allows_public_write_only(),
            )
            .await?;
        let leaves_private = channel.kind == Kind::Private
            && !actor.is_admin()
            && matches!(&command, Command::RemoveMember(participant) if *participant == actor.participant());
        let op = Operation {
            scope,
            auth: self,
            caller,
            actor,
        };
        op.authorize_command(&mut tx, &channel, &command).await?;
        if !delete || actor.is_viewer() {
            quota?;
        }
        let request = if let Some(key) = idempotency_key {
            let (target, content) = command.message_input().ok_or(ChannelError::Invalid(
                "idempotency requires a message write",
            ))?;
            let request = attachments::message_request(
                scope,
                (actor.account(), actor.agent_id()),
                key,
                (channel_id, target, content, &[]),
            )?;
            if let Some(id) = request.replay(&mut tx).await.map_err(comment_file_error)? {
                let committed = op
                    .replayed_message(&mut tx, channel, can_read, id, target)
                    .await?;
                tx.commit().await?;
                return Ok(committed);
            }
            Some(request)
        } else {
            None
        };
        if let Some(limit) = self.auth.viewer_posting_rate_limit
            && actor.is_viewer()
            && command.message_input().is_some()
        {
            limit
                .record(
                    &mut tx,
                    scope,
                    actor.account().expect("Viewer is a human account"),
                )
                .await?;
        }
        let storage = if delete {
            crate::files::StorageChanges::capture(&mut tx, self.auth.authority(), [scope]).await?
        } else {
            crate::files::StorageChanges::default()
        };
        let project_policy = command.returns_settings();
        let removed_private_human = match (&channel.kind, &command) {
            (Kind::Private, Command::RemoveMember(Participant::Human(account))) => {
                sqlx::query_scalar(
                    "SELECT account_id FROM channel_members
                     WHERE (organization_id, workspace_id, channel_id, account_id) = ($1, $2, $3, $4)",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(channel.id)
                .bind(account)
                .fetch_optional(&mut *tx)
                .await?
            }
            _ => None,
        };
        let mutation = op.mutate(&mut tx, channel, command).await?;
        let mut committed = self
            .project(&mut tx, scope, actor, mutation, can_read && !leaves_private)
            .await?;
        committed.removed_private_human = removed_private_human;
        if project_policy {
            committed.project_guard(&mut tx).await?;
        }
        if let (Some(request), Some(message)) = (request, committed.message_id) {
            request
                .record(&mut tx, message)
                .await
                .map_err(comment_file_error)?;
        }
        if let Caller::Managed(managed) = caller {
            managed
                .authorize_in(&mut tx, scope, WorkspaceAction::Write)
                .await?;
        }
        storage.commit(tx, self.auth.authority()).await?;
        ObserverEffects::committed(committed.next_wake_at);
        if delete {
            crate::jobs::record_committed_wake(OffsetDateTime::now_utc());
        }
        Ok(committed)
    }

    /// Discover current Channels including retained archived history, with human unread state.
    ///
    /// # Errors
    /// Rejects unauthorized callers or database failures.
    pub async fn list(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Vec<ChannelSummary>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let channels = Self::snapshot_list(&mut tx, scope, actor).await?;
        tx.commit().await?;
        Ok(channels)
    }

    pub(crate) async fn snapshot_list(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: Reader,
    ) -> Result<Vec<ChannelSummary>> {
        timeline::list(tx, scope, actor, None).await
    }

    pub(crate) async fn mcp_visibility(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        reader: Reader,
    ) -> Result<Vec<u8>> {
        Ok(visibility::mcp_digest(tx, scope, reader).await?)
    }

    pub(crate) async fn mcp_list(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        reader: Reader,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<ChannelSummary>> {
        timeline::list(tx, scope, reader, Some((after, limit))).await
    }

    pub(crate) async fn mcp_channel(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
    ) -> Result<Channel> {
        self.readable_channel(tx, scope, caller, channel_id).await
    }

    pub(crate) async fn mcp_history(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        after_seq: i64,
        limit: i64,
    ) -> Result<HistorySlice> {
        let channel = self.mcp_channel(tx, scope, caller, channel_id).await?;
        Self::history_rows(
            tx,
            scope,
            channel,
            HistoryWindow::After(after_seq),
            limit,
            matches!(caller, Caller::Managed(_)),
        )
        .await
    }

    pub(crate) async fn readable_channel(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
    ) -> Result<Channel> {
        let actor = self
            .resolve(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        visibility::load(tx, scope, channel_id, actor).await
    }

    pub(crate) async fn snapshot_channel(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        reader: Reader,
        channel_id: Uuid,
    ) -> Result<(Channel, Vec<Membership>)> {
        let channel = visibility::load(tx, scope, channel_id, reader).await?;
        Ok((channel, management::members(tx, scope, channel_id).await?))
    }

    /// Read timeline body prefixes and Channel metadata in one authorized snapshot.
    ///
    /// # Errors
    /// Rejects unauthorized callers, invalid bounds, or database failures.
    pub async fn history(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        after_seq: i64,
        limit: i64,
    ) -> Result<(Channel, Vec<Message>)> {
        let mut tx = self.auth.begin_read().await?;
        let page = self
            .snapshot_history(
                &mut tx,
                scope,
                caller,
                channel_id,
                HistoryWindow::After(after_seq),
                limit,
            )
            .await?;
        tx.commit().await?;
        Ok((
            page.channel,
            page.messages
                .into_iter()
                .map(|(mut row, body, _)| {
                    row.body = body.body;
                    row
                })
                .collect(),
        ))
    }

    /// Read an authorized, bounded timeline page with body and metadata truncation flags.
    ///
    /// # Errors
    /// Rejects unauthorized callers, invalid bounds, or database failures.
    pub async fn history_page(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        window: HistoryWindow,
        limit: i64,
    ) -> Result<owlspace_types::channels::ChannelHistory> {
        let mut tx = self.auth.begin_read().await?;
        let slice = self
            .snapshot_history(&mut tx, scope, caller, channel_id, window, limit)
            .await?;
        let page = crate::auth::history_page(slice, crate::discussion::LIST_BYTES)?;
        tx.commit().await?;
        Ok(page)
    }

    pub(crate) async fn snapshot_history(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        window: HistoryWindow,
        limit: i64,
    ) -> Result<HistorySlice> {
        let valid = match window {
            HistoryWindow::Latest | HistoryWindow::FromMessage(_) => true,
            HistoryWindow::Before(seq) => seq > 0,
            HistoryWindow::After(seq) => seq >= 0,
        };
        if !valid || !(1..=100).contains(&limit) {
            return Err(ChannelError::Invalid("invalid timeline page"));
        }
        let actor = self
            .resolve(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let channel = visibility::load(tx, scope, channel_id, actor).await?;
        let epoch = (actor.managed && channel.kind == Kind::Dm).then_some(channel.thread_epoch);
        let window = match window {
            HistoryWindow::FromMessage(message) => HistoryWindow::After(
                timeline::locate(tx, scope, channel_id, message, epoch).await? - 1,
            ),
            window => window,
        };
        let first_unread_seq = if let Some(account) = actor.account()
            && matches!(window, HistoryWindow::Latest | HistoryWindow::After(_))
        {
            timeline::first_unread(tx, scope, channel_id, account).await?
        } else {
            None
        };
        let mut slice =
            Self::history_rows(tx, scope, channel, window, limit, actor.managed).await?;
        slice.first_unread_seq = first_unread_seq;
        Ok(slice)
    }

    async fn history_rows(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        channel: Channel,
        window: HistoryWindow,
        limit: i64,
        managed: bool,
    ) -> Result<HistorySlice> {
        let epoch = (managed && channel.kind == Kind::Dm).then_some(channel.thread_epoch);
        let channel_id = channel.id;
        let (rows, projection) =
            timeline::history(tx, scope, channel_id, window, limit + 1, epoch).await?;
        let earlier = match window {
            HistoryWindow::After(seq) if seq > 0 && !rows.is_empty() => {
                timeline::has_at_or_before(tx, scope, channel_id, seq, epoch).await?
            }
            _ => false,
        };
        let limit = usize::try_from(limit).expect("bounded timeline page limit");
        let ids: Vec<_> = rows
            .iter()
            .take(limit)
            .filter(|row| row.deleted_at.is_none())
            .map(|row| row.id)
            .collect();
        let bytes = links::card_bytes(tx, scope, channel_id, &ids).await?;
        let count = crate::discussion::byte_prefix(
            rows.iter().zip(&projection).take(limit).map(|(row, body)| {
                body.mention_bytes() + bytes.get(&row.id).copied().unwrap_or_default()
            }),
            crate::discussion::LIST_BYTES,
        );
        // An oversized head is still a returned entry. Its full relationships are available via GET.
        let truncated = count == 0 && !rows.is_empty();
        let count = count + usize::from(truncated);
        let has_more = count < rows.len();
        let mut rows: Vec<_> = rows.into_iter().take(count).collect();
        if truncated {
            rows[0].mentioned_account_ids.clear();
            rows[0].mentioned_agent_ids.clear();
        } else {
            links::hydrate(tx, scope, channel_id, &mut rows).await?;
        }
        Ok(HistorySlice {
            channel,
            messages: rows
                .into_iter()
                .zip(projection)
                .map(|(row, body)| (row, body.into(), truncated))
                .collect(),
            window,
            continuation: has_more,
            earlier,
            first_unread_seq: None,
            mentions: None,
        })
    }

    /// Read a live message and its relationships under current Channel read authority.
    ///
    /// # Errors
    /// Rejects unauthorized callers, missing messages, conflicting revisions, or database failures.
    pub async fn read_message_detail(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel: Uuid,
        message: Uuid,
        expected_revision: Option<i64>,
    ) -> Result<Message> {
        let mut tx = self.auth.begin_read().await?;
        self.readable_channel(&mut tx, scope, caller, channel)
            .await?;
        let row =
            Self::message_detail(&mut tx, scope, channel, message, expected_revision, true).await?;
        tx.commit().await?;
        Ok(row)
    }

    /// Load a live message after authorizing its Channel in this snapshot.
    pub(crate) async fn message_detail(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        channel: Uuid,
        message: Uuid,
        expected: Option<i64>,
        include_links: bool,
    ) -> Result<Message> {
        let mut message = timeline::live_message(tx, scope, channel, message).await?;
        if let Some(expected) = expected {
            if expected <= 0 {
                return Err(ChannelError::Invalid("expected_revision must be positive"));
            }
            if expected != message.revision {
                return Err(ChannelError::DetailRevision {
                    current: message.revision,
                });
            }
        }
        if include_links {
            links::hydrate(tx, scope, channel, std::slice::from_mut(&mut message)).await?;
        }
        Ok(message)
    }

    /// List explicit memberships for a readable Channel. DMs have no explicit members.
    ///
    /// # Errors
    /// Rejects unauthorized callers or database failures.
    pub async fn members(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
    ) -> Result<Vec<Membership>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let (_, rows) = Self::snapshot_channel(&mut tx, scope, actor, channel_id).await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// Advance the human caller's own read state to a visible real timeline message.
    ///
    /// # Errors
    /// Rejects unauthorized callers, nonexistent messages, context dividers, and database failures.
    pub async fn mark_read(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        message_id: Uuid,
    ) -> Result<i64> {
        self.advance_read_cursor(
            scope,
            caller,
            channel_id,
            timeline::ReadPosition::Message(message_id),
        )
        .await
        .map(|(position, _)| position)
    }

    pub(crate) async fn mark_read_seq(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        message_seq: i64,
    ) -> Result<(i64, Option<Uuid>)> {
        if message_seq <= 0 {
            return Err(ChannelError::Invalid(
                "last_read_message_seq must be positive",
            ));
        }
        self.advance_read_cursor(
            scope,
            caller,
            channel_id,
            timeline::ReadPosition::Sequence(message_seq),
        )
        .await
    }

    pub(crate) async fn set_dm_visibility(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        hidden: bool,
        through_seq: Option<i64>,
    ) -> Result<Option<Uuid>> {
        let mut tx = self.auth.begin().await?;
        let actor = self
            .lock_actor(
                &mut tx,
                scope,
                caller,
                WorkspaceAction::Read,
                (&[], &[]),
                false,
            )
            .await?;
        let account = actor.account().ok_or(AuthorityError::Denied)?;
        let channel = visibility::load(&mut tx, scope, channel_id, actor).await?;
        if !matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
            return Err(ChannelError::Invalid(
                "visibility is only available for DMs",
            ));
        }
        let changed =
            timeline::set_dm_visibility(&mut tx, scope, channel_id, account, hidden, through_seq)
                .await?;
        tx.commit().await?;
        Ok(changed.then_some(account))
    }

    async fn advance_read_cursor(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        until: timeline::ReadPosition,
    ) -> Result<(i64, Option<Uuid>)> {
        let mut tx = self.auth.begin().await?;
        let actor = self
            .lock_actor(
                &mut tx,
                scope,
                caller,
                WorkspaceAction::Read,
                (&[], &[]),
                false,
            )
            .await?;
        let account = actor.account().ok_or(AuthorityError::Denied)?;
        visibility::load(&mut tx, scope, channel_id, actor).await?;
        let (position, advanced) =
            timeline::mark_read(&mut tx, scope, channel_id, until, account).await?;
        tx.commit().await?;
        Ok((position, advanced.then_some(account)))
    }

    async fn commit(
        &self,
        mut tx: Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: Reader,
        mutation: Mutation,
        can_read: bool,
    ) -> Result<Committed> {
        let result = self
            .project(&mut tx, scope, actor, mutation, can_read)
            .await?;
        tx.commit().await?;
        ObserverEffects::committed(result.next_wake_at);
        Ok(result)
    }

    async fn project(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: Reader,
        mut mutation: Mutation,
        can_read: bool,
    ) -> Result<Committed> {
        if can_read && let Some(message) = &mut mutation.message {
            links::hydrate(
                tx,
                scope,
                mutation.channel.id,
                std::slice::from_mut(message),
            )
            .await?;
        }
        let source_id = Uuid::new_v4();
        let mut effects = if let Some(observer) = self.observer {
            observer
                .before_commit(
                    tx,
                    ChannelDelta {
                        scope,
                        source_id,
                        change: mutation.change,
                        channel: &mutation.channel,
                        message: mutation.message.as_ref(),
                        new_agent_mentions: &mutation.new_agent_mentions,
                        actor: actor.participant(),
                        managed_authorizer: actor.managed_authorizer,
                        viewer: actor.is_viewer(),
                        authorizer: self.auth.authority().authorizer(),
                        can_read,
                    },
                )
                .await?
        } else {
            ObserverEffects::default()
        };
        effects.notices.extend(mutation.notices(scope, source_id));
        mutation.inbox = effects
            .notices
            .iter()
            .map(|notice| notice.recipient_account_id)
            .collect();
        mutation.inbox.sort_unstable();
        mutation.inbox.dedup();
        let recorded =
            crate::inbox::record_batch(tx, scope, std::mem::take(&mut effects.notices)).await?;
        if let Some(wake) = recorded.next_wake_at {
            effects.wake(wake);
        }
        Ok(Committed {
            channel_id: mutation.channel.id,
            message_id: mutation.message.as_ref().map(|m| m.id),
            revision: mutation
                .message
                .as_ref()
                .map_or(mutation.channel.revision, |m| m.revision),
            channel: can_read.then_some(mutation.channel),
            effective_loop_guard: None,
            message: mutation.message.filter(|_| can_read),
            scope,
            changed: true,
            inbox: mutation.inbox,
            removed_private_human: None,
            next_wake_at: effects.next_wake_at,
        })
    }
}

struct Operation<'op, 'auth> {
    scope: WorkspaceScope,
    auth: &'op Channels<'auth>,
    caller: Caller<'op>,
    actor: Reader,
}

impl Operation<'_, '_> {
    async fn mutate(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        command: Command,
    ) -> Result<Mutation> {
        Ok(match command {
            Command::Append {
                expected_thread_epoch,
                content,
            } => {
                self.append(tx, channel, expected_thread_epoch, content)
                    .await?
            }
            Command::Edit {
                message_id,
                expected_revision,
                content,
            } => {
                self.edit(tx, channel, message_id, expected_revision, content)
                    .await?
            }
            Command::Delete {
                message_id,
                expected_revision,
            } => {
                self.delete(tx, channel, message_id, expected_revision, None)
                    .await?
            }
            Command::DeleteAttachment {
                message_id,
                attachment_id,
                expected_revision,
            } => {
                self.delete(
                    tx,
                    channel,
                    message_id,
                    expected_revision,
                    Some(attachment_id),
                )
                .await?
            }
            Command::Reset {
                expected_thread_epoch,
            } => self.reset(tx, channel, expected_thread_epoch).await?,
            other => Mutation::channel(self.manage(tx, channel, other).await?),
        })
    }
}

struct Mutation {
    channel: Channel,
    message: Option<Message>,
    change: Change,
    new_agent_mentions: Vec<Uuid>,
    inbox: Vec<Uuid>,
}

impl Mutation {
    fn channel(channel: Channel) -> Self {
        Self {
            channel,
            message: None,
            change: Change::Channel,
            new_agent_mentions: Vec::new(),
            inbox: Vec::new(),
        }
    }
}

const fn human(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

pub(crate) async fn provision_general(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> std::result::Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO channels (organization_id, workspace_id, id, kind, name, is_default, posting_policy)
        VALUES ($1, $2, $3, 'public', 'general', true, 'all_members')")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).execute(db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_kind_uses_builtin_postgres_text_oids() {
        assert_eq!(
            EntryKind::type_info().oid(),
            Some(sqlx::postgres::types::Oid(25))
        );
        assert_eq!(
            EntryKind::array_type_info().oid(),
            Some(sqlx::postgres::types::Oid(1009)),
        );
    }
}
