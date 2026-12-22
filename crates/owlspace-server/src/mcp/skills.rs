//! Read-only tools for delivery-aware Skill distribution.

use owlspace_types::skills::{SkillFilter, SkillScope};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, ErrorData, Tool, ToolAnnotations,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{Server, context::claimed_error, managed::InvocationCaller, read};
use crate::{
    auth::McpPrincipal,
    authority::WorkspaceScope,
    dispatch::context,
    skills::{Error, Skills, wire_file},
};

// Bound serialized summaries independently of the JSON-RPC/SSE envelope.
const SUMMARY_BYTES: usize = 128 * 1024;

pub(super) fn tool(name: &str) -> Option<Tool> {
    let description = match name {
        "list_skills" => {
            "List Organization, Workspace, and eligible Personal Skill packages. Continue with next_cursor."
        }
        "read_skill" => "Read a Skill file and discover its companion paths. Defaults to SKILL.md.",
        _ => return None,
    };
    let mut properties = Map::from_iter([
        (
            "workspace_id".into(),
            json!({"type": "string", "format": "uuid", "x-mcp-header": "Workspace-Id"}),
        ),
        (
            "delivery_id".into(),
            json!({"type": "string", "format": "uuid"}),
        ),
    ]);
    let mut required = vec!["workspace_id"];
    if name == "list_skills" {
        properties.insert("scope".into(), json!({"type": "string", "enum": ["all", "organization", "workspace", "personal"], "default": "all"}));
        properties.insert("limit".into(), json!({"type": "integer", "minimum": 1, "maximum": read::LIMIT, "default": read::LIMIT}));
        properties.insert("cursor".into(), json!({"type": "string"}));
    } else {
        properties.insert(
            "scope".into(),
            json!({"type": "string", "enum": ["organization", "workspace", "personal"]}),
        );
        properties.insert("slug".into(), json!({"type": "string"}));
        properties.insert(
            "path".into(),
            json!({"type": "string", "default": "SKILL.md"}),
        );
        required.extend(["scope", "slug"]);
    }
    let schema = Map::from_iter([
        ("type".into(), json!("object")),
        ("properties".into(), json!(properties)),
        ("required".into(), json!(required)),
        ("additionalProperties".into(), json!(false)),
    ]);
    Some(
        Tool::new(name.to_owned(), description, schema).with_annotations(
            ToolAnnotations::new()
                .read_only(true)
                .idempotent(true)
                .open_world(false),
        ),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    workspace_id: Uuid,
    #[serde(default)]
    scope: SkillFilter,
    delivery_id: Option<Uuid>,
    limit: Option<i64>,
    cursor: Option<String>,
}

struct SkillReader<'a> {
    tx: Transaction<'a, Postgres>,
    scope: WorkspaceScope,
    principal: Option<McpPrincipal>,
    skills: Skills,
    generation: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    workspace_id: Uuid,
    scope: SkillScope,
    slug: String,
    path: Option<String>,
    delivery_id: Option<Uuid>,
}

#[allow(clippy::needless_pass_by_value)] // Result::map_err adapter.
pub(super) fn store_error(error: Error) -> ErrorData {
    match error {
        Error::Database(error) => read::database(error),
        Error::Invalid(message) => ErrorData::invalid_params(message, None),
        _ => read::hidden(),
    }
}

pub(super) const fn visible(scope: WorkspaceScope, principal: &McpPrincipal) -> Skills {
    Skills::workspace(
        scope,
        match principal {
            McpPrincipal::Human(human) => Some(human.account_id),
            McpPrincipal::Agent(_) => None,
        },
    )
}

