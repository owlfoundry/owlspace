use owlspace_types::runtime_accounts::RuntimeAccountProvider;
use std::time::Duration;

use owlspace_client::{ClientError, MachineClient};
use owlspace_types::fleet::{
    AgentRuntimeConfig, MachineBindingSnapshot, ProjectDirectories, ProjectDirectoriesV2,
    ReportAgentRuntimeState, ReportRuntimeState, RuntimeConfigSource, normalize_runtime_model_id,
};
use tokio::{sync::watch, time};

use crate::{
    harnesses,
    state::{
        AgentConfigs, AgentKey, EffectiveRuntimeConfig, integrations::IntegrationSelection,
        merge_runtime_config,
    },
};

use super::{
    carrier::unauthorized,
    orchestrator::runtime_execution_limit,
    projects::DirectoryInventory,
    runtime::{self, RuntimeAdapter, accounts::AccountTarget, qualification::InventoryState},
};

type Selection = Option<(IntegrationSelection, Box<dyn RuntimeAdapter>)>;

#[derive(Clone)]
pub(super) struct Settings {
    pub overrides: AgentConfigs,
    pub inventory: InventoryState,
    pub directories: DirectoryInventory,
}

pub(super) struct Report {
    pub runtime: Vec<ReportRuntimeState>,
    pub binding_version: i64,
    pub native_candidates:
        std::collections::BTreeMap<RuntimeAccountProvider, Vec<std::path::PathBuf>>,
    pub codex_targets: Vec<AccountTarget>,
    pub shared_targets: std::collections::BTreeMap<
        owlspace_types::runtime_accounts::RuntimeAccountProvider,
        Vec<AccountTarget>,
    >,
    pub directories: DirectoryInventory,
    pub unavailable: usize,
}

fn valid_field(value: &mut Option<String>, max: usize) -> bool {
    let Some(value) = value else {
        return true;
    };
    let trimmed = value.trim();
    if value.chars().any(char::is_control)
        || trimmed.len() > max
        || !trimmed
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        || !trimmed
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        *value = String::new();
        return false;
    }
    value.truncate(value.trim_end().len());
    let start = value.len() - value.trim_start().len();
    value.drain(..start);
    true
}

pub(super) fn sanitize(config: &mut AgentRuntimeConfig) -> bool {
    let mut valid = true;
    for (value, max) in [
        (&mut config.harness, 64),
        (&mut config.channel, 64),
        (&mut config.reasoning_effort, 32),
    ] {
        if !valid_field(value, max) {
            *value = None;
            valid = false;
        }
    }
    if config
        .model
        .as_mut()
        .is_some_and(|model| !normalize_runtime_model_id(model))
    {
        config.model = None;
        valid = false;
    }
    if config
        .max_concurrent_turns
        .is_some_and(|n| !(1..=256).contains(&n))
    {
        config.max_concurrent_turns = None;
        valid = false;
    }
    valid
}

impl Settings {
    pub(super) fn select(
        &self,
        key: AgentKey,
        remote: Option<&AgentRuntimeConfig>,
        manifest: Option<IntegrationSelection>,
    ) -> (EffectiveRuntimeConfig, Selection) {
        let mut local = self.overrides.get(key).cloned().unwrap_or_default();
        if let Some(manifest) = &manifest
            && local
                .harness
                .as_deref()
                .is_none_or(|harness| harness == manifest.harness)
        {
            local
                .harness
                .get_or_insert_with(|| manifest.harness.clone());
            local
                .channel
                .get_or_insert_with(|| manifest.channel.clone());
        }
        let mut desired =
            merge_runtime_config(Some(&local), remote, &AgentRuntimeConfig::default());
        let selection = self.adapter(&mut desired.config, manifest);
        if selection.is_some() {
            let limit = runtime_execution_limit(desired.config.max_concurrent_turns);
            desired.config.max_concurrent_turns =
                Some(u32::try_from(limit).expect("bounded runtime limit"));
        } else {
            // The wire contract has no availability flag; unset effective runtime fields
            // rather than claiming the desired (but unusable) selection is executing.
            desired.config = AgentRuntimeConfig::default();
        }
        (desired, selection)
    }

