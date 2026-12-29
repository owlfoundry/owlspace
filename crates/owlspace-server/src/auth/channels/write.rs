use axum::{
    Extension, Json,
    http::{HeaderMap, StatusCode},
};
use url::Url;
use uuid::Uuid;

use super::{
    AuthError, ChannelError, Command, Committed, Context, Result, dto,
    extract::{ApiJson, ApiQuery},
    idempotency_key, optional_idempotency_key,
    read::{channel_dto, message_dto},
    required,
};
use crate::{
    authority::AuthorityError,
    channels::{
        Caller, ChannelFields, Content, CreationPolicy, Kind, MessageEdit, MessageTarget,
        Participant, PostingPolicy, Role,
    },
    files::{SpaceFiles, chat::AttachmentUpload},
    kanban::links::CardLinkScope,
};

pub(super) async fn create(
    ctx: Context,
    ApiJson(body): ApiJson<dto::CreateChannel>,
) -> Result<(StatusCode, Json<dto::Channel>)> {
    let kind = match body.kind {
        dto::ChannelVisibility::Public => Kind::Public,
        dto::ChannelVisibility::Private => Kind::Private,
    };
    let committed = ctx
        .service()
        .create_with_tags(
            ctx.scope,
            ctx.caller(),
            kind,
            fields(body.fields),
            body.tags.unwrap_or_default(),
        )
        .await?;
    committed.hint(&ctx.feed.jobs, &ctx.auth).await;
    Ok((StatusCode::CREATED, channel_result(committed)?))
}

