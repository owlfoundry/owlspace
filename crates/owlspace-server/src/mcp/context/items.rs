use owlspace_types::instructions::{CreateInstructionItem, InstructionItem};
use rmcp::{
    model::{CallToolResult, ErrorData},
    schemars::{self, JsonSchema},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::super::{
    read::{database, failure, hidden, load_board, workspace_caller},
    schema,
};
use super::{
    Access, DELIVERY_DESCRIPTION, Server, ToolResponseBudget, caller_scope, claimed_error, invalid,
    observation_limit, parse, read_conflict,
};
use crate::{
    auth::{AuthError, McpCaller, McpPrincipal},
    authority::{
        InviteScope,
        records::{AuditOutcome, audit},
    },
    channels::Channels,
    context_observations::{Kind, Observation},
    dispatch::context::{self, EntityInstructions, InstructionTargets},
    instructions::{self, Error, Namespace, Patch},
};

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_field_names,
    reason = "entity selector IDs in the public schema"
)]
pub(super) struct Instructions {
    #[schemars(with = "schema::Uuid")]
    workspace_id: Uuid,
    #[schemars(with = "Option<schema::Uuid>", extend("description" = DELIVERY_DESCRIPTION))]
    delivery_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    board_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    column_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    channel_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    machine_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    agent_id: Option<Uuid>,
}

impl Instructions {
    pub(super) fn for_managed(
        &self,
        caller: &crate::dispatch::ManagedToolCaller,
    ) -> Result<InstructionTargets, ErrorData> {
        if self.workspace_id != caller.scope().workspace_id
            || self
                .delivery_id
                .is_some_and(|id| id != caller.delivery_id())
        {
            return Err(hidden());
        }
        Ok(InstructionTargets {
            board_id: self.board_id,
            column_id: self.column_id,
            channel_id: self.channel_id,
            machine_id: self.machine_id,
            agent_id: self.agent_id,
        })
    }
}

impl Server {
    pub(super) async fn get_instructions(
        &self,
        caller: &McpCaller,
        args: Instructions,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let selectors = InstructionTargets {
            board_id: args.board_id,
            column_id: args.column_id,
            channel_id: args.channel_id,
            machine_id: args.machine_id,
            agent_id: args.agent_id,
        };
        if !caller.is_agent {
            if args.delivery_id.is_some() {
                return Err(invalid("delivery_id requires an Agent Credential"));
            }
            let xml = self
                .human_instructions(caller, args.workspace_id, selectors)
                .await?;
            return budget.fit(CallToolResult::structured(
                json!({"instructions": xml.unwrap_or_default()}),
            ));
        }
        let scope = caller_scope(caller, args.workspace_id)?;
        let Some(id) = args.delivery_id else {
            let mut tx = self.auth.begin_read().await.map_err(failure)?;
            let (_, principal) = caller
                .read_workspace(&self.auth, &mut tx, args.workspace_id)
                .await
                .map_err(failure)?;
            let McpPrincipal::Agent(agent) = principal else {
                return Err(hidden());
            };
            let actual = InstructionTargets {
                machine_id: Some(agent.machine_id),
                agent_id: Some(agent.agent_id),
                ..InstructionTargets::default()
            };
            if !selectors.within(actual) {
                return Err(invalid(
                    "Without a delivery, an Agent may select only its own Machine and Agent",
                ));
            }
            let (xml, _) = context::delivery_instructions(&mut tx, scope, actual, None, None)
                .await
                .map_err(database)?;
            return self
                .finish_context_read(
                    tx,
                    None,
                    &[],
                    CallToolResult::structured(json!({"instructions":xml.unwrap_or_default()})),
                    budget,
                )
                .await;
        };
        let mut run = context::claimed(&self.auth, scope, caller.token.expose(), id, None)
            .await
            .map_err(claimed_error)?;
        let targets = run.instruction_targets().await.map_err(database)?;
        if !selectors.within(targets) {
            return Err(invalid(
                "Instruction selectors must match the claimed delivery",
            ));
        }
        let claim = run.observation_claim().map_err(claimed_error)?;
        let provided = run
            .provided_instructions(&self.auth)
            .await
            .map_err(claimed_error)?;
        let (xml, observed) = context::delivery_instructions(
            &mut run.tx,
            scope,
            targets,
            run.access
                .personal_instructions
                .then_some(run.agent.owner_account_id),
            provided.as_deref(),
        )
        .await
        .map_err(database)?;
        let result = CallToolResult::structured(json!({"instructions": xml.unwrap_or_default()}));
        self.finish_context_read(run.tx, Some(claim), &observed, result, budget)
            .await
    }

