use axum::response::Response;

use super::extract::ApiQuery;

use super::{Context, Result, WorkspaceAction, dto, feed, required};
use crate::channels::{
    self, ChannelError, Channels, HistoryWindow,
    projection::{channel_dto, history_page, member_dto, message_dto, policy_dto},
};
use crate::{
    discussion::LIST_BYTES,
    dispatch::{self, MentionAnchor},
};
use owlspace_types::discussion::DetailQuery;

pub(super) async fn list(ctx: Context) -> Result<Response> {
    let (mut tx, cursor, caller) = ctx.read_posting().await?;
    let rows = Channels::snapshot_list(&mut tx, ctx.scope, caller.reader).await?;
    let posting = ctx
        .service()
        .dm_posting(
            &mut tx,
            ctx.scope,
            &caller,
            rows.iter().map(|row| &row.channel),
        )
        .await?;
    let summaries = rows
        .into_iter()
        .map(|row| {
            let can_send = posting.can_send(&caller, &row.channel);
            Ok(dto::ChannelSummary {
                channel: channel_dto(row.channel)?,
                has_unread: row.has_unread,
                has_unread_mention: row.has_unread_mention,
                dm_hidden: row.dm_hidden,
                last_message_seq: row.last_message_seq,
                can_manage: Some(caller.can_write && row.has_management_role),
                can_send,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(feed::snapshot(tx, cursor, summaries).await?)
}

pub(super) async fn channel(ctx: Context) -> Result<Response> {
    channel_snapshot(&ctx, ctx.channel()?).await
}

pub(super) async fn channel_snapshot(ctx: &Context, id: uuid::Uuid) -> Result<Response> {
    let (mut tx, cursor, caller) = ctx.read_posting().await?;
    let (channel, members) =
        Channels::snapshot_channel(&mut tx, ctx.scope, caller.reader, id).await?;
    let posting = ctx
        .service()
        .dm_posting(&mut tx, ctx.scope, &caller, [&channel])
        .await?;
    let can_send = posting.can_send(&caller, &channel);
    let agent_activities = if channel.kind == channels::Kind::HumanDm {
        Vec::new()
    } else {
        crate::dispatch::channel_activities(&mut tx, ctx.scope, channel.id, channel.thread_epoch)
            .await?
            .into_iter()
            .map(|row| {
                let intervention_reason =
                    dispatch::intervention_reason(row.intervention.as_deref());
                let retryable = crate::dispatch::retryable_reason(row.reason.as_deref());
                // Release only public status codes, independent of the Cloud intervention field.
                let reason = row.reason.filter(|reason| {
                    retryable
                        || matches!(
                            reason.as_str(),
                            "business_skip_disabled"
                                | "business_skip_insufficient_capacity"
                                | "business_skip_capacity_contended"
                        )
                });
                Ok(dto::ChannelAgentActivity {
                    agent_id: row.agent_id,
                    delivery_id: row.delivery_id,
                    status: if row.live {
                        dto::ChannelAgentActivityStatus::Thinking
                    } else {
                        dto::ChannelAgentActivityStatus::Failed
                    },
                    phase: match row.phase.as_str() {
                        "queued" => Some(dto::ChannelAgentActivityPhase::Queued),
                        "starting" => Some(dto::ChannelAgentActivityPhase::Starting),
                        "running" => Some(dto::ChannelAgentActivityPhase::Running),
                        "failed" => Some(dto::ChannelAgentActivityPhase::Failed),
                        _ => None,
                    },
                    retryable,
                    reason,
                    intervention_reason,
                    updated_at: feed::timestamp(row.updated_at)?,
                })
            })
            .collect::<Result<Vec<_>>>()?
    };
    let mut channel = channel_dto(channel)?;
    let loop_guard_paused = if matches!(
        channel.kind,
        dto::ChannelKind::Public | dto::ChannelKind::Private
    ) {
        let policy =
            crate::dispatch::effective_guard(&mut tx, ctx.scope, None, Some(channel.id)).await?;
        channel.effective_loop_guard = Some(crate::auth::dispatch::effective_guard(
            policy,
            owlspace_types::dispatch::LoopGuardSource::Channel,
        ));
        Some(
            sqlx::query_scalar(
                "SELECT paused FROM guard_counters WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3)",
            )
            .bind(ctx.scope.organization_id)
            .bind(ctx.scope.workspace_id)
            .bind(channel.id)
            .fetch_optional(&mut *tx)
            .await?
            .unwrap_or(false),
        )
    } else {
        None
    };
    Ok(feed::snapshot(
        tx,
        cursor,
        dto::ChannelSnapshot {
            channel,

            members: members.into_iter().map(member_dto).collect(),
            agent_activities,
            loop_guard_paused,
            can_send,
        },
    )
    .await?)
}

#[derive(serde::Deserialize)]
pub(super) struct HistoryQuery {
    after_seq: Option<i64>,
    before_seq: Option<i64>,
    around_message_id: Option<uuid::Uuid>,
    limit: Option<i64>,
}

pub(super) async fn history(
    ctx: Context,
    ApiQuery(query): ApiQuery<HistoryQuery>,
) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let limit = query.limit.unwrap_or(50);
    let window = match (query.after_seq, query.before_seq, query.around_message_id) {
        (Some(seq), None, None) => HistoryWindow::After(seq),
        (None, Some(seq), None) => HistoryWindow::Before(seq),
        (None, None, Some(id)) => HistoryWindow::FromMessage(id),
        (None, None, None)
            if matches!(
                ctx.credential.surface(),
                crate::files::http::Surface::Machine
            ) =>
        {
            HistoryWindow::After(0)
        }
        (None, None, None) => HistoryWindow::Latest,
        _ => return Err(ChannelError::Invalid("use only one timeline cursor")),
    };
    let mut slice = ctx
        .service()
        .snapshot_history(
            &mut tx,
            ctx.scope,
            ctx.caller(),
            ctx.channel()?,
            window,
            limit,
        )
        .await?;
    if matches!(
        ctx.credential.surface(),
        crate::files::http::Surface::Browser
    ) {
        let sources = slice
            .messages
            .iter()
            .filter_map(|(message, _, truncated)| {
                (!truncated
                    && message.deleted_at.is_none()
                    && !message.mentioned_agent_ids.is_empty())
                .then_some(message.id)
            })
            .collect::<Vec<_>>();
        slice.mentions = Some(
            dispatch::mention_outcomes(
                &mut tx,
                ctx.scope,
                MentionAnchor::Channel(slice.channel.id),
                &sources,
            )
            .await?,
        );
    }
    let page = history_page(slice, LIST_BYTES)?;
    Ok(feed::snapshot(tx, cursor, page).await?)
}

pub(super) async fn message(
    ctx: Context,
    ApiQuery(query): ApiQuery<DetailQuery>,
) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let channel = ctx.channel()?;
    ctx.service()
        .readable_channel(&mut tx, ctx.scope, ctx.caller(), channel)
        .await?;
    let row = Channels::message_detail(
        &mut tx,
        ctx.scope,
        channel,
        required(ctx.path.message)?,
        query.expected_revision,
        true,
    )
    .await?;
    let mut message = message_dto(row)?;
    if matches!(
        ctx.credential.surface(),
        crate::files::http::Surface::Browser
    ) && !message.metadata.mentioned_agent_ids.is_empty()
    {
        let id = message.metadata.id;
        let outcomes =
            dispatch::mention_outcomes(&mut tx, ctx.scope, MentionAnchor::Channel(channel), &[id])
                .await?;
        message.metadata.mention_deliveries =
            dispatch::mention_deliveries(&outcomes, id, &message.metadata.mentioned_agent_ids);
    }
    Ok(feed::snapshot(tx, cursor, message).await?)
}

pub(super) async fn policies(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let (public, private) = channels::management::creation_policies(&mut tx, ctx.scope).await?;
    Ok(feed::snapshot(
        tx,
        cursor,
        dto::ChannelCreationPolicy {
            public: policy_dto(public),
            private: policy_dto(private),
        },
    )
    .await?)
}
