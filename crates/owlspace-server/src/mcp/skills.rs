//! Read-only tools for delivery-aware Skill distribution.

use owlspace_types::skills::{SkillFilter, SkillScope};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, ErrorData, Tool, ToolAnnotations,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{Server, context::claimed_error, read};
use crate::{
    auth::{McpCaller, McpPrincipal},
    authority::{WorkspaceAction, WorkspaceScope},
    dispatch::context,
    skills::{Error, Skills, wire_file},
};

pub(super) fn tools() -> impl Iterator<Item = Tool> {
    [
        ("list_skills", "List Workspace and eligible Personal Skill packages."),
        ("read_skill", "Read a Skill file and discover its companion paths. Defaults to SKILL.md."),
    ].into_iter().map(|(name, description)| {
        let mut properties = Map::from_iter([
            ("workspace_id".into(), json!({"type": "string", "format": "uuid", "x-mcp-header": "Workspace-Id"})),
            ("delivery_id".into(), json!({"type": "string", "format": "uuid"})),
        ]);
        let mut required = vec!["workspace_id"];
        if name == "list_skills" {
            properties.insert("scope".into(), json!({"type": "string", "enum": ["all", "workspace", "personal"], "default": "all"}));
        } else {
            properties.insert("scope".into(), json!({"type": "string", "enum": ["workspace", "personal"]}));
            properties.insert("slug".into(), json!({"type": "string"}));
            properties.insert("path".into(), json!({"type": "string", "default": "SKILL.md"}));
            required.extend(["scope", "slug"]);
        }
        let schema = Map::from_iter([
            ("type".into(), json!("object")),
            ("properties".into(), json!(properties)),
            ("required".into(), json!(required)),
            ("additionalProperties".into(), json!(false)),
        ]);
        Tool::new(name, description, schema).with_annotations(
            ToolAnnotations::new().read_only(true).idempotent(true).open_world(false),
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    workspace_id: Uuid,
    #[serde(default)]
    scope: SkillFilter,
    delivery_id: Option<Uuid>,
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
    Skills {
        scope,
        personal: match principal {
            McpPrincipal::Human(human) => Some(human.account_id),
            McpPrincipal::Agent(_) => None,
        },
    }
}

impl Server {
    async fn skills_reader(
        &self,
        caller: &McpCaller,
        workspace_id: Uuid,
        delivery_id: Option<Uuid>,
    ) -> Result<(Transaction<'_, Postgres>, Skills), ErrorData> {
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
            let claim = context::claimed(
                &self.auth,
                scope,
                caller.token.expose(),
                id,
                WorkspaceAction::Read,
            )
            .await
            .map_err(claimed_error)?;
            return Ok((
                claim.tx,
                Skills {
                    scope,
                    personal: claim.access.personal_instructions.then_some(claim.owner),
                },
            ));
        }
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, workspace_id)
            .await
            .map_err(read::failure)?;
        Ok((tx, visible(scope, &principal)))
    }

    pub(super) async fn call_skill_tool(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
    ) -> Result<CallToolResult, ErrorData> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        let invalid = |_| ErrorData::invalid_params("Invalid Skill tool arguments", None);
        let listing = request.name == "list_skills";
        let (tx, result) = if listing {
            let input: List = serde_json::from_value(args).map_err(invalid)?;
            let (mut tx, skills) = self
                .skills_reader(caller, input.workspace_id, input.delivery_id)
                .await?;
            require_personal(skills, input.scope == SkillFilter::Personal)?;
            let items = skills
                .list(&mut tx, input.scope)
                .await
                .map_err(read::database)?;
            (tx, json!({"items": items}))
        } else {
            let input: Read = serde_json::from_value(args).map_err(invalid)?;
            let (mut tx, skills) = self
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
            (
                tx,
                json!({"scope": skill.scope, "slug": skill.slug, "path": file.path,
                "revision": skill.revision, "digest": skill.digest, "files": files,
                "content": file.content, "encoding": file.encoding}),
            )
        };
        tx.commit().await.map_err(read::database)?;
        // MCP limits responses to 2 MiB; the full catalog fits once, including
        // escaped descriptions, but can exceed the limit when duplicated as text.
        if listing {
            let mut response =
                CallToolResult::success(vec![ContentBlock::text("Visible Skill packages")]);
            response.structured_content = Some(result);
            Ok(response)
        } else {
            Ok(CallToolResult::structured(result))
        }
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
