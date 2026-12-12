use std::{path::Path, time::Duration};

use owlspace_client::MachineClient;
use owlspace_types::fleet::{
    AgentRuntimeConfig, DetectedHarness, MachineBindingSnapshot, ProjectDirectories,
    ProjectDirectory, ReportAgentRuntimeState, ReportRuntimeState,
};
use tokio::{sync::watch, time};

use crate::state::{AgentConfigs, AgentKey, merge_runtime_config};

use super::carrier::unauthorized;

#[derive(Clone)]
pub(super) struct Settings {
    pub overrides: AgentConfigs,
    pub harnesses: Vec<DetectedHarness>,
    pub directories: Vec<ProjectDirectory>,
}

pub(super) struct Report {
    pub runtime: Vec<ReportRuntimeState>,
    pub directories: Vec<ProjectDirectory>,
    pub unavailable: usize,
}

pub(super) fn detect() -> Vec<DetectedHarness> {
    const KNOWN: &[(&str, &str, &[&str])] = &[
        ("codex", "codex", &["exec", "app_server"]),
        ("claude-code", "claude", &["print"]),
        ("a13n-harness-ui", "a13n-harness-ui", &["acp"]),
        ("opencode", "opencode", &["acp"]),
        ("gemini", "gemini", &["acp"]),
        ("pi", "pi", &["rpc"]),
        ("openclaw", "openclaw", &["gateway"]),
    ];
    let paths = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::env::split_paths(&paths)
        .filter(|path| path.is_absolute())
        .collect::<Vec<_>>();
    KNOWN
        .iter()
        .filter(|(_, binary, _)| paths.iter().any(|path| executable(path, binary)))
        .map(|(harness, _, channels)| DetectedHarness {
            harness: (*harness).into(),
            available_channels: channels.iter().map(|channel| (*channel).into()).collect(),
            version: None,
        })
        .collect()
}

fn executable(path: &Path, binary: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.join(binary)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        ["exe", "cmd", "bat"]
            .iter()
            .any(|ext| path.join(binary).with_extension(ext).is_file())
    }
}

fn valid_field(value: &mut Option<String>, max: usize, extra: &[u8]) -> bool {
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
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || extra.contains(&c))
    {
        *value = String::new();
        return false;
    }
    value.truncate(value.trim_end().len());
    let start = value.len() - value.trim_start().len();
    value.drain(..start);
    true
}

fn sanitize(config: &mut AgentRuntimeConfig) -> bool {
    let mut valid = true;
    for (value, max, extra) in [
        (&mut config.harness, 64, &b""[..]),
        (&mut config.channel, 64, &b""[..]),
        (&mut config.model, 128, &b".+"[..]),
        (&mut config.reasoning_effort, 32, &b""[..]),
    ] {
        if !valid_field(value, max, extra) {
            *value = None;
            valid = false;
        }
    }
    if config
        .max_concurrent_turns
        .is_some_and(|n| !(1..=64).contains(&n))
    {
        config.max_concurrent_turns = None;
        valid = false;
    }
    valid
}

impl Settings {
    pub(super) fn report(&self, snapshot: &MachineBindingSnapshot) -> Report {
        let mut agents = Vec::new();
        let mut unavailable = 0;
        for binding in &snapshot.bindings {
            for agent in &binding.agents {
                let key = AgentKey {
                    workspace_id: binding.workspace_id,
                    agent_id: agent.agent_id,
                };
                let local = self.overrides.get(key);
                let remote = agent.desired_runtime_config.as_ref();
                let preferred_harness = local
                    .and_then(|c| c.harness.as_deref())
                    .or_else(|| remote.and_then(|c| c.harness.as_deref()));
                let preferred_channel = local
                    .and_then(|c| c.channel.as_deref())
                    .or_else(|| remote.and_then(|c| c.channel.as_deref()));
                let detected =
                    self.harnesses
                        .iter()
                        .find(|h| match (preferred_harness, preferred_channel) {
                            (Some(name), _) => h.harness == name.trim(),
                            (None, Some(channel)) => h
                                .available_channels
                                .iter()
                                .any(|available| available == channel.trim()),
                            (None, None) => true,
                        });
                let guess =
                    detected.map_or_else(AgentRuntimeConfig::default, |h| AgentRuntimeConfig {
                        harness: Some(h.harness.clone()),
                        channel: h.available_channels.first().cloned(),
                        ..Default::default()
                    });
                let mut effective = merge_runtime_config(local, remote, &guess);
                let valid = sanitize(&mut effective.config);
                let available = valid
                    && self.harnesses.iter().any(|h| {
                        effective.config.harness.as_ref() == Some(&h.harness)
                            && effective
                                .config
                                .channel
                                .as_ref()
                                .is_some_and(|c| h.available_channels.contains(c))
                    });
                unavailable += usize::from(!available);
                agents.push(ReportAgentRuntimeState {
                    workspace_id: key.workspace_id,
                    agent_id: key.agent_id,
                    effective: effective.config,
                    config_source: effective.source,
                });
            }
        }
        agents.sort_unstable_by_key(|agent| (agent.workspace_id, agent.agent_id));
        let mut agents = agents.into_iter().peekable();
        let mut runtime = Vec::new();
        // An empty batch still replaces the Machine's harness list.
        loop {
            runtime.push(ReportRuntimeState {
                harnesses: self.harnesses.clone(),
                agents: agents.by_ref().take(256).collect(),
            });
            if agents.peek().is_none() {
                break;
            }
        }
        Report {
            runtime,
            directories: self.directories.clone(),
            unavailable,
        }
    }
}