    fn adapter(
        &self,
        config: &mut AgentRuntimeConfig,
        manifest: Option<IntegrationSelection>,
    ) -> Selection {
        let inventory = self.inventory.observed()?;
        if !sanitize(config) {
            return None;
        }
        let harness = config.harness.as_deref().and_then(harnesses::find);
        let custom = harness.is_some_and(harnesses::HarnessSpec::is_exec);
        let record = if custom {
            if config.channel.is_none() {
                config.channel = Some(harness?.channels.first()?.canonical_id.into());
            }
            None
        } else {
            let record =
                inventory.preferred(config.harness.as_deref(), config.channel.as_deref())?;
            config.harness = Some(record.installation.harness.clone());
            config.channel = Some(record.installation.channel.clone());
            Some(record)
        };
        let selection = IntegrationSelection {
            harness: config.harness.clone()?,
            channel: config.channel.clone()?,
            exec: manifest.and_then(|item| item.exec).filter(|_| custom),
        };
        selection.validate().ok()?;
        let adapter = runtime::resolve(
            &selection,
            config,
            record.map(|record| &record.installation),
        )?;
        adapter.probe()?;
        let adapter = match record {
            Some(record) => runtime::with_capability_evidence(adapter, record.evidence.as_ref()),
            None => adapter,
        };
        Some((selection, adapter))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one binding snapshot determines all report batches"
    )]
    pub(super) fn report(
        &self,
        snapshot: &MachineBindingSnapshot,
        session_options: &runtime::options::Snapshots,
        mut manifest: impl FnMut(AgentKey) -> Option<IntegrationSelection>,
        mut connected: impl FnMut(AgentKey) -> bool,
        mut auto_connect_pending: impl FnMut(AgentKey) -> bool,
    ) -> Report {
        let Some(inventory) = self.inventory.observed() else {
            // Keep the last confirmed runtime observations in Core until we
            // have a new snapshot. Directory reports don't depend on probing.
            return Report {
                runtime: Vec::new(),
                binding_version: snapshot.binding_version,
                native_candidates: std::collections::BTreeMap::new(),
                codex_targets: Vec::new(),
                shared_targets: std::collections::BTreeMap::new(),
                directories: self.directories.clone(),
                unavailable: 0,
            };
        };
        let mut agents = Vec::new();
        let mut unavailable = 0;
        let mut native_candidates = std::collections::BTreeMap::<_, Vec<_>>::new();
        let mut codex_targets = Vec::new();
        let mut shared_targets = std::collections::BTreeMap::<_, Vec<_>>::new();
        for binding in &snapshot.bindings {
            for agent in &binding.agents {
                let key = AgentKey {
                    workspace_id: binding.workspace_id,
                    agent_id: agent.agent_id,
                };
                let (effective, selected) =
                    if agent.auto_connect_request_id.is_some() || auto_connect_pending(key) {
                        (
                            EffectiveRuntimeConfig {
                                config: AgentRuntimeConfig::default(),
                                source: RuntimeConfigSource::AutoDetected,
                            },
                            None,
                        )
                    } else {
                        self.select(key, agent.runtime_config().as_ref(), manifest(key))
                    };
                unavailable += usize::from(selected.is_none());
                if let Some((_, adapter)) = &selected
                    && connected(key)
                    && agent.runtime_account_eligible
                {
                    let codex = adapter.codex_account_program();
                    let target = codex
                        .map(|program| (RuntimeAccountProvider::Codex, program))
                        .or_else(|| adapter.shared_account_program());
                    if let Some((provider, program)) = target
                        && let Some(runtime_identity) = adapter.probe()
                    {
                        native_candidates
                            .entry(provider)
                            .or_default()
                            .push(program.clone());
                        if agent.runtime_account_policy_revision.is_none()
                            || agent.desired_runtime_account.is_some()
                        {
                            let targets = if provider == RuntimeAccountProvider::Codex {
                                &mut codex_targets
                            } else {
                                shared_targets.entry(provider).or_default()
                            };
                            targets.push(AccountTarget {
                                workspace_id: binding.workspace_id,
                                agent_id: agent.agent_id,
                                slot_id: agent.desired_runtime_account,
                                model: effective.config.model.clone(),
                                program,
                                runtime_identity,
                            });
                        }
                    }
                }
                agents.push(ReportAgentRuntimeState {
                    workspace_id: key.workspace_id,
                    agent_id: key.agent_id,
                    effective: effective.config,
                    config_source: effective.source,
                    session_options: session_options.get(&key).and_then(|snapshot| {
                        let identity = selected.as_ref()?.1.probe()?;
                        (snapshot.identity == identity).then(|| snapshot.options.clone())
                    }),
                });
            }
        }
        agents.sort_unstable_by_key(|agent| (agent.workspace_id, agent.agent_id));
        let mut agents = agents.into_iter().peekable();
        let mut runtime = Vec::new();
        // An empty batch still replaces the Machine's harness list.
        loop {
            let mut batch = Vec::new();
            let mut bytes = 0;
            while let Some(agent) = agents.peek() {
                let size = serde_json::to_vec(agent).map_or(0, |json| json.len() + 1);
                if batch.len() == 2048 || bytes + size > 1024 * 1024 {
                    break;
                }
                bytes += size;
                batch.push(agents.next().expect("peeked row"));
            }
            runtime.push(ReportRuntimeState {
                harnesses: inventory.report(),
                agents: batch,
            });
            if agents.peek().is_none() {
                break;
            }
        }
        Report {
            runtime,
            binding_version: snapshot.binding_version,
            native_candidates,
            codex_targets,
            shared_targets,
            directories: self.directories.clone(),
            unavailable,
        }
    }
}

