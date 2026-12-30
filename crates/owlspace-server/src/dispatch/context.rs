//! The input source decides when a delivery can use its Agent owner's personal context.

use owlspace_types::{
    dispatch::{DeliveryContext, DeliveryMemory, DeliverySelf},
    fleet::DeliveryPurpose,
};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AgentAuthority, AuthService},
    authority::{AuthorityError, AuthorityFuture, WorkspaceAction, WorkspaceScope},
    connectors::Directory,
    context_observations::{Claim, Observation},
    instructions::{self, LAYER_BYTES},
    memory::{Memory, Owner},
    skills::Skills,
};

use super::{
    DeliveryError,
    automation::member_account,
    lifecycle::Result,
    store::{self, Delivery, Key, Policy},
};

/// An optional, read-only layer evaluated on the delivery transaction. Providers do no external I/O.
pub trait DeliveryInstructionsProvider: Send + Sync + 'static {
    fn instructions<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        delivery_id: Uuid,
        agent_id: Uuid,
        purpose: DeliveryPurpose,
    ) -> AuthorityFuture<'a, Option<String>>;
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PersonalContextAccess {
    pub personal_instructions: bool,
    pub personal_memory: bool,
}

async fn is_human_account(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    owner: Uuid,
    account: Option<Uuid>,
    principal: Option<Uuid>,
) -> sqlx::Result<bool> {
    Ok(match (account, principal) {
        (Some(account), _) => account == owner,
        (None, Some(principal)) => member_account(tx, scope, principal).await? == Some(owner),
        (None, None) => false,
    })
}

async fn resolve_personal_context_access(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    owner: Uuid,
    delivery: &Delivery,
) -> sqlx::Result<PersonalContextAccess> {
    let both = if delivery.input_kind == "dm" {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM channels
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3)
            AND kind = 'dm' AND dm_user_account_id = $4 AND thread_epoch = $5)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(delivery.channel_id)
        .bind(owner)
        .bind(delivery.thread_epoch)
        .fetch_one(&mut **tx)
        .await?
    } else if delivery.automation() && delivery.schedule_run_id.is_some() {
        is_human_account(
            tx,
            scope,
            owner,
            delivery.authorizer_account_id,
            delivery.authorizer_principal_id,
        )
        .await?
    } else {
        false
    };
    let instructions = both
        || (matches!(delivery.input_kind.as_str(), "work" | "explicit_mention")
            && delivery.actor_kind == "member"
            && is_human_account(
                tx,
                scope,
                owner,
                delivery.actor_account_id,
                delivery.actor_principal_id,
            )
            .await?);
    Ok(PersonalContextAccess {
        personal_instructions: instructions,
        personal_memory: both,
    })
}

