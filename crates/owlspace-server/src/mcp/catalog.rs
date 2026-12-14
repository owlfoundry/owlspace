//! Static registration and caller-scoped discovery for Remote MCP extensions.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::future::BoxFuture;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResult, ErrorData, GetSkillResult, ListSkillsResult,
    ListToolsResult, ReadResourceResult, ResourceContents, Skill, SkillFrontmatter, SkillResource,
    SkillResources, Tool,
};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{Server, builtin_tools, read, write};
use crate::{
    auth::{AuthError, BearerSurface, McpCaller, McpPrincipal},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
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
    pub definition: Tool,
    pub action: WorkspaceAction,
}

/// Identity established by the Core authorizer for this transaction and Workspace.
pub struct McpExtensionContext<'a> {
    scope: WorkspaceScope,
    account_id: Uuid,
    principal_id: Option<Uuid>,
    agent_id: Option<Uuid>,
    connection: &'a mut PgConnection,
}

impl McpExtensionContext<'_> {
    #[must_use]
    pub const fn scope(&self) -> WorkspaceScope {
        self.scope
    }

    #[must_use]
    pub const fn account_id(&self) -> Uuid {
        self.account_id
    }

    #[must_use]
    pub const fn principal_id(&self) -> Option<Uuid> {
        self.principal_id
    }

    #[must_use]
    pub const fn agent_id(&self) -> Option<Uuid> {
        self.agent_id
    }

    /// Use this connection for scoped extension operations. Core controls the transaction.
    pub fn connection(&mut self) -> &mut PgConnection {
        self.connection
    }
}

/// Trusted deployment extension. Visibility callbacks use a read-only snapshot during listing.
/// Tool invocations use the same transaction for authorization and the extension operation.
pub trait McpExtensionProvider: Send + Sync + 'static {
    /// Tool schemas require a `workspace_id` UUID and declare any `x-mcp-header` bindings.
    fn tools(&self) -> Vec<McpExtensionTool>;
    fn skills(&self) -> Vec<McpStaticSkill>;
    /// Check visibility of a registered tool name or canonical SKILL.md URI in this Workspace.
    fn is_visible<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        name_or_uri: &'a str,
    ) -> BoxFuture<'a, Result<bool, ErrorData>>;
    fn call_tool<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        request: CallToolRequestParams,
    ) -> BoxFuture<'a, Result<CallToolResult, ErrorData>>;
}