#[derive(Default)]
struct DirectoryPublication {
    settled: Option<ProjectDirectoriesV2>,
    legacy_generation: Option<uuid::Uuid>,
}

impl DirectoryPublication {
    async fn publish(
        &mut self,
        machine: &MachineClient,
        inventory: &DirectoryInventory,
    ) -> Result<(), ClientError> {
        let content = &inventory.content;
        if self
            .legacy_generation
            .is_some_and(|generation| generation != inventory.generation)
        {
            self.legacy_generation = None;
            self.settled = None;
        }
        if self.settled.as_ref() == Some(content) {
            return Ok(());
        }
        let result = if self.legacy_generation.is_none() {
            match machine.put_project_directories_v2(content).await {
                Err(
                    ClientError::NotFound
                    | ClientError::HttpStatus(reqwest::StatusCode::METHOD_NOT_ALLOWED),
                ) => {
                    self.legacy_generation = Some(inventory.generation);
                    Self::publish_legacy(machine, content).await
                }
                result => result,
            }
        } else {
            Self::publish_legacy(machine, content).await
        };
        let result = match result {
            Err(ClientError::HttpStatus(status)) if status.as_u16() == 413 => {
                eprintln!(
                    "owlspace daemon: project directory report rejected (HTTP 413, {} directories); reduce project scan roots or raise the ingress request-body limit",
                    content.directories.len()
                );
                Ok(())
            }
            result => result,
        };
        // A lost response can follow a committed PUT, so clear the previous settlement on failure.
        self.settled = result.is_ok().then(|| content.clone());
        result
    }

    async fn publish_legacy(
        machine: &MachineClient,
        content: &ProjectDirectoriesV2,
    ) -> Result<(), ClientError> {
        machine
            .put_project_directories(&ProjectDirectories {
                directories: content.directories.clone(),
            })
            .await
    }
}