pub(super) async fn resume_guard(
    ctx: Context,
    headers: HeaderMap,
) -> std::result::Result<StatusCode, crate::dispatch::PolicyError> {
    use crate::auth::dispatch::{human_caller, resume_key};
    crate::dispatch::DispatchPolicies::new(&ctx.auth)
        .resume_channel_guard(
            human_caller(&ctx.credential)?,
            ctx.scope,
            ctx.path
                .channel
                .ok_or(crate::dispatch::PolicyError::NotFound)?,
            &resume_key(&headers)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn require_human(ctx: &Context) -> Result<()> {
    if matches!(ctx.caller(), Caller::Agent(_)) {
        return Err(AuthorityError::Denied.into());
    }
    Ok(())
}

pub(super) async fn update(
    ctx: Context,
    ApiJson(body): ApiJson<dto::UpdateChannel>,
) -> Result<Json<dto::Channel>> {
    require_human(&ctx)?;
    let command = match body {
        dto::UpdateChannel::Update {
            expected_revision,
            fields: input,
            tags,
        } => match tags {
            Some(tags) => Command::SettingsWithTags {
                expected_revision,
                fields: fields(input),
                tags,
            },
            None => Command::Settings {
                expected_revision,
                fields: fields(input),
            },
        },
        dto::UpdateChannel::SetMetadata {
            expected_revision,
            name,
            tags,
        } => Command::SetMetadata {
            expected_revision,
            name,
            tags,
        },
        dto::UpdateChannel::MakePrivate { expected_revision } => {
            Command::MakePrivate { expected_revision }
        }
        dto::UpdateChannel::Archive { expected_revision } => Command::Archive { expected_revision },
        dto::UpdateChannel::SetProject {
            expected_revision,
            project_id,
        } => Command::SetProject {
            expected_revision,
            project_id,
        },
    };
    channel_result(ctx.apply(command).await?)
}

pub(super) async fn put_member(
    ctx: Context,
    ApiJson(body): ApiJson<dto::SetChannelMember>,
) -> Result<StatusCode> {
    require_human(&ctx)?;
    let participant = participant(&ctx)?;
    ctx.apply(Command::SetMember {
        participant,
        role: match body.role {
            dto::ChannelRole::Manager => Role::Manager,
            dto::ChannelRole::Member => Role::Member,
        },
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove_member(ctx: Context) -> Result<StatusCode> {
    require_human(&ctx)?;
    let participant = participant(&ctx)?;
    ctx.apply(Command::RemoveMember(participant)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn open_dm(ctx: Context) -> Result<Json<dto::Channel>> {
    let committed = ctx
        .service()
        .open_dm(ctx.scope, ctx.caller(), required(ctx.path.agent)?)
        .await?;
    committed.hint(&ctx.feed.jobs, &ctx.auth).await;
    channel_result(committed)
}

pub(super) async fn open_human_dm(ctx: Context) -> Result<axum::response::Response> {
    let committed = ctx
        .service()
        .open_human_dm(ctx.scope, ctx.caller(), required(ctx.path.account)?)
        .await?;
    committed.hint(&ctx.feed.jobs, &ctx.auth).await;
    super::read::channel_snapshot(&ctx, committed.channel_id).await
}

pub(super) async fn policies(
    ctx: Context,
    ApiJson(body): ApiJson<dto::ChannelCreationPolicy>,
) -> Result<Json<dto::ChannelCreationPolicy>> {
    let general = ctx
        .service()
        .set_creation_policies(
            ctx.scope,
            ctx.caller(),
            policy(body.public),
            policy(body.private),
        )
        .await?;
    if let Some(general) = general {
        ctx.hint(general).await;
    }
    Ok(Json(body))
}

pub(super) async fn mark_read(
    ctx: Context,
    ApiJson(body): ApiJson<dto::ChannelReadCursor>,
) -> Result<Json<dto::ChannelReadCursor>> {
    let channel = ctx.channel()?;
    let (last_read_message_seq, advanced_account) = ctx
        .service()
        .mark_read_seq(ctx.scope, ctx.caller(), channel, body.last_read_message_seq)
        .await?;
    hint_personal_channels(&ctx, advanced_account).await;
    Ok(Json(dto::ChannelReadCursor {
        last_read_message_seq,
    }))
}

pub(super) async fn set_dm_visibility(
    ctx: Context,
    ApiJson(body): ApiJson<dto::SetDmVisibility>,
) -> Result<StatusCode> {
    let account = ctx
        .service()
        .set_dm_visibility(
            ctx.scope,
            ctx.caller(),
            ctx.channel()?,
            body.hidden,
            body.through_seq,
        )
        .await?;
    hint_personal_channels(&ctx, account).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn hint_personal_channels(ctx: &Context, account: Option<Uuid>) {
    if let Some(account) = account
        && let Err(error) = ctx
            .feed
            .jobs
            .push_account_hint(ctx.scope, account, "channels")
            .await
    {
        tracing::warn!(%error, "could not publish personal Channel invalidation");
    }
}

pub(super) async fn reset(
    ctx: Context,
    ApiJson(body): ApiJson<dto::ExpectedThreadEpoch>,
) -> Result<Json<dto::MessageMutation>> {
    require_human(&ctx)?;
    let committed = ctx
        .apply(Command::Reset {
            expected_thread_epoch: body.expected_thread_epoch,
        })
        .await?;
    message_result(committed)
}

pub(super) async fn send_dm_to_member(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::SendDmToMember>,
) -> Result<(StatusCode, Json<dto::MessageMutation>)> {
    let content = Content {
        body: body.body,
        mentioned_account_ids: body.mentioned_account_ids,
        mentioned_agent_ids: body.mentioned_agent_ids,
        ..Content::default()
    };
    let origin = Url::parse(&ctx.auth.origin).map_err(|_| AuthError::Internal)?;
    let org = ctx.scope.organization_id.to_string();
    let workspace = ctx.scope.workspace_id.to_string();
    let committed = ctx
        .service()
        .with_link_scope(CardLinkScope {
            origin: &origin,
            base_path: ctx.auth.base_path.trim_end_matches('/'),
            organization: (!ctx.auth.authority().authorizer().single_organization())
                .then_some(&org),
            workspace: &workspace,
        })
        .send_dm_to_member(
            ctx.scope,
            ctx.caller(),
            required(ctx.path.account)?,
            content,
            idempotency_key(&headers)?,
        )
        .await?;
    committed.hint(&ctx.feed.jobs, &ctx.auth).await;
    Ok((StatusCode::CREATED, message_result(committed)?))
}

pub(super) async fn append(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::CreateMessage>,
) -> Result<(StatusCode, Json<dto::MessageMutation>)> {
    let target = MessageTarget::Append {
        expected_thread_epoch: body.expected_thread_epoch,
    };
    Ok((
        StatusCode::CREATED,
        write_message(
            &ctx,
            files.as_deref(),
            &headers,
            target,
            body.reply_to_message_id,
            body.fields,
        )
        .await?,
    ))
}

pub(super) async fn edit(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::EditMessage>,
) -> Result<Json<dto::MessageMutation>> {
    let target = MessageTarget::Edit {
        message_id: required(ctx.path.message)?,
        expected_revision: body.expected_revision,
    };
    write_message(&ctx, files.as_deref(), &headers, target, None, body.fields).await
}

pub(super) async fn remove(
    ctx: Context,
    ApiQuery(body): ApiQuery<owlspace_types::kanban::ExpectedRevision>,
) -> Result<StatusCode> {
    let message_id = required(ctx.path.message)?;
    ctx.apply(Command::Delete {
        message_id,
        expected_revision: body.expected_revision,
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn write_message(
    ctx: &Context,
    files: Option<&SpaceFiles>,
    headers: &HeaderMap,
    target: MessageTarget,
    reply_to_message_id: Option<Uuid>,
    mut body: dto::MessageFields,
) -> Result<Json<dto::MessageMutation>> {
    let channel_id = ctx.channel()?;
    let attachments: Vec<_> = body
        .upload_intent_ids
        .into_iter()
        .map(|intent_id| AttachmentUpload {
            intent_id,
            filename: body
                .filenames
                .remove(&intent_id)
                .unwrap_or_else(|| "attachment".into()),
        })
        .collect();
    if !body.filenames.is_empty() {
        return Err(ChannelError::Invalid(
            "filename requires a matching upload intent ID",
        ));
    }
    let content = Content {
        reply_to_message_id,
        body: body.body,
        mentioned_account_ids: body.mentioned_account_ids,
        mentioned_agent_ids: body.mentioned_agent_ids,
        card_ids: body.card_ids,
        card_numbers: body.card_numbers,
    };
    let origin = Url::parse(&ctx.auth.origin).map_err(|_| AuthError::Internal)?;
    let (org, workspace) = (
        ctx.scope.organization_id.to_string(),
        ctx.scope.workspace_id.to_string(),
    );
    let organization =
        (!ctx.auth.authority().authorizer().single_organization()).then_some(org.as_str());
    let service = ctx.service().with_link_scope(CardLinkScope {
        origin: &origin,
        base_path: ctx.auth.base_path.trim_end_matches('/'),
        organization,
        workspace: &workspace,
    });
    let committed = if attachments.is_empty() {
        let command = match target {
            MessageTarget::Append {
                expected_thread_epoch,
            } => Command::Append {
                expected_thread_epoch,
                content,
            },
            MessageTarget::Edit {
                message_id,
                expected_revision,
            } => Command::Edit {
                message_id,
                expected_revision,
                content,
            },
        };
        service
            .apply_command(
                ctx.scope,
                ctx.caller(),
                channel_id,
                command,
                optional_idempotency_key(headers)?,
            )
            .await?
    } else {
        let key = idempotency_key(headers);
        if files.is_none() || key.is_err() {
            service
                .require_attachment_writer(ctx.scope, ctx.caller())
                .await?;
        }
        let files = files.ok_or(ChannelError::Invalid("Chat Files are not configured"))?;
        service
            .write_message(
                files,
                ctx.scope,
                ctx.caller(),
                MessageEdit {
                    channel_id,
                    target,
                    idempotency_key: key?,
                    content,
                    attachments,
                },
            )
            .await?
    };
    committed.hint(&ctx.feed.jobs, &ctx.auth).await;
    message_result(committed)
}

fn channel_result(committed: Committed) -> Result<Json<dto::Channel>> {
    let mut channel = channel_dto(committed.channel.ok_or(AuthError::Internal)?)?;
    channel.effective_loop_guard = committed.effective_loop_guard.map(|policy| {
        crate::auth::dispatch::effective_guard(
            policy,
            owlspace_types::dispatch::LoopGuardSource::Channel,
        )
    });
    Ok(Json(channel))
}

fn message_result(committed: Committed) -> Result<Json<dto::MessageMutation>> {
    Ok(Json(message_mutation(committed)?))
}

pub(crate) fn message_mutation(committed: Committed) -> Result<dto::MessageMutation> {
    Ok(dto::MessageMutation {
        id: committed.message_id.ok_or(AuthError::Internal)?,
        channel_id: committed.channel_id,
        revision: committed.revision,
        message: committed.message.map(message_dto).transpose()?,
    })
}

fn participant(ctx: &Context) -> Result<Participant> {
    let id = required(ctx.path.id)?;
    Ok(match required(ctx.path.kind)? {
        dto::ChannelMemberKind::Human => Participant::Human(id),
        dto::ChannelMemberKind::Agent => Participant::Agent(id),
    })
}

fn fields(fields: dto::ChannelFields) -> ChannelFields {
    ChannelFields {
        default_response_agent_id: fields.default_response_agent_id,
        name: fields.name,
        topic: fields.topic,
        instructions: fields.instructions,
        project_id: fields.project_id,
        posting_policy: match fields.posting_policy {
            dto::PostingPolicy::AllMembers => PostingPolicy::AllMembers,
            dto::PostingPolicy::WritersOnly => PostingPolicy::WritersOnly,
            dto::PostingPolicy::ManagersOnly => PostingPolicy::ManagersOnly,
        },
        loop_guard_warning_override: fields.loop_guard_warning_override,
        loop_guard_hard_stop_override: fields.loop_guard_hard_stop_override,
    }
}

const fn policy(policy: dto::CreationPolicy) -> CreationPolicy {
    match policy {
        dto::CreationPolicy::MembersAndAdmins => CreationPolicy::MembersAndAdmins,
        dto::CreationPolicy::AdminsOnly => CreationPolicy::AdminsOnly,
    }
}
