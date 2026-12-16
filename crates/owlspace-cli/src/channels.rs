use std::collections::BTreeMap;

use clap::{Args, Subcommand};
use owlspace_client::{ChannelHistoryQuery, ClientError, WorkspaceClient};
use owlspace_types::{channels as dto, discussion::DetailQuery};
use uuid::Uuid;

use crate::{
    Result, cards, encode,
    scope::{Authority, Context, Workspace, with_workspace},
};

#[derive(Subcommand)]
pub(super) enum Command {
    List,
    History {
        #[arg(long)]
        after_seq: Option<i64>,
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
    let channel = if matches!(command, Command::List) {
        None
    } else {
        Some(context.channel()?)
    };
    let write = !matches!(
        command,
        Command::List | Command::History { .. } | Command::Message { .. }
    );
    if let Command::ResetThread {
        expected_thread_epoch,
    } = command
    {
        let Workspace::Pat(client) = context.workspace(true, Authority::Human).await? else {
            return Err(ClientError::CredentialScope.into());
        };
        context.announce("Reset Channel thread");
        let request = dto::ExpectedThreadEpoch {
            expected_thread_epoch,
        };
        return encode(
            client
                .reset_channel_thread(channel.expect("Channel selected"), &request)
                .await?,
        );
    }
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
        Command::List | Command::ResetThread { .. } => unreachable!("handled separately"),
        Command::History { after_seq, limit } => encode(
            client
                .channel_history(channel, &ChannelHistoryQuery { after_seq, limit })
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
