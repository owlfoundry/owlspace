use owlspace_types::fleet::{
    AgentRuntimeConfig, MachineKind, ObservedAgentRuntimeState, ObservedMachineRuntimeCapabilities,
    ReportRuntimeState, SetAgentRuntimeConfig, normalize_runtime_model_id,
    valid_acp_config_options, valid_runtime_option_catalog,
};
use sqlx::types::Json;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{
    MACHINE_PREFIX, MachineKindExt, bump_bindings, denied, load_machine, load_machine_credential,
    lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Result, Secret, VerifiedSession},
    authority::{
        InviteScope, WorkspaceScope,
        records::{AuditOutcome, audit},
    },
    presence::Changes,
};

impl AuthService {
    pub(super) async fn set_runtime_config(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
        SetAgentRuntimeConfig(mut config): SetAgentRuntimeConfig,
    ) -> Result<OffsetDateTime> {
        if let Some(config) = &mut config {
            normalize_config(config)?;
        }
        let config = config.filter(|value| *value != AgentRuntimeConfig::default());
        let mut tx = self.begin().await?;
        let (caller, actor) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let machine = self
            .lock_settings_machine(&mut tx, scope, machine_id, caller, actor.organization_role)
            .await?;
        let row = load_machine(&mut tx, machine, false).await?;
        let (previous, observed, folder_count): (Option<Json<AgentRuntimeConfig>>, Option<Json<ObservedAgentRuntimeState>>, i32) = sqlx::query_as(
            "SELECT desired_runtime_config, observed_runtime_state, cardinality(workspace_folders) FROM agents
             WHERE (organization_id,workspace_id,machine_id,id) = ($1,$2,$3,$4) AND removed_at IS NULL FOR UPDATE",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(agent_id)
            .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
        let extras = |value: Option<&AgentRuntimeConfig>| {
            value
                .filter(|value| !value.acp_config_options.is_empty())
                .map(|value| value.acp_config_options.clone())
        };
        let local = row.kind == MachineKind::LocalDaemon.as_str();
        if extras(previous.as_ref().map(|value| &value.0)) != extras(config.as_ref())
            && (!local || row.owner_account_id != caller.account_id)
        {
            return Err(denied());
        }
        if local {
            let lane = |value: Option<&AgentRuntimeConfig>| {
                value.map_or_else(
                    || (None, None),
                    |config| (config.harness.clone(), config.channel.clone()),
                )
            };
            if lane(previous.as_ref().map(|value| &value.0)) != lane(config.as_ref()) {
                if row.owner_account_id != caller.account_id {
                    return Err(denied());
                }
                let folder_limit = super::folders::settings_folder_limit(
                    config.as_ref(),
                    observed.as_ref().map(|value| &value.0),
                );
                if usize::try_from(folder_count).map_err(|_| AuthError::Internal)? > folder_limit {
                    return Err(AuthError::Conflict);
                }
                sqlx::query(
                    "UPDATE agent_connect_codes SET consumed_at = clock_timestamp()
                    WHERE (organization_id,workspace_id,machine_id,agent_id) = ($1,$2,$3,$4)
                      AND auto_request_id IS NOT NULL AND consumed_at IS NULL",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(machine_id)
                .bind(agent_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        let updated = sqlx::query(
            "UPDATE agents SET desired_runtime_config = $5, observed_runtime_account = NULL
             WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)
               AND removed_at IS NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine_id)
        .bind(agent_id)
        .bind(config.map(Json))
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(AuthError::NotFound);
        }
        let wake = bump_bindings(&mut tx, machine).await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.runtime_config.set"),
        )
        .await?;
        let mut changes = Changes::default();
        changes.include(scope);
        changes.commit(tx).await?;
        Ok(wake)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "lock, validate, and record one atomic Machine report"
    )]
    pub(super) async fn report_runtime_state(
        &self,
        bearer: &str,
        binding_version: Option<i64>,
        mut input: ReportRuntimeState,
    ) -> Result<()> {
        normalize_report(&mut input)?;
        let mut workspaces: Vec<_> = input
            .agents
            .iter()
            .map(|agent| agent.workspace_id)
            .collect();
        workspaces.dedup();

        let mut tx = self.begin().await?;
        let secret = Secret::parse(bearer, MACHINE_PREFIX)?;
        let machine = self.lock_machine_credential_owner(&mut tx, &secret).await?;
        self.authority
            .lock_org_exclusive(&mut tx, machine.organization_id)
            .await?;
        self.authority
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        let attached: Vec<Uuid> = sqlx::query_scalar(
            "SELECT w.id FROM workspaces w JOIN workspace_machines b
               ON (b.organization_id, b.workspace_id) = (w.organization_id, w.id)
             WHERE w.organization_id = $1 AND b.machine_id = $2 AND w.id = ANY($3)
               AND b.detached_at IS NULL AND w.status <> 'deleted'
             ORDER BY w.id FOR UPDATE OF w",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(&workspaces)
        .fetch_all(&mut *tx)
        .await?;
        lock_machine(&mut tx, machine).await?;
        load_machine_credential(&mut tx, &secret).await?;
        if let Some(version) = binding_version {
            let current: i64 = sqlx::query_scalar(
                "SELECT binding_version FROM machines WHERE (organization_id,id) = ($1,$2)",
            )
            .bind(machine.organization_id)
            .bind(machine.id)
            .fetch_one(&mut *tx)
            .await?;
            if version != current {
                return Err(AuthError::Conflict);
            }
        }
        if attached.len() != workspaces.len() {
            return Err(AuthError::NotFound);
        }
        let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut *tx)
            .await?;
        let reported_at = now.format(&Rfc3339).map_err(|_| AuthError::Internal)?;
        sqlx::query(
            "UPDATE machines SET observed_runtime_capabilities = $3
             WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(Json(ObservedMachineRuntimeCapabilities {
            harnesses: input.harnesses,
            reported_at: reported_at.clone(),
        }))
        .execute(&mut *tx)
        .await?;
        for agent in input.agents {
            let updated = sqlx::query(
                "UPDATE agents SET observed_runtime_state = $5,
                    observed_runtime_account = CASE WHEN observed_runtime_state->'effective' IS DISTINCT FROM ($5::jsonb)->'effective'
                        THEN NULL ELSE observed_runtime_account END
                 WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)
                   AND removed_at IS NULL",
            )
            .bind(machine.organization_id)
            .bind(agent.workspace_id)
            .bind(machine.id)
            .bind(agent.agent_id)
            .bind(Json(ObservedAgentRuntimeState {
                effective: agent.effective,
                config_source: agent.config_source,
                session_options: agent.session_options,
                reported_at: reported_at.clone(),
            }))
            .execute(&mut *tx)
            .await?;
            if updated.rows_affected() == 0 {
                return Err(AuthError::NotFound);
            }
        }

        // Machine capabilities are visible in every attached Workspace's Machine list.
        let affected: Vec<Uuid> = sqlx::query_scalar(
            "SELECT b.workspace_id FROM workspace_machines b JOIN workspaces w
               ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
             WHERE (b.organization_id, b.machine_id) = ($1, $2)
               AND b.detached_at IS NULL AND w.status <> 'deleted'",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_all(&mut *tx)
        .await?;
        let mut changes = Changes::default();
        for workspace_id in affected {
            changes.include(WorkspaceScope {
                organization_id: machine.organization_id,
                workspace_id,
            });
        }
        changes.commit(tx).await?;
        Ok(())
    }
}

fn normalize_report(input: &mut ReportRuntimeState) -> Result<()> {
    if input.harnesses.len() > 1024 || input.agents.len() > 2048 {
        return Err(AuthError::Invalid);
    }
    for harness in &mut input.harnesses {
        if harness.available_channels.len() > 64 {
            return Err(AuthError::Invalid);
        }
        normalize_identifier(&mut harness.harness, 64, b"")?;
        for channel in &mut harness.available_channels {
            normalize_identifier(channel, 64, b"")?;
        }
        if let Some(version) = &mut harness.version {
            normalize_identifier(version, 128, b".+")?;
        }
    }
    let key = |agent: &owlspace_types::fleet::ReportAgentRuntimeState| {
        (agent.workspace_id, agent.agent_id)
    };
    input.agents.sort_unstable_by_key(key);
    if input
        .agents
        .windows(2)
        .any(|pair| key(&pair[0]) == key(&pair[1]))
    {
        return Err(AuthError::Invalid);
    }
    for agent in &mut input.agents {
        normalize_config(&mut agent.effective)?;
        if agent
            .session_options
            .as_deref()
            .is_some_and(|options| !valid_runtime_option_catalog(options))
        {
            return Err(AuthError::Invalid);
        }
    }
    Ok(())
}

pub(super) fn normalize_config(config: &mut AgentRuntimeConfig) -> Result<()> {
    for (value, max, extra) in [
        (&mut config.harness, 64, &b""[..]),
        (&mut config.channel, 64, &b""[..]),
        (&mut config.reasoning_effort, 32, &b""[..]),
    ] {
        if let Some(value) = value {
            normalize_identifier(value, max, extra)?;
        }
    }
    if config
        .model
        .as_mut()
        .is_some_and(|model| !normalize_runtime_model_id(model))
    {
        return Err(AuthError::Invalid);
    }
    if !valid_acp_config_options(&config.acp_config_options) {
        return Err(AuthError::Invalid);
    }
    if config
        .max_concurrent_turns
        .is_some_and(|turns| !(1..=256).contains(&turns))
    {
        return Err(AuthError::Invalid);
    }
    Ok(())
}

fn normalize_identifier(value: &mut String, max: usize, extra: &[u8]) -> Result<()> {
    let trimmed = value.trim();
    if value.chars().any(char::is_control)
        || trimmed.len() > max
        || !trimmed
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || extra.contains(&b))
    {
        return Err(AuthError::Invalid);
    }
    if trimmed.len() != value.len() {
        *value = trimmed.to_owned();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runtime_config_validates_identifier_fields_and_concurrency_bounds() {
        for value in [
            json!({"harness":" "}),
            json!({"harness":"x".repeat(65)}),
            json!({"channel":"/bin/sh"}),
            json!({"harness":"opencode/acp"}),
            json!({"reasoning_effort":"high\n"}),
            json!({"max_concurrent_turns":0}),
            json!({"max_concurrent_turns":257}),
        ] {
            let mut input = serde_json::from_value(value.clone()).unwrap();
            assert!(
                matches!(normalize_config(&mut input), Err(AuthError::Invalid)),
                "{value}"
            );
        }
        let mut valid = serde_json::from_value(json!({"harness":" opencode ", "channel":" acp ", "reasoning_effort":" high ", "max_concurrent_turns":256})).unwrap();
        normalize_config(&mut valid).unwrap();
        assert_eq!(valid.harness.as_deref(), Some("opencode"));
        assert_eq!(valid.channel.as_deref(), Some("acp"));
        assert_eq!(valid.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(valid.max_concurrent_turns, Some(256));
    }

    #[test]
    fn runtime_report_validates_inventory_and_unique_agent_keys() {
        let agent = |id: Uuid| json!({"workspace_id":Uuid::nil(),"agent_id":id,"effective":{},"config_source":"local_override"});
        let harness = |name: &str, channels| json!({"harness":name,"available_channels":channels,"version":"1.2.3+local"});
        for input in [
            json!({"harnesses":[harness("codex",vec!["path/like"])],"agents":[]}),
            json!({"harnesses":[harness("codex",vec!["app_server";65])],"agents":[]}),
            json!({"harnesses":vec![harness("codex",vec![]);1025],"agents":[]}),
            json!({"harnesses":[],"agents":(0..2049).map(|_| agent(Uuid::new_v4())).collect::<Vec<_>>()}),
            json!({"harnesses":[],"agents":[agent(Uuid::nil()),agent(Uuid::nil())]}),
            json!({"harnesses":[harness(&"x".repeat(65),vec![])],"agents":[]}),
        ] {
            let mut report: ReportRuntimeState = serde_json::from_value(input).unwrap();
            assert!(matches!(
                normalize_report(&mut report),
                Err(AuthError::Invalid)
            ));
        }
    }
}