pub(super) async fn publish(
    machine: MachineClient,
    mut reports: watch::Receiver<Option<std::sync::Arc<Report>>>,
    revoked: watch::Sender<bool>,
) {
    let mut directories = DirectoryPublication::default();
    while reports.changed().await.is_ok() {
        let Some(report) = reports.borrow_and_update().clone() else {
            continue;
        };
        let mut batches = report.runtime.iter();
        let mut batch = batches.next();
        let mut delay = Duration::from_secs(1);
        loop {
            // Try both independently: a transient runtime error must not starve directory reporting.
            let directory_result = directories.publish(&machine, &report.directories).await;
            if directory_result.as_ref().is_err_and(unauthorized) {
                revoked.send_replace(true);
                return;
            }
            let runtime_result = if let Some(request) = batch {
                machine
                    .put_runtime_state_for_binding(report.binding_version, request)
                    .await
            } else {
                Ok(())
            };
            if runtime_result.as_ref().is_err_and(unauthorized) {
                revoked.send_replace(true);
                return;
            }
            if reports.has_changed().unwrap_or(true) {
                break;
            }
            let settled = match runtime_result {
                Ok(()) => {
                    batch = batches.next();
                    true
                }
                Err(ClientError::Conflict(_)) => {
                    batch = None;
                    true
                }
                Err(_) => false,
            };
            if directory_result.is_ok() && settled {
                if batch.is_none() {
                    break;
                }
                delay = Duration::from_secs(1);
            } else {
                let mut next = reports.clone();
                tokio::select! {
                    () = time::sleep(delay) => (),
                    // Keep the new value unseen for the outer loop.
                    () = wait_for_update(&mut next) => break,
                }
                delay = (delay * 2).min(Duration::from_secs(60));
            }
        }
    }
}

async fn wait_for_update<T>(receiver: &mut watch::Receiver<T>) {
    let _ = receiver.changed().await;
}

#[test]
fn runtime_config_accepts_concurrency_up_to_256() {
    for (limit, valid) in [(0, false), (1, true), (65, true), (256, true), (257, false)] {
        let mut config = AgentRuntimeConfig {
            max_concurrent_turns: Some(limit),
            ..Default::default()
        };
        assert_eq!(sanitize(&mut config), valid);
        assert_eq!(config.max_concurrent_turns, valid.then_some(limit));
    }
}

#[test]
fn selected_adapter_resolves_namespaced_model_and_admission_limit() {
    use crate::state::integrations::IntegrationExec;
    use owlspace_types::fleet::RuntimeConfigSource;
    use uuid::Uuid;

    let key = AgentKey {
        workspace_id: Uuid::nil(),
        agent_id: Uuid::nil(),
    };
    let manifest = IntegrationSelection {
        harness: "exec".into(),
        channel: "exec".into(),
        exec: Some(IntegrationExec {
            executable: std::env::current_exe().unwrap().to_str().unwrap().into(),
            args: vec![],
        }),
    };
    let mut settings = Settings {
        overrides: AgentConfigs::default(),
        inventory: InventoryState::Probed(super::runtime::qualification::Inventory::default()),
        directories: DirectoryInventory::default(),
    };
    let (effective, adapter) = settings.select(key, None, Some(manifest.clone()));
    assert!(adapter.is_some());
    assert_eq!(effective.config.max_concurrent_turns, Some(4));

    let synced = AgentRuntimeConfig {
        model: Some("kimi-code/fixture".into()),
        max_concurrent_turns: Some(2),
        ..Default::default()
    };
    let (effective, adapter) = settings.select(key, Some(&synced), Some(manifest.clone()));
    assert!(adapter.is_some());
    assert_eq!(effective.config.model, synced.model);
    assert_eq!(effective.config.max_concurrent_turns, Some(2));

    let local = settings
        .overrides
        .workspaces
        .entry(key.workspace_id)
        .or_default();
    local.insert(
        key.agent_id,
        AgentRuntimeConfig {
            model: Some(" opencode-go/fixture ".into()),
            max_concurrent_turns: Some(256),
            ..Default::default()
        },
    );
    let (effective, adapter) = settings.select(key, Some(&synced), Some(manifest));
    assert!(adapter.is_some());
    assert_eq!(
        effective.config.model.as_deref(),
        Some("opencode-go/fixture")
    );
    assert_eq!(effective.config.max_concurrent_turns, Some(8));
    assert_eq!(effective.source, RuntimeConfigSource::LocalOverride);
}