fn context<'a>(
    scope: WorkspaceScope,
    principal: &McpPrincipal,
    connection: &'a mut PgConnection,
) -> McpExtensionContext<'a> {
    let (account_id, principal_id, agent_id) = match principal {
        McpPrincipal::Human(actor) => (actor.account_id, actor.principal_id, None),
        McpPrincipal::Agent(actor) => (
            actor.owner_account_id,
            Some(actor.principal_id),
            Some(actor.agent_id),
        ),
    };
    McpExtensionContext {
        scope,
        account_id,
        principal_id,
        agent_id,
        connection,
    }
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
        let yaml = markdown
            .split_once('\n')
            .and_then(|(first, rest)| {
                if first.trim_end_matches('\r') != "---" {
                    return None;
                }
                let mut offset = 0;
                for line in rest.split_inclusive('\n') {
                    if line.trim_end_matches(['\n', '\r']) == "---" {
                        return Some(&rest[..offset]);
                    }
                    offset += line.len();
                }
                None
            })
            .ok_or_else(|| format!("missing frontmatter in {uri}"))?;
        let frontmatter: SkillFrontmatter = yaml_serde::from_str(yaml)
            .map_err(|error| format!("invalid frontmatter in {uri}: {error}"))?;
        // The registration name also determines our canonical URI host.
        if frontmatter.name != bundle.name
            || !bundle
                .name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || frontmatter.description.trim().is_empty()
            || frontmatter.description.chars().count() > 1024
        {
            return Err(format!("invalid Agent Skills name or description in {uri}"));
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
    pub(super) fn new(
        provider: Option<Arc<dyn McpExtensionProvider>>,
        builtins: impl IntoIterator<Item = Tool>,
    ) -> Result<Self, String> {
        let names: BTreeSet<_> = builtins.into_iter().map(|tool| tool.name).collect();
        let mut tools = BTreeMap::new();
        let mut bundles: Vec<_> = BUILTIN_SKILLS
            .iter()
            .map(|bundle| Embedded::compile(bundle, false))
            .collect::<Result<_, _>>()?;
        if let Some(provider) = &provider {
            for tool in provider.tools() {
                let name = tool.definition.name.to_string();
                if names.contains(name.as_str()) || tools.contains_key(&name) {
                    return Err(format!("duplicate MCP tool {name}"));
                }
                if !matches!(
                    tool.action,
                    WorkspaceAction::Read
                        | WorkspaceAction::Write
                        | WorkspaceAction::AutomationWrite
                ) {
                    return Err(format!("invalid Workspace action for MCP tool {name}"));
                }
                let schema = &tool.definition.input_schema;
                if schema.get("type").and_then(serde_json::Value::as_str) != Some("object")
                    || schema
                        .get("properties")
                        .and_then(|props| props.pointer("/workspace_id/type"))
                        .and_then(serde_json::Value::as_str)
                        != Some("string")
                    || !schema
                        .get("required")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|items| items.iter().any(|item| item == "workspace_id"))
                {
                    return Err(format!(
                        "MCP tool {name} must accept a required workspace_id"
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

impl Server {
    async fn visible_catalog<'a, T>(
        &self,
        caller: &McpCaller,
        entries: Vec<(&'a String, &'a T, bool)>,
    ) -> Result<(Vec<&'a T>, Vec<[u8; 32]>), ErrorData>
    where
        T: Sync + 'a,
    {
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let scopes = self
            .live_workspaces(&mut tx, caller, WorkspaceAction::Read)
            .await?;
        let mut live = Vec::with_capacity(scopes.len());
        for (scope, principal) in &scopes {
            live.push(self.workspace_authority(&mut tx, *scope, principal).await?);
        }
        let mut visible = Vec::new();
        if !scopes.is_empty() {
            for (name, entry, extension) in entries {
                if !extension {
                    visible.push(entry);
                } else if let Some(provider) = &self.catalog.provider {
                    for (scope, principal) in &scopes {
                        if provider
                            .is_visible(context(*scope, principal, &mut tx), name)
                            .await?
                        {
                            visible.push(entry);
                            break;
                        }
                    }
                }
            }
        }
        tx.commit().await.map_err(read::database)?;
        Ok((visible, live))
    }

    pub(super) async fn tools_page(
        &self,
        caller: &McpCaller,
        cursor: Option<&str>,
    ) -> Result<ListToolsResult, ErrorData> {
        let (tools, live) = self.visible_tools(caller).await?;
        let binding = read::cursor_binding(caller, ("tools/list", live))?;
        let after = self.position::<String>(&binding, cursor)?;
        let page = self.page(
            &binding,
            tools
                .into_iter()
                .filter(|tool| {
                    after
                        .as_deref()
                        .is_none_or(|after| tool.name.as_ref() > after)
                })
                .take(usize::try_from(read::LIMIT + 1).expect("bounded page size"))
                .collect(),
            read::LIMIT,
            |tool| tool.name.clone(),
        )?;
        let mut result = ListToolsResult::with_all_items(page.items)
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0);
        result.next_cursor = page.next_cursor;
        Ok(result)
    }
    async fn visible_tools(&self, caller: &McpCaller) -> Result<(Vec<Tool>, [u8; 32]), ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let mut admissions = Vec::new();
        for action in [
            WorkspaceAction::Read,
            WorkspaceAction::Write,
            WorkspaceAction::AutomationWrite,
        ] {
            admissions.push((action, self.live_workspaces(&mut tx, caller, action).await?));
        }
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
        let can_notify = if !caller.is_agent || !writes_allowed {
            false
        } else if !scopes_for(WorkspaceAction::Write).is_empty() {
            true
        } else if let Some((scope, McpPrincipal::Agent(agent))) =
            scopes_for(WorkspaceAction::Read).first()
        {
            self.run_notice_eligible(&mut tx, *scope, agent).await?
        } else {
            false
        };
        let mut tools = builtin_tools();
        tools.retain(|tool| {
            let name = tool.name.as_ref();
            match name {
                "list_workspaces" => true,
                "agent_notify" => can_notify,
                _ => scopes_for(
                    write::action(name)
                        .or_else(|| super::context::action(name))
                        .unwrap_or(WorkspaceAction::Read),
                )
                .iter()
                .any(|(scope, _)| {
                    !super::context::edit_requires_read(name)
                        || scopes_for(WorkspaceAction::Read)
                            .iter()
                            .any(|(read_scope, _)| read_scope == scope)
                }),
            }
        });
        if let Some(provider) = &self.catalog.provider {
            for (name, item) in &self.catalog.tools {
                for (scope, principal) in scopes_for(item.action) {
                    if scopes_for(WorkspaceAction::Read)
                        .iter()
                        .any(|(read_scope, _)| read_scope == scope)
                        && provider
                            .is_visible(context(*scope, principal, &mut tx), name)
                            .await?
                    {
                        tools.push(item.definition.clone());
                        break;
                    }
                }
            }
        }
        tools.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        let mut live = Vec::new();
        for (_, scopes) in &admissions {
            let mut authority = Vec::with_capacity(scopes.len());
            for (scope, principal) in scopes {
                authority.push(self.workspace_authority(&mut tx, *scope, principal).await?);
            }
            // The action order above is stable; empty action scopes also affect the binding.
            live.push(authority);
        }
        let live = read::digest((
            live,
            tools.iter().map(|tool| &tool.name).collect::<Vec<_>>(),
        ))?;
        tx.commit().await.map_err(read::database)?;
        Ok((tools, live))
    }

    // Claim-bound automation notices use Read admission, plus the target owner's
    // Workspace Write eligibility. The actual notice still validates the held claim.
    async fn run_notice_eligible(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        agent: &crate::auth::AgentAuthority,
    ) -> Result<bool, ErrorData> {
        match self
            .auth
            .authority()
            .authorizer()
            .agent_owner(tx, scope, agent.owner_account_id, WorkspaceAction::Write)
            .await
        {
            Ok(_) => (),
            Err(AuthorityError::Denied) => return Ok(false),
            Err(error) => return Err(read::failure(AuthError::from(error))),
        }
        sqlx::query_scalar("SELECT 'automation' = ANY(delivery_purposes) FROM agents WHERE (organization_id,workspace_id,id) = ($1,$2,$3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(agent.agent_id).fetch_one(&mut **tx).await.map_err(read::database)
    }

    pub(super) async fn extension_call(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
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
            .as_ref()
            .and_then(|args| args.get("workspace_id"))
            .and_then(serde_json::Value::as_str)
            .and_then(|value| Uuid::parse_str(value).ok())
            .ok_or_else(|| ErrorData::invalid_params("workspace_id must be a UUID", None))?;
        let scope = WorkspaceScope {
            organization_id: caller.organization_id,
            workspace_id,
        };
        let mut tx = if item.action == WorkspaceAction::Read {
            self.auth.begin_read().await
        } else {
            self.auth.begin().await
        }
        .map_err(read::failure)?;
        let principal = if caller.is_agent {
            self.auth
                .authorize_agent(&mut tx, caller.token.expose(), scope, item.action)
                .await
                .map(McpPrincipal::Agent)
        } else {
            self.auth
                .authorize_bearer(
                    &mut tx,
                    caller.token.expose(),
                    BearerSurface::Mcp,
                    scope,
                    item.action,
                )
                .await
                .map(McpPrincipal::Human)
        }
        .map_err(write::failure)?;
        if !provider
            .is_visible(context(scope, &principal, &mut tx), &request.name)
            .await?
        {
            return Err(missing());
        }
        let result = provider
            .call_tool(context(scope, &principal, &mut tx), request)
            .await?;
        tx.commit().await.map_err(read::database)?;
        Ok(result)
    }

    pub(super) async fn skills(
        &self,
        caller: &McpCaller,
        cursor: Option<&str>,
    ) -> Result<ListSkillsResult, ErrorData> {
        let (visible, live) = self
            .visible_catalog(
                caller,
                self.catalog
                    .skills
                    .iter()
                    .map(|(uri, item)| (uri, item, item.extension))
                    .collect(),
            )
            .await?;
        let binding = read::cursor_binding(
            caller,
            (
                "skills/list",
                live,
                visible
                    .iter()
                    .map(|entry| &entry.skill.uri)
                    .collect::<Vec<_>>(),
            ),
        )?;
        let after = self.position::<String>(&binding, cursor)?;
        let page = self.page(
            &binding,
            visible
                .into_iter()
                .filter(|entry| after.as_ref().is_none_or(|after| entry.skill.uri > *after))
                .take(51)
                .map(|entry| entry.skill.clone())
                .collect(),
            50,
            |skill| skill.uri.clone(),
        )?;
        let mut result = ListSkillsResult::with_all_items(page.items)
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0);
        result.next_cursor = page.next_cursor;
        Ok(result)
    }

    pub(super) async fn skill(
        &self,
        caller: &McpCaller,
        uri: &str,
    ) -> Result<GetSkillResult, ErrorData> {
        let (visible, _) = self
            .visible_catalog(
                caller,
                self.catalog
                    .skills
                    .get_key_value(uri)
                    .map(|(uri, item)| (uri, item, item.extension))
                    .into_iter()
                    .collect(),
            )
            .await?;
        let item = visible
            .first()
            .ok_or_else(|| ErrorData::invalid_params("Unknown skill", None))?;
        Ok(GetSkillResult::new(item.skill.clone())
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0))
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
        let (visible, _) = self
            .visible_catalog(
                caller,
                self.catalog
                    .skills
                    .get_key_value(&root)
                    .map(|(uri, item)| (uri, item, item.extension))
                    .into_iter()
                    .collect(),
            )
            .await?;
        let bytes = visible
            .first()
            .and_then(|item| item.files.get(uri))
            .ok_or_else(read::hidden)?;
        let resource = match std::str::from_utf8(bytes) {
            Ok(text) => ResourceContents::text(text, uri).with_mime_type(
                if uri
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"))
                {
                    "text/markdown"
                } else {
                    "text/plain"
                },
            ),
            Err(_) => ResourceContents::blob(STANDARD.encode(bytes), uri)
                .with_mime_type("application/octet-stream"),
        };
        Ok(ReadResourceResult::new(vec![resource])
            .with_cache_scope(CacheScope::Private)
            .with_ttl_ms(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_skill_digests_are_reproducible() {
        let expected = [
            (
                "skill://coordinate-card/SKILL.md",
                "sha256:77d5b7f3e3310f823239ab9d9aeeb7b1af339ef17224510537fe419c2e7521f3",
            ),
            (
                "skill://coordinate-card/references/workflow.md",
                "sha256:67268da151fa06bde8e0155f5560766dc4f951fcef14817ea72957fa457a89da",
            ),
            (
                "skill://discuss-and-share/SKILL.md",
                "sha256:fe1a19d98ae589a60407fb35324f4d956da2832a26fdd4e393d8ecb3945798f1",
            ),
        ];
        let catalog = Catalog::new(None, []).unwrap();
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
