//! Machine-local samples from native runtime turns, fenced to the observed binding.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use owlspace_types::runtime_accounts::{
    MAX_RUNTIME_ACCOUNT_OBSERVATIONS, ReportRuntimeAccounts, RuntimeAccountLink,
    RuntimeAccountObservation, RuntimeAccountProvider, RuntimeUsage,
};
use uuid::Uuid;

use super::AccountTarget;
use crate::state::AgentKey;

const MAX_AGE: Duration = Duration::from_secs(90);
const MAX_AGENTS: usize = 256;

type Key = (RuntimeAccountProvider, Uuid, Uuid);
type Samples = HashMap<Key, Sample>;

#[derive(Clone, Default)]
pub(in crate::daemon) struct Observed(Arc<Mutex<Samples>>);

struct Sample {
    version: i64,
    runtime_identity: String,
    started: Instant,
    observed: Option<Observation>,
    last_slot: Option<([u8; 32], Uuid)>,
}

struct Observation {
    slot: Uuid,
    usage: RuntimeUsage,
    time: Instant,
    observed_at: i64,
}

pub(in crate::daemon) struct Sink {
    observed: Observed,
    key: Key,
    version: i64,
    runtime_identity: String,
    started: Instant,
}

impl Observed {
    pub(in crate::daemon) fn sink(
        &self,
        provider: RuntimeAccountProvider,
        key: AgentKey,
        version: i64,
        runtime_identity: String,
    ) -> Sink {
        Sink {
            observed: self.clone(),
            key: (provider, key.workspace_id, key.agent_id),
            version,
            runtime_identity,
            started: Instant::now(),
        }
    }

    pub(in crate::daemon::runtime) fn report(
        &self,
        provider: RuntimeAccountProvider,
        targets: &[AccountTarget],
        publication: &mut ReportRuntimeAccounts,
    ) {
        let Ok(mut store) = self.0.lock() else { return };
        store.retain(|_, sample| {
            sample
                .observed
                .as_ref()
                .map_or(sample.started, |value| value.time)
                .elapsed()
                < MAX_AGE
        });
        let mut slots = BTreeMap::new();
        for target in targets {
            let key = (provider, target.workspace_id, target.agent_id);
            let Some(sample) = store
                .get(&key)
                .filter(|sample| {
                    sample.version == publication.binding_version
                        && sample.runtime_identity == target.runtime_identity
                })
                .and_then(|sample| sample.observed.as_ref())
            else {
                continue;
            };
            if target.slot_id.is_none() {
                let (newest, links) = slots
                    .entry(sample.slot)
                    .or_insert_with(|| (sample, Vec::new()));
                if sample.time > newest.time {
                    *newest = sample;
                }
                links.push(RuntimeAccountLink {
                    workspace_id: key.1,
                    agent_id: key.2,
                    slot_id: sample.slot,
                });
            }
        }
        for (slot_id, (sample, links)) in slots
            .into_iter()
            .take(8.min(MAX_RUNTIME_ACCOUNT_OBSERVATIONS - publication.accounts.len()))
        {
            publication.accounts.push(RuntimeAccountObservation {
                slot_id,
                provider,
                selectable: false,
                native_login: None,
                alias: None,
                observed_at: sample.observed_at,
                usage: sample.usage.clone(),
            });
            publication
                .links
                .extend(links.into_iter().take(256 - publication.links.len()));
        }
    }
}

impl Sink {
    /// For account evidence on the exact native turn without a provider identity,
    /// keep an Agent-local observation. Never merge these slots across Agents.
    pub(in crate::daemon::runtime) fn record_scoped(&self, usage: RuntimeUsage) {
        let mut scope = [0; 32];
        scope[..16].copy_from_slice(self.key.1.as_bytes());
        scope[16..].copy_from_slice(self.key.2.as_bytes());
        self.record(scope, usage);
    }

    pub(in crate::daemon::runtime) fn record(&self, identity: [u8; 32], usage: RuntimeUsage) {
        let Ok(mut store) = self.observed.0.lock() else {
            return;
        };
        let slot = store
            .iter()
            .filter(|(key, _)| key.0 == self.key.0)
            .filter_map(|(_, sample)| sample.last_slot)
            .find(|(previous, _)| *previous == identity)
            .map_or_else(Uuid::new_v4, |(_, slot)| slot);
        if let Some(entry) = store
            .get_mut(&self.key)
            .filter(|sample| sample.version == self.version && sample.started == self.started)
        {
            entry.last_slot = Some((identity, slot));
            entry.observed = Some(Observation {
                slot,
                usage,
                time: Instant::now(),
                observed_at: super::observed_at(),
            });
        }
    }

    pub(in crate::daemon::runtime) fn begin(&self) -> bool {
        let Ok(mut store) = self.observed.0.lock() else {
            return false;
        };
        store.retain(|_, sample| {
            sample
                .observed
                .as_ref()
                .map_or(sample.started, |value| value.time)
                .elapsed()
                < MAX_AGE
        });
        if let Some(sample) = store.get(&self.key) {
            if (sample.version, sample.started) > (self.version, self.started) {
                return false;
            }
        } else if store.len() >= MAX_AGENTS {
            return false;
        }
        let last_slot = store.get(&self.key).and_then(|sample| sample.last_slot);
        store.insert(
            self.key,
            Sample {
                version: self.version,
                runtime_identity: self.runtime_identity.clone(),
                started: self.started,
                observed: None,
                last_slot,
            },
        );
        true
    }
}