#[test]
fn runtime_report_preserves_field_precedence_and_bounds_each_batch() {
    use owlspace_types::fleet::{MachineBinding, MachineBindingAgent, RuntimeConfigSource};
    use std::collections::BTreeMap;
    use uuid::Uuid;

    let workspace = Uuid::new_v4();
    let first = Uuid::from_u128(1);
    let overrides = AgentConfigs {
        workspaces: BTreeMap::from([(
            workspace,
            BTreeMap::from([(
                first,
                AgentRuntimeConfig {
                    channel: Some("exec".into()),
                    max_concurrent_turns: Some(9),
                    ..Default::default()
                },
            )]),
        )]),
    };
    let settings = Settings {
        overrides,
        inventory: InventoryState::Probed(super::runtime::qualification::Inventory::default()),
        directories: DirectoryInventory::default(),
    };
    let remote = owlspace_types::fleet::MachineBindingRuntimeConfig {
        harness: Some("codex".into()),
        channel: Some("app_server".into()),
        model: Some("remote-model".into()),
        max_concurrent_turns: Some(2),
        ..Default::default()
    };
    let snapshot = MachineBindingSnapshot {
        runtime_option_catalog_request: None,
        organization_id: Uuid::new_v4(),
        machine_id: Uuid::new_v4(),
        binding_version: 2,
        bindings: vec![MachineBinding {
            workspace_id: workspace,
            workspace_name: "workspace".into(),
            default_agent_id: None,
            default_project_id: None,
            projects: Vec::new(),
            agents: (1..=2049)
                .map(|id| MachineBindingAgent {
                    auto_connect_request_id: None,
                    auto_connect_expires_at: None,
                    auto_connect_harness: None,
                    agent_id: Uuid::from_u128(id),
                    name: "Test Agent".into(),
                    desired_runtime_account: None,
                    runtime_account_policy_revision: None,
                    runtime_account_generation: 0,
                    runtime_account_eligible: true,
                    desired_workspace_directory_mode: None,
                    desired_acp_config_options: None,
                    desired_runtime_config: Some(if id == 2049 {
                        owlspace_types::fleet::MachineBindingRuntimeConfig {
                            channel: Some("incompatible".into()),
                            ..remote.clone()
                        }
                    } else {
                        remote.clone()
                    }),
                })
                .collect(),
        }],
    };
    let report = settings.report(
        &snapshot,
        &BTreeMap::default(),
        |_| None,
        |_| false,
        |_| false,
    );
    let sizes: Vec<_> = report
        .runtime
        .iter()
        .map(|batch| batch.agents.len())
        .collect();
    assert_eq!(sizes, [2048, 1]);
    assert_eq!(report.unavailable, 2049);
    assert!(
        report
            .runtime
            .iter()
            .all(|batch| batch.harnesses.len() <= 1024)
    );
    let agent = &report.runtime[0].agents[0];
    assert_eq!(agent.agent_id, first);
    assert_eq!(agent.config_source, RuntimeConfigSource::LocalOverride);
    assert_eq!(agent.effective, AgentRuntimeConfig::default());
    assert_eq!(
        report.runtime[1].agents[0].config_source,
        RuntimeConfigSource::RemoteDesired
    );
}