impl Server {
    async fn skills_reader(
        &self,
        caller: InvocationCaller<'_>,
        workspace_id: Uuid,
        delivery_id: Option<Uuid>,
    ) -> Result<SkillReader<'_>, ErrorData> {
        if let InvocationCaller::Managed(caller) = caller {
            let scope = caller.scope();
            if scope.workspace_id != workspace_id
                || delivery_id.is_some_and(|id| id != caller.delivery_id())
            {
                return Err(read::hidden());
            }
            let tx = caller
                .begin_read(&self.auth, scope)
                .await
                .map_err(read::failure)?;
            return Ok(SkillReader {
                tx,
                scope,
                principal: None,
                skills: Skills::workspace(scope, None),
                generation: Some(caller.generation()),
            });
        }
        let caller = caller.bearer()?;
        if !caller.workspaces.contains_key(&workspace_id) {
            return Err(read::hidden());
        }
        if caller.is_agent
            && let Some(id) = delivery_id
        {
            let scope = WorkspaceScope {
                organization_id: caller.organization_id,
                workspace_id,
            };
            let claim = context::claimed(&self.auth, scope, caller.token.expose(), id, None)
                .await
                .map_err(claimed_error)?;
            let generation = claim.generation();
            return Ok(SkillReader {
                tx: claim.tx,
                scope,
                principal: Some(McpPrincipal::Agent(claim.agent)),
                skills: Skills::workspace(
                    scope,
                    claim
                        .access
                        .personal_instructions
                        .then_some(claim.agent.owner_account_id),
                ),
                generation,
            });
        }
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, workspace_id)
            .await
            .map_err(read::failure)?;
        Ok(SkillReader {
            tx,
            scope,
            skills: visible(scope, &principal),
            principal: Some(principal),
            generation: None,
        })
    }

    pub(super) async fn call_skill_tool(
        &self,
        caller: InvocationCaller<'_>,
        request: CallToolRequestParams,
    ) -> Result<CallToolResult, ErrorData> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        let invalid = |_| ErrorData::invalid_params("Invalid Skill tool arguments", None);
        if request.name == "list_skills" {
            let input = serde_json::from_value(args).map_err(invalid)?;
            return self.list_skill_tool(caller, input).await;
        }
        let input: Read = serde_json::from_value(args).map_err(invalid)?;
        let SkillReader { mut tx, skills, .. } = self
            .skills_reader(caller, input.workspace_id, input.delivery_id)
            .await?;
        require_personal(skills, input.scope == SkillScope::Personal)?;
        let skill = skills
            .by_slug(&mut tx, input.scope, &input.slug)
            .await
            .map_err(store_error)?;
        let path = input.path.unwrap_or_else(|| "SKILL.md".into());
        let bytes = skills
            .file(&mut tx, &skill, &path)
            .await
            .map_err(store_error)?;
        let files = skills
            .paths(&mut tx, &skill)
            .await
            .map_err(read::database)?;
        let file = wire_file(path, bytes);
        tx.commit().await.map_err(read::database)?;
        let data = json!({
            "scope": skill.scope, "slug": skill.slug, "path": file.path,
            "revision": skill.revision, "digest": skill.digest, "files": files,
            "content": file.content, "encoding": file.encoding,
        });
        let mut response = CallToolResult::structured(data);
        if serde_json::to_vec(&response)
            .map_err(|_| read::internal())?
            .len()
            > super::MAX_RESPONSE - 4096
        {
            super::compact_tool_result(&mut response, "Skill file content");
        }
        Ok(response)
    }

    async fn list_skill_tool(
        &self,
        caller: InvocationCaller<'_>,
        input: List,
    ) -> Result<CallToolResult, ErrorData> {
        let limit = read::limit(input.limit)?;
        let SkillReader {
            mut tx,
            scope,
            principal,
            skills,
            generation,
        } = self
            .skills_reader(caller, input.workspace_id, input.delivery_id)
            .await?;
        require_personal(skills, input.scope == SkillFilter::Personal)?;
        let selector = (
            "list_skills",
            input.scope,
            input.delivery_id,
            generation,
            skills.personal,
        );
        let binding = match caller {
            InvocationCaller::Managed(caller) => {
                InvocationCaller::managed_cursor(caller, selector)?
            }
            InvocationCaller::Bearer(caller) => {
                self.workspace_binding(
                    &mut tx,
                    caller,
                    scope,
                    &principal.ok_or_else(read::hidden)?,
                    selector,
                )
                .await?
            }
        };
        let after = self.position(&binding, input.cursor.as_deref())?;
        let mut items = skills
            .list_page(&mut tx, input.scope, after.as_ref(), limit + 1)
            .await
            .map_err(read::database)?;
        let mut remaining = SUMMARY_BYTES - 2; // JSON array brackets.
        let mut count = 0;
        for item in items
            .iter()
            .take(usize::try_from(limit).expect("bounded page limit"))
        {
            let bytes = serde_json::to_vec(item)
                .map_err(|_| read::internal())?
                .len();
            let Some(rest) = remaining.checked_sub(bytes + 1) else {
                break;
            };
            remaining = rest;
            count += 1;
        }
        if count == 0 && !items.is_empty() {
            return Err(read::internal());
        }
        // Keep one lookahead item so the cursor follows the last emitted summary.
        items.truncate(usize::try_from(count + 1).expect("bounded page length"));
        let page = self.page(&binding, items, count, |item| {
            (item.scope, item.slug.clone())
        })?;
        tx.commit().await.map_err(read::database)?;
        let mut response =
            CallToolResult::success(vec![ContentBlock::text("Visible Skill packages")]);
        response.structured_content =
            Some(serde_json::to_value(page).map_err(|_| read::internal())?);
        Ok(response)
    }
}

fn require_personal(skills: Skills, requested: bool) -> Result<(), ErrorData> {
    if requested && skills.personal.is_none() {
        return Err(ErrorData::invalid_params(
            "Personal Skills require an eligible active claimed delivery_id for this Agent",
            None,
        ));
    }
    Ok(())
}
