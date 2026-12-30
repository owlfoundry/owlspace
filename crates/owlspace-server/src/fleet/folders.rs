use std::collections::{HashMap, HashSet};

use owlspace_types::fleet::{
    AgentFolders, AgentFoldersResult, AgentFoldersStatus, AgentRuntimeConfig, DiscoveredFolder,
    FolderInventory, FolderSuggestion, MAX_AGENT_FOLDERS, MAX_FOLDER_TARGETS, MAX_MACHINE_FOLDERS,
    MULTI_FOLDER_LANES, MachineAgentFolders, MachineKind, ObservedAgentRuntimeState,
    RuntimeConfigSource, SetAgentFolders, SetAgentFoldersResult, agent_folder_limit,
    valid_folder_path, valid_folder_selection,
};
use sqlx::{PgConnection, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, MachineKindExt, attached, check_text, denied, load_machine, lock_machine};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession},
    authority::WorkspaceScope,
    feed,
};

impl AuthService {
    pub(super) async fn publish_folder_inventory(
        &self,
        bearer: &str,
        input: FolderInventory,
    ) -> Result<()> {
        if input.directories.len() > MAX_MACHINE_FOLDERS {
            return Err(AuthError::Invalid);
        }
        let mut names = Vec::with_capacity(input.directories.len());
        let mut paths = Vec::with_capacity(input.directories.len());
        let mut distinct = HashSet::new();
        for directory in &input.directories {
            check_text(&directory.name, 128, false)?;
            if !valid_folder_path(&directory.path) || !distinct.insert(directory.path.as_str()) {
                return Err(AuthError::Invalid);
            }
            paths.push(directory.path.as_str());
            names.push(directory.name.as_str());
        }
        let sources = index_suggestions(paths.len(), input.suggestions)?;
        let mut tx = self.begin().await?;
        let machine = self.fence_machine_credential(&mut tx, bearer).await?;
        if load_machine(&mut tx, machine, false).await?.kind != MachineKind::LocalDaemon.as_str() {
            return Err(denied());
        }
        self.authority()
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        sqlx::query("DELETE FROM machine_folders WHERE (organization_id, machine_id) = ($1, $2)")
            .bind(machine.organization_id)
            .bind(machine.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO machine_folders (organization_id, machine_id, name, path, slot, sources)
            SELECT $1, $2, name, path, slot::smallint, sources
            FROM unnest($3::text[], $4::text[], $5::jsonb[]) WITH ORDINALITY AS folders(name, path, sources, slot)")
            .bind(machine.organization_id).bind(machine.id).bind(&names).bind(&paths).bind(&sources)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn machine_agent_folders(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine_id: Uuid,
    ) -> Result<MachineAgentFolders> {
        let (mut tx, _) = feed::read(self, session, scope).await?;
        let machine = Machine {
            organization_id: scope.organization_id,
            id: machine_id,
        };
        let row = load_machine(&mut tx, machine, false).await?;
        ensure_local_owner(&row, session.account_id())?;
        attached(&mut tx, scope, machine_id).await?;
        let inventory = inventory(&mut tx, machine).await?;
        let paths: HashSet<_> = inventory
            .directories
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        let agents: Vec<FolderSettingsRow> = sqlx::query_as(
            "SELECT id, name, workspace_folders, folders_revision, desired_runtime_config, observed_runtime_state
             FROM agents WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3)
             AND removed_at IS NULL ORDER BY name,id",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id)
         .fetch_all(&mut *tx).await?;
        let agents = agents
            .into_iter()
            .map(|row| {
                let max_folders = row.folder_limit();
                let stale_folders = row
                    .workspace_folders
                    .iter()
                    .filter(|path| !paths.contains(path.as_str()))
                    .cloned()
                    .collect();
                AgentFolders {
                    agent_id: row.id,
                    name: row.name,
                    workspace_folders: row.workspace_folders,
                    stale_folders,
                    folders_revision: row.folders_revision,
                    max_folders,
                }
            })
            .collect();
        tx.commit().await?;
        Ok(MachineAgentFolders {
            inventory,
            agents,
            multi_folder_lanes: MULTI_FOLDER_LANES,
        })
    }

    pub(super) async fn set_agent_folders(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine_id: Uuid,
        input: SetAgentFolders,
    ) -> Result<(SetAgentFoldersResult, Option<OffsetDateTime>)> {
        if !valid_folder_selection(&input.folders)
            || input.targets.is_empty()
            || input.targets.len() > MAX_FOLDER_TARGETS
        {
            return Err(AuthError::Invalid);
        }
        let revisions: HashMap<_, _> = input
            .targets
            .iter()
            .map(|target| (target.agent_id, target.expected_folders_revision))
            .collect();
        if revisions.len() != input.targets.len()
            || revisions.values().any(|revision| *revision < 0)
        {
            return Err(AuthError::Invalid);
        }
        let mut tx = self.begin().await?;
        let (caller, _) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let machine = Machine {
            organization_id: scope.organization_id,
            id: machine_id,
        };
        let row = lock_machine(&mut tx, machine).await?;
        ensure_local_owner(&row, caller.account_id)?;
        attached(&mut tx, scope, machine_id).await?;
        let ids: Vec<_> = revisions.keys().copied().collect();
        let rows: Vec<FolderSettingsRow> = sqlx::query_as(
            "SELECT id, name, workspace_folders, folders_revision, desired_runtime_config, observed_runtime_state
             FROM agents WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3)
             AND id = ANY($4) AND removed_at IS NULL ORDER BY id FOR UPDATE",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(ids)
         .fetch_all(&mut *tx).await?;
        let paths = inventory_paths(&mut tx, machine).await?;
        let mut applied = rows.len() == revisions.len();
        let mut results: Vec<_> = rows
            .iter()
            .map(|row| {
                let next = evaluate_target(
                    row,
                    revisions[&row.id],
                    &input.folders,
                    &paths,
                    revisions.len() > 1,
                );
                applied &= matches!(
                    next,
                    AgentFoldersStatus::Changed | AgentFoldersStatus::Unchanged
                );
                AgentFoldersResult {
                    agent_id: row.id,
                    status: next,
                    applied: false,
                    folders_revision: row.folders_revision,
                }
            })
            .collect();
        let wake = if applied {
            apply_folders(&mut tx, scope, machine_id, &input.folders, &mut results).await?
        } else {
            // Report only visible targets. An eligible target remains unchanged on rollback.
            for item in &mut results {
                if item.status == AgentFoldersStatus::Changed {
                    item.status = AgentFoldersStatus::Unchanged;
                }
            }
            None
        };
        tx.commit().await?;
        Ok((
            SetAgentFoldersResult {
                applied,
                targets: results,
            },
            wake,
        ))
    }
}

fn ensure_local_owner(row: &super::MachineRow, account_id: Uuid) -> Result<()> {
    if row.kind == MachineKind::LocalDaemon.as_str() && row.owner_account_id == account_id {
        Ok(())
    } else {
        Err(denied())
    }
}

async fn inventory(db: &mut PgConnection, machine: Machine) -> Result<FolderInventory> {
    let rows: Vec<(String, String, Json<Vec<FolderSuggestion>>)> = sqlx::query_as(
        "SELECT name, path, sources FROM machine_folders WHERE (organization_id,machine_id)=($1,$2) ORDER BY slot",
    ).bind(machine.organization_id).bind(machine.id).fetch_all(db).await?;
    let mut result = FolderInventory::default();
    for (name, path, Json(sources)) in rows {
        result.directories.push(DiscoveredFolder { name, path });
        result.suggestions.extend(sources);
    }
    Ok(result)
}

async fn inventory_paths(db: &mut PgConnection, machine: Machine) -> Result<HashSet<String>> {
    let paths: Vec<String> = sqlx::query_scalar(
        "SELECT path FROM machine_folders WHERE (organization_id,machine_id)=($1,$2)",
    )
    .bind(machine.organization_id)
    .bind(machine.id)
    .fetch_all(db)
    .await?;
    Ok(paths.into_iter().collect())
}

fn index_suggestions(
    count: usize,
    suggestions: Vec<FolderSuggestion>,
) -> Result<Vec<Json<Vec<FolderSuggestion>>>> {
    if suggestions.len() > MAX_MACHINE_FOLDERS {
        return Err(AuthError::Invalid);
    }
    let mut sources = vec![Json(Vec::new()); count];
    let mut groups = HashSet::new();
    for suggestion in suggestions {
        check_text(&suggestion.harness, 128, false)?;
        if let Some(name) = &suggestion.name {
            check_text(name, 128, false)?;
        }
        let Some(&slot) = suggestion.roots.first() else {
            return Err(AuthError::Invalid);
        };
        let mut distinct = HashSet::new();
        if suggestion.roots.len() > MAX_AGENT_FOLDERS
            || suggestion
                .roots
                .iter()
                .any(|&index| index >= count || !distinct.insert(index))
            || !groups.insert((
                suggestion.harness.clone(),
                suggestion.name.clone(),
                suggestion.roots.clone(),
            ))
        {
            return Err(AuthError::Invalid);
        }
        sources[slot].0.push(suggestion);
    }
    Ok(sources)
}

#[derive(sqlx::FromRow)]
struct FolderSettingsRow {
    id: Uuid,
    name: String,
    workspace_folders: Vec<String>,
    folders_revision: i64,
    desired_runtime_config: Option<Json<AgentRuntimeConfig>>,
    observed_runtime_state: Option<Json<ObservedAgentRuntimeState>>,
}

impl FolderSettingsRow {
    fn folder_limit(&self) -> usize {
        settings_folder_limit(
            self.desired_runtime_config
                .as_ref()
                .map(|Json(value)| value),
            self.observed_runtime_state
                .as_ref()
                .map(|Json(value)| value),
        )
    }
}

pub(super) fn settings_folder_limit(
    desired: Option<&AgentRuntimeConfig>,
    observed: Option<&ObservedAgentRuntimeState>,
) -> usize {
    let limit = |config: &AgentRuntimeConfig| {
        agent_folder_limit(config.harness.as_deref(), config.channel.as_deref())
    };
    let observed_limit = observed.map(|state| limit(&state.effective));
    let auto_limit = observed.filter(|state| state.effective.harness.as_deref() != Some("claude"));
    if let Some(config) = desired.filter(|config| config.harness.is_some()) {
        let desired_limit = limit(config);
        if observed.is_some_and(|state| state.config_source == RuntimeConfigSource::LocalOverride) {
            return desired_limit.min(observed_limit.unwrap_or(1));
        }
        desired_limit
    } else if let Some(channel) = desired.and_then(|value| value.channel.as_deref()) {
        agent_folder_limit(
            observed.and_then(|state| state.effective.harness.as_deref()),
            Some(channel),
        )
        .min(observed_limit.unwrap_or(1))
    } else {
        auto_limit.map_or(1, |state| limit(&state.effective))
    }
}

pub(super) async fn check_initial_folders(
    db: &mut PgConnection,
    machine: Machine,
    config: &AgentRuntimeConfig,
    folders: &[String],
) -> Result<()> {
    if !valid_folder_selection(folders) {
        return Err(AuthError::Invalid);
    }
    if folders.len() > settings_folder_limit(Some(config), None) {
        return Err(AuthError::Conflict);
    }
    if !folders.is_empty() {
        let paths = inventory_paths(db, machine).await?;
        if folders.iter().any(|path| !paths.contains(path)) {
            return Err(AuthError::Conflict);
        }
    }
    Ok(())
}

fn evaluate_target(
    current: &FolderSettingsRow,
    expected_revision: i64,
    next: &[String],
    inventory: &HashSet<String>,
    batch: bool,
) -> AgentFoldersStatus {
    let removes_only = !batch
        && next.len() < current.workspace_folders.len()
        && next
            .iter()
            .all(|path| current.workspace_folders.contains(path));
    if current.folders_revision != expected_revision {
        AgentFoldersStatus::Conflict
    } else if !batch && current.workspace_folders == next {
        AgentFoldersStatus::Unchanged
    } else if next.len() > current.folder_limit() && !removes_only {
        AgentFoldersStatus::Incompatible
    } else if next.iter().any(|path| {
        !inventory.contains(path) && (batch || !current.workspace_folders.contains(path))
    }) {
        AgentFoldersStatus::Stale
    } else if current.workspace_folders == next {
        AgentFoldersStatus::Unchanged
    } else {
        AgentFoldersStatus::Changed
    }
}

async fn apply_folders(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    folders: &[String],
    results: &mut [AgentFoldersResult],
) -> Result<Option<OffsetDateTime>> {
    let mut changed = Vec::new();
    for item in results {
        item.applied = true;
        if item.status == AgentFoldersStatus::Changed {
            changed.push(item.agent_id);
            item.folders_revision += 1;
        }
    }
    if changed.is_empty() {
        return Ok(None);
    }
    sqlx::query(
        "UPDATE agents SET workspace_folders=$5, folders_revision=folders_revision+1
        WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3) AND id=ANY($4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machine)
    .bind(&changed)
    .bind(folders)
    .execute(&mut *db)
    .await?;
    let result = sqlx::query("UPDATE deliveries SET state='pending', offer_epoch=NULL, receipted_at=NULL,
        attempt_lease_until=NULL, offered_folders_revision=NULL, retry_at=clock_timestamp(), updated_at=clock_timestamp()
        WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3) AND target_agent_id=ANY($4)
          AND state IN ('offered','receipted') AND route_mode='local'")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(&changed)
        .execute(&mut *db).await?;
    Ok((result.rows_affected() > 0).then(OffsetDateTime::now_utc))
}
