//! Channel and message projections shared by Browser, Machine, and MCP reads.

use owlspace_types::channels as dto;

use crate::{auth::AuthError, discussion::page_prefix, dispatch, feed};

use super::{self as channels, Channel, HistorySlice, Membership, Message, Result};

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

pub(super) const fn member_dto(member: Membership) -> dto::ChannelMember {
    dto::ChannelMember {
        account_id: member.account_id,
        agent_id: member.agent_id,
        role: match member.role {
            channels::Role::Manager => dto::ChannelRole::Manager,
            channels::Role::Member => dto::ChannelRole::Member,
        },
    }
}

pub(super) const fn policy_dto(policy: channels::CreationPolicy) -> dto::CreationPolicy {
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
                column_category: crate::kanban::projection::category_dto(card.column_category),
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