pub(super) async fn publish(
    machine: MachineClient,
    mut reports: watch::Receiver<Option<std::sync::Arc<Report>>>,
    revoked: watch::Sender<bool>,
) {
    let mut sent_directories = None;
    while reports.changed().await.is_ok() {
        let Some(report) = reports.borrow_and_update().clone() else {
            continue;
        };
        let mut batches = report.runtime.iter();
        let mut batch = batches.next();
        let mut delay = Duration::from_secs(1);
        loop {
            // Try both independently: a transient runtime error must not starve directory reporting.
            let directory_result = if sent_directories.as_ref() == Some(&report.directories) {
                Ok(())
            } else {
                let result = machine
                    .put_project_directories(&ProjectDirectories {
                        directories: report.directories.clone(),
                    })
                    .await;
                // A failed response can follow a committed PUT. In that case even the
                // previously published set may need to be sent again after a reload.
                sent_directories = result.is_ok().then(|| report.directories.clone());
                result
            };
            if directory_result.as_ref().is_err_and(unauthorized) {
                revoked.send_replace(true);
                return;
            }
            let runtime_result = if let Some(request) = batch {
                machine.put_runtime_state(request).await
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
            if runtime_result.is_ok() {
                batch = batches.next();
            }
            if directory_result.is_ok() && runtime_result.is_ok() {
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
        harnesses: vec![DetectedHarness {
            harness: "codex".into(),
            available_channels: vec!["app_server".into(), "exec".into()],
            version: None,
        }],
        directories: vec![],
    };
    let remote = AgentRuntimeConfig {
        harness: Some("codex".into()),
        channel: Some("app_server".into()),
        model: Some("remote-model".into()),
        max_concurrent_turns: Some(2),
        ..Default::default()
    };
    let snapshot = MachineBindingSnapshot {
        organization_id: Uuid::new_v4(),
        machine_id: Uuid::new_v4(),
        binding_version: 2,
        bindings: vec![MachineBinding {
            workspace_id: workspace,
            workspace_name: "workspace".into(),
            default_agent_id: None,
            default_project: None,
            project_mappings: vec![],
            agents: (1..=257)
                .map(|id| MachineBindingAgent {
                    agent_id: Uuid::from_u128(id),
                    desired_runtime_config: Some(if id == 257 {
                        AgentRuntimeConfig {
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
    let report = settings.report(&snapshot);
    let sizes: Vec<_> = report
        .runtime
        .iter()
        .map(|batch| batch.agents.len())
        .collect();
    assert_eq!(sizes, [256, 1]);
    assert_eq!(report.unavailable, 1);
    assert!(
        report
            .runtime
            .iter()
            .all(|batch| batch.harnesses.len() <= 16)
    );
    let agent = &report.runtime[0].agents[0];
    assert_eq!(agent.agent_id, first);
    assert_eq!(agent.config_source, RuntimeConfigSource::LocalOverride);
    assert_eq!(agent.effective.channel.as_deref(), Some("exec"));
    assert_eq!(agent.effective.max_concurrent_turns, Some(9));
    assert_eq!(agent.effective.model.as_deref(), Some("remote-model"));
    assert_eq!(
        report.runtime[1].agents[0].config_source,
        RuntimeConfigSource::RemoteDesired
    );
}
