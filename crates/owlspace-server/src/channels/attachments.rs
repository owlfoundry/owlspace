#![allow(clippy::missing_errors_doc)]

use std::sync::Mutex;

use serde::Serialize;
use sha2::{Digest as _, Sha256};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    files::{
        FileActor, FileCaller, FileError, FileFuture, SpaceFiles, SpaceVersion, Upload,
        UploadIntent, UploadOwner,
        chat::{
            AttachmentInfo, AttachmentOwner, AttachmentUpload, ChatDownload, ChatFile, ChatOwner,
            ChatSource, Promotion,
        },
        store::DownloadTarget,
    },
    idempotency::Idempotency,
};

use super::{
    Caller, Channel, ChannelError, Channels, Committed, Content, Mutation, Operation, Reader,
    Result, links, management, visibility,
};

#[derive(Clone, Copy, Debug, Serialize)]
pub enum MessageTarget {
    Append {
        expected_thread_epoch: i64,
    },
    Edit {
        message_id: Uuid,
        expected_revision: i64,
    },
}

pub struct MessageEdit<'a> {
    pub channel_id: Uuid,
    pub target: MessageTarget,
    pub idempotency_key: &'a str,
    pub content: Content,
    pub attachments: Vec<AttachmentUpload>,
}

pub struct MessageUpload<'a> {
    pub channel_id: Uuid,
    pub target: MessageTarget,
    pub idempotency_key: &'a str,
    pub upload: Upload<'a>,
}

