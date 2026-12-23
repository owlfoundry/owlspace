use std::collections::BTreeMap;

use owlspace_types::fleet::{
    AgentRuntimeConfig, BoundProject, MachineBindingSnapshot, RuntimeConfigSource,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ProfileState, StateError, StateResult,
    storage::{self, Format},
};

const LOCAL: &str = "agents.local.toml";
const SYNCED: &str = "agents.synced.toml";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentKey {
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
}

/// Path-free runtime overrides, grouped by Workspace UUID and then Agent UUID.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AgentConfigs {
    #[serde(default)]
    pub workspaces: BTreeMap<Uuid, BTreeMap<Uuid, AgentRuntimeConfig>>,
}

impl AgentConfigs {
    #[must_use]
    pub fn get(&self, key: AgentKey) -> Option<&AgentRuntimeConfig> {
        self.workspaces.get(&key.workspace_id)?.get(&key.agent_id)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct AccountSelection {
    pub slot_id: Option<Uuid>,
    pub generation: i64,
    #[serde(default)]
    pub managed: bool,
}

/// A daemon-owned binding projection and its version fence.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct BindingConfig {
    pub binding_version: i64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_names: BTreeMap<Uuid, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workspace_routes: BTreeMap<Uuid, WorkspaceRoute>,
    #[serde(flatten)]
    pub configs: AgentConfigs,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<Uuid, BTreeMap<Uuid, AccountSelection>>,
}

impl BindingConfig {
    pub(crate) fn account(&self, key: AgentKey) -> AccountSelection {
        self.accounts
            .get(&key.workspace_id)
            .and_then(|agents| agents.get(&key.agent_id))
            .copied()
            .unwrap_or_default()
    }
}

/// Workspace defaults and explicit project assignments from the same binding read.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct WorkspaceRoute {
    pub default_agent_id: Option<Uuid>,
    pub default_project_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub project_mappings: BTreeMap<Uuid, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multi_root_projects: Vec<BoundProject>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectiveRuntimeConfig {
    pub config: AgentRuntimeConfig,
    pub source: RuntimeConfigSource,
}

/// Resolve each portable field independently. A layer contributes only when it supplies a field.
#[must_use]
pub fn merge_runtime_config(
    local: Option<&AgentRuntimeConfig>,
    remote: Option<&AgentRuntimeConfig>,
    auto: &AgentRuntimeConfig,
) -> EffectiveRuntimeConfig {
    let mut source = RuntimeConfigSource::AutoDetected;
    macro_rules! field {
        ($name:ident) => {
            if let Some(value) = local.and_then(|config| config.$name.clone()) {
                source = RuntimeConfigSource::LocalOverride;
                Some(value)
            } else if let Some(value) = remote.and_then(|config| config.$name.clone()) {
                if source != RuntimeConfigSource::LocalOverride {
                    source = RuntimeConfigSource::RemoteDesired;
                }
                Some(value)
            } else {
                auto.$name.clone()
            }
        };
    }
    let config = AgentRuntimeConfig {
        harness: field!(harness),
        channel: field!(channel),
        model: field!(model),
        reasoning_effort: field!(reasoning_effort),
        max_concurrent_turns: {
            if let Some(value) = local.and_then(|config| config.max_concurrent_turns) {
                source = RuntimeConfigSource::LocalOverride;
                Some(value)
            } else if let Some(value) = remote.and_then(|config| config.max_concurrent_turns) {
                if source != RuntimeConfigSource::LocalOverride {
                    source = RuntimeConfigSource::RemoteDesired;
                }
                Some(value)
            } else {
                auto.max_concurrent_turns
            }
        },
    };
    EffectiveRuntimeConfig { config, source }
}

impl ProfileState {
    /// Load daemon-managed desired runtime configuration, if present.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn synced_agents(&self) -> StateResult<Option<BindingConfig>> {
        storage::load(&self.dir.join(SYNCED), Format::Toml)
    }

