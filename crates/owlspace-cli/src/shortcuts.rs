//! Revision-aware collaboration shortcuts. Each shortcut sends at most one fenced
//! update to its primary resource and surfaces conflicts without retrying.

use std::collections::{BTreeMap, BTreeSet};

use clap::Args;
use owlspace_client::{CardListQuery, ClientError, IdentityQuery, WorkspaceClient};
use owlspace_types::{
    identity::{DirectoryAgent, DirectoryMember, WhoAmI},
    kanban as dto,
};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    Failure, Result,
    cards::resolve_card,
    collaboration::{all_agents, all_members},
    encode,
    scope::{Authority, Context, with_workspace},
};

pub(super) struct Directory {
    pub members: Vec<DirectoryMember>,
    pub agents: Vec<DirectoryAgent>,
}

#[derive(Clone, Copy)]
pub(super) enum Peer<'a> {
    Human(&'a DirectoryMember),
    Agent(&'a DirectoryAgent),
}

impl Peer<'_> {
    fn principal(self) -> Option<Uuid> {
        match self {
            Self::Human(person) => person.principal_id,
            Self::Agent(agent) => Some(agent.principal_id),
        }
    }
}

impl Directory {
    pub async fn load<C>(client: &WorkspaceClient<C>) -> Result<Self> {
        let (members, agents) =
            tokio::try_join!(all_members(client, None), all_agents(client, None))?;
        Ok(Self { members, agents })
    }

    pub fn peer(&self, selector: &str) -> Result<Peer<'_>> {
        let candidates = self
            .members
            .iter()
            .map(|p| (p.account_id, p.display_name.as_str(), Peer::Human(p)))
            .chain(
                self.agents
                    .iter()
                    .map(|p| (p.agent_id, p.name.as_str(), Peer::Agent(p))),
            );
        unique("collaborator", selector, candidates)
    }

    fn principal(&self, selector: &str) -> Result<Uuid> {
        if let Ok(id) = selector.parse()
            && (self.members.iter().any(|p| p.principal_id == Some(id))
                || self.agents.iter().any(|p| p.principal_id == id))
        {
            return Ok(id);
        }
        self.peer(selector)?.principal().ok_or_else(|| {
            Failure::input(
                "principal_missing",
                "This Human has no assignable Workspace principal.",
            )
        })
    }

    pub fn mentions(&self, body: &str) -> Result<(Vec<Uuid>, Vec<Uuid>)> {
        let (mut accounts, mut agents) = (BTreeSet::new(), BTreeSet::new());
        for name in mention_names(body)? {
            match self.peer(name)? {
                Peer::Human(human) => {
                    accounts.insert(human.account_id);
                }
                Peer::Agent(agent) => {
                    agents.insert(agent.agent_id);
                }
            }
        }
        Ok((accounts.into_iter().collect(), agents.into_iter().collect()))
    }
}

fn mention_names(mut text: &str) -> Result<Vec<&str>> {
    let mut names = Vec::new();
    while let Some((before, after)) = text.split_once('@') {
        text = after;
        if before
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || "_\\@".contains(c))
        {
            continue;
        }
        if let Some(after) = after.strip_prefix('{') {
            let (name, rest) = after
                .split_once('}')
                .filter(|(name, _)| !name.is_empty())
                .ok_or_else(|| {
                    Failure::input(
                        "mention_invalid",
                        "Use @{Exact Name} for a multiword mention.",
                    )
                })?;
            names.push(name);
            text = rest;
        } else {
            let stop = after
                .find(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
                .unwrap_or(after.len());
            if stop != 0 {
                names.push(&after[..stop]);
            }
            text = &after[stop..];
        }
    }
    Ok(names)
}

pub(super) async fn mentions<C>(
    client: &WorkspaceClient<C>,
    body: &str,
) -> Result<(Vec<Uuid>, Vec<Uuid>)> {
    if mention_names(body)?.is_empty() {
        Ok((Vec::new(), Vec::new()))
    } else {
        Directory::load(client).await?.mentions(body)
    }
}