impl Channels<'_> {
    // An attachment-shaped request has the Workspace write ceiling even when storage or
    // its idempotency key is unavailable. The publication transaction rechecks valid requests.
    pub(crate) async fn require_attachment_writer(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<()> {
        let mut tx = self.auth.begin().await?;
        self.lock_actor(
            &mut tx,
            scope,
            caller,
            WorkspaceAction::FileWrite,
            (&[], &[]),
            false,
        )
        .await?;
        Ok(())
    }

    /// Publish a message write and its staged attachments as one durable mutation.
    pub async fn write_message(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        mut edit: MessageEdit<'_>,
    ) -> Result<Committed> {
        if edit.attachments.is_empty() {
            return Err(ChannelError::Invalid(
                "message publication requires upload intents",
            ));
        }
        edit.attachments.sort_unstable_by_key(|file| file.intent_id);
        if edit
            .attachments
            .iter()
            .any(|file| !crate::files::chat::valid_filename(&file.filename))
        {
            return Err(ChannelError::Invalid("invalid attachment filename"));
        }
        let operation = owner_key(edit.channel_id, edit.target, edit.idempotency_key)?;
        let ids: Vec<_> = edit.attachments.iter().map(|file| file.intent_id).collect();
        let owner = Owner::new(
            self,
            caller,
            Some((edit.channel_id, edit.target)),
            Some(&edit),
        );
        files
            .publish_chat_uploads(self.file_caller(caller)?, scope, &owner, &operation, &ids)
            .await?;
        let committed = owner
            .result
            .into_inner()
            .map_err(|_| ChannelError::Invalid("message publication failed"))?
            .ok_or(ChannelError::Invalid("missing message publication result"))?;
        crate::dispatch::ObserverEffects::committed(committed.next_wake_at);
        Ok(committed)
    }

    pub async fn create_message_upload_intent(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        request: MessageUpload<'_>,
    ) -> Result<UploadIntent> {
        let operation = owner_key(request.channel_id, request.target, request.idempotency_key)?;
        let owner = Owner::new(
            self,
            caller,
            Some((request.channel_id, request.target)),
            None,
        );
        Ok(files
            .create_chat_upload_intent(
                self.file_caller(caller)?,
                scope,
                &owner,
                &operation,
                request.upload,
            )
            .await?)
    }

    pub async fn cancel_message_upload_intent(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        intent: Uuid,
    ) -> Result<()> {
        Ok(files
            .cancel_chat_upload_for_owner(
                self.file_caller(caller)?,
                scope,
                intent,
                &owner_prefix(channel_id),
            )
            .await?)
    }

    pub async fn list_message_attachments(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        message_id: Uuid,
    ) -> Result<Vec<AttachmentInfo>> {
        let mut tx = self.auth.begin_read().await?;
        let (_, rows) = self
            .snapshot_attachments(&mut tx, scope, caller, channel_id, message_id)
            .await?;
        tx.commit().await?;
        Ok(rows)
    }

    pub(crate) async fn stage_message_upload(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        intent: Uuid,
        body: impl futures_util::Stream<Item = std::io::Result<impl AsRef<[u8]>>> + Unpin,
    ) -> Result<()> {
        Ok(files
            .stage_upload(
                self.file_caller(caller)?,
                scope,
                intent,
                Some(UploadOwner::Chat {
                    operation_prefix: &owner_prefix(channel_id),
                }),
                body,
            )
            .await?)
    }

    pub(crate) async fn snapshot_attachments(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        message_id: Uuid,
    ) -> Result<(i64, Vec<AttachmentInfo>)> {
        self.file_caller(caller)?
            .authorize(self.auth.authority(), tx, scope, WorkspaceAction::FileRead)
            .await?;
        let reader = self
            .resolve(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        visibility::load(tx, scope, channel_id, reader).await?;
        let revision = sqlx::query_scalar("SELECT revision FROM channel_messages
            WHERE (organization_id,workspace_id,channel_id,id)=($1,$2,$3,$4) AND entry_kind = 'message'")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(channel_id).bind(message_id)
            .fetch_optional(&mut **tx).await?.ok_or(ChannelError::NotFound)?;
        let limits = self
            .auth
            .authority()
            .file_limits(tx, scope.organization_id)
            .await?;
        let cutoff = limits
            .chat_retention
            .map(|ttl| OffsetDateTime::now_utc() - ttl);
        let rows = sqlx::query_as("SELECT a.id,a.filename,a.size_bytes,a.content_type,a.created_at,
                a.deleted_at IS NULL AND m.deleted_at IS NULL AND ($5::timestamptz IS NULL OR a.created_at > $5) AS available
            FROM attachments a JOIN channel_messages m ON (m.organization_id,m.workspace_id,m.id) = (a.organization_id,a.workspace_id,a.message_id)
            WHERE (m.organization_id,m.workspace_id,m.channel_id,m.id) = ($1,$2,$3,$4) ORDER BY a.created_at,a.id")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(channel_id).bind(message_id).bind(cutoff)
            .fetch_all(&mut **tx).await?;
        Ok((revision, rows))
    }

    pub async fn download_message_attachment(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        request: ChatDownload<'_>,
    ) -> Result<(DownloadTarget, std::time::Duration)> {
        Ok(files
            .download_chat_file(
                self.file_caller(caller)?,
                &Owner::new(self, caller, None, None),
                source,
                request,
            )
            .await?)
    }

    pub async fn promote_message_attachment(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        target: WorkspaceScope,
        request: Promotion<'_>,
    ) -> Result<SpaceVersion> {
        Ok(files
            .promote_chat_file(
                self.file_caller(caller)?,
                &Owner::new(self, caller, None, None),
                source,
                target,
                request,
            )
            .await?)
    }

    pub(crate) async fn promote_message_attachment_relative(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        target: crate::files::FileRequestScope,
        request: Promotion<'_>,
    ) -> Result<SpaceVersion> {
        Ok(files
            .promote_chat_relative(
                match caller {
                    Caller::Managed(managed) => FileCaller::Managed(managed),
                    _ => self.file_caller(caller)?,
                },
                &Owner::new(self, caller, None, None),
                source,
                target,
                request,
            )
            .await?)
    }

    fn file_caller<'a>(&'a self, caller: Caller<'a>) -> Result<FileCaller<'a>> {
        Ok(match caller {
            Caller::Managed(_) => return Err(crate::authority::AuthorityError::Denied.into()),
            Caller::Human(human) => FileCaller::Human(human),
            Caller::Session(session) => FileCaller::Session(self.auth, session),
            Caller::Delegated(bearer, surface) => FileCaller::Delegated(self.auth, bearer, surface),
            Caller::Agent(bearer) => FileCaller::Agent(self.auth, bearer),
        })
    }
}

fn owner_prefix(channel: Uuid) -> String {
    format!("channel.message:{channel}:")
}

fn owner_key(channel: Uuid, target: MessageTarget, key: &str) -> Result<String> {
    if !(1..=255).contains(&key.len()) {
        return Err(ChannelError::Invalid("invalid idempotency key length"));
    }
    let bytes = serde_json::to_vec(&(target, key))
        .map_err(|_| ChannelError::Invalid("invalid message target"))?;
    Ok(format!(
        "{}{}",
        owner_prefix(channel),
        hex::encode(Sha256::digest(bytes))
    ))
}

struct Owner<'a> {
    channels: &'a Channels<'a>,
    caller: Caller<'a>,
    target: Option<(Uuid, MessageTarget)>,
    edit: Option<&'a MessageEdit<'a>>,
    pending: Mutex<Option<(Mutation, Reader, bool)>>,
    result: Mutex<Option<Committed>>,
}

impl<'a> Owner<'a> {
    fn new(
        channels: &'a Channels<'a>,
        caller: Caller<'a>,
        target: Option<(Uuid, MessageTarget)>,
        edit: Option<&'a MessageEdit<'a>>,
    ) -> Self {
        Self {
            channels,
            caller,
            target,
            edit,
            pending: Mutex::new(None),
            result: Mutex::new(None),
        }
    }

    async fn writer(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        channel_id: Uuid,
    ) -> Result<(Operation<'_, '_>, Channel, bool)> {
        let actor = self
            .channels
            .resolve(tx, scope, self.caller, WorkspaceAction::Write)
            .await?;
        let (channel, can_read) = self
            .channels
            .mutation_channel(tx, scope, self.caller, actor, channel_id, true)
            .await?;
        Ok((
            Operation {
                scope,
                auth: self.channels,
                caller: self.caller,
                actor,
            },
            channel,
            can_read,
        ))
    }
}

impl ChatOwner for Owner<'_> {
    fn account_locks<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> FileFuture<'a, Vec<Uuid>> {
        Box::pin(async move {
            let Some((channel, _)) = self.target else {
                return Ok(Vec::new());
            };
            let (mut accounts, mut agents) = management::dm_participants(db, scope, channel)
                .await
                .map_err(FileError::from)?;
            if let Some(edit) = self.edit {
                accounts.extend(&edit.content.mentioned_account_ids);
                agents.extend(&edit.content.mentioned_agent_ids);
                if matches!(edit.target, MessageTarget::Append { .. }) {
                    edit.content
                        .extend_reply_locks(db, scope, channel, &mut accounts, &mut agents)
                        .await
                        .map_err(FileError::from)?;
                }
            }
            self.channels
                .extend_target_accounts(db, scope, &agents, &mut accounts)
                .await
                .map_err(FileError::from)?;
            Ok(accounts)
        })
    }

    fn authorize_before_admission_error<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            if let Some((channel_id, _)) = self.target {
                let (op, channel, _) = self
                    .writer(tx, scope, channel_id)
                    .await
                    .map_err(FileError::from)?;
                op.require_post(tx, &channel)
                    .await
                    .map_err(FileError::from)?;
                if let Some(edit) = self.edit {
                    op.authorize_mentions(&channel, &edit.content)
                        .map_err(FileError::from)?;
                }
            }
            Ok(())
        })
    }

    fn check_attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        _operation: &'a str,
    ) -> FileFuture<'a, usize> {
        Box::pin(async move {
            let (channel_id, target) = self
                .target
                .ok_or(FileError::Invalid("missing message target"))?;
            let (op, channel, _) = self
                .writer(tx, scope, channel_id)
                .await
                .map_err(FileError::from)?;
            op.require_post(tx, &channel)
                .await
                .map_err(FileError::from)?;
            match target {
                MessageTarget::Append {
                    expected_thread_epoch,
                } => {
                    super::timeline::check_epoch(expected_thread_epoch, channel.thread_epoch)
                        .map_err(FileError::from)?;
                    Ok(0)
                }
                MessageTarget::Edit {
                    message_id,
                    expected_revision,
                } => {
                    let prior = op
                        .editable(tx, &channel, message_id)
                        .await
                        .map_err(FileError::from)?;
                    if !op.is_author(&prior) {
                        return Err(AuthorityError::Denied.into());
                    }
                    management::check_revision(expected_revision, prior.revision)
                        .map_err(FileError::from)?;
                    Ok(AttachmentOwner::Message(message_id)
                        .count(tx, scope)
                        .await?)
                }
            }
        })
    }

    fn attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        _operation: &'a str,
        files: &'a [ChatFile],
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let edit = self
                .edit
                .ok_or(FileError::Invalid("missing message mutation"))?;
            let (op, channel, can_read) = self
                .writer(tx, scope, edit.channel_id)
                .await
                .map_err(FileError::from)?;
            let mutation = match edit.target {
                MessageTarget::Append {
                    expected_thread_epoch,
                } => {
                    op.append(tx, channel, expected_thread_epoch, edit.content.clone())
                        .await
                }
                MessageTarget::Edit {
                    message_id,
                    expected_revision,
                } => {
                    op.edit(
                        tx,
                        channel,
                        message_id,
                        expected_revision,
                        edit.content.clone(),
                    )
                    .await
                }
            }
            .map_err(FileError::from)?;
            let message = mutation
                .message
                .as_ref()
                .expect("message write produces a message");
            if files.len() != edit.attachments.len() {
                return Err(FileError::Invalid("unexpected message attachment batch"));
            }
            for (file, attachment) in files.iter().zip(&edit.attachments) {
                AttachmentOwner::Message(message.id)
                    .insert(tx, scope, file, &attachment.filename)
                    .await?;
            }
            request(scope, actor, edit)?
                .record(tx, message.id)
                .await
                .map_err(FileError::from)?;
            *self
                .pending
                .lock()
                .expect("owner pending mutex is not poisoned") =
                Some((mutation, op.actor, can_read));
            Ok(())
        })
    }

    fn replay<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            let Some(edit) = self.edit else {
                return Ok(false);
            };
            let (op, channel, can_read) = self
                .writer(tx, scope, edit.channel_id)
                .await
                .map_err(FileError::from)?;
            op.require_post(tx, &channel)
                .await
                .map_err(FileError::from)?;
            op.authorize_mentions(&channel, &edit.content)
                .map_err(FileError::from)?;
            let Some(id) = request(scope, actor, edit)?
                .replay(tx)
                .await
                .map_err(FileError::from)?
            else {
                return Ok(false);
            };
            let committed = op
                .replayed_message(tx, channel, can_read, id, edit.target)
                .await
                .map_err(FileError::from)?;
            *self
                .result
                .lock()
                .expect("owner result mutex is not poisoned") = Some(committed);
            Ok(true)
        })
    }

    fn finish<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let (mutation, actor, can_read) = self
                .pending
                .lock()
                .expect("owner pending mutex is not poisoned")
                .take()
                .ok_or(FileError::Invalid("missing message projection"))?;
            let committed = self
                .channels
                .project(tx, scope, actor, mutation, can_read)
                .await
                .map_err(FileError::from)?;
            *self
                .result
                .lock()
                .expect("owner result mutex is not poisoned") = Some(committed);
            Ok(())
        })
    }

    fn readable<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>> {
        Box::pin(async move {
            let reader = self
                .channels
                .resolve(tx, scope, self.caller, WorkspaceAction::Read)
                .await
                .map_err(FileError::from)?;
            let visible = Reader::scoped_sql("ch", "$4", "$5", 6);
            Ok(sqlx::query_as(AssertSqlSafe(format!("SELECT a.id AS attachment_id,a.storage_key,a.size_bytes,a.sha256,a.content_type,a.created_at,true AS visible
                FROM attachments a JOIN channel_messages m ON (m.organization_id,m.workspace_id,m.id) = (a.organization_id,a.workspace_id,a.message_id)
                JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id) = (m.organization_id,m.workspace_id,m.channel_id)
                WHERE (a.organization_id,a.workspace_id,a.id) = ($1,$2,$3) AND a.deleted_at IS NULL AND m.deleted_at IS NULL AND {visible}
                  AND (NOT $6::bool OR ch.kind <> 'dm' OR m.thread_epoch=ch.thread_epoch)")))
                .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(reader.id).bind(reader.kind)
                .bind(reader.managed).bind(reader.discussion.map(|(anchor, _)| anchor)).bind(reader.discussion.map(|(_, epoch)| epoch))
                .fetch_optional(&mut **tx).await?)
        })
    }
}

impl Operation<'_, '_> {
    pub(super) async fn replayed_message(
        &self,
        tx: &mut PgConnection,
        channel: Channel,
        can_read: bool,
        id: Uuid,
        target: MessageTarget,
    ) -> Result<Committed> {
        let revision = match target {
            MessageTarget::Append { .. } => 1,
            MessageTarget::Edit {
                expected_revision, ..
            } => expected_revision + 1,
        };
        let mut message = if can_read {
            match self.editable(tx, &channel, id).await {
                Ok(message) if message.revision == revision => Some(message),
                Ok(_) | Err(ChannelError::NotFound) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        if let Some(row) = &mut message {
            links::hydrate(tx, self.scope, channel.id, std::slice::from_mut(row)).await?;
        }
        Ok(Committed {
            effective_loop_guard: None,
            channel_id: channel.id,
            message_id: Some(id),
            revision,
            channel: can_read.then_some(channel),
            message,
            scope: self.scope,
            changed: false,
            inbox: Vec::new(),
            removed_private_human: None,
            next_wake_at: None,
        })
    }
}

fn request<'a>(
    scope: WorkspaceScope,
    actor: FileActor,
    edit: &'a MessageEdit<'_>,
) -> crate::files::Result<Idempotency<'a>> {
    message_request(
        scope,
        actor.ids(),
        edit.idempotency_key,
        (
            edit.channel_id,
            edit.target,
            &edit.content,
            &edit.attachments,
        ),
    )
}

pub(super) fn message_request<'a>(
    scope: WorkspaceScope,
    actor: (Option<Uuid>, Option<Uuid>),
    key: &'a str,
    fingerprint: (Uuid, MessageTarget, &Content, &[AttachmentUpload]),
) -> crate::files::Result<Idempotency<'a>> {
    Idempotency::new_for_ids(scope, actor, "channel.message", key, &fingerprint)
        .map_err(FileError::from)
}

impl From<ChannelError> for FileError {
    fn from(error: ChannelError) -> Self {
        match error {
            ChannelError::Authority(error) => error.into(),
            ChannelError::Credential(error) => error.into(),
            ChannelError::File(error) => error,
            ChannelError::Database(error) => error.into(),
            ChannelError::Revision { current } | ChannelError::DetailRevision { current } => {
                FileError::Revision { current }
            }
            ChannelError::ThreadEpoch { current } => FileError::ChatThreadEpoch { current },
            ChannelError::NotFound => FileError::NotFound,
            ChannelError::Invalid(message) => FileError::Invalid(message),
        }
    }
}
