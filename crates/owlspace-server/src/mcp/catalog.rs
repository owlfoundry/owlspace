//! Static registration and caller-scoped discovery for Remote MCP extensions.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::future::BoxFuture;
use owlspace_types::skills::{SkillScope, SkillSummary};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResult, ErrorData, GetSkillResult, ListSkillsResult,
    ReadResourceResult, ResourceContents, Skill, SkillResource, SkillResources, Tool,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Server, ToolResponseBudget,
    groups::{self, Actor, Effect, Handler, Pool, Target},
    read, write,
};
use crate::{
    auth::{AuthError, AuthService, BearerSurface, McpCaller, McpPrincipal},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    jobs::record_committed_wake,
    skills::{Skills, frontmatter},
};

/// Build-embedded skill files rooted at `skill://<name>/`.
pub struct McpStaticSkill {
    pub name: &'static str,
    /// Relative paths and exact contents, including `SKILL.md`.
    pub files: &'static [(&'static str, &'static [u8])],
}

/// Static tool schema and enforced Workspace authorization for invocation.
/// Registered actions are `Read`, `Write`, and `AutomationWrite`.
pub struct McpExtensionTool {
    pub group: &'static str,
    pub definition: Tool,
    pub action: WorkspaceAction,
    pub read_only: bool,
}

impl McpExtensionTool {
    pub(super) const fn target(&self) -> Target {
        Target {
            group: self.group,
            effect: if self.read_only {
                Effect::Read
            } else {
                Effect::Write
            },
            action: self.action,
            actor: Actor::Both,
            requires_workspace: true,
            requires_idempotency_key: false,
            sse_progress: false,
            pool: Pool::Local32,
            handler: Handler::Extension,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ExtensionActor {
    account: Uuid,
    principal: Option<Uuid>,
    agent: Option<Uuid>,
}

impl From<&McpPrincipal> for ExtensionActor {
    fn from(actor: &McpPrincipal) -> Self {
        match actor {
            McpPrincipal::Human(actor) => Self {
                account: actor.account_id,
                principal: actor.principal_id,
                agent: None,
            },
            McpPrincipal::Agent(actor) => Self {
                account: actor.owner_account_id,
                principal: Some(actor.principal_id),
                agent: Some(actor.agent_id),
            },
        }
    }
}

/// Owned authority proof for rechecking a write tool after external I/O.
/// Carries no public credential, action, or Workspace accessors.
pub struct McpExtensionRechecker {
    caller: McpCaller,
    scope: WorkspaceScope,
    action: WorkspaceAction,
    actor: ExtensionActor,
}

impl McpExtensionRechecker {
    /// Reauthorize the original tool and actor on a fresh read-committed write transaction.
    /// The caller must commit its scoped mutation on this same transaction.
    ///
    /// # Errors
    /// Rejects revoked credentials, actor drift, lost authority, or a stopped Organization.
    pub async fn recheck(
        &self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), AuthError> {
        let actor = extension_write(auth, tx, &self.caller, self.scope, self.action).await?;
        if actor != self.actor {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }
}

/// Identity established by the Core authorizer for this transaction and Workspace.
pub struct McpExtensionContext<'a> {
    scope: WorkspaceScope,
    actor: ExtensionActor,
    connection: &'a mut PgConnection,
    wake: Option<&'a mut Option<OffsetDateTime>>,
    write: Option<(&'a McpCaller, WorkspaceAction)>,
}

impl McpExtensionContext<'_> {
    #[must_use]
    pub const fn scope(&self) -> WorkspaceScope {
        self.scope
    }

    #[must_use]
    pub const fn account_id(&self) -> Uuid {
        self.actor.account
    }

    #[must_use]
    pub const fn principal_id(&self) -> Option<Uuid> {
        self.actor.principal
    }

    #[must_use]
    pub const fn agent_id(&self) -> Option<Uuid> {
        self.actor.agent
    }

    /// Capture the authority of a real mutating tool call for an after-commit phase.
    #[must_use]
    pub fn rechecker(&self) -> Option<McpExtensionRechecker> {
        self.write.map(|(caller, action)| McpExtensionRechecker {
            caller: caller.clone(),
            scope: self.scope,
            action,
            actor: self.actor,
        })
    }

    /// Use this connection for scoped extension operations. Core controls the transaction.
    pub fn connection(&mut self) -> &mut PgConnection {
        self.connection
    }

    /// Register an affected deadline for publication only if the tool transaction commits.
    /// Visibility checks do not register wakes.
    pub fn wake_after_commit(&mut self, deadline: OffsetDateTime) {
        if let Some(wake) = &mut self.wake {
            **wake = Some(wake.map_or(deadline, |prior| prior.min(deadline)));
        }
    }
}

/// Result of an extension tool's authorized database phase.
pub enum McpExtensionOutcome {
    Complete(CallToolResult),
    /// Run only after Core commits and releases its database connection. Capture owned inputs;
    /// any subsequent durable change needs its own transaction and current authority/fences.
    /// Report new deadlines through [`crate::jobs::record_committed_wake`] after that commit.
    AfterCommit(BoxFuture<'static, Result<CallToolResult, ErrorData>>),
}

/// Trusted deployment extension. Visibility checks during listing use a read-only snapshot.
/// Keep the tool's authorized transaction short; put external I/O in `AfterCommit`.
pub trait McpExtensionProvider: Send + Sync + 'static {
    /// Declare leaf names and argument schemas. Core supplies the admitted Workspace in the context.
    fn tools(&self) -> Vec<McpExtensionTool>;
    fn skills(&self) -> Vec<McpStaticSkill>;
    /// Check visibility of a qualified target name or canonical SKILL.md URI in this Workspace.
    fn is_visible<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        name_or_uri: &'a str,
    ) -> BoxFuture<'a, Result<bool, ErrorData>>;
    fn call_tool<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        request: CallToolRequestParams,
    ) -> BoxFuture<'a, Result<McpExtensionOutcome, ErrorData>>;
}

fn context(
    scope: WorkspaceScope,
    actor: ExtensionActor,
    connection: &mut PgConnection,
) -> McpExtensionContext<'_> {
    McpExtensionContext {
        scope,
        actor,
        connection,
        wake: None,
        write: None,
    }
}