/// Match a complete result set by exact name or stable ID. Never resolve a tie.
pub(super) fn unique<'a, T>(
    kind: &str,
    selector: &str,
    candidates: impl IntoIterator<Item = (Uuid, &'a str, T)>,
) -> Result<T> {
    let id = selector.parse::<Uuid>().ok();
    let mut matches: Vec<_> = candidates
        .into_iter()
        .filter(|(item_id, name, _)| id.map_or(*name == selector, |id| *item_id == id))
        .collect();
    match matches.len() {
        0 => Err(Failure::input(
            "scope_missing",
            format!("No {kind} matches {selector:?}."),
        )),
        1 => Ok(matches.swap_remove(0).2),
        _ => Err(Failure::input(
            "scope_ambiguous",
            format!(
                "Multiple {kind} matches; use an ID: {}.",
                matches
                    .iter()
                    .map(|(id, name, _)| format!("{name:?} ({id})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

#[derive(Args)]
pub(super) struct CreateCard {
    #[arg(long)]
    title: String,
    #[arg(long, default_value = "")]
    description: String,
    #[arg(long)]
    column: String,
    #[arg(long)]
    project: Option<String>,
    #[arg(long)]
    milestone: Option<String>,
    #[arg(long = "label")]
    labels: Vec<String>,
    #[arg(long, value_parser = crate::wire_enum::<dto::Priority>, default_value = "none")]
    priority: dto::Priority,
    #[arg(long, default_value_t)]
    position: i64,
}

#[derive(Args)]
pub(super) struct MoveCard {
    card: String,
    #[arg(long)]
    to_board: Option<String>,
    #[arg(long)]
    to_column: String,
    #[arg(long)]
    run_fence: Option<Uuid>,
    #[arg(long, default_value_t)]
    position: i64,
}

#[derive(Args)]
pub(super) struct AssignCard {
    card: String,
    /// Add assignees by exact name, account/Agent ID, or principal ID.
    #[arg(long = "add", conflicts_with = "replace")]
    add: Vec<String>,
    #[arg(long = "remove", conflicts_with = "replace")]
    remove: Vec<String>,
    #[arg(long = "replace", num_args = 0..=1, default_missing_value = "")]
    replace: Vec<String>,
    #[arg(long, conflicts_with = "clear_execution")]
    execution: Option<String>,
    #[arg(long)]
    clear_execution: bool,
    #[arg(long)]
    run_fence: Option<Uuid>,
    /// Additional assignees to append, equivalent to --add.
    assignees: Vec<String>,
}

#[derive(Args)]
pub(super) struct DispatchCard {
    card: String,
    #[arg(long)]
    to: String,
    #[arg(long)]
    idempotency_key: Option<String>,
}

#[derive(Args)]
pub(super) struct CommentCard {
    card: String,
    #[arg(long)]
    body: String,
    #[arg(long)]
    idempotency_key: Option<String>,
}

pub(super) async fn my_cards(context: &mut Context<'_>) -> Result {
    let workspace = context.workspace(false, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let directory = Directory::load(client).await?;
        let principal = match client.whoami(&IdentityQuery::default()).await? {
            WhoAmI::Agent { agent, .. } => Some(agent.principal_id),
            WhoAmI::Human { human, .. } => directory.members.iter().find(|p| p.account_id == human.account_id).and_then(|p| p.principal_id),
        }.ok_or_else(|| Failure::input("principal_missing", "No Workspace principal is available for this credential."))?;
        let query = CardListQuery { assignee_mode: Some(dto::AssigneeMode::Ids), assignee_ids: vec![principal], ..CardListQuery::default() };
        let cards = if context.options.board.is_some() {
            client.list_cards(shortcut_board(context, client, false).await?.id, &query).await?
        } else { client.list_workspace_cards(&query).await? };
        let mut columns = BTreeMap::new();
        for board in cards.iter().map(|card| card.board_id).collect::<BTreeSet<_>>() {
            columns.extend(client.list_columns(board).await?.into_iter().map(|column| (column.id, column.name)));
        }
        let names: BTreeMap<_, _> = directory.members.iter().filter_map(|p| p.principal_id.map(|id| (id, p.display_name.as_str())))
            .chain(directory.agents.iter().map(|a| (a.principal_id, a.name.as_str()))).collect();
        let mut rows = Vec::with_capacity(cards.len());
        for card in cards {
            let detail = client.get_card(&card.id.to_string(), None).await?;
            let assignees: Vec<_> = detail.assignee_principal_ids.iter().map(|id| json!({"principal_id": id, "name": names.get(id)})).collect();
            let mut row = encode(detail)?;
            row["assignees"] = json!(assignees);
            row["column_name"] = json!(columns.get(&card.column_id));
            rows.push(row);
        }
        encode(rows)
    })
}

async fn shortcut_board<C>(
    context: &mut Context<'_>,
    client: &WorkspaceClient<C>,
    write: bool,
) -> Result<dto::Board> {
    let selected = context.options.board.as_deref();
    if write && !context.options.interactive() && selected.is_none() {
        return Err(Failure::input(
            "board_required",
            "A non-interactive write to a Board route requires --board.",
        ));
    }
    let boards = client.list_boards().await?;
    let board = if let Some(selector) = selected {
        board_by_name(boards, selector)?
    } else {
        context.choose(
            "Board",
            boards,
            |board| format!("{} ({})", board.fields.name, board.id),
            write,
        )?
    };
    context.scope.board_id = Some(board.id);
    Ok(board)
}

fn board_by_name(boards: Vec<dto::Board>, selector: &str) -> Result<dto::Board> {
    unique(
        "Board",
        selector,
        boards
            .iter()
            .map(|board| (board.id, board.fields.name.as_str(), board.id)),
    )
    .map(|id| {
        boards
            .into_iter()
            .find(|board| board.id == id)
            .expect("matched board")
    })
}

async fn column<C>(
    client: &WorkspaceClient<C>,
    board: Uuid,
    selector: &str,
) -> Result<dto::Column> {
    let columns = client.list_columns(board).await?;
    let index = unique(
        "Column",
        selector,
        columns
            .iter()
            .enumerate()
            .map(|(index, column)| (column.id, column.name.as_str(), index)),
    )?;
    Ok(columns.into_iter().nth(index).expect("matched column"))
}

pub(super) async fn create_card(context: &mut Context<'_>, args: CreateCard) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let board = shortcut_board(context, client, true).await?;
        let column = column(client, board.id, &args.column).await?;
        let project_id = if let Some(selector) = args.project.as_deref() {
            let projects = client.list_projects().await?.projects;
            Some(unique("Project", selector, projects.iter().map(|p| (p.project_id, p.name.as_str(), p.project_id)))?)
        } else { None };
        let milestone_id = if let Some(selector) = args.milestone.as_deref() {
            let milestones = client.list_milestones().await?;
            Some(unique("Milestone", selector, milestones.iter().filter(|m| m.archived_at.is_none()).map(|m| (m.id, m.fields.name.as_str(), m.id)))?)
        } else { None };
        let label_ids = if args.labels.is_empty() { Vec::new() } else {
            let labels = client.list_labels().await?;
            args.labels.iter().map(|selector| unique("Label", selector, labels.iter().filter(|l| l.archived_at.is_none()).map(|l| (l.id, l.fields.name.as_str(), l.id))))
                .collect::<Result<BTreeSet<_>>>()?.into_iter().collect()
        };
        let result = client.create_card(board.id, &dto::CreateCard {
            column_id: column.id, revisions: dto::ColumnRevisions { expected_board_revision: board.revision, expected_column_revision: column.revision },
            position: args.position, source_channel_id: None, source_message_id: None, priority: args.priority, parent_card_id: None,
            milestone_id, label_ids, fields: dto::CardFields { project_id, title: args.title, description: args.description },
        }).await;
        let mut outcome = write_result(result, None);
        if let Err(failure) = &mut outcome && failure.reason == "revision_conflict" {
            let column_ref = column.id.to_string();
            let (board, column) = tokio::join!(client.get_board(board.id), self::column(client, board.id, &column_ref));
            add_state(failure, json!({"board": board.ok(), "column": column.ok()}));
        }
        encode(outcome?)
    })
}

async fn card_snapshot<C>(
    context: &mut Context<'_>,
    client: &WorkspaceClient<C>,
    reference: &str,
) -> Result<dto::CardSnapshot> {
    let reference = resolve_card(reference)?;
    context.scope.card = Some(reference.clone());
    let card = client.get_card(&reference, None).await?;
    if context.options.board.is_some()
        && shortcut_board(context, client, false).await?.id != card.card.board_id
    {
        return Err(Failure::input(
            "board_mismatch",
            "The Card does not belong to the selected Board.",
        ));
    }
    Ok(card)
}

pub(super) async fn move_card(context: &mut Context<'_>, args: MoveCard) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let card = card_snapshot(context, client, &args.card).await?.card;
        let card_ref = card.id.to_string();
        let from = client.get_board(card.board_id).await?;
        let to = if let Some(selector) = args.to_board.as_deref() { Some(board_by_name(client.list_boards().await?, selector)?) } else { None };
        let to = to.as_ref().unwrap_or(&from);
        let from_column_ref = card.column_id.to_string();
        let (from_column, to_column) = tokio::try_join!(column(client, from.id, &from_column_ref), column(client, to.id, &args.to_column))?;
        let location = |board: &dto::Board, column: &dto::Column| dto::CardLocation { board_id: board.id, column_id: column.id, revisions: dto::ColumnRevisions { expected_board_revision: board.revision, expected_column_revision: column.revision } };
        let result = client.move_card(&card_ref, &dto::MoveCard {
            revision: dto::CardRevision { expected_revision: card.revision, run_fence: args.run_fence },
            from: location(&from, &from_column), to: location(to, &to_column), position: args.position,
        }).await;
        card_result(client, &card_ref, result, None).await
    })
}

fn assignment(
    args: &AssignCard,
    card: &dto::CardSnapshot,
    directory: &Directory,
) -> Result<dto::ReplaceAssignees> {
    let empty = args.replace.iter().any(String::is_empty);
    if (empty && args.replace.len() != 1)
        || (!args.replace.is_empty() && !args.assignees.is_empty())
    {
        return Err(Failure::input(
            "assignment_invalid",
            "Use --replace with names or use --replace alone to remove all assignees.",
        ));
    }
    let mut ids: BTreeSet<_> = if args.replace.is_empty() {
        card.assignee_principal_ids.iter().copied().collect()
    } else {
        BTreeSet::new()
    };
    let additions = if args.replace.is_empty() {
        args.add.iter().chain(&args.assignees).collect::<Vec<_>>()
    } else {
        args.replace
            .iter()
            .filter(|value| !value.is_empty())
            .collect()
    };
    let additions = additions
        .into_iter()
        .map(|name| directory.principal(name))
        .collect::<Result<BTreeSet<_>>>()?;
    let removals = args
        .remove
        .iter()
        .map(|name| directory.principal(name))
        .collect::<Result<BTreeSet<_>>>()?;
    if !additions.is_disjoint(&removals) {
        return Err(Failure::input(
            "assignment_invalid",
            "An assignee cannot be both added and removed.",
        ));
    }
    ids.extend(additions);
    ids.retain(|id| !removals.contains(id));
    let execution = match args.execution.as_deref() {
        Some(name) => {
            let agent = resolve_agent(directory, name)?;
            if !ids.contains(&agent.principal_id) {
                return Err(Failure::input(
                    "assignment_invalid",
                    "The execution Agent must remain assigned; also specify --add or include it in --replace.",
                ));
            }
            dto::ExecutionSelection::Select {
                agent_id: agent.agent_id,
            }
        }
        None if args.clear_execution || card.card.execution_agent_id.is_none() => {
            dto::ExecutionSelection::Clear
        }
        None => {
            if !removals.is_empty() || !args.replace.is_empty() {
                let current = directory
                    .agents
                    .iter()
                    .find(|agent| Some(agent.agent_id) == card.card.execution_agent_id);
                if current.is_none_or(|agent| !ids.contains(&agent.principal_id)) {
                    return Err(Failure::input(
                        "assignment_invalid",
                        "Removing the execution Agent requires --clear-execution or a new --execution selection.",
                    ));
                }
            }
            dto::ExecutionSelection::Keep
        }
    };
    Ok(dto::ReplaceAssignees {
        revision: dto::CardRevision {
            expected_revision: card.card.revision,
            run_fence: args.run_fence,
        },
        principal_ids: ids.into_iter().collect(),
        execution,
    })
}

fn resolve_agent<'a>(directory: &'a Directory, selector: &str) -> Result<&'a DirectoryAgent> {
    unique(
        "Agent",
        selector,
        directory
            .agents
            .iter()
            .map(|agent| (agent.agent_id, agent.name.as_str(), agent)),
    )
}