/// Fence the Cloud upload snapshot against the managed claim before reading packages.
/// Only owner-exclusive sessions (DM or Schedule) may persist Personal Skills.
pub(crate) async fn cloud_skill_owner(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    delivery_id: Uuid,
    claim_generation: Uuid,
    personal_session: bool,
) -> Result<Option<Uuid>> {
    let key = Key {
        scope,
        id: delivery_id,
    };
    let delivery: Delivery = sqlx::query_as(
        "SELECT * FROM deliveries
        WHERE (organization_id, workspace_id, id, claim_generation) = ($1, $2, $3, $4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(delivery_id)
    .bind(claim_generation)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DeliveryError::Stale)?;
    if delivery.local()
        || !delivery.claimed(store::now(tx).await?)
        || !store::authority(auth, tx, key, &delivery).await?
        || store::anchor(tx, key, &delivery).await?.is_none()
    {
        return Err(DeliveryError::Stale);
    }
    if !personal_session {
        return Ok(None);
    }
    let Some(owner) = delivery_owner(tx, scope, &delivery).await? else {
        return Ok(None);
    };
    auth.authority()
        .authorizer()
        .agent_owner(tx, scope, owner, WorkspaceAction::Read)
        .await?;
    let access = resolve_personal_context_access(tx, scope, owner, &delivery).await?;
    Ok(access.personal_memory.then_some(owner))
}

async fn delivery_owner(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    delivery: &Delivery,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar("SELECT owner_account_id FROM agents WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(delivery.target_agent_id)
        .fetch_one(&mut **tx).await
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[expect(
    clippy::struct_field_names,
    reason = "names match the Remote MCP selectors"
)]
pub(crate) struct InstructionTargets {
    pub board_id: Option<Uuid>,
    pub column_id: Option<Uuid>,
    pub channel_id: Option<Uuid>,
    pub machine_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
}

impl InstructionTargets {
    pub(crate) fn within(self, source: Self) -> bool {
        [
            (self.board_id, source.board_id),
            (self.column_id, source.column_id),
            (self.channel_id, source.channel_id),
            (self.machine_id, source.machine_id),
            (self.agent_id, source.agent_id),
        ]
        .into_iter()
        .all(|(requested, actual)| requested.is_none() || requested == actual)
    }
}

fn targets(delivery: &Delivery, card: Option<(Uuid, Uuid)>) -> InstructionTargets {
    InstructionTargets {
        board_id: card.map(|(board, _)| board).or(delivery.board_id),
        column_id: card.map(|(_, column)| column),
        channel_id: delivery.channel_id,
        machine_id: Some(delivery.machine_id),
        agent_id: Some(delivery.target_agent_id),
    }
}

pub(crate) struct ClaimedContext<'a> {
    pub tx: Transaction<'a, Postgres>,
    pub agent: AgentAuthority,
    pub access: PersonalContextAccess,
    key: Key,
    delivery: Delivery,
}

impl ClaimedContext<'_> {
    pub(crate) const fn generation(&self) -> Option<Uuid> {
        self.delivery.claim_generation
    }

    pub(crate) fn observation_claim(&self) -> Result<Claim> {
        Ok(Claim {
            scope: self.key.scope,
            delivery: self.key.id,
            generation: self.generation().ok_or(DeliveryError::Stale)?,
        })
    }

    pub(crate) async fn provided_instructions(
        &mut self,
        auth: &AuthService,
    ) -> Result<Option<String>> {
        provided_instructions(auth, &mut self.tx, self.key, &self.delivery).await
    }

    pub(crate) async fn instruction_targets(&mut self) -> sqlx::Result<InstructionTargets> {
        instruction_targets(&mut self.tx, self.key.scope, &self.delivery).await
    }
}

pub(super) async fn instruction_targets(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    delivery: &Delivery,
) -> sqlx::Result<InstructionTargets> {
    let card = if let Some(card) = delivery.card_id {
        sqlx::query_as(
            "SELECT board_id, column_id FROM cards
                WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(card)
        .fetch_optional(&mut **tx)
        .await?
    } else {
        None
    };
    Ok(targets(delivery, card))
}

pub(crate) async fn claimed<'a>(
    auth: &'a AuthService,
    scope: WorkspaceScope,
    bearer: &str,
    id: Uuid,
    write_scope: Option<owlspace_types::memory::MemoryScope>,
) -> Result<ClaimedContext<'a>> {
    let key = Key { scope, id };
    let (mut tx, delivery, write_admission) = if let Some(level) = write_scope {
        let (tx, delivery, admission) =
            store::lock_with_policy(auth, key, false, Policy::ContextWrite(level))
                .await?
                .ok_or(DeliveryError::NotFound)?;
        (tx, delivery, admission.write)
    } else {
        let mut tx = auth.begin_read().await?;
        let delivery = load_claim(&mut tx, key)
            .await?
            .ok_or(DeliveryError::NotFound)?;
        (tx, delivery, Ok(()))
    };
    let action = if write_scope.is_some() {
        WorkspaceAction::Write
    } else {
        WorkspaceAction::Read
    };
    let agent = auth.agent_identity(&mut tx, bearer, scope, action).await?;
    let access = claim_access(auth, &mut tx, key, agent, &delivery)
        .await?
        .ok_or(DeliveryError::NotFound)?;
    write_admission?;
    Ok(ClaimedContext {
        tx,
        agent,
        access,
        key,
        delivery,
    })
}

async fn load_claim(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
) -> sqlx::Result<Option<Delivery>> {
    sqlx::query_as(
        "SELECT * FROM deliveries WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
    )
    .bind(key.scope.organization_id)
    .bind(key.scope.workspace_id)
    .bind(key.id)
    .fetch_optional(&mut **tx)
    .await
}