    async fn human_instructions(
        &self,
        caller: &McpCaller,
        workspace_id: Uuid,
        targets: InstructionTargets,
    ) -> Result<Option<String>, ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, workspace_id)
            .await
            .map_err(failure)?;
        let McpPrincipal::Human(human) = principal else {
            return Err(hidden());
        };
        let shared = instructions::shared_layers(
            &mut tx,
            scope.organization_id,
            scope.workspace_id,
            Some(human.account_id),
        )
        .await
        .map_err(database)?;
        let mut entities = EntityInstructions::default();
        if let Some(board) = targets.board_id {
            entities.board = Some(load_board(&mut tx, scope, board).await?.fields.instructions);
        }
        if let Some(column) = targets.column_id {
            entities.column = Some(sqlx::query_scalar("SELECT c.instructions FROM columns c JOIN boards b
                ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
                WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, $3)
                AND ($4::uuid IS NULL OR c.board_id = $4) AND c.archived_at IS NULL AND b.archived_at IS NULL")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(column).bind(targets.board_id)
                .fetch_optional(&mut *tx).await.map_err(database)?.ok_or_else(hidden)?);
        }
        if let Some(channel) = targets.channel_id {
            entities.channel = Some(
                Channels::new(&self.auth)
                    .mcp_channel(&mut tx, scope, workspace_caller(caller), channel)
                    .await
                    .map_err(failure)?
                    .instructions,
            );
        }
        let machine = match (targets.machine_id, targets.agent_id) {
            (Some(machine), _) => Some(machine),
            (None, Some(agent)) => Some(
                sqlx::query_scalar(
                    "SELECT machine_id FROM agents
                WHERE (organization_id, workspace_id, id) = ($1, $2, $3) AND removed_at IS NULL",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(agent)
                .fetch_optional(&mut *tx)
                .await
                .map_err(database)?
                .ok_or_else(hidden)?,
            ),
            (None, None) => None,
        };
        if let Some(machine) = machine {
            entities.machine = Some(
                self.auth
                    .fleet_instructions_for(
                        &mut tx,
                        scope,
                        McpPrincipal::Human(human),
                        machine,
                        None,
                    )
                    .await
                    .map_err(failure)?,
            );
            if let Some(agent) = targets.agent_id {
                entities.agent = Some(
                    self.auth
                        .fleet_instructions_for(
                            &mut tx,
                            scope,
                            McpPrincipal::Human(human),
                            machine,
                            Some(agent),
                        )
                        .await
                        .map_err(failure)?,
                );
            }
        }
        tx.commit().await.map_err(database)?;
        let layers: Vec<_> = shared.iter().map(Vec::as_slice).collect();
        Ok(instructions::render_instructions_xml(&layers, entities.blocks(), None).0)
    }
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    title: String,
    body: String,
    enabled: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct Edit {
    #[schemars(with = "schema::Uuid")]
    id: Uuid,
    old_string: String,
    new_string: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    #[schemars(with = "schema::Uuid")]
    id: Uuid,
    title: Option<String>,
    body: Option<String>,
    enabled: Option<bool>,
    #[schemars(range(min = i32::MIN, max = i32::MAX))]
    position: Option<i32>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct Delete {
    #[schemars(with = "schema::Uuid")]
    id: Uuid,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(super) struct List {}

enum Mutation {
    Create(Create),
    Edit(Edit),
    Update(Update),
    Delete(Delete),
}

impl Mutation {
    const fn id(&self) -> Option<Uuid> {
        match self {
            Self::Create(_) => None,
            Self::Edit(input) => Some(input.id),
            Self::Update(input) => Some(input.id),
            Self::Delete(input) => Some(input.id),
        }
    }

    const fn event(&self) -> &'static str {
        match self {
            Self::Create(_) => "instruction.create",
            Self::Edit(_) | Self::Update(_) => "instruction.update",
            Self::Delete(_) => "instruction.delete",
        }
    }

    async fn apply(
        self,
        tx: &mut sqlx::PgConnection,
        namespace: Namespace,
        writer: crate::memory::Writer,
        current: Option<InstructionItem>,
    ) -> Result<Option<InstructionItem>, Error> {
        match self {
            Self::Create(input) => Ok(Some(
                namespace
                    .create(
                        tx,
                        writer,
                        CreateInstructionItem {
                            title: input.title,
                            body: input.body,
                            enabled: input.enabled,
                            position: None,
                        },
                    )
                    .await?,
            )),
            Self::Edit(input) => {
                let item = current.ok_or(Error::NotFound)?;
                let body =
                    instructions::replace_body(&item.body, &input.old_string, &input.new_string)?;
                Ok(Some(
                    namespace
                        .update(
                            tx,
                            writer,
                            item,
                            Patch {
                                body: Some(body),
                                ..Patch::default()
                            },
                        )
                        .await?,
                ))
            }
            Self::Update(input) => Ok(Some(
                namespace
                    .update(
                        tx,
                        writer,
                        current.ok_or(Error::NotFound)?,
                        Patch {
                            title: input.title,
                            body: input.body,
                            enabled: input.enabled,
                            position: input.position,
                        },
                    )
                    .await?,
            )),
            Self::Delete(_) => {
                namespace
                    .delete(tx, current.ok_or(Error::NotFound)?.id)
                    .await?;
                Ok(None)
            }
        }
    }
}

impl Server {
    pub(super) async fn instruction_operation(
        &self,
        access: Access<'_>,
        name: &str,
        args: Value,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let Access {
            mut tx,
            scope,
            owner,
            writer,
            actor,
            claim,
            can_read,
        } = access;
        let namespace = Namespace {
            organization_id: scope.organization_id,
            owner,
        };
        if name == "instruction_list" {
            let List {} = parse(args)?;
            return self
                .list_instruction_items(tx, namespace, claim, budget)
                .await;
        }
        let change = match name {
            "instruction_create" => Mutation::Create(parse(args)?),
            "instruction_edit" => Mutation::Edit(parse(args)?),
            "instruction_update" => Mutation::Update(parse(args)?),
            "instruction_delete" => Mutation::Delete(parse(args)?),
            _ => return Err(invalid("Unknown Instruction tool")),
        };
        let id = change.id();
        let current = if let Some(id) = id {
            namespace.read(&mut tx, id).await.map_err(database)?
        } else {
            None
        };
        let absent = |id: Uuid| Observation {
            kind: Kind::Instruction,
            scope: namespace.scope(),
            key: id.to_string(),
            version: None,
        };
        if let (Some(claim), Some(id)) = (claim, id) {
            let observed = current
                .as_ref()
                .map_or_else(|| absent(id), Observation::instruction);
            if !claim.agrees(&mut tx, &observed).await.map_err(database)? {
                return budget.fit(read_conflict(
                    "instruction_list",
                    visible_item(current.as_ref(), can_read),
                ));
            }
        }
        let event = change.event();
        let recovery = visible_item(current.as_ref(), can_read);
        let item = match change.apply(&mut tx, namespace, writer, current).await {
            Ok(item) => item,
            Err(error) => return budget.fit(instruction_error(error, recovery)?),
        };
        let id = item
            .as_ref()
            .map(|item| item.id)
            .or(id)
            .expect("mutation has an item ID");
        let value = match item.as_ref() {
            Some(item) if can_read => item_details(item),
            Some(item) => {
                json!({"id": id, "updated_at": item.updated_at.format(&time::format_description::well_known::Rfc3339).expect("stored timestamp")})
            }
            None => json!({"id": id, "deleted": true}),
        };
        let result = budget.fit(CallToolResult::structured(value))?;
        if let Some(claim) = claim {
            let observed = item
                .as_ref()
                .map_or_else(|| absent(id), Observation::instruction);
            if !claim.record(&mut tx, &[observed]).await.map_err(database)? {
                return Ok(observation_limit());
            }
        }
        let target = match owner {
            crate::memory::Owner::Organization => InviteScope::Organization(scope.organization_id),
            _ => InviteScope::Workspace(scope),
        };
        audit(&mut tx, target, actor, id, AuditOutcome::Fleet(event))
            .await
            .map_err(|error| failure(AuthError::from(error)))?;
        tx.commit().await.map_err(database)?;
        Ok(result)
    }

    async fn list_instruction_items(
        &self,
        mut tx: Transaction<'_, Postgres>,
        namespace: Namespace,
        claim: Option<crate::context_observations::Claim>,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let (result, observed) = instruction_items(&mut tx, namespace, claim).await?;
        self.finish_context_read(tx, claim, &observed, result, budget)
            .await
    }
}

pub(super) async fn managed_instruction_items(
    tx: &mut Transaction<'_, Postgres>,
    namespace: Namespace,
    claim: crate::context_observations::Claim,
    args: Value,
) -> Result<(CallToolResult, Vec<Observation>), ErrorData> {
    let List {} = parse(args)?;
    instruction_items(tx, namespace, Some(claim)).await
}

async fn instruction_items(
    tx: &mut Transaction<'_, Postgres>,
    namespace: Namespace,
    claim: Option<crate::context_observations::Claim>,
) -> Result<(CallToolResult, Vec<Observation>), ErrorData> {
    let items = namespace.list(tx, false).await.map_err(database)?;
    let mut observed: Vec<_> = items.iter().map(Observation::instruction).collect();
    if let Some(claim) = claim {
        let missing = claim
            .missing_instructions(tx, namespace.scope(), &observed)
            .await
            .map_err(database)?;
        observed.extend(missing);
    }
    let items: Vec<_> = items.iter().map(item_details).collect();
    Ok((
        CallToolResult::structured(json!({"items": items})),
        observed,
    ))
}

fn item_details(item: &InstructionItem) -> Value {
    json!({"id": item.id, "title": item.title, "body": item.body, "enabled": item.enabled, "position": item.position,
        "updated_at": item.updated_at.format(&time::format_description::well_known::Rfc3339).expect("stored timestamp")})
}

fn visible_item(item: Option<&InstructionItem>, can_read: bool) -> Option<Value> {
    item.filter(|_| can_read).map(item_details)
}

fn instruction_error(error: Error, current: Option<Value>) -> Result<CallToolResult, ErrorData> {
    let code = match error {
        Error::Title => "invalid_title",
        Error::Body => "invalid_body",
        Error::EmptyPatch => "empty_patch",
        Error::EmptyEdit => "invalid_old_string",
        Error::NoMatch => "no_match",
        Error::AmbiguousMatch => "ambiguous_match",
        Error::Full => "instructions_full",
        Error::NotFound => "not_found",
        Error::Revision => "revision_conflict",
        Error::Database(error) => return Err(database(error)),
    };
    Ok(super::tool_error(code, &error.to_string(), current))
}
