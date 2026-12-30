use std::{collections::BTreeMap, path::Path};

use owlspace_types::fleet::{AgentRuntimeConfig, MachineBindingSnapshot, RuntimeConfigSource};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{
    ProfileState, StateError, StateResult,
    storage::{self, Format},
};

const LOCAL: &str = "agents.local.toml";
const SYNCED: &str = "agents.synced.toml";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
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
    #[serde(flatten)]
    pub configs: AgentConfigs,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<Uuid, BTreeMap<Uuid, AccountSelection>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    auto_connect_deadlines: BTreeMap<Uuid, BTreeMap<Uuid, i64>>,
}

impl BindingConfig {
    pub(crate) fn connecting(&self, key: AgentKey) -> bool {
        self.auto_connect_deadlines
            .get(&key.workspace_id)
            .and_then(|agents| agents.get(&key.agent_id))
            .is_some_and(|&expiry| expiry > OffsetDateTime::now_utc().unix_timestamp())
    }

    pub(crate) fn account(&self, key: AgentKey) -> AccountSelection {
        self.accounts
            .get(&key.workspace_id)
            .and_then(|agents| agents.get(&key.agent_id))
            .copied()
            .unwrap_or_default()
    }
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
        acp_config_options: {
            let extras = |config: Option<&AgentRuntimeConfig>| {
                config
                    .map(|c| c.acp_config_options.clone())
                    .filter(|map| !map.is_empty())
            };
            if let Some(options) = extras(local) {
                source = RuntimeConfigSource::LocalOverride;
                options
            } else if let Some(options) = extras(remote) {
                if source != RuntimeConfigSource::LocalOverride {
                    source = RuntimeConfigSource::RemoteDesired;
                }
                options
            } else {
                auto.acp_config_options.clone()
            }
        },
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

// The retired v0.15 directory mode can survive in an on-disk runtime cache or override.
fn load_local_runtime<T: DeserializeOwned>(path: &Path) -> StateResult<Option<T>> {
    storage::load::<toml::Table>(path, Format::Toml)?
        .map(|mut document| {
            if let Some(workspaces) = document
                .get_mut("workspaces")
                .and_then(toml::Value::as_table_mut)
            {
                for agents in workspaces
                    .iter_mut()
                    .filter_map(|(_, value)| value.as_table_mut())
                {
                    for config in agents
                        .iter_mut()
                        .filter_map(|(_, value)| value.as_table_mut())
                    {
                        config.remove("workspace_directory_mode");
                    }
                }
            }
            document.try_into().map_err(|_| StateError::InvalidState)
        })
        .transpose()
}

impl ProfileState {
    /// Load daemon-managed desired runtime configuration, if present.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn synced_agents(&self) -> StateResult<Option<BindingConfig>> {
        load_local_runtime(&self.dir.join(SYNCED))
    }

    /// Load user-owned runtime overrides, if present.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn local_agents(&self) -> StateResult<Option<AgentConfigs>> {
        load_local_runtime(&self.dir.join(LOCAL))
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
        if self
            .synced_agents()?
            .is_some_and(|current| current.binding_version >= snapshot.binding_version)
        {
            return Ok(false);
        }
        let mut configs = AgentConfigs::default();
        let mut accounts = BTreeMap::new();
        let mut auto_connect_deadlines = BTreeMap::<_, BTreeMap<_, _>>::new();
        let mut workspace_names = BTreeMap::new();
        for binding in &snapshot.bindings {
            workspace_names.insert(binding.workspace_id, binding.workspace_name.clone());
            let agents = configs.workspaces.entry(binding.workspace_id).or_default();
            for agent in &binding.agents {
                if agent.auto_connect_request_id.is_some()
                    && !agent.runtime_account_eligible
                    && let Some(expires) = agent.auto_connect_expires_at.as_deref()
                    && let Ok(expires) = OffsetDateTime::parse(expires, &Rfc3339)
                {
                    auto_connect_deadlines
                        .entry(binding.workspace_id)
                        .or_default()
                        .insert(agent.agent_id, expires.unix_timestamp());
                }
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
                configs,
                accounts,
                auto_connect_deadlines,
            },
            true,
        )?;
        Ok(true)
    }

    /// Export the desired settings as a user-owned template. Without force this never clobbers.
    /// # Errors
    /// Returns an existing-file error without force and rejects unsafe or incompatible state.
    pub fn export_local_agents(&self, force: bool) -> StateResult<()> {
        self.export_local_agents_pinned(self.profile()?.installation_id, force)
    }

    /// Export overrides only for the installation selected by the caller.
    /// # Errors
    /// Rejects a removed or rebound profile, or a failure to save the local template.
    pub fn export_local_agents_pinned(
        &self,
        installation_id: Uuid,
        force: bool,
    ) -> StateResult<()> {
        let _lock = self.lock()?;
        if self.profile()?.installation_id != installation_id {
            return Err(StateError::InvalidState);
        }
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