pub(super) async fn assign_card(context: &mut Context<'_>, args: AssignCard) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let card = card_snapshot(context, client, &args.card).await?;
        let directory = Directory::load(client).await?;
        let request = assignment(&args, &card, &directory)?;
        let card_ref = card.card.id.to_string();
        card_result(client, &card_ref, client.replace_card_assignees(&card_ref, &request).await, None).await
    })
}

pub(super) async fn dispatch_card(context: &mut Context<'_>, args: DispatchCard) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let card = card_snapshot(context, client, &args.card).await?.card;
        let agents = all_agents(client, None).await?;
        let agent = unique("Agent", &args.to, agents.iter().map(|agent| (agent.agent_id, agent.name.as_str(), agent)))?;
        if !agent.can_dispatch { return Err(Failure::input("agent_undispatchable", "The selected Agent is not currently dispatchable.")); }
        let request = owlspace_types::dispatch::DispatchCard { expected_revision: card.revision, target_agent_id: agent.agent_id };
        let key = operation_key(args.idempotency_key, "dispatch");
        let card_ref = card.id.to_string();
        card_result(client, &card_ref, client.dispatch_card(&card_ref, &key, &request).await, Some(&key)).await
    })
}

pub(super) async fn comment_card(context: &mut Context<'_>, args: CommentCard) -> Result {
    let workspace = context.workspace(true, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let card = card_snapshot(context, client, &args.card).await?.card;
        let (mentioned_account_ids, mentioned_agent_ids) = mentions(client, &args.body).await?;
        let request = dto::WriteComment { expected_revision: card.revision, body: args.body, mentioned_account_ids, mentioned_agent_ids,
            card_ids: None, card_numbers: None, upload_intent_ids: Vec::new(), filenames: BTreeMap::new() };
        let key = operation_key(args.idempotency_key, "comment");
        let card_ref = card.id.to_string();
        card_result(client, &card_ref, client.create_card_comment(&card_ref, &key, &request).await, Some(&key)).await
    })
}