    /// Load user-owned runtime overrides, if present.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn local_agents(&self) -> StateResult<Option<AgentConfigs>> {
        storage::load(&self.dir.join(LOCAL), Format::Toml)
    }

    /// Apply desired config from a newer binding snapshot; never write the user-owned file.
    /// # Errors
    /// Rejects a mismatched Machine, lock contention and storage/errors.
    pub fn sync_agents(&self, snapshot: &MachineBindingSnapshot) -> StateResult<bool> {
        self.sync_agents_pinned(snapshot, None)
    }

    pub(crate) fn sync_agents_pinned(
        &self,
        snapshot: &MachineBindingSnapshot,
        installation: Option<Uuid>,
    ) -> StateResult<bool> {
        let _lock = self.lock()?;
        let profile = self.profile()?;
        if installation.is_some_and(|id| id != profile.installation_id)
            || snapshot.organization_id != profile.organization_id
            || snapshot.machine_id != profile.machine_id
            || snapshot.binding_version < 0
        {
            return Err(StateError::InvalidState);
        }
        if self.synced_agents()?.is_some_and(|current| {
            current.binding_version > snapshot.binding_version
                || (current.binding_version == snapshot.binding_version
                    && snapshot.bindings.iter().all(|binding| {
                        let applied = current
                            .workspace_routes
                            .get(&binding.workspace_id)
                            .map_or(&[][..], |route| route.multi_root_projects.as_slice());
                        applied == binding.multi_root_projects
                    }))
        }) {
            return Ok(false);
        }
        let mut configs = AgentConfigs::default();
        let mut accounts = BTreeMap::new();
        let mut workspace_names = BTreeMap::new();
        let mut workspace_routes = BTreeMap::new();
        for binding in &snapshot.bindings {
            workspace_names.insert(binding.workspace_id, binding.workspace_name.clone());
            workspace_routes.insert(
                binding.workspace_id,
                WorkspaceRoute {
                    default_agent_id: binding.default_agent_id,
                    default_project_id: binding
                        .default_project
                        .as_ref()
                        .map(|project| project.project_id),
                    multi_root_projects: binding.multi_root_projects.clone(),
                    project_mappings: binding
                        .project_mappings
                        .iter()
                        .map(|m| (m.project.project_id, m.path.clone()))
                        .collect(),
                },
            );
            let agents = configs.workspaces.entry(binding.workspace_id).or_default();
            for agent in &binding.agents {
                if agent.runtime_account_generation != 0
                    || agent.desired_runtime_account.is_some()
                    || agent.runtime_account_policy_revision.is_some()
                {
                    accounts
                        .entry(binding.workspace_id)
                        .or_insert_with(BTreeMap::new)
                        .insert(
                            agent.agent_id,
                            AccountSelection {
                                slot_id: agent.desired_runtime_account,
                                generation: agent.runtime_account_generation,
                                managed: agent.runtime_account_policy_revision.is_some(),
                            },
                        );
                }
                agents.insert(
                    agent.agent_id,
                    agent.desired_runtime_config.clone().unwrap_or_default(),
                );
            }
        }
        storage::save(
            &self.dir.join(SYNCED),
            Format::Toml,
            &BindingConfig {
                binding_version: snapshot.binding_version,
                workspace_names,
                workspace_routes,
                configs,
                accounts,
            },
            true,
        )?;
        Ok(true)
    }

    /// Export the desired settings as a user-owned template. Without force this never clobbers.
    /// # Errors
    /// Returns an existing-file error without force and rejects unsafe or incompatible state.
    pub fn export_local_agents(&self, force: bool) -> StateResult<()> {
        let _lock = self.lock()?;
        if force {
            self.local_agents()?;
        }
        let configs = self
            .synced_agents()?
            .map_or_else(AgentConfigs::default, |synced| synced.configs);
        storage::save(&self.dir.join(LOCAL), Format::Toml, &configs, force)
    }

    /// Compose the user's override, daemon-synced desired values and detected defaults.
    /// # Errors
    /// Propagates either config file's storage or schema errors.
    pub fn effective_runtime(
        &self,
        agent: AgentKey,
        detected: &AgentRuntimeConfig,
    ) -> StateResult<EffectiveRuntimeConfig> {
        let local = self.local_agents()?;
        let synced = self.synced_agents()?;
        Ok(merge_runtime_config(
            local.as_ref().and_then(|configs| configs.get(agent)),
            synced
                .as_ref()
                .and_then(|binding| binding.configs.get(agent)),
            detected,
        ))
    }
}