async fn extension_write(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    caller: &McpCaller,
    scope: WorkspaceScope,
    action: WorkspaceAction,
) -> Result<ExtensionActor, AuthError> {
    let token = caller.token.expose();
    let principal = if caller.is_agent {
        auth.authorize_agent(tx, token, scope, action)
            .await
            .map(McpPrincipal::Agent)
    } else {
        auth.authorize_bearer(tx, token, BearerSurface::Mcp, scope, action)
            .await
            .map(McpPrincipal::Human)
    }?;
    let (_, reader) = caller.read_workspace(auth, tx, scope.workspace_id).await?;
    let actor = ExtensionActor::from(&principal);
    if ExtensionActor::from(&reader) != actor {
        return Err(AuthorityError::Denied.into());
    }
    Ok(actor)
}

struct Embedded {
    skill: Skill,
    files: BTreeMap<String, &'static [u8]>,
    extension: bool,
}

const BUILTIN_SKILLS: &[McpStaticSkill] = &[
    McpStaticSkill {
        name: "coordinate-card",
        files: &[
            (
                "SKILL.md",
                include_bytes!("../../skills/coordinate-card/SKILL.md"),
            ),
            (
                "references/workflow.md",
                include_bytes!("../../skills/coordinate-card/references/workflow.md"),
            ),
        ],
    },
    McpStaticSkill {
        name: "discuss-and-share",
        files: &[(
            "SKILL.md",
            include_bytes!("../../skills/discuss-and-share/SKILL.md"),
        )],
    },
];

impl Embedded {
    fn compile(bundle: &McpStaticSkill, extension: bool) -> Result<Self, String> {
        let uri = format!("skill://{}/SKILL.md", bundle.name);
        let mut files = BTreeMap::new();
        for &(path, bytes) in bundle.files {
            // Leave room for JSON escaping or base64 in the bounded resource response.
            if bytes.len() > 128 * 1024 {
                return Err(format!("skill file exceeds 128 KiB in {uri}: {path}"));
            }
            if path.split('/').any(|part| {
                part.is_empty()
                    || matches!(part, "." | "..")
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            }) {
                return Err(format!("invalid path in {uri}: {path}"));
            }
            let file_uri = format!("skill://{}/{path}", bundle.name);
            if files.insert(file_uri.clone(), bytes).is_some() {
                return Err(format!("duplicate skill resource {file_uri}"));
            }
        }
        let markdown = files
            .get(&uri)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| format!("missing UTF-8 {uri}"))?;
        let frontmatter = crate::skills::frontmatter(markdown)
            .map_err(|error| format!("invalid frontmatter in {uri}: {error}"))?;
        // The registration name also determines our canonical URI host.
        if frontmatter.name != bundle.name {
            return Err(format!("Skill name does not match {uri}"));
        }
        let manifest = files
            .iter()
            .map(|(uri, bytes)| SkillResource::from_bytes(uri, bytes))
            .collect();
        let skill = Skill::new(uri, frontmatter, SkillResources::Files(manifest));
        skill.validate().map_err(|error| error.to_string())?;
        // Fifty complete entries must fit in one 2 MiB response.
        if serde_json::to_vec(&skill)
            .map_err(|error| error.to_string())?
            .len()
            > 32 * 1024
        {
            return Err(format!("skill entry exceeds 32 KiB in {}", skill.uri));
        }
        Ok(Self {
            skill,
            files,
            extension,
        })
    }
}

