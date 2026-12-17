use std::collections::HashSet;

use clap::{Args, Subcommand};
use owlspace_cli::state::StateHome;
use owlspace_client::{
    AgentCredential, ClientError, DirectoryQuery, IdentityQuery, InboxQuery, WorkspaceClient,
};
use owlspace_types::{
    NotificationCategory, NotificationIdsRequest,
    fleet::WorkspaceProjectName,
    identity::{DirectoryAgent, DirectoryMember, WhoAmI},
};
use uuid::Uuid;

use crate::{
    Failure, Result, encode,
    scope::{Authority, Context, Workspace, with_workspace},
};

#[derive(Args)]
pub(super) struct Identity {
    #[arg(long)]
    cursor: Option<String>,
    #[arg(long)]
    limit: Option<u16>,
}

pub(super) async fn whoami(context: &mut Context<'_>, args: Identity) -> Result {
    let home = StateHome::discover_read_only()?;
    let profile = context.profile(&home, false)?;
    let client = profile.deployment()?;
    if let Some(agent_id) = context.options.agent {
        if args.cursor.is_some() || args.limit.is_some() {
            return Err(Failure::input(
                "invalid_input",
                "Agent identity has no pagination.",
            ));
        }
        let workspace =
            if context.options.agent_secret_stdin || context.options.agent_secret_env.is_some() {
                // The external credential does not use a local Workspace key.
                Uuid::nil()
            } else {
                let matches = profile
                    .bindings()
                    .await?
                    .bindings
                    .into_iter()
                    .filter(|binding| {
                        binding
                            .agents
                            .iter()
                            .any(|agent| agent.agent_id == agent_id)
                    })
                    .collect();
                context
                    .choose(
                        "Agent binding",
                        matches,
                        |binding| binding.workspace_id.to_string(),
                        false,
                    )?
                    .workspace_id
            };
        let secret = context.agent_secret(&profile, workspace, agent_id)?;
        let identity = client
            .whoami_agent(&AgentCredential::new(secret.expose())?)
            .await?;
        let WhoAmI::Agent {
            organization,
            workspace,
            agent,
            ..
        } = &identity
        else {
            return Err(ClientError::Protocol.into());
        };
        if agent.agent_id != agent_id || organization.id != profile.identity.organization_id {
            return Err(ClientError::CredentialScope.into());
        }
        context.scope.agent_id = Some(agent_id);
        context.scope.workspace_id = Some(workspace.id);
        encode(identity)
    } else {
        let pat = context.pat(&profile, None, false)?;
        let identity = client
            .whoami_pat(
                &pat,
                &IdentityQuery {
                    cursor: args.cursor.as_deref(),
                    limit: args.limit,
                },
            )
            .await?;
        encode(identity)
    }
}

#[derive(Args)]
pub(super) struct DirectoryPage {
    #[arg(long)]
    query: Option<String>,
    #[arg(long)]
    cursor: Option<Uuid>,
    #[arg(long)]
    limit: Option<u16>,
}

impl DirectoryPage {
    fn query(&self) -> DirectoryQuery<'_> {
        DirectoryQuery {
            query: self.query.as_deref(),
            cursor: self.cursor,
            limit: self.limit,
        }
    }
}

#[derive(Subcommand)]
pub(super) enum Directory {
    Members(DirectoryPage),
    Agents {
        #[command(flatten)]
        page: DirectoryPage,
        #[arg(long)]
        dispatchable_only: bool,
    },
    #[command(name = "+find")]
    Find {
        #[arg(long)]
        query: String,
    },
}

pub(super) async fn directory(context: &mut Context<'_>, command: Directory) -> Result {
    let workspace = context.workspace(false, Authority::Workspace).await?;
    with_workspace!(&workspace, client => match command {
        Directory::Members(page) => encode(client.directory_members(&page.query()).await?),
        Directory::Agents { page, dispatchable_only } => encode(client.directory_agents(&page.query(), dispatchable_only).await?),
        Directory::Find { query } => {
            let (members, agents) = tokio::try_join!(all_members(client, Some(&query)), all_agents(client, Some(&query)))?;
            encode(serde_json::json!({"members": members, "agents": agents}))
        }
    })
}

pub(super) async fn all_members<C>(
    client: &WorkspaceClient<C>,
    query: Option<&str>,
) -> Result<Vec<DirectoryMember>> {
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut seen = HashSet::new();
    loop {
        let page = client
            .directory_members(&DirectoryQuery {
                query,
                cursor,
                limit: Some(100),
            })
            .await?;
        rows.extend(page.items);
        let Some(next) = page.next_cursor else {
            return Ok(rows);
        };
        require_new_cursor(&mut seen, next)?;
        cursor = Some(next);
    }
}

