use axum::response::Response;

use super::extract::ApiQuery;

use super::{Context, Result, WorkspaceAction, dto, feed};
use crate::channels::{self, Channel, Channels, Membership, Message};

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
                Ok(dto::ChannelAgentActivity {
                    agent_id: row.agent_id,
                    delivery_id: row.delivery_id,
                    status: if row.live {
                        dto::ChannelAgentActivityStatus::Thinking
                    } else {
                        dto::ChannelAgentActivityStatus::Failed
                    },
                    retryable: crate::dispatch::retryable_reason(row.reason.as_deref()),
                    reason: row.reason,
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
    #[serde(default)]
    after_seq: i64,
    limit: Option<i64>,
}

pub(super) async fn history(
    ctx: Context,
    ApiQuery(query): ApiQuery<HistoryQuery>,
) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let (channel, messages) = ctx
        .service()
        .snapshot_history(
            &mut tx,
            ctx.scope,
            ctx.caller(),
            ctx.channel()?,
            query.after_seq,
            query.limit.unwrap_or(50),
        )
        .await?;
    let messages = messages
        .into_iter()
        .map(message_dto)
        .collect::<Result<Vec<_>>>()?;
    Ok(feed::snapshot(
        tx,
        cursor,
        dto::ChannelHistory {
            channel: channel_dto(channel)?,
            messages,
        },
    )
    .await?)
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

pub(crate) fn channel_dto(channel: Channel) -> Result<dto::Channel> {
    Ok(dto::Channel {
        id: channel.id,
        kind: match channel.kind {
            channels::Kind::Public => dto::ChannelKind::Public,
            channels::Kind::Private => dto::ChannelKind::Private,
            channels::Kind::Dm => dto::ChannelKind::Dm,
            channels::Kind::HumanDm => dto::ChannelKind::HumanDm,
        },
        name: channel.name,
        topic: channel.topic,
        instructions: channel.instructions,
        project_id: channel.project_id,
        is_default: channel.is_default,
        posting_policy: channel.posting_policy.map(|policy| match policy {
            channels::PostingPolicy::AllMembers => dto::PostingPolicy::AllMembers,
            channels::PostingPolicy::WritersOnly => dto::PostingPolicy::WritersOnly,
            channels::PostingPolicy::ManagersOnly => dto::PostingPolicy::ManagersOnly,
        }),
        thread_epoch: channel.thread_epoch,
        revision: channel.revision,
        effective_loop_guard: None,
        loop_guard_warning_override: channel.loop_guard_warning_override,
        loop_guard_hard_stop_override: channel.loop_guard_hard_stop_override,
        dm_user_account_id: channel.dm_user_account_id,
        dm_agent_id: channel.dm_agent_id,
        human_low_account_id: channel.human_low_account_id,
        human_high_account_id: channel.human_high_account_id,
        archived_at: channel.archived_at.map(feed::timestamp).transpose()?,
        created_at: feed::timestamp(channel.created_at)?,
        updated_at: feed::timestamp(channel.updated_at)?,
    })
}

const fn member_dto(member: Membership) -> dto::ChannelMember {
    dto::ChannelMember {
        account_id: member.account_id,
        agent_id: member.agent_id,
        role: match member.role {
            channels::Role::Manager => dto::ChannelRole::Manager,
            channels::Role::Member => dto::ChannelRole::Member,
        },
    }
}

const fn policy_dto(policy: channels::CreationPolicy) -> dto::CreationPolicy {
    match policy {
        channels::CreationPolicy::MembersAndAdmins => dto::CreationPolicy::MembersAndAdmins,
        channels::CreationPolicy::AdminsOnly => dto::CreationPolicy::AdminsOnly,
    }
}

pub(crate) fn message_dto(message: Message) -> Result<dto::Message> {
    Ok(dto::Message {
        id: message.id,
        channel_id: message.channel_id,
        seq: message.seq,
        entry_kind: match message.entry_kind {
            channels::EntryKind::Message => dto::MessageEntryKind::Message,
            channels::EntryKind::ContextDivider => dto::MessageEntryKind::ContextDivider,
        },
        thread_epoch: message.thread_epoch,
        author_account_id: message.author_account_id,
        author_principal_id: message.author_principal_id,
        body: message.body,
        mentioned_account_ids: message.mentioned_account_ids,
        mentioned_agent_ids: message.mentioned_agent_ids,
        edited_by_account_id: message.edited_by_account_id,
        edited_by_principal_id: message.edited_by_principal_id,
        revision: message.revision,
        deleted_at: message.deleted_at.map(feed::timestamp).transpose()?,
        created_at: feed::timestamp(message.created_at)?,
        edited_at: message.edited_at.map(feed::timestamp).transpose()?,
        linked_cards: message
            .linked_cards
            .into_iter()
            .map(|card| dto::MessageLinkedCard {
                card_id: card.card_id,
                card_number: card.card_number,
                title: card.title,
                column_category: super::super::kanban::read::category_dto(card.column_category),
                board_id: card.board_id,
                archived: card.archived,
            })
            .collect(),
        link_locations: message
            .link_locations
            .into_iter()
            .map(|link| dto::MessageLinkLocation {
                card_id: link.card_id,
                source: match link.source {
                    channels::LinkSource::Explicit => dto::MessageLinkSource::Explicit,
                    channels::LinkSource::BodyRef => dto::MessageLinkSource::BodyRef,
                    channels::LinkSource::CreatedFromMessage => {
                        dto::MessageLinkSource::CreatedFromMessage
                    }
                },
            })
            .collect(),
    })
}