pub(super) struct Catalog {
    provider: Option<Arc<dyn McpExtensionProvider>>,
    pub(super) tools: BTreeMap<String, McpExtensionTool>,
    skills: BTreeMap<String, Embedded>,
}

impl Catalog {
    pub(super) fn new(provider: Option<Arc<dyn McpExtensionProvider>>) -> Result<Self, String> {
        let mut tools = BTreeMap::new();
        let mut bundles: Vec<_> = BUILTIN_SKILLS
            .iter()
            .map(|bundle| Embedded::compile(bundle, false))
            .collect::<Result<_, _>>()?;
        if let Some(provider) = &provider {
            for tool in provider.tools() {
                let leaf = tool.definition.name.as_ref();
                let name = format!("{}.{leaf}", tool.group);
                if !name_segment(tool.group)
                    || !name_segment(leaf)
                    || groups::GROUPS.iter().any(|(group, _)| *group == tool.group)
                    || groups::public_tool(tool.group).is_some()
                    || groups::public_tool(leaf).is_some()
                    || tools.contains_key(&name)
                {
                    return Err(format!("invalid or duplicate MCP extension target {name}"));
                }
                if !matches!(
                    tool.action,
                    WorkspaceAction::Read
                        | WorkspaceAction::Write
                        | WorkspaceAction::AutomationWrite
                ) || (!tool.read_only && tool.action == WorkspaceAction::Read)
                {
                    return Err(format!(
                        "invalid Workspace action for MCP extension target {name}"
                    ));
                }
                let schema = &tool.definition.input_schema;
                if schema.get("type").and_then(Value::as_str) != Some("object")
                    || schema
                        .get("properties")
                        .is_some_and(|props| props.get("workspace_id").is_some())
                    || schema
                        .get("required")
                        .and_then(Value::as_array)
                        .is_some_and(|fields| fields.iter().any(|field| field == "workspace_id"))
                    || serde_json::to_vec(schema)
                        .map_err(|error| error.to_string())?
                        .len()
                        > 128 * 1024
                {
                    return Err(format!(
                        "invalid argument schema for MCP extension target {name}"
                    ));
                }
                tools.insert(name, tool);
            }
            for bundle in provider.skills() {
                bundles.push(Embedded::compile(&bundle, true)?);
            }
        }
        rmcp::model::validate_skills(
            &bundles
                .iter()
                .map(|item| item.skill.clone())
                .collect::<Vec<_>>(),
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            provider,
            tools,
            skills: bundles
                .into_iter()
                .map(|item| (item.skill.uri.clone(), item))
                .collect(),
        })
    }
}