pub(super) fn operation_key(key: Option<String>, verb: &str) -> String {
    key.unwrap_or_else(|| format!("owlspace-cli:{verb}:{}", Uuid::new_v4()))
}

pub(super) fn write_result<T>(
    outcome: std::result::Result<T, ClientError>,
    key: Option<&str>,
) -> Result<T> {
    outcome.map_err(|err| {
        let mut failure = match err {
            ClientError::Conflict(details) | ClientError::KanbanConflict(details)
                if matches!(
                    details.code(),
                    Some(
                        "revision_conflict"
                            | "stale_revision"
                            | "thread_epoch_conflict"
                            | "stale_thread_epoch"
                    )
                ) =>
            {
                let message = details.current_revision.map_or_else(
                    || "The fenced resource changed".to_owned(),
                    |rev| format!("The fenced resource changed (current revision: {rev})"),
                );
                Failure::new(
                    1,
                    "revision_conflict",
                    format!("{message}; mutation stopped without retrying."),
                )
                .with_data(json!({"current_revision": details.current_revision}))
            }
            other => Failure::from(other),
        };
        if failure.reason == "unknown_commit"
            && let Some(key) = key
        {
            failure = failure.with_data(json!({"idempotency_key": key}));
        }
        failure
    })
}

pub(super) fn add_state(failure: &mut Failure, state: Value) {
    failure.data.get_or_insert_with(|| Box::new(json!({})))["current_state"] = state;
}

async fn card_result<C, T: Serialize>(
    client: &WorkspaceClient<C>,
    card: &str,
    result: std::result::Result<T, ClientError>,
    key: Option<&str>,
) -> Result {
    match write_result(result, key) {
        Ok(value) => encode(value),
        Err(mut failure) => {
            if failure.reason == "revision_conflict"
                && let Ok(current) = client.get_card(card, Some(true)).await
            {
                add_state(&mut failure, json!(current));
            }
            Err(failure)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_exact_names_list_all_matching_ids() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        let failure =
            unique("Agent", "same", [(a, "same", a), (b, "same", b)]).expect_err("ambiguity");
        assert_eq!(failure.reason, "scope_ambiguous");
        assert!(
            failure.message.contains(&a.to_string()) && failure.message.contains(&b.to_string())
        );
    }

    #[test]
    fn mentions_require_exact_tokens_and_preserve_multiword_names() {
        assert_eq!(
            mention_names("joe@example.org @{Ada Lovelace} and @ops-bot!")
                .ok()
                .unwrap(),
            ["Ada Lovelace", "ops-bot"]
        );
        assert!(mention_names("@{unfinished").is_err());
    }
}