async fn matches_claim(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    agent: AgentAuthority,
    delivery: &Delivery,
) -> Result<bool> {
    Ok(
        (agent.agent_id, agent.machine_id) == (delivery.target_agent_id, delivery.machine_id)
            && delivery.claimed(store::now(tx).await?)
            && store::authority(auth, tx, key, delivery).await?
            && store::anchor(tx, key, delivery).await?.is_some(),
    )
}

async fn claim_access(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    agent: AgentAuthority,
    delivery: &Delivery,
) -> Result<Option<PersonalContextAccess>> {
    if !matches_claim(auth, tx, key, agent, delivery).await? {
        return Ok(None);
    }
    Ok(Some(
        resolve_personal_context_access(tx, key.scope, agent.owner_account_id, delivery).await?,
    ))
}

/// The caller already owns the Workspace fence (mutation) or a read-only snapshot.
/// Reuse Personal Memory admission without opening a second transaction.
pub(crate) async fn personal_file_claim(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    agent: AgentAuthority,
    id: Uuid,
) -> Result<Option<Uuid>> {
    let key = Key { scope, id };
    let Some(delivery) = load_claim(tx, key).await? else {
        return Ok(None);
    };
    let access = claim_access(auth, tx, key, agent, &delivery).await?;
    Ok(access
        .filter(|access| access.personal_memory)
        .and(delivery.claim_generation))
}

pub(crate) async fn personal_connector_owner(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    agent: AgentAuthority,
    id: Uuid,
) -> Result<Option<Uuid>> {
    let key = Key { scope, id };
    let Some(delivery) = load_claim(tx, key).await? else {
        return Ok(None);
    };
    Ok(claim_access(auth, tx, key, agent, &delivery)
        .await?
        .filter(|access| access.personal_instructions)
        .map(|_| agent.owner_account_id))
}

#[derive(Default, sqlx::FromRow)]
pub(crate) struct EntityInstructions {
    pub board: Option<String>,
    pub column: Option<String>,
    pub channel: Option<String>,
    pub machine: Option<String>,
    pub agent: Option<String>,
}

impl EntityInstructions {
    pub(crate) fn blocks(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("board", &self.board),
            ("column", &self.column),
            ("channel", &self.channel),
            ("machine", &self.machine),
            ("agent", &self.agent),
        ]
        .into_iter()
        .filter_map(|(label, content)| Some((label, content.as_deref()?)))
    }
}

pub(super) async fn provided_instructions(
    auth: &AuthService,
    db: &mut PgConnection,
    key: Key,
    delivery: &Delivery,
) -> Result<Option<String>> {
    let Some(provider) = &auth.state.delivery_instructions else {
        return Ok(None);
    };
    let purpose = match delivery.purpose.as_str() {
        "work" => DeliveryPurpose::Work,
        "attention" => DeliveryPurpose::Attention,
        "automation" => DeliveryPurpose::Automation,
        _ => return Err(AuthorityError::Invalid("invalid delivery purpose").into()),
    };
    Ok(provider
        .instructions(db, key.scope, key.id, delivery.target_agent_id, purpose)
        .await?)
}