fn name_segment(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Detail {
    Groups,
    Summary,
    Full,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscoverArgs {
    workspace_id: Option<Uuid>,
    group: Option<String>,
    query: Option<String>,
    tools: Option<Vec<String>>,
    detail: Option<Detail>,
    cursor: Option<String>,
    limit: Option<i64>,
}

struct VisibleTool {
    name: String,
    definition: Tool,
    target: Target,
}

impl VisibleTool {
    fn description(&self) -> &str {
        self.definition.description.as_deref().unwrap_or_default()
    }
}

impl Server {
    async fn embedded_visible(
        &self,
        tx: &mut PgConnection,
        scopes: &[(WorkspaceScope, McpPrincipal)],
        embedded: &Embedded,
    ) -> Result<bool, ErrorData> {
        if !embedded.extension {
            return Ok(!scopes.is_empty());
        }
        if let Some(provider) = &self.catalog.provider {
            for (scope, principal) in scopes {
                if provider
                    .is_visible(context(*scope, principal.into(), tx), &embedded.skill.uri)
                    .await?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) async fn discover_tools(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let args: DiscoverArgs =
            serde_json::from_value(Value::Object(request.arguments.unwrap_or_default()))
                .map_err(|_| groups::invalid("Invalid discover_tools arguments"))?;
        let (tools, live) = self.visible_tools(caller, args.workspace_id).await?;
        self.discovery_page(
            super::managed::InvocationCaller::Bearer(caller),
            &args,
            tools,
            live,
            budget,
        )
    }

    pub(super) async fn discover_managed_tools(
        &self,
        caller: &crate::dispatch::ManagedToolCaller,
        request: CallToolRequestParams,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let args: DiscoverArgs =
            serde_json::from_value(Value::Object(request.arguments.unwrap_or_default()))
                .map_err(|_| groups::invalid("Invalid discover_tools arguments"))?;
        let scope = caller.scope();
        if args
            .workspace_id
            .is_some_and(|workspace| workspace != scope.workspace_id)
        {
            return Err(read::hidden());
        }
        let mut tx = caller
            .begin_read(&self.auth, scope)
            .await
            .map_err(read::failure)?;
        let access = caller
            .authorize_in(&mut tx, scope, WorkspaceAction::Read)
            .await
            .map_err(read::failure)?;
        let permissions: Vec<String> = sqlx::query_scalar(
            "SELECT permissions FROM agents WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(access.agent)
        .fetch_one(&mut *tx)
        .await
        .map_err(read::database)?;
        let mut tools: Vec<_> = groups::BUILTINS
            .iter()
            .filter(|tool| {
                super::managed::supports(tool.target, tool.name)
                    && match tool.target.action {
                        WorkspaceAction::Discover | WorkspaceAction::Read => true,
                        WorkspaceAction::Write => permissions.iter().any(|p| p == "write"),
                        WorkspaceAction::AutomationWrite => {
                            permissions.iter().any(|p| p == "automation_write")
                        }
                        _ => false,
                    }
            })
            .map(|tool| VisibleTool {
                name: tool.full_name.to_owned(),
                definition: tool.definition(),
                target: tool.target,
            })
            .collect();
        tools.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        tx.commit().await.map_err(read::database)?;
        let live = read::digest((access.agent, access.discussion, permissions))?;
        self.discovery_page(
            super::managed::InvocationCaller::Managed(caller),
            &args,
            tools,
            live,
            budget,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scoped discovery operation with a signed page boundary"
    )]
    fn discovery_page(
        &self,
        caller: super::managed::InvocationCaller<'_>,
        args: &DiscoverArgs,
        tools: Vec<VisibleTool>,
        live: [u8; 32],
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = read::limit(args.limit)?;
        if args
            .tools
            .as_ref()
            .is_some_and(|tools| tools.is_empty() || tools.len() > 50)
        {
            return Err(groups::invalid(
                "Specify between one and fifty target names",
            ));
        }
        let detail = args.detail.unwrap_or_else(|| {
            if args.tools.is_some() {
                Detail::Full
            } else if args.group.is_some() || args.query.is_some() {
                Detail::Summary
            } else {
                Detail::Groups
            }
        });
        let query = args.query.as_deref().map(str::to_lowercase);
        let filtered = tools.into_iter().filter(|tool| {
            args.group
                .as_deref()
                .is_none_or(|group| tool.target.group == group)
                && args
                    .tools
                    .as_ref()
                    .is_none_or(|names| names.contains(&tool.name))
                && query.as_ref().is_none_or(|query| {
                    tool.name.contains(query) || tool.description().to_lowercase().contains(query)
                })
        });
        if detail == Detail::Groups {
            if args.cursor.is_some() {
                return Err(groups::invalid(
                    "Group discovery has no continuation cursor",
                ));
            }
            let mut by_group = BTreeMap::<_, Vec<_>>::new();
            for tool in filtered {
                by_group
                    .entry(tool.target.group)
                    .or_default()
                    .push(tool.name);
            }
            let entries: Vec<_> = by_group.into_iter().map(|(group, tools)| {
                let description = groups::GROUPS.iter().find(|(name, _)| *name == group)
                    .map_or("Tools supplied by this deployment.", |(_, text)| *text);
                json!({"group":group,"description":description,"tool_count":tools.len(),"tools":tools})
            }).collect();
            return budget.fit(CallToolResult::structured(json!({"groups":entries})));
        }
        let selector = (
            groups::DISCOVER,
            live,
            args.workspace_id,
            &args.group,
            query.as_deref(),
            &args.tools,
            detail,
        );
        let binding = match caller {
            super::managed::InvocationCaller::Bearer(caller) => {
                read::cursor_binding(caller, selector)
            }
            super::managed::InvocationCaller::Managed(caller) => {
                super::managed::InvocationCaller::managed_cursor(caller, selector)
            }
        }?;
        let after = self.position::<String>(&binding, args.cursor.as_deref())?;
        let mut items = Vec::new();
        let mut names = Vec::new();
        let mut filtered = filtered
            .filter(|tool| after.as_ref().is_none_or(|after| tool.name > *after))
            .peekable();
        let mut page = None;
        for _ in 0..limit {
            let Some(tool) = filtered.next() else {
                break;
            };
            let mut item = json!({
                "name":tool.name,"description":tool.description(),"group":tool.target.group,
                "effect":tool.target.effect.as_str(),"requires_workspace_id":tool.target.requires_workspace,
                "requires_idempotency_key":tool.target.requires_idempotency_key,
            });
            if detail == Detail::Full {
                item["inputSchema"] = groups::argument_schema(&tool.definition);
            }
            items.push(item);
            names.push(tool.name);
            let next_cursor = if filtered.peek().is_some() {
                Some(
                    self.cursor
                        .sign(&binding, names.last().expect("page entry"))
                        .map_err(read::failure)?,
                )
            } else {
                None
            };
            match budget.fit(CallToolResult::structured(
                json!({"items":items,"next_cursor":next_cursor}),
            )) {
                Ok(result) => page = Some(result),
                Err(error) => return page.ok_or(error),
            }
        }
        Ok(page
            .unwrap_or_else(|| CallToolResult::structured(json!({"items":[],"next_cursor":null}))))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one snapshot evaluates all registered target audiences"
    )]
    async fn visible_tools(
        &self,
        caller: &McpCaller,
        workspace: Option<Uuid>,
    ) -> Result<(Vec<VisibleTool>, [u8; 32]), ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let snapshot = caller
            .discovery_snapshot(&self.auth, &mut tx)
            .await
            .map_err(read::failure)?;
        let mut admissions = [
            WorkspaceAction::Read,
            WorkspaceAction::Write,
            WorkspaceAction::AutomationWrite,
        ]
        .into_iter()
        .map(|action| {
            (
                action,
                snapshot
                    .iter()
                    .filter(|row| workspace.is_none_or(|id| row.scope.workspace_id == id))
                    .filter_map(|row| row.admitted(action).map(|principal| (row.scope, principal)))
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
        let check_writes = admissions.iter().any(|(action, scopes)| {
            !scopes.is_empty() && (*action != WorkspaceAction::Read || caller.is_agent)
        });
        let writes_allowed = if check_writes {
            match self
                .auth
                .authority()
                .check_write_access(&mut tx, caller.organization_id)
                .await
            {
                Ok(()) => true,
                Err(AuthorityError::OrganizationSuspended | AuthorityError::Denied) => false,
                Err(error) => return Err(read::failure(AuthError::from(error))),
            }
        } else {
            false
        };
        if !writes_allowed {
            admissions.retain(|(action, _)| *action == WorkspaceAction::Read);
        }
        let scopes_for = |action| {
            admissions
                .iter()
                .find(|(candidate, _)| *candidate == action)
                .map_or(&[][..], |(_, scopes)| scopes.as_slice())
        };
        let can_notify = caller.is_agent
            && writes_allowed
            && (!scopes_for(WorkspaceAction::Write).is_empty()
                || snapshot.iter().any(|row| {
                    workspace.is_none_or(|id| row.scope.workspace_id == id)
                        && row.claim_notice_eligible()
                }));
        let mut tools: Vec<_> = groups::BUILTINS
            .iter()
            .filter(|item| {
                let target = item.target;
                if !target.actor.allows(caller.is_agent) {
                    return false;
                }
                match item.full_name {
                    "automation.agent_notify" => can_notify,
                    _ if !target.requires_workspace && workspace.is_none() => true,
                    _ => scopes_for(target.action).iter().any(|(scope, _)| {
                        !super::context::edit_requires_read(item.name)
                            || scopes_for(WorkspaceAction::Read)
                                .iter()
                                .any(|(other, _)| other == scope)
                    }),
                }
            })
            .map(|item| VisibleTool {
                name: item.full_name.into(),
                definition: item.definition(),
                target: item.target,
            })
            .collect();
        if let Some(provider) = &self.catalog.provider {
            for (name, item) in &self.catalog.tools {
                for (scope, principal) in scopes_for(item.action) {
                    if scopes_for(WorkspaceAction::Read)
                        .iter()
                        .any(|(read_scope, _)| read_scope == scope)
                        && provider
                            .is_visible(context(*scope, principal.into(), &mut tx), name)
                            .await?
                    {
                        tools.push(VisibleTool {
                            name: name.clone(),
                            definition: item.definition.clone(),
                            target: item.target(),
                        });
                        break;
                    }
                }
            }
        }
        tools.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        let authority = snapshot
            .iter()
            .map(|row| Ok((row.scope.workspace_id, read::discovery_digest(row)?)))
            .collect::<Result<BTreeMap<_, _>, ErrorData>>()?;
        // Preserve stable action order, including empty action scopes, in the cursor.
        let live: Vec<_> = admissions
            .iter()
            .map(|(_, scopes)| {
                scopes
                    .iter()
                    .map(|(scope, _)| authority[&scope.workspace_id])
                    .collect::<Vec<_>>()
            })
            .collect();
        let live = read::digest((
            live,
            tools.iter().map(|tool| &tool.name).collect::<Vec<_>>(),
        ))?;
        tx.commit().await.map_err(read::database)?;
        Ok((tools, live))
    }

    pub(super) async fn extension_call(
        &self,
        caller: &McpCaller,
        mut request: CallToolRequestParams,
    ) -> Result<CallToolResult, ErrorData> {
        let missing = || ErrorData::invalid_params("Unknown tool", None);
        let item = self
            .catalog
            .tools
            .get(request.name.as_ref())
            .ok_or_else(missing)?;
        let provider = self.catalog.provider.as_ref().ok_or_else(missing)?;
        let workspace_id = request
            .arguments
            .as_mut()
            .and_then(|args| args.remove("workspace_id"))
            .and_then(|value| serde_json::from_value(value).ok())
            .ok_or_else(|| ErrorData::invalid_params("workspace_id must be a UUID", None))?;
        let scope = WorkspaceScope {
            organization_id: caller.organization_id,
            workspace_id,
        };
        let mut tx = if item.read_only {
            self.auth.begin_read().await
        } else {
            self.auth.begin().await
        }
        .map_err(read::failure)?;
        let actor = if item.read_only {
            let principal = caller
                .workspace_in_snapshot(&self.auth, &mut tx, workspace_id, item.action)
                .await
                .map_err(write::failure)?;
            if item.action != WorkspaceAction::Read {
                self.auth
                    .authority()
                    .check_write_access(&mut tx, scope.organization_id)
                    .await
                    .map_err(|error| write::failure(AuthError::from(error)))?;
            }
            caller
                .read_workspace(&self.auth, &mut tx, workspace_id)
                .await
                .map_err(read::failure)?;
            ExtensionActor::from(&principal.1)
        } else {
            extension_write(&self.auth, &mut tx, caller, scope, item.action)
                .await
                .map_err(write::failure)?
        };
        if !provider
            .is_visible(context(scope, actor, &mut tx), &request.name)
            .await?
        {
            return Err(missing());
        }
        let mut wake = None;
        let mut invocation = context(scope, actor, &mut tx);
        invocation.wake = Some(&mut wake);
        invocation.write = (!item.read_only).then_some((caller, item.action));
        let result = provider.call_tool(invocation, request).await?;
        tx.commit().await.map_err(read::database)?;
        if let Some(deadline) = wake {
            record_committed_wake(deadline);
            if let Some(wake) = &self.wake {
                wake.arm_earlier(deadline);
            }
        }
        match result {
            McpExtensionOutcome::Complete(result) => Ok(result),
            McpExtensionOutcome::AfterCommit(work) => work.await,
        }
    }

    pub(super) async fn skills(
        &self,
        caller: &McpCaller,
        cursor: Option<&str>,
    ) -> Result<ListSkillsResult, ErrorData> {
        const PAGE_SIZE: usize = 50;
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let snapshot = caller
            .discovery_snapshot(&self.auth, &mut tx)
            .await
            .map_err(read::failure)?;
        let mut scopes = Vec::new();
        let mut live = Vec::new();
        for row in &snapshot {
            if let Some(principal) = row.admitted(WorkspaceAction::Read) {
                live.push(read::discovery_digest(row)?);
                scopes.push((row.scope, principal));
            }
        }
        let workspaces: Vec<_> = scopes.iter().map(|(scope, _)| scope.workspace_id).collect();
        let personal = scopes.iter().find_map(|(_, principal)| match principal {
            McpPrincipal::Human(human) => Some(human.account_id),
            McpPrincipal::Agent(_) => None,
        });
        let mut entries = BTreeMap::new();
        for (location, summary) in
            Skills::discovery(&mut tx, caller.organization_id, &workspaces, personal)
                .await
                .map_err(read::database)?
        {
            let uri = skill_uri(summary.scope, location, &summary.slug, "SKILL.md");
            entries.insert(uri, NativeEntry::Stored(location, summary));
        }
        for (uri, embedded) in &self.catalog.skills {
            if self.embedded_visible(&mut tx, &scopes, embedded).await? {
                entries.insert(uri.clone(), NativeEntry::Embedded(embedded));
            }
        }
        let binding = read::cursor_binding(
            caller,
            ("skills/list", live, entries.keys().collect::<Vec<_>>()),
        )?;
        let after = self.position::<String>(&binding, cursor)?;
        let mut candidates: Vec<_> = entries
            .into_iter()
            .filter(|(uri, _)| after.as_ref().is_none_or(|after| uri > after))
            .take(PAGE_SIZE + 1)
            .collect();
        let mut more = candidates.len() > PAGE_SIZE;
        candidates.truncate(PAGE_SIZE);
        let keys = candidates.iter().filter_map(|(_, entry)| match entry {
            NativeEntry::Stored(_, summary) => Some(summary.id),
            NativeEntry::Embedded(_) => None,
        });
        let mut manifests = skill_manifests(&mut tx, caller.organization_id, keys).await?;
        let mut items = Vec::new();
        let mut bytes = 0;
        for (uri, entry) in candidates {
            let skill = match entry {
                NativeEntry::Embedded(embedded) => embedded.skill.clone(),
                NativeEntry::Stored(workspace, summary) => {
                    let files = manifests.remove(&summary.id).ok_or_else(invalid_manifest)?;
                    native_skill(workspace, &summary, uri, files)?
                }
            };
            bytes += serde_json::to_vec(&skill)
                .map_err(|_| invalid_manifest())?
                .len()
                + 1;
            if !items.is_empty() && bytes > super::MAX_RESPONSE - 4096 {
                more = true;
                break;
            }
            items.push(skill);
        }
        tx.commit().await.map_err(read::database)?;
        let next_cursor = if more {
            let last = items.last().expect("a nonempty Skill page");
            Some(
                self.cursor
                    .sign(&binding, &last.uri)
                    .map_err(read::failure)?,
            )
        } else {
            None
        };
        let mut result = ListSkillsResult::with_all_items(items)
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0);
        result.next_cursor = next_cursor;
        Ok(result)
    }

    pub(super) async fn skill(
        &self,
        caller: &McpCaller,
        uri: &str,
    ) -> Result<GetSkillResult, ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let skill = if let Some(embedded) = self.catalog.skills.get(uri) {
            let scopes = self
                .live_workspaces(&mut tx, caller, WorkspaceAction::Read)
                .await?;
            if !self.embedded_visible(&mut tx, &scopes, embedded).await? {
                return Err(unknown_skill());
            }
            embedded.skill.clone()
        } else {
            let request = StoredUri::parse(uri)
                .filter(|request| request.path == "SKILL.md")
                .ok_or_else(unknown_skill)?;
            let (skills, summary) = self.stored_skill(&mut tx, caller, &request).await?;
            let files =
                skill_manifests(&mut tx, skills.organization_id, std::iter::once(summary.id))
                    .await?
                    .remove(&summary.id)
                    .ok_or_else(invalid_manifest)?;
            native_skill(request.location, &summary, uri.to_owned(), files)?
        };
        tx.commit().await.map_err(read::database)?;
        Ok(GetSkillResult::new(skill)
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0))
    }

    async fn stored_skill(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
        request: &StoredUri<'_>,
    ) -> Result<(Skills, SkillSummary), ErrorData> {
        let (scope, principal) = if request.scope == SkillScope::Workspace {
            caller
                .read_workspace(&self.auth, tx, request.location)
                .await
                .map_err(read::failure)?
        } else if request.location == caller.organization_id {
            self.live_workspaces(tx, caller, WorkspaceAction::Read)
                .await?
                .into_iter()
                .next()
                .ok_or_else(unknown_skill)?
        } else {
            return Err(unknown_skill());
        };
        let skills = super::skills::visible(scope, &principal);
        let summary = skills
            .by_slug(tx, request.scope, request.slug)
            .await
            .map_err(super::skills::store_error)?;
        Ok((skills, summary))
    }

    pub(super) async fn skill_resource(
        &self,
        caller: &McpCaller,
        uri: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        let (root, _) = uri
            .strip_prefix("skill://")
            .and_then(|uri| uri.split_once('/'))
            .ok_or_else(read::hidden)?;
        let root = format!("skill://{root}/SKILL.md");
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let embedded = self
            .catalog
            .skills
            .get(&root)
            .filter(|item| item.files.contains_key(uri));
        let bytes = if let Some(item) = embedded {
            let scopes = self
                .live_workspaces(&mut tx, caller, WorkspaceAction::Read)
                .await?;
            if !self.embedded_visible(&mut tx, &scopes, item).await? {
                return Err(read::hidden());
            }
            item.files[uri].to_vec()
        } else {
            let request = StoredUri::parse(uri).ok_or_else(read::hidden)?;
            let (skills, summary) = self.stored_skill(&mut tx, caller, &request).await?;
            skills
                .file(&mut tx, &summary, &request.path)
                .await
                .map_err(super::skills::store_error)?
        };
        tx.commit().await.map_err(read::database)?;
        let resource = match std::str::from_utf8(&bytes) {
            Ok(text) if embedded.is_some() || dynamic_skill_fits_as_text(text) => {
                ResourceContents::text(text, uri).with_mime_type(
                    if uri
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
                    {
                        "text/markdown"
                    } else {
                        "text/plain"
                    },
                )
            }
            _ => ResourceContents::blob(STANDARD.encode(bytes), uri)
                .with_mime_type("application/octet-stream"),
        };
        Ok(ReadResourceResult::new(vec![resource])
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0))
    }
}

fn dynamic_skill_fits_as_text(text: &str) -> bool {
    // Reserve envelope/URI space. A 512 KiB resource can expand past the
    // 2 MiB MCP response cap as JSON text, but always fits as a base64 blob.
    !text.contains('\0')
        && text
            .bytes()
            .map(|byte| match byte {
                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
                0..=31 => 6,
                _ => 1,
            })
            .sum::<usize>()
            <= super::MAX_RESPONSE - 4096
}

enum NativeEntry<'a> {
    Embedded(&'a Embedded),
    Stored(Uuid, SkillSummary),
}

const PATH_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn skill_uri(scope: SkillScope, location: Uuid, slug: &str, path: &str) -> String {
    use std::fmt::Write as _;
    let mut uri = format!("skill://{}/{location}/{slug}", scope.as_str());
    for segment in path.split('/') {
        write!(uri, "/{}", utf8_percent_encode(segment, PATH_SEGMENT)).expect("String write");
    }
    uri
}

struct StoredUri<'a> {
    scope: SkillScope,
    location: Uuid,
    slug: &'a str,
    path: String,
}

impl<'a> StoredUri<'a> {
    fn parse(uri: &'a str) -> Option<Self> {
        let mut parts = uri.strip_prefix("skill://")?.splitn(4, '/');
        let scope = match parts.next()? {
            "organization" => SkillScope::Organization,
            "workspace" => SkillScope::Workspace,
            "personal" => SkillScope::Personal,
            _ => return None,
        };
        let location = parts.next()?.parse().ok()?;
        let slug = parts.next()?;
        let path = percent_decode_str(parts.next()?)
            .decode_utf8()
            .ok()?
            .into_owned();
        (uri == skill_uri(scope, location, slug, &path)).then_some(Self {
            scope,
            location,
            slug,
            path,
        })
    }
}

fn unknown_skill() -> ErrorData {
    ErrorData::invalid_params("Unknown skill", None)
}

fn invalid_manifest() -> ErrorData {
    ErrorData::internal_error("Invalid stored Skill manifest", None)
}

#[derive(sqlx::FromRow)]
struct ManifestFile {
    skill_id: Uuid,
    path: String,
    byte_len: i32,
    sha256: String,
    markdown: Option<Vec<u8>>,
}

async fn skill_manifests(
    db: &mut PgConnection,
    organization_id: Uuid,
    keys: impl Iterator<Item = Uuid>,
) -> Result<BTreeMap<Uuid, Vec<ManifestFile>>, ErrorData> {
    let ids = keys.collect::<Vec<_>>();
    let mut manifests = BTreeMap::<_, Vec<_>>::new();
    if ids.is_empty() {
        return Ok(manifests);
    }
    // Fetch all authorized page entries together. Companion files contribute metadata only.
    let rows: Vec<ManifestFile> = sqlx::query_as(
        "SELECT skill_id, path, byte_len, sha256, CASE WHEN path = 'SKILL.md' THEN content END AS markdown
        FROM skill_files WHERE organization_id = $1 AND skill_id = ANY($2) ORDER BY path COLLATE \"C\"",
    ).bind(organization_id).bind(&ids).fetch_all(db).await.map_err(read::database)?;
    for file in rows {
        manifests.entry(file.skill_id).or_default().push(file);
    }
    Ok(manifests)
}

fn native_skill(
    workspace: Uuid,
    summary: &SkillSummary,
    uri: String,
    rows: Vec<ManifestFile>,
) -> Result<Skill, ErrorData> {
    let info = rows
        .iter()
        .find_map(|file| file.markdown.as_deref())
        .and_then(|body| std::str::from_utf8(body).ok())
        .and_then(|body| frontmatter(body).ok())
        .ok_or_else(invalid_manifest)?;
    let resources = rows
        .into_iter()
        .map(|file| {
            SkillResource::new(
                skill_uri(summary.scope, workspace, &summary.slug, &file.path),
                format!("sha256:{}", file.sha256),
                u64::try_from(file.byte_len).expect("nonnegative Skill file length"),
            )
        })
        .collect();
    Ok(Skill::new(uri, info, SkillResources::Files(resources)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_skill_digests_are_reproducible() {
        let expected = [
            (
                "skill://coordinate-card/SKILL.md",
                "sha256:79e6e3a4fa5ae887dcf72fd411f2877ca7a1dbb916d922543a7790449a392c8a",
            ),
            (
                "skill://coordinate-card/references/workflow.md",
                "sha256:67268da151fa06bde8e0155f5560766dc4f951fcef14817ea72957fa457a89da",
            ),
            (
                "skill://discuss-and-share/SKILL.md",
                "sha256:dd40bf8a5982a6a5c4bf99c4b4376eb2db34a6f732e8a1ade3a43b778e19cc8b",
            ),
        ];
        let catalog = Catalog::new(None).unwrap();
        let actual = catalog
            .skills
            .values()
            .flat_map(|item| {
                let SkillResources::Files(files) = &item.skill.resources else {
                    panic!("static manifest")
                };
                files
                    .iter()
                    .map(|file| (file.uri.as_str(), file.digest.as_str()))
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }
}
