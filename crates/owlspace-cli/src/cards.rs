use std::{collections::BTreeMap, path::PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use owlspace_client::{CardListQuery, ClientError, WorkspaceClient};
use owlspace_types::{dispatch::DispatchCard, kanban as dto};
use uuid::Uuid;

use crate::{
    Failure, Result, encode, request_file,
    scope::{Authority, Context, Workspace, with_workspace},
    shortcuts,
};

#[derive(Subcommand)]
pub(super) enum Command {
    List(ListFilters),
    Show {
        card: String,
        #[arg(long)]
        include_archived: bool,
    },
    Create {
        #[command(flatten)]
        args: CardCreateArgs,
        /// Link to a message in the explicitly selected --channel.
        #[arg(long)]
        source_message: Option<Uuid>,
    },
    /// Edit a Card using a JSON `UpdateCard` request (including its expected revision).
    Edit {
        card: String,
        #[arg(long)]
        request: PathBuf,
    },
    /// Replace assignees and optionally change the execution Agent.
    Assign {
        card: String,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        run_fence: Option<Uuid>,
        #[arg(long = "principal")]
        principals: Vec<Uuid>,
        #[arg(long, conflicts_with = "clear_execution_agent")]
        execution_agent: Option<Uuid>,
        #[arg(long)]
        clear_execution_agent: bool,
    },
    Dispatch {
        card: String,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        target_agent: Uuid,
        #[arg(long)]
        idempotency_key: String,
    },
    /// Claim Card execution; an Agent claims for itself.
    Claim {
        card: String,
        #[arg(long)]
        expected_revision: i64,
        /// A human selects this claimant.
        #[arg(long)]
        claimant: Option<Uuid>,
    },
    /// Move a Card using a JSON `MoveCard` request with source and destination fences.
    Move {
        card: String,
        #[arg(long)]
        request: PathBuf,
    },
    Block {
        card: String,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        reason: String,
    },
    Resolve {
        card: String,
        gate: Uuid,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long, value_enum)]
        destination: Category,
        #[arg(long)]
        note: Option<String>,
    },
    Comment(Comment),
    /// Hand off work by posting a Card comment.
    Handoff(Comment),
    #[command(subcommand)]
    Deps(Dependencies),
    #[command(subcommand)]
    Artifact(Artifacts),
    Follow {
        card: String,
    },
    Unfollow {
        card: String,
    },
    ResumeGuard {
        card: String,
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    CommentEdit {
        card: String,
        comment: Uuid,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        idempotency_key: String,
    },
    CommentDelete {
        card: String,
        comment: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
    #[command(name = "+my")]
    My,
    #[command(name = "+create")]
    CreateShortcut(shortcuts::CreateCard),
    #[command(name = "+move")]
    MoveShortcut(shortcuts::MoveCard),
    #[command(name = "+assign")]
    AssignShortcut(shortcuts::AssignCard),
    #[command(name = "+dispatch")]
    DispatchShortcut(shortcuts::DispatchCard),
    #[command(name = "+comment")]
    CommentShortcut(shortcuts::CommentCard),
    Activity {
        card: String,
    },
}

#[derive(Args)]
pub(super) struct ListFilters {
    #[arg(long)]
    view_id: Option<String>,
    #[arg(long, value_delimiter = ',', value_parser = crate::wire_enum::<dto::ColumnCategory>)]
    categories: Vec<dto::ColumnCategory>,
    #[arg(long, value_delimiter = ',', value_parser = crate::wire_enum::<dto::Priority>)]
    priorities: Vec<dto::Priority>,
    #[arg(long, value_delimiter = ',')]
    label_ids: Vec<Uuid>,
    #[arg(long, value_parser = crate::wire_enum::<dto::MilestoneMode>)]
    milestone_mode: Option<dto::MilestoneMode>,
    #[arg(long, value_delimiter = ',')]
    milestone_ids: Vec<Uuid>,
    #[arg(long, value_parser = crate::wire_enum::<dto::AssigneeMode>)]
    assignee_mode: Option<dto::AssigneeMode>,
    #[arg(long, value_delimiter = ',')]
    assignee_ids: Vec<Uuid>,
    #[arg(long)]
    has_open_gate: Option<bool>,
    #[arg(long, value_parser = crate::wire_enum::<dto::DependencyState>)]
    dependency_state: Option<dto::DependencyState>,
    #[arg(long)]
    include_archived: bool,
    #[arg(long)]
    completed_within_days: Option<i32>,
    #[arg(long, value_parser = crate::wire_enum::<dto::ViewSort>)]
    sort_by: Option<dto::ViewSort>,
    #[arg(long, value_parser = crate::wire_enum::<dto::SubCardsMode>)]
    sub_cards_mode: Option<dto::SubCardsMode>,
}

impl From<ListFilters> for CardListQuery {
    fn from(args: ListFilters) -> Self {
        Self {
            view_id: args.view_id,
            categories: args.categories,
            priorities: args.priorities,
            label_ids: args.label_ids,
            milestone_mode: args.milestone_mode,
            milestone_ids: args.milestone_ids,
            assignee_mode: args.assignee_mode,
            assignee_ids: args.assignee_ids,
            has_open_gate: args.has_open_gate,
            dependency_state: args.dependency_state,
            include_archived: args.include_archived.then_some(true),
            completed_within_days: args.completed_within_days,
            sort_by: args.sort_by,
            sub_cards_mode: args.sub_cards_mode,
            ..Self::default()
        }
    }
}

#[derive(Subcommand)]
pub(super) enum Dependencies {
    Add(Dependency),
    Remove(Dependency),
}

#[derive(Args)]
pub(super) struct Dependency {
    card: String,
    prerequisite: String,
    #[arg(long)]
    expected_revision: i64,
}

#[derive(Subcommand)]
pub(super) enum Artifacts {
    List {
        card: String,
    },
    Add {
        card: String,
        #[arg(long)]
        request: PathBuf,
    },
    Remove {
        card: String,
        artifact: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Category {
    Backlog,
    Ready,
    Active,
    Review,
    Blocked,
    Done,
    Cancelled,
}

impl From<Category> for dto::ColumnCategory {
    fn from(value: Category) -> Self {
        match value {
            Category::Backlog => Self::Backlog,
            Category::Ready => Self::Ready,
            Category::Active => Self::Active,
            Category::Review => Self::Review,
            Category::Blocked => Self::Blocked,
            Category::Done => Self::Done,
            Category::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Priority {
    None,
    Urgent,
    High,
    Medium,
    Low,
}

impl From<Priority> for dto::Priority {
    fn from(value: Priority) -> Self {
        match value {
            Priority::None => Self::None,
            Priority::Urgent => Self::Urgent,
            Priority::High => Self::High,
            Priority::Medium => Self::Medium,
            Priority::Low => Self::Low,
        }
    }
}

#[derive(Args)]
pub(super) struct CardCreateArgs {
    #[arg(long)]
    title: String,
    #[arg(long, default_value = "")]
    description: String,
    #[arg(long)]
    column: Uuid,
    #[arg(long)]
    expected_board_revision: i64,
    #[arg(long)]
    expected_column_revision: i64,
    #[arg(long, default_value = "0")]
    position: i64,
    #[arg(long)]
    project: Option<Uuid>,
    #[arg(long, value_enum, default_value = "none")]
    priority: Priority,
    #[arg(long)]
    parent: Option<Uuid>,
    #[arg(long)]
    milestone: Option<Uuid>,
    #[arg(long = "label")]
    labels: Vec<Uuid>,
}

impl CardCreateArgs {
    pub fn request(self, channel: Option<Uuid>, message: Option<Uuid>) -> dto::CreateCard {
        dto::CreateCard {
            column_id: self.column,
            revisions: dto::ColumnRevisions {
                expected_board_revision: self.expected_board_revision,
                expected_column_revision: self.expected_column_revision,
            },
            position: self.position,
            source_channel_id: channel,
            source_message_id: message,
            priority: self.priority.into(),
            parent_card_id: self.parent,
            milestone_id: self.milestone,
            label_ids: self.labels,
            fields: dto::CardFields {
                title: self.title,
                description: self.description,
                project_id: self.project,
            },
        }
    }
}

#[derive(Args)]
pub(super) struct Comment {
    card: String,
    #[arg(long)]
    expected_revision: i64,
    #[arg(long)]
    idempotency_key: String,
    #[arg(long)]
    body: String,
    #[arg(long = "mention-account")]
    mentioned_accounts: Vec<Uuid>,
    #[arg(long = "mention-agent")]
    mentioned_agents: Vec<Uuid>,
    #[arg(long = "link-card", value_parser = card_id)]
    card_links: Vec<String>,
}

pub(super) fn card_id(value: &str) -> std::result::Result<String, &'static str> {
    if let Ok(id) = value.parse::<Uuid>() {
        return Ok(id.to_string());
    }
    let number = value.strip_prefix('#').unwrap_or(value);
    if !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && number.parse::<i64>().is_ok_and(|value| value > 0)
    {
        Ok(number.into())
    } else {
        Err("provide a Card UUID or positive Workspace Card number")
    }
}

pub(super) fn resolve_card(value: &str) -> Result<String> {
    card_id(value).map_err(|message| Failure::input("card_invalid", message))
}

pub(super) fn card_links(values: &[String]) -> (Option<Vec<Uuid>>, Option<Vec<i64>>) {
    let ids: Vec<_> = values
        .iter()
        .filter_map(|value| value.parse().ok())
        .collect();
    let numbers: Vec<_> = values
        .iter()
        .filter_map(|value| value.parse().ok())
        .collect();
    (
        (!ids.is_empty()).then_some(ids),
        (!numbers.is_empty()).then_some(numbers),
    )
}

impl Command {
    fn writes(&self) -> bool {
        !matches!(
            self,
            Self::Show { .. }
                | Self::List(_)
                | Self::Artifact(Artifacts::List { .. })
                | Self::Activity { .. }
        )
    }

    fn card(&self) -> Option<&str> {
        match self {
            Self::List(_)
            | Self::Create { .. }
            | Self::My
            | Self::CreateShortcut(_)
            | Self::MoveShortcut(_)
            | Self::AssignShortcut(_)
            | Self::DispatchShortcut(_)
            | Self::CommentShortcut(_) => None,
            Self::Deps(Dependencies::Add(args) | Dependencies::Remove(args)) => Some(&args.card),
            Self::Artifact(
                Artifacts::List { card }
                | Artifacts::Add { card, .. }
                | Artifacts::Remove { card, .. },
            )
            | Self::Follow { card }
            | Self::Unfollow { card }
            | Self::ResumeGuard { card, .. }
            | Self::CommentEdit { card, .. }
            | Self::CommentDelete { card, .. }
            | Self::Show { card, .. }
            | Self::Edit { card, .. }
            | Self::Assign { card, .. }
            | Self::Dispatch { card, .. }
            | Self::Claim { card, .. }
            | Self::Move { card, .. }
            | Self::Block { card, .. }
            | Self::Resolve { card, .. }
            | Self::Activity { card } => Some(card),
            Self::Comment(comment) | Self::Handoff(comment) => Some(&comment.card),
        }
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let command = match command {
        Command::My => return shortcuts::my_cards(context).await,
        Command::CreateShortcut(args) => return shortcuts::create_card(context, args).await,
        Command::MoveShortcut(args) => return shortcuts::move_card(context, args).await,
        Command::AssignShortcut(args) => return shortcuts::assign_card(context, args).await,
        Command::DispatchShortcut(args) => return shortcuts::dispatch_card(context, args).await,
        Command::CommentShortcut(args) => return shortcuts::comment_card(context, args).await,
        command => command,
    };
    let card = command.card().map(resolve_card).transpose()?;
    context.scope.card.clone_from(&card);
    if matches!(
        command,
        Command::Follow { .. } | Command::Unfollow { .. } | Command::ResumeGuard { .. }
    ) {
        let Workspace::Pat(client) = context.workspace(true, Authority::Human).await? else {
            return Err(ClientError::CredentialScope.into());
        };
        let card = card.as_deref().expect("Card argument");
        ensure_board(context, &client, card, true).await?;
        return match command {
            Command::ResumeGuard {
                idempotency_key, ..
            } => encode(
                client
                    .resume_card_guard(card, idempotency_key.as_deref())
                    .await?,
            ),
            command => {
                let state = if matches!(command, Command::Follow { .. }) {
                    dto::FollowState::Following
                } else {
                    dto::FollowState::Unfollowed
                };
                encode(
                    client
                        .set_card_follow(card, &dto::CardFollow { state })
                        .await?,
                )
            }
        };
    }
    let workspace = context
        .workspace(command.writes(), Authority::Workspace)
        .await?;
    with_workspace!(&workspace, client => execute(context, client, command, card.as_deref()).await)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the typed Card endpoint dispatch in one match"
)]
async fn execute<C>(
    context: &mut Context<'_>,
    client: &WorkspaceClient<C>,
    command: Command,
    card: Option<&str>,
) -> Result {
    if let Command::List(filters) = command {
        let filter = filters.into();
        return if context.options.board.is_some() {
            let board = context.board(client, false).await?;
            encode(client.list_cards(board, &filter).await?)
        } else {
            encode(client.list_workspace_cards(&filter).await?)
        };
    }
    if let Command::Create {
        args,
        source_message,
    } = command
    {
        let channel = source_message.map(|_| context.channel()).transpose()?;
        let board = context.board(client, true).await?;
        context.announce("Create Card");
        return encode(
            client
                .create_card(board, &args.request(channel, source_message))
                .await?,
        );
    }
    let card = card.expect("remaining Card commands have a Card argument");
    ensure_board(context, client, card, command.writes()).await?;
    if command.writes() && !matches!(command, Command::Move { .. }) {
        context.announce("Update Card");
    }
    match command {
        Command::List(_)
        | Command::Create { .. }
        | Command::Follow { .. }
        | Command::Unfollow { .. }
        | Command::ResumeGuard { .. }
        | Command::My
        | Command::CreateShortcut(_)
        | Command::MoveShortcut(_)
        | Command::AssignShortcut(_)
        | Command::DispatchShortcut(_)
        | Command::CommentShortcut(_) => {
            unreachable!("handled before Card-specific commands")
        }
        Command::Show {
            include_archived, ..
        } => encode(client.get_card(card, Some(include_archived)).await?),
        Command::Edit { request, .. } => {
            encode(client.update_card(card, &request_file(&request)?).await?)
        }
        Command::Assign {
            expected_revision,
            run_fence,
            principals,
            execution_agent,
            clear_execution_agent,
            ..
        } => {
            let execution = if let Some(agent_id) = execution_agent {
                dto::ExecutionSelection::Select { agent_id }
            } else if clear_execution_agent {
                dto::ExecutionSelection::Clear
            } else {
                dto::ExecutionSelection::Keep
            };
            encode(
                client
                    .replace_card_assignees(
                        card,
                        &dto::ReplaceAssignees {
                            revision: dto::CardRevision {
                                expected_revision,
                                run_fence,
                            },
                            principal_ids: principals,
                            execution,
                        },
                    )
                    .await?,
            )
        }
        Command::Dispatch {
            expected_revision,
            target_agent,
            idempotency_key,
            ..
        } => encode(
            client
                .dispatch_card(
                    card,
                    &idempotency_key,
                    &DispatchCard {
                        expected_revision,
                        target_agent_id: target_agent,
                    },
                )
                .await?,
        ),
        Command::Claim {
            expected_revision,
            claimant,
            ..
        } => {
            if context.options.agent.is_some() == claimant.is_some() {
                return Err(Failure::input(
                    "claimant_invalid",
                    "Agents claim for themselves; human PAT requests require --claimant.",
                ));
            }
            encode(
                client
                    .claim_card(
                        card,
                        &dto::ClaimCard {
                            expected_revision,
                            agent_id: claimant,
                        },
                    )
                    .await?,
            )
        }
        Command::Move { request, .. } => {
            let request: dto::MoveCard = request_file(&request)?;
            if context
                .scope
                .board_id
                .is_some_and(|board| request.from.board_id != board)
            {
                return Err(Failure::input(
                    "board_mismatch",
                    "The move source does not match the selected Board.",
                ));
            }
            context.scope.board_id = Some(request.from.board_id);
            context.announce("Move Card");
            encode(client.move_card(card, &request).await?)
        }
        Command::Block {
            expected_revision,
            reason,
            ..
        } => encode(
            client
                .open_blocking_gate(
                    card,
                    &dto::OpenBlockingGate {
                        expected_revision,
                        reason,
                    },
                )
                .await?,
        ),
        Command::Resolve {
            gate,
            expected_revision,
            destination,
            note,
            ..
        } => encode(
            client
                .resolve_blocking_gate(
                    card,
                    gate,
                    &dto::ResolveBlockingGate {
                        expected_revision,
                        destination: destination.into(),
                        note,
                    },
                )
                .await?,
        ),
        Command::Comment(args) | Command::Handoff(args) => {
            let (card_ids, card_numbers) = card_links(&args.card_links);
            let request = dto::WriteComment {
                expected_revision: args.expected_revision,
                body: args.body,
                mentioned_account_ids: args.mentioned_accounts,
                mentioned_agent_ids: args.mentioned_agents,
                card_ids,
                card_numbers,
                upload_intent_ids: Vec::new(),
                filenames: BTreeMap::new(),
            };
            encode(
                client
                    .create_card_comment(card, &args.idempotency_key, &request)
                    .await?,
            )
        }
        Command::Deps(Dependencies::Add(args)) => encode(
            client
                .add_card_dependency(
                    card,
                    &resolve_card(&args.prerequisite)?,
                    &dto::ExpectedRevision {
                        expected_revision: args.expected_revision,
                    },
                )
                .await?,
        ),
        Command::Deps(Dependencies::Remove(args)) => encode(
            client
                .remove_card_dependency(
                    card,
                    &resolve_card(&args.prerequisite)?,
                    args.expected_revision,
                )
                .await?,
        ),
        Command::Artifact(Artifacts::List { .. }) => {
            encode(client.list_card_artifacts(card).await?)
        }
        Command::Artifact(Artifacts::Add { request, .. }) => encode(
            client
                .create_card_artifact(card, &request_file(&request)?)
                .await?,
        ),
        Command::Artifact(Artifacts::Remove {
            artifact,
            expected_revision,
            ..
        }) => encode(
            client
                .remove_card_artifact(card, artifact, expected_revision)
                .await?,
        ),
        Command::CommentEdit {
            comment,
            idempotency_key,
            request,
            ..
        } => encode(
            client
                .edit_card_comment(card, comment, &idempotency_key, &request_file(&request)?)
                .await?,
        ),
        Command::CommentDelete {
            comment,
            expected_revision,
            ..
        } => encode(
            client
                .delete_card_comment(card, comment, expected_revision)
                .await?,
        ),
        Command::Activity { .. } => encode(client.list_card_activity(card).await?),
    }
}

async fn ensure_board<C>(
    context: &mut Context<'_>,
    client: &WorkspaceClient<C>,
    card: &str,
    write: bool,
) -> Result<()> {
    if context.options.board.is_some() {
        let board = context.board(client, write).await?;
        let snapshot = client.get_card(card, Some(true)).await?;
        if snapshot.card.board_id != board {
            return Err(Failure::input(
                "board_mismatch",
                "The Card does not belong to the selected Board.",
            ));
        }
    }
    Ok(())
}
