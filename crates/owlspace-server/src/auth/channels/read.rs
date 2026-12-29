use axum::response::Response;

use super::extract::ApiQuery;

use super::{Context, Result, WorkspaceAction, dto, feed, required};
use crate::channels::{
    self, Channel, ChannelError, Channels, HistorySlice, HistoryWindow, Membership, Message,
};
use crate::{
    auth::AuthError,
    discussion::{LIST_BYTES, page_prefix},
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
    let (effective_project_id, project_source) = if channel.kind == channels::Kind::Dm {
        let (project, source) =
            crate::dispatch::channel_project(&mut tx, ctx.scope, channel.id).await?;
        (project, Some(source))
    } else {
        (None, None)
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
            effective_project_id,
            project_source,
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
                crate::auth::files::Surface::Machine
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
        crate::auth::files::Surface::Browser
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

pub(crate) fn history_page(slice: HistorySlice, budget: usize) -> Result<dto::ChannelHistory> {
    let backwards = slice.window.backwards();
    let mut page = dto::ChannelHistory {
        channel: channel_dto(slice.channel)?,
        messages: Vec::new(),
        has_earlier: slice.earlier,
        has_more: false,
        next_after_seq: None,
        first_unread_seq: slice.first_unread_seq,
    };
    let base = serde_json::to_vec(&page)
        .map_err(|_| AuthError::Internal)?
        .len();
    page.messages = slice
        .messages
        .into_iter()
        .map(|(mut row, projection, metadata_truncated)| {
            let mut metadata = message_metadata(&mut row)?;
            if let Some(mentions) = &slice.mentions
                && !metadata_truncated
                && metadata.deleted_at.is_none()
                && matches!(metadata.entry_kind, dto::MessageEntryKind::Message)
            {
                metadata.mention_deliveries = dispatch::mention_deliveries(
                    mentions,
                    metadata.id,
                    &metadata.mentioned_agent_ids,
                );
            }
            Ok(dto::MessageSummary {
                metadata_truncated,
                metadata,
                projection,
            })
        })
        .collect::<Result<_>>()?;
    let envelope = |next: Option<&dto::MessageSummary>| {
        if backwards {
            base
        } else {
            next.map_or(base, |row| base - 5 + row.metadata.seq.to_string().len())
        }
    };
    let mut count = page_prefix(&page.messages, slice.continuation, budget, envelope)
        .map_err(|_| AuthError::Internal)?;
    if count == 0
        && let Some(row) = page.messages.first_mut()
    {
        // Preserve the row and its body projection if its relationships cannot fit even alone.
        row.metadata_truncated = true;
        row.metadata.mentioned_account_ids.clear();
        row.metadata.mentioned_agent_ids.clear();
        row.metadata.linked_cards.clear();
        row.metadata.link_locations.clear();
        row.metadata.mention_deliveries.clear();
        count = page_prefix(&page.messages, slice.continuation, budget, envelope)
            .map_err(|_| AuthError::Internal)?;
        if count == 0 {
            return Err(AuthError::Internal.into());
        }
    }
    let continues = slice.continuation || count < page.messages.len();
    page.messages.truncate(count);
    if backwards {
        page.has_earlier = continues;
        page.messages.reverse();
    } else if continues {
        page.has_more = true;
        page.next_after_seq = page.messages.last().map(|row| row.metadata.seq);
    }
    Ok(page)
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
        crate::auth::files::Surface::Browser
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
        tag_keys: channel
            .tags
            .iter()
            .map(|tag| channels::tag_key(tag))
            .collect(),
        tags: channel.tags,
        instructions: channel.instructions,
        project_id: channel.project_id,
        is_default: channel.is_default,
        default_response_agent_id: channel.default_response_agent_id,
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
        dm_agent_name: channel.dm_agent_name,
        dm_agent_removed: channel.dm_agent_removed,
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

pub(crate) fn message_dto(mut message: Message) -> Result<dto::Message> {
    let metadata = message_metadata(&mut message)?;
    Ok(dto::Message {
        metadata,
        body: message.body,
    })
}

fn message_metadata(message: &mut Message) -> Result<dto::MessageMetadata> {
    Ok(dto::MessageMetadata {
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
        mentioned_account_ids: std::mem::take(&mut message.mentioned_account_ids),
        mentioned_agent_ids: std::mem::take(&mut message.mentioned_agent_ids),
        mention_deliveries: Vec::new(),
        reply_to_message_id: message.reply_to_message_id,
        edited_by_account_id: message.edited_by_account_id,
        edited_by_principal_id: message.edited_by_principal_id,
        revision: message.revision,
        deleted_at: message.deleted_at.map(feed::timestamp).transpose()?,
        created_at: feed::timestamp(message.created_at)?,
        edited_at: message.edited_at.map(feed::timestamp).transpose()?,
        linked_cards: std::mem::take(&mut message.linked_cards)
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
        link_locations: std::mem::take(&mut message.link_locations)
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