pub(super) async fn all_agents<C>(
    client: &WorkspaceClient<C>,
    query: Option<&str>,
) -> Result<Vec<DirectoryAgent>> {
    let mut rows = Vec::new();
    let mut cursor = None;
    let mut seen = HashSet::new();
    loop {
        let page = client
            .directory_agents(
                &DirectoryQuery {
                    query,
                    cursor,
                    limit: Some(100),
                },
                false,
            )
            .await?;
        rows.extend(page.items);
        let Some(next) = page.next_cursor else {
            return Ok(rows);
        };
        require_new_cursor(&mut seen, next)?;
        cursor = Some(next);
    }
}

fn require_new_cursor<T: std::hash::Hash + Eq>(seen: &mut HashSet<T>, next: T) -> Result<()> {
    if seen.insert(next) {
        Ok(())
    } else {
        Err(Failure::new(
            1,
            "incomplete_directory",
            "Directory pagination repeated a cursor; no complete match set is available.",
        ))
    }
}

#[derive(Subcommand)]
pub(super) enum Project {
    List,
    Create {
        #[arg(long)]
        name: String,
    },
}

pub(super) async fn projects(context: &mut Context<'_>, command: Project) -> Result {
    let workspace = context
        .workspace(
            matches!(command, Project::Create { .. }),
            Authority::Workspace,
        )
        .await?;
    with_workspace!(&workspace, client => match command {
        Project::List => encode(client.list_projects().await?),
        Project::Create { name } => encode(client.create_project(&WorkspaceProjectName { name }).await?),
    })
}

#[derive(Args)]
pub(super) struct InboxPage {
    #[arg(long)]
    cursor: Option<String>,
    #[arg(long)]
    limit: Option<u16>,
    #[arg(long)]
    done: bool,
    #[arg(long, value_parser = crate::wire_enum::<NotificationCategory>)]
    category: Option<NotificationCategory>,
}

impl InboxPage {
    fn query(&self) -> InboxQuery<'_> {
        InboxQuery {
            cursor: self.cursor.as_deref(),
            limit: self.limit,
            done: self.done,
            category: self.category,
        }
    }
}

#[derive(Args)]
pub(super) struct Notices {
    #[arg(long, value_parser = ["card", "channel"])]
    anchor_kind: String,
    #[arg(long)]
    anchor_id: Uuid,
    #[command(flatten)]
    page: InboxPage,
}

#[derive(Args)]
pub(super) struct NoticeIds {
    #[arg(long, required = true)]
    notification_id: Vec<Uuid>,
}

#[derive(Subcommand)]
pub(super) enum Inbox {
    List(InboxPage),
    Notices(Notices),
    Read(NoticeIds),
    Done(NoticeIds),
    Reopen(NoticeIds),
    #[command(name = "+triage")]
    Triage(InboxPage),
}

pub(super) async fn inbox(context: &mut Context<'_>, command: Inbox) -> Result {
    let write = matches!(&command, Inbox::Read(_) | Inbox::Done(_) | Inbox::Reopen(_));
    let Workspace::Pat(client) = context.workspace(write, Authority::Human).await? else {
        return Err(ClientError::CredentialScope.into());
    };
    let ids = |args: NoticeIds| NotificationIdsRequest {
        notification_ids: args.notification_id,
    };
    match command {
        Inbox::List(page) => encode(client.list_inbox(&page.query()).await?),
        Inbox::Notices(args) => encode(
            client
                .list_inbox_notices(&args.anchor_kind, args.anchor_id, &args.page.query())
                .await?,
        ),
        Inbox::Read(args) => encode(client.mark_inbox_read(&ids(args)).await?),
        Inbox::Done(args) => encode(client.mark_inbox_done(&ids(args)).await?),
        Inbox::Reopen(args) => encode(client.reopen_inbox(&ids(args)).await?),
        Inbox::Triage(page) => {
            let page = client.list_inbox(&page.query()).await?;
            let mut groups = Vec::with_capacity(page.groups.len());
            for group in page.groups {
                let title = match group.anchor_kind.as_str() {
                    "card" => client
                        .get_card(&group.anchor_id.to_string(), Some(true))
                        .await
                        .map(|card| Some(card.card.fields.title)),
                    "channel" => client
                        .get_channel(group.anchor_id)
                        .await
                        .map(|channel| channel.channel.name),
                    _ => Ok(None),
                };
                let title = match title {
                    Err(ClientError::NotFound) => None,
                    result => result?,
                };
                let mut group = encode(group)?;
                group["title"] = encode(title)?;
                groups.push(group);
            }
            encode(
                serde_json::json!({"groups": groups, "next_cursor": page.next_cursor, "unread_group_count": page.unread_group_count}),
            )
        }
    }
}