/// The delivery's own source and execution target have already been authorized.
pub(crate) async fn delivery_instructions(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    selectors: InstructionTargets,
    personal_owner: Option<Uuid>,
    provided: Option<&str>,
) -> sqlx::Result<(Option<String>, Vec<Observation>)> {
    let layers = instructions::shared_layers(
        tx,
        scope.organization_id,
        scope.workspace_id,
        personal_owner,
    )
    .await?;
    let entities: EntityInstructions = sqlx::query_as("SELECT b.instructions AS board,
           c.instructions AS column, ch.instructions AS channel, m.instructions AS machine, a.instructions AS agent
        FROM workspaces w
        LEFT JOIN boards b ON (b.organization_id, b.workspace_id, b.id) = (w.organization_id, w.id, $3)
        LEFT JOIN columns c ON (c.organization_id, c.workspace_id, c.board_id, c.id) = (b.organization_id, w.id, b.id, $4)
        LEFT JOIN channels ch ON (ch.organization_id, ch.workspace_id, ch.id) = (w.organization_id, w.id, $5)
        LEFT JOIN workspace_machines m ON (m.organization_id, m.workspace_id, m.machine_id) = (w.organization_id, w.id, $6)
        LEFT JOIN agents a ON (a.organization_id, a.workspace_id, a.machine_id, a.id) = (m.organization_id, m.workspace_id, m.machine_id, $7)
        WHERE (w.organization_id, w.id) = ($1, $2)")
        .bind(scope.organization_id).bind(scope.workspace_id)
        .bind(selectors.board_id).bind(selectors.column_id).bind(selectors.channel_id)
        .bind(selectors.machine_id).bind(selectors.agent_id)
        .fetch_one(&mut **tx).await?;
    let layers: Vec<_> = layers.iter().map(Vec::as_slice).collect();
    let (xml, included) = instructions::render_instructions_xml(
        &layers,
        entities
            .blocks()
            .chain(provided.map(|text| ("delivery", text))),
        Some(LAYER_BYTES),
    );
    Ok((
        xml,
        included.into_iter().map(Observation::instruction).collect(),
    ))
}

#[expect(
    clippy::too_many_lines,
    reason = "assemble the delivery context in one transaction"
)]
pub(super) async fn project(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    delivery: &Delivery,
    card: Option<(Uuid, Uuid)>,
    observed: &mut Vec<Observation>,
) -> Result<Option<DeliveryContext>> {
    let scope = key.scope;
    let (owner, can_write, name, owner_display_name, machine_name): (
        Option<Uuid>,
        bool,
        String,
        Option<String>,
        String,
    ) = sqlx::query_as(
        "SELECT a.owner_account_id, 'write' = ANY(a.permissions), a.name, o.display_name, m.name
         FROM agents a LEFT JOIN accounts o ON o.id=a.owner_account_id
         JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
         WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(delivery.target_agent_id)
    .fetch_one(&mut **tx)
    .await?;
    let access = if let Some(owner) = owner {
        resolve_personal_context_access(tx, scope, owner, delivery).await?
    } else {
        PersonalContextAccess::default()
    };
    let personal_context = owner.filter(|_| access.personal_instructions);
    let provided = provided_instructions(auth, tx, key, delivery).await?;
    let (instructions, mut observations) = delivery_instructions(
        tx,
        scope,
        targets(delivery, card),
        personal_context,
        provided.as_deref(),
    )
    .await?;
    let mut memory = DeliveryMemory::default();
    for (owner, slot) in [
        (Some(Owner::Organization), &mut memory.organization),
        (
            Some(Owner::Workspace(scope.workspace_id)),
            &mut memory.workspace,
        ),
        (
            owner
                .filter(|_| access.personal_memory)
                .map(Owner::Personal),
            &mut memory.personal,
        ),
    ] {
        if let Some(owner) = owner {
            let (projected, observed) = Memory {
                organization_id: scope.organization_id,
                owner,
            }
            .project(tx)
            .await?;
            *slot = projected;
            observations.extend(observed);
        }
    }
    observed.extend(observations);
    let memory =
        (memory.organization.is_some() || memory.workspace.is_some() || memory.personal.is_some())
            .then_some(memory);
    let skills = Skills::workspace(scope, personal_context)
        .project(tx)
        .await?;
    let mut connectors = Vec::new();
    if can_write {
        let write = async {
            let authority = auth.authority();
            authority
                .authorizer()
                .agent_ceiling(tx, scope, owner, WorkspaceAction::Write)
                .await?;
            authority
                .check_write_access(tx, scope.organization_id)
                .await
        }
        .await;
        match write {
            Ok(()) => {
                connectors = Directory {
                    organization_id: scope.organization_id,
                    workspace_id: Some(scope.workspace_id),
                    personal: personal_context,
                }
                .project(tx)
                .await?;
            }
            Err(AuthorityError::Denied | AuthorityError::OrganizationSuspended) => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Some(DeliveryContext {
        self_identity: Some(DeliverySelf {
            agent_id: delivery.target_agent_id,
            principal_id: delivery.target_agent_id,
            name,
            owner_account_id: owner,
            owner_display_name,
            machine_id: delivery.machine_id,
            machine_name,
        }),
        instructions,
        memory,
        skills,
        connectors,
    }))
}