#[tokio::test]
async fn directory_report_falls_back_only_when_the_v2_route_is_unavailable() {
    use axum::{Router, http::StatusCode, routing::put};
    use owlspace_client::{MachineCredential, OwlSpaceClient};
    use owlspace_types::fleet::ProjectDirectory;
    use std::sync::{Arc, Mutex};

    for (status, fallback) in [
        (StatusCode::NOT_FOUND, true),
        (StatusCode::METHOD_NOT_ALLOWED, true),
        (StatusCode::FORBIDDEN, false),
        (StatusCode::SERVICE_UNAVAILABLE, false),
    ] {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let v2 = calls.clone();
        let v1 = calls.clone();
        let router = Router::new()
            .route(
                "/api/machine/project-directories/v2",
                put(move || async move {
                    v2.lock().unwrap().push(2);
                    status
                }),
            )
            .route(
                "/api/machine/project-directories",
                put(move || async move {
                    v1.lock().unwrap().push(1);
                    StatusCode::NO_CONTENT
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let machine = OwlSpaceClient::new(&format!("http://{}", listener.local_addr().unwrap()))
            .unwrap()
            .machine(MachineCredential::new("fixture").unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut state = DirectoryPublication::default();
        let mut report = DirectoryInventory {
            generation: uuid::Uuid::new_v4(),
            content: ProjectDirectoriesV2 {
                directories: vec![ProjectDirectory {
                    name: "alpha".into(),
                    path: "/alpha".into(),
                }],
                suggestions: Vec::new(),
            },
        };
        assert_eq!(state.publish(&machine, &report).await.is_ok(), fallback);
        report.content.directories[0].path = "/beta".into();
        assert_eq!(state.publish(&machine, &report).await.is_ok(), fallback);
        report.generation = uuid::Uuid::new_v4();
        assert_eq!(state.publish(&machine, &report).await.is_ok(), fallback);
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            if fallback {
                &[2, 1, 1, 2, 1][..]
            } else {
                &[2, 2, 2]
            }
        );
        server.abort();
    }
}

#[tokio::test]
async fn directory_report_does_not_retry_413_until_the_inventory_changes() {
    use axum::{Router, http::StatusCode, routing::put};
    use owlspace_client::{MachineCredential, OwlSpaceClient};
    use owlspace_types::fleet::ProjectDirectory;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let directory_requests = Arc::new(AtomicUsize::new(0));
    let count = directory_requests.clone();
    let (runtime_sent, mut runtime_received) = tokio::sync::mpsc::unbounded_channel();
    let router = Router::new()
        .route(
            "/api/machine/project-directories/v2",
            put(move || async move {
                if count.fetch_add(1, Ordering::SeqCst) == 0 {
                    StatusCode::PAYLOAD_TOO_LARGE
                } else {
                    StatusCode::NO_CONTENT
                }
            }),
        )
        .route(
            "/api/machine/runtime-state",
            put(move || async move {
                runtime_sent.send(()).unwrap();
                StatusCode::NO_CONTENT
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let machine = OwlSpaceClient::new(&format!("http://{}", listener.local_addr().unwrap()))
        .unwrap()
        .machine(MachineCredential::new("fixture").unwrap());
    let server = tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
    let (sender, receiver) = watch::channel(None);
    let (revoked, _) = watch::channel(false);
    let reporter = tokio::spawn(publish(machine, receiver, revoked));
    for (path, expected_requests) in [("/large", 1), ("/large", 1), ("/smaller", 2)] {
        sender.send_replace(Some(Arc::new(Report {
            runtime: vec![ReportRuntimeState {
                agents: Vec::new(),
                harnesses: Vec::new(),
            }],
            binding_version: 1,
            native_candidates: std::collections::BTreeMap::new(),
            codex_targets: Vec::new(),
            shared_targets: std::collections::BTreeMap::new(),
            directories: DirectoryInventory {
                content: ProjectDirectoriesV2 {
                    directories: vec![ProjectDirectory {
                        name: "project".into(),
                        path: path.into(),
                    }],
                    suggestions: Vec::new(),
                },
                generation: uuid::Uuid::nil(),
            },
            unavailable: 0,
        })));
        time::timeout(Duration::from_secs(2), runtime_received.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(directory_requests.load(Ordering::SeqCst), expected_requests);
    }
    drop(sender);
    reporter.await.unwrap();
    server.abort();
}
