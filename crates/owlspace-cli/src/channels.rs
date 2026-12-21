use std::{collections::BTreeMap, path::PathBuf};

use clap::{Args, Subcommand};
use owlspace_client::{ChannelHistoryQuery, ClientError, WorkspaceClient};
use owlspace_types::{channels as dto, discussion::DetailQuery};
use uuid::Uuid;

use crate::{
    Failure, Result, cards, encode, request_file,
    scope::{Authority, Context, Workspace, with_workspace},
    shortcuts::{self, Directory, Peer},
};

#[derive(Subcommand)]
pub(super) enum Command {
    List,
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        #[arg(long)]
        request: PathBuf,
    },
    #[command(subcommand)]
    Members(Members),
    MarkRead {
        #[arg(long)]
        last_read_message_seq: i64,
    },
    DmAgent {
        agent: Uuid,
    },
    DmHuman {
        account: Uuid,
    },
    DeleteMessage {
        message: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
    ResumeGuard {
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    /// Send to a Channel or --dm peer. Agents can start a DM with a member by name or account ID.
    #[command(name = "+send")]
    SendShortcut(SendShortcut),
    #[command(name = "+history")]
    HistoryShortcut(HistoryShortcut),
    History {
        #[arg(long)]
        after_seq: Option<i64>,
        #[arg(long, conflicts_with = "after_seq")]
        before_seq: Option<i64>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Read a full Channel message, optionally at a specific revision.
    Message {
        message: Uuid,
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        expected_revision: Option<i64>,
    },
    Send {
        #[arg(long)]
        reply_to_message_id: Option<Uuid>,
        #[arg(long)]
        expected_thread_epoch: i64,
        #[command(flatten)]
        fields: Message,
    },
    Edit {
        message: Uuid,
        #[arg(long)]
        expected_revision: i64,
        #[command(flatten)]
        fields: Message,
    },
    ResetThread {
        #[arg(long)]
        expected_thread_epoch: i64,
    },
    /// Create a Card linked to the selected source Channel message.
    CreateCard {
        message: Uuid,
        #[command(flatten)]
        card: cards::CardCreateArgs,
    },
}

#[derive(Subcommand)]
pub(super) enum Members {
    Add {
        #[arg(value_parser = crate::wire_enum::<dto::ChannelMemberKind>)]
        kind: dto::ChannelMemberKind,
        id: Uuid,
        #[arg(long, value_parser = crate::wire_enum::<dto::ChannelRole>, default_value = "member")]
        role: dto::ChannelRole,
    },
    Remove {
        #[arg(value_parser = crate::wire_enum::<dto::ChannelMemberKind>)]
        kind: dto::ChannelMemberKind,
        id: Uuid,
    },
}

#[derive(Args)]
pub(super) struct SendShortcut {
    #[arg(long, conflicts_with = "dm")]
    reply_to_message_id: Option<Uuid>,
    #[arg(long, conflicts_with = "channel")]
    dm: Option<String>,
    #[arg(long)]
    body: String,
    #[arg(long)]
    idempotency_key: Option<String>,
}

#[derive(Args)]
pub(super) struct HistoryShortcut {
    #[arg(long, conflicts_with = "channel")]
    dm: Option<String>,
    #[arg(long)]
    limit: Option<i64>,
    #[arg(long)]
    after_seq: Option<i64>,
    #[arg(long, conflicts_with = "after_seq")]
    before_seq: Option<i64>,
}

#[derive(Args)]
pub(super) struct Message {
    #[arg(long)]
    body: String,
    #[arg(long)]
    idempotency_key: Option<String>,
    #[arg(long = "mention-account")]
    mentioned_accounts: Vec<Uuid>,
    #[arg(long = "mention-agent")]
    mentioned_agents: Vec<Uuid>,
    #[arg(long = "link-card", value_parser = cards::card_id)]
    card_links: Vec<String>,
}

impl Message {
    fn fields(self) -> (Option<String>, dto::MessageFields) {
        let (card_ids, card_numbers) = cards::card_links(&self.card_links);
        (
            self.idempotency_key,
            dto::MessageFields {
                body: self.body,
                mentioned_account_ids: self.mentioned_accounts,
                mentioned_agent_ids: self.mentioned_agents,
                card_ids,
                card_numbers,
                upload_intent_ids: Vec::new(),
                filenames: BTreeMap::new(),
            },
        )
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let command = match command {
        Command::SendShortcut(args) => return send_shortcut(context, args).await,
        Command::HistoryShortcut(args) => return history_shortcut(context, args).await,
        command => command,
    };
    if matches!(
        &command,
        Command::Create { .. }
            | Command::Update { .. }
            | Command::Members(_)
            | Command::MarkRead { .. }
            | Command::DmAgent { .. }
            | Command::DmHuman { .. }
            | Command::ResumeGuard { .. }
            | Command::ResetThread { .. }
    ) {
        let Workspace::Pat(client) = context.workspace(true, Authority::Human).await? else {
            return Err(ClientError::CredentialScope.into());
        };
        return match command {
            Command::Create { request } => {
                encode(client.create_channel(&request_file(&request)?).await?)
            }
            Command::Update { request } => encode(
                client
                    .update_channel(context.channel()?, &request_file(&request)?)
                    .await?,
            ),
            Command::Members(Members::Add { kind, id, role }) => encode(
                client
                    .set_channel_member(
                        context.channel()?,
                        kind,
                        id,
                        &dto::SetChannelMember { role },
                    )
                    .await?,
            ),
            Command::Members(Members::Remove { kind, id }) => encode(
                client
                    .remove_channel_member(context.channel()?, kind, id)
                    .await?,
            ),
            Command::MarkRead {
                last_read_message_seq,
            } => encode(
                client
                    .mark_channel_read(
                        context.channel()?,
                        &dto::ChannelReadCursor {
                            last_read_message_seq,
                        },
                    )
                    .await?,
            ),
            Command::DmAgent { agent } => encode(client.open_agent_dm(agent).await?),
            Command::DmHuman { account } => encode(client.open_human_dm(account).await?),
            Command::ResumeGuard { idempotency_key } => encode(
                client
                    .resume_channel_guard(context.channel()?, idempotency_key.as_deref())
                    .await?,
            ),
            Command::ResetThread {
                expected_thread_epoch,
            } => encode(
                client
                    .reset_channel_thread(
                        context.channel()?,
                        &dto::ExpectedThreadEpoch {
                            expected_thread_epoch,
                        },
                    )
                    .await?,
            ),
            _ => unreachable!("classified Human command"),
        };
    }
    let channel = if matches!(command, Command::List) {
        None
    } else {
        Some(context.channel()?)
    };
    let write = !matches!(
        command,
        Command::List | Command::History { .. } | Command::Message { .. }
    );
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => execute(context, client, command, channel).await)
}

async fn execute<C>(
    context: &mut Context<'_>,
    client: &WorkspaceClient<C>,
    command: Command,
    channel: Option<Uuid>,
) -> Result {
    if let Command::List = command {
        return encode(client.list_channels().await?);
    }
    let channel = channel.expect("non-list commands require a Channel");
    match command {
        Command::List
        | Command::ResetThread { .. }
        | Command::Create { .. }
        | Command::Update { .. }
        | Command::Members(_)
        | Command::MarkRead { .. }
        | Command::DmAgent { .. }
        | Command::DmHuman { .. }
        | Command::ResumeGuard { .. }
        | Command::SendShortcut(_)
        | Command::HistoryShortcut(_) => unreachable!("handled separately"),
        Command::DeleteMessage {
            message,
            expected_revision,
        } => encode(
            client
                .delete_channel_message(channel, message, expected_revision)
                .await?,
        ),
        Command::History {
            after_seq,
            before_seq,
            limit,
        } => encode(
            client
                .channel_history(
                    channel,
                    &ChannelHistoryQuery {
                        after_seq,
                        before_seq,
                        limit,
                    },
                )
                .await?,
        ),
        Command::Message {
            message,
            expected_revision,
        } => encode(
            client
                .get_channel_message(channel, message, &DetailQuery { expected_revision })
                .await?,
        ),
        Command::Send {
            reply_to_message_id,
            expected_thread_epoch,
            fields,
        } => {
            let (key, fields) = fields.fields();
            context.announce("Send Channel message");
            encode(
                client
                    .send_channel_message(
                        channel,
                        key.as_deref(),
                        &dto::CreateMessage {
                            reply_to_message_id,
                            expected_thread_epoch,
                            fields,
                        },
                    )
                    .await?,
            )
        }
        Command::Edit {
            message,
            expected_revision,
            fields,
        } => {
            let (key, fields) = fields.fields();
            context.announce("Edit Channel message");
            encode(
                client
                    .edit_channel_message(
                        channel,
                        message,
                        key.as_deref(),
                        &dto::EditMessage {
                            expected_revision,
                            fields,
                        },
                    )
                    .await?,
            )
        }
        Command::CreateCard { message, card } => {
            let board = context.board(client, true).await?;
            let request = card.request(Some(channel), Some(message));
            context.announce("Create Card from Channel message");
            encode(client.create_card_from_message(board, &request).await?)
        }
    }
}

enum Destination {
    Channel { id: Uuid, epoch: i64 },
    Member(Uuid),
}

#[expect(
    clippy::too_many_lines,
    reason = "one exact Channel or DM resolution path"
)]
async fn select_shortcut_channel(
    context: &mut Context<'_>,
    workspace: &Workspace,
    dm: Option<&str>,
    allow_open: bool,
) -> Result<Destination> {
    let selected = context.options.channel.as_deref();
    if selected.is_some() == dm.is_some() {
        return Err(Failure::input(
            "channel_required",
            "Select exactly one --channel or --dm.",
        ));
    }
    let channel = if let Some(selector) = selected {
        let id = if let Ok(id) = selector.parse() {
            id
        } else {
            let channels = with_workspace!(workspace, client => client.list_channels().await?);
            shortcuts::unique(
                "Channel",
                selector,
                channels.iter().filter_map(|entry| {
                    entry
                        .channel
                        .name
                        .as_deref()
                        .map(|name| (entry.channel.id, name, entry.channel.id))
                }),
            )?
        };
        with_workspace!(workspace, client => client.get_channel(id).await?.channel)
    } else {
        let selector = dm.expect("exactly one selector");
        let mut channels = with_workspace!(workspace, client => client.list_channels().await?);
        channels.retain(|entry| {
            entry.channel.archived_at.is_none()
                && matches!(
                    entry.channel.kind,
                    dto::ChannelKind::Dm | dto::ChannelKind::HumanDm
                )
        });
        if let Some(index) = selector
            .parse::<Uuid>()
            .ok()
            .and_then(|id| channels.iter().position(|c| c.channel.id == id))
        {
            channels.swap_remove(index).channel
        } else {
            let directory = with_workspace!(workspace, client => Directory::load(client).await?);
            let peer = directory.peer(selector)?;
            let existing: Vec<_> = channels
                .into_iter()
                .filter(|entry| {
                    let channel = &entry.channel;
                    match peer {
                        Peer::Agent(agent) => channel.dm_agent_id == Some(agent.agent_id),
                        Peer::Human(human) => {
                            !human.is_self
                                && [
                                    channel.dm_user_account_id,
                                    channel.human_low_account_id,
                                    channel.human_high_account_id,
                                ]
                                .contains(&Some(human.account_id))
                        }
                    }
                })
                .map(|entry| entry.channel)
                .collect();
            if existing.is_empty() {
                match (workspace, allow_open, peer) {
                    (Workspace::Agent(_), true, Peer::Human(human)) => {
                        return Ok(Destination::Member(human.account_id));
                    }
                    (Workspace::Pat(client), true, Peer::Human(human)) => {
                        client.open_human_dm(human.account_id).await?.channel
                    }
                    (Workspace::Pat(client), true, Peer::Agent(agent)) => {
                        client.open_agent_dm(agent.agent_id).await?
                    }
                    _ => {
                        return Err(Failure::input(
                            "dm_missing",
                            "No visible DM matches. Use channel +send --dm with a Workspace member to start one.",
                        ));
                    }
                }
            } else {
                let mut existing = existing;
                if existing.len() != 1 {
                    return Err(Failure::input(
                        "scope_ambiguous",
                        format!(
                            "Multiple DMs match; select a Channel ID: {}.",
                            existing
                                .iter()
                                .map(|channel| channel.id.to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
                existing.swap_remove(0)
            }
        }
    };
    context.scope.channel_id = Some(channel.id);
    Ok(Destination::Channel {
        id: channel.id,
        epoch: channel.thread_epoch,
    })
}

async fn send_shortcut(context: &mut Context<'_>, args: SendShortcut) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    // Resolve mentions before opening a DM so an ambiguous mention does not create one.
    let (mentioned_account_ids, mentioned_agent_ids) =
        with_workspace!(&workspace, client => shortcuts::mentions(client, &args.body).await?);
    let key = shortcuts::operation_key(args.idempotency_key, "send");
    let (id, epoch) =
        match select_shortcut_channel(context, &workspace, args.dm.as_deref(), true).await? {
            Destination::Channel { id, epoch } => (id, epoch),
            Destination::Member(account) => {
                let Workspace::Agent(client) = &workspace else {
                    unreachable!()
                };
                let request = dto::SendDmToMember {
                    body: args.body,
                    mentioned_account_ids,
                    mentioned_agent_ids,
                };
                let result = shortcuts::write_result(
                    client.send_dm_to_member(account, &key, &request).await,
                    Some(&key),
                )?;
                context.scope.channel_id = Some(result.channel_id);
                return encode(result);
            }
        };
    let request = dto::CreateMessage {
        reply_to_message_id: args.reply_to_message_id,
        expected_thread_epoch: epoch,
        fields: dto::MessageFields {
            body: args.body,
            mentioned_account_ids,
            mentioned_agent_ids,
            card_ids: None,
            card_numbers: None,
            upload_intent_ids: Vec::new(),
            filenames: BTreeMap::new(),
        },
    };
    with_workspace!(&workspace, client => {
        match shortcuts::write_result(client.send_channel_message(id, Some(&key), &request).await, Some(&key)) {
            Ok(result) => encode(result),
            Err(mut failure) => {
                if failure.reason == "revision_conflict" && let Ok(current) = client.get_channel(id).await {
                    shortcuts::add_state(&mut failure, serde_json::json!(current));
                }
                Err(failure)
            }
        }
    })
}

async fn history_shortcut(context: &mut Context<'_>, args: HistoryShortcut) -> Result {
    let workspace = context.workspace(false, Authority::Workspace).await?;
    let Destination::Channel { id, .. } =
        select_shortcut_channel(context, &workspace, args.dm.as_deref(), false).await?
    else {
        unreachable!()
    };
    with_workspace!(&workspace, client => {
        let history = client.channel_history(id, &ChannelHistoryQuery { after_seq: args.after_seq, before_seq: args.before_seq, limit: args.limit }).await?;
        let directory = Directory::load(client).await?;
        let names: BTreeMap<_, _> = directory.agents.iter().map(|agent| (agent.principal_id, agent.name.as_str()))
            .chain(directory.members.iter().filter_map(|human| human.principal_id.map(|id| (id, human.display_name.as_str())))).collect();
        let accounts: BTreeMap<_, _> = directory.members.iter().map(|human| (human.account_id, human.display_name.as_str())).collect();
        let mut items = Vec::with_capacity(history.messages.len());
        for message in history.messages {
            let name = match message.metadata.author_principal_id {
                Some(agent) => names.get(&agent),
                None => message.metadata.author_account_id.and_then(|id| accounts.get(&id)),
            };
            let mut row = encode(message)?;
            row["author_name"] = encode(name)?;
            items.push(row);
        }
        encode(serde_json::json!({"channel": history.channel, "messages": items, "has_earlier": history.has_earlier,
            "has_more": history.has_more, "next_after_seq": history.next_after_seq}))
    })
}
