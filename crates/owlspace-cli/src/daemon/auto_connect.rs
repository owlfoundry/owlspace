use std::{collections::BTreeMap, sync::Arc, time::Duration};

use ::time::{OffsetDateTime, format_description::well_known::Rfc3339};
use owlspace_client::{AgentCredential, ClientError, MachineClient};
use owlspace_types::fleet::{AgentConnectClaim, MachineBindingAgent, MachineBindingSnapshot};
use tokio::{sync::watch, time};
use uuid::Uuid;

use super::{carrier::unauthorized, profile::Refresh};
use crate::state::{Profile, ProfileAlias, ProfileState, Secret, integrations::AgentIntegration};

type Received = BTreeMap<(Uuid, Uuid), (Uuid, Secret)>;

pub(super) struct Reconciler {
    pub machine: MachineClient,
    pub state: ProfileState,
    pub profile: Profile,
    pub alias: ProfileAlias,
    pub refresh: watch::Sender<Refresh>,
}

impl Reconciler {
    pub async fn run(
        self,
        mut snapshots: watch::Receiver<Option<Arc<MachineBindingSnapshot>>>,
        mut stop: watch::Receiver<bool>,
    ) {
        let mut retry = false;
        let mut received = Received::new();
        loop {
            tokio::select! {
                biased;
                _ = stop.changed() => return,
                result = snapshots.changed() => if result.is_err() { return; },
                () = time::sleep(Duration::from_secs(30)), if retry => (),
            }
            let Some(snapshot) = snapshots.borrow_and_update().clone() else {
                continue;
            };
            received.retain(|(workspace, id), (request, _)| {
                snapshot.bindings.iter().any(|binding| {
                    binding.workspace_id == *workspace
                        && binding.agents.iter().any(|agent| {
                            agent.agent_id == *id
                                && (agent.runtime_account_eligible
                                    || agent.auto_connect_request_id == Some(*request))
                        })
                })
            });
            retry = false;
            for binding in &snapshot.bindings {
                for agent in &binding.agents {
                    if *stop.borrow() || snapshots.has_changed().unwrap_or(true) {
                        break;
                    }
                    retry |= self
                        .reconcile(binding.workspace_id, agent, &mut received)
                        .await;
                }
            }
        }
    }

    async fn reconcile(
        &self,
        workspace: Uuid,
        agent: &MachineBindingAgent,
        received: &mut Received,
    ) -> bool {
        let integration = self.state.integration(
            &self.alias,
            self.profile.installation_id,
            workspace,
            agent.agent_id,
        );
        let key = (workspace, agent.agent_id);
        if received.contains_key(&key) {
            return self.persist_received(key, &integration, received);
        }
        if agent.runtime_account_eligible {
            return match integration.recover_auto_connect(&self.profile) {
                Ok(Some(true)) => {
                    Refresh::trigger(&self.refresh, None);
                    false
                }
                Ok(Some(false)) => {
                    eprintln!(
                        "owlspace daemon: Agent {} was issued a credential that is missing locally; the Machine Owner must revoke it and authorize a new connection",
                        agent.agent_id
                    );
                    false
                }
                Ok(None) => false,
                Err(_) => true,
            };
        }
        let (Some(request_id), Some(harness), Some(expires)) = (
            agent.auto_connect_request_id,
            agent.auto_connect_harness,
            agent.auto_connect_expires_at.as_deref(),
        ) else {
            return false;
        };
        let Ok(expires) = OffsetDateTime::parse(expires, &Rfc3339) else {
            return false;
        };
        if expires <= OffsetDateTime::now_utc() {
            return false;
        }
        if integration
            .prepare_auto_connect(&self.profile, request_id, harness, expires)
            .is_err()
        {
            return true;
        }
        // Store the response before observing a replacement snapshot or shutdown.
        let response = time::timeout(
            Duration::from_secs(15),
            self.machine.claim_auto_connect(
                self.profile.organization_id,
                workspace,
                agent.agent_id,
                &AgentConnectClaim { request_id },
            ),
        )
        .await;
        match response {
            Ok(Ok(issued))
                if issued.agent_id == agent.agent_id
                    && AgentCredential::new(&issued.credential).is_ok() =>
            {
                received.insert(key, (request_id, Secret::new(issued.credential)));
                self.persist_received(key, &integration, received)
            }
            Ok(Err(error)) if unauthorized(&error) || matches!(error, ClientError::NotFound) => {
                false
            }
            _ => true,
        }
    }

    fn persist_received(
        &self,
        key: (Uuid, Uuid),
        integration: &AgentIntegration<'_>,
        received: &mut Received,
    ) -> bool {
        let (request_id, secret) = &received[&key];
        match integration.store_auto_connect(&self.profile, *request_id, secret) {
            Ok(stored) => {
                received.remove(&key);
                if stored {
                    let recovered = integration.recover_auto_connect(&self.profile);
                    Refresh::trigger(&self.refresh, None);
                    recovered.is_err()
                } else {
                    false
                }
            }
            // Keep the secret in memory and retry the local write without another claim.
            Err(_) => true,
        }
    }
}
