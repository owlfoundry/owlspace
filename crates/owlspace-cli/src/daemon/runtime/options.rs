//! Portable configuration controls and sanitized native session observations.

use std::{collections::BTreeMap, sync::Arc};

use owlspace_types::fleet::{
    RuntimeConfigOption, RuntimeOptionChoice, valid_runtime_option_catalog,
};
use serde_json::Value;
use tokio::sync::watch;

use crate::state::AgentKey;

pub(in crate::daemon) type Snapshots = BTreeMap<AgentKey, Snapshot>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::daemon) struct Snapshot {
    pub identity: String,
    pub options: Vec<RuntimeConfigOption>,
}

#[derive(Clone)]
pub(in crate::daemon) struct Observed(Arc<watch::Sender<Snapshots>>);

impl Default for Observed {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(BTreeMap::new())))
    }
}

impl Observed {
    pub(in crate::daemon) fn subscribe(&self) -> watch::Receiver<Snapshots> {
        self.0.subscribe()
    }

    pub(in crate::daemon) fn sink(&self, key: AgentKey, identity: String) -> Sink {
        Sink {
            observed: self.clone(),
            key,
            identity,
        }
    }
}

pub(in crate::daemon) struct Sink {
    observed: Observed,
    key: AgentKey,
    identity: String,
}

impl Sink {
    pub(super) fn record(&self, harness: &str, payload: &Value) {
        let snapshot = Snapshot {
            identity: self.identity.clone(),
            options: acp_catalog(harness, payload),
        };
        self.observed.0.send_if_modified(|snapshots| {
            if snapshots.get(&self.key) == Some(&snapshot) {
                return false;
            }
            snapshots.insert(self.key, snapshot);
            true
        });
    }
}

/// Extra options are restricted to known inference controls or a restrictive mode.
/// In particular, never forward approval policies, auto-approve, or custom modes.
pub(super) fn allowed_extra(harness: &str, id: &str, value: &str) -> bool {
    matches!(
        (harness, id, value),
        (
            "a13n-harness-ui",
            "fast",
            "default" | "on" | "off" | "ultrafast"
        ) | (
            "a13n-harness-ui",
            "reasoning_mode",
            "default" | "standard" | "pro"
        ) | ("antigravity", "mode", "plan")
    )
}

pub(super) fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|item| {
            if let Some(grouped) = item["options"].as_array() {
                grouped.as_slice()
            } else {
                std::slice::from_ref(item)
            }
        })
}

pub(super) fn acp_catalog(harness: &str, payload: &Value) -> Vec<RuntimeConfigOption> {
    let mut output = Vec::new();
    for raw in payload["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .take(128)
    {
        let (Some(id), Some(name)) = (raw["id"].as_str(), raw["name"].as_str()) else {
            continue;
        };
        if raw["type"] != "select"
            || output
                .iter()
                .any(|item: &RuntimeConfigOption| item.id == id)
        {
            continue;
        }
        let category = raw["category"].as_str();
        let standard = matches!(category, Some("model" | "thought_level"));
        let mut option = RuntimeConfigOption {
            id: id.to_owned(),
            name: name.to_owned(),
            category: category.map(str::to_owned),
            current_value: raw["currentValue"]
                .as_str()
                .filter(|value| standard || allowed_extra(harness, id, value))
                .map(str::to_owned),
            options: Vec::new(),
        };
        if !valid_runtime_option_catalog(std::slice::from_ref(&option)) {
            option.current_value = None;
            if !valid_runtime_option_catalog(std::slice::from_ref(&option)) {
                continue;
            }
        }
        for raw_choice in choices(raw).take(256) {
            let (Some(value), Some(name)) =
                (raw_choice["value"].as_str(), raw_choice["name"].as_str())
            else {
                continue;
            };
            if !standard && !allowed_extra(harness, id, value) {
                continue;
            }
            option.options.push(RuntimeOptionChoice {
                value: value.to_owned(),
                name: name.to_owned(),
            });
            if !valid_runtime_option_catalog(std::slice::from_ref(&option)) {
                option.options.pop();
            }
            if option.options.len() == 64 {
                break;
            }
        }
        if !option.options.is_empty() {
            output.push(option);
            if output.len() == 18 {
                break;
            }
        }
    }
    output
}

pub(in crate::daemon) async fn preview(
    harness: owlspace_types::fleet::RuntimeCatalogHarness,
    inventory: &super::qualification::Inventory,
) -> Option<Vec<RuntimeConfigOption>> {
    use super::{accounts, native, native::resolve_candidates, rpc::Rpc, stdio::Stdio};
    use owlspace_types::fleet::RuntimeCatalogHarness::{A13nHarnessUi, Codex};
    use serde_json::json;

    let spec = crate::harnesses::find(harness.as_str())?;
    let channel = spec.channel(match harness {
        A13nHarnessUi => "acp",
        Codex => "app-server",
    })?;
    let installation = &inventory
        .preferred(Some(spec.canonical_id), Some(channel.canonical_id))?
        .installation;
    let program = resolve_candidates(spec.candidates)?;
    if !installation.matches_executable(&program.canonical_exe, &program.entry_dir) {
        return None;
    }

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        // Hold the directory until the owned process has been stopped.
        let scratch = tempfile::tempdir()?;
        let cwd = scratch.path().canonicalize()?;
        let mut command = tokio::process::Command::new(program.canonical_exe);
        command.current_dir(&cwd).args(channel.args);
        native::scrub(&mut command);
        command
            .envs(channel.env.iter().copied())
            .env("PATH", program.child_path);
        let mut rpc = Rpc::new(Stdio::spawn(command)?, harness == A13nHarnessUi);
        let result = match harness {
            A13nHarnessUi => super::acp::preview_options(&mut rpc, &cwd).await,
            Codex => {
                accounts::codex::initialize(&mut rpc, false).await?;
                let id = rpc
                    .request("model/list", json!({"limit":64,"includeHidden":false}))
                    .await?;
                rpc.reply(id, |_| None)
                    .await
                    .map(|value| codex_catalog(&value))
            }
        };
        let _ = rpc.finish().await;
        result
    })
    .await
    .ok()?
    .ok()
    .filter(|options| !options.is_empty())
}

fn codex_catalog(payload: &Value) -> Vec<RuntimeConfigOption> {
    use serde_json::json;
    let mut models = Vec::new();
    let mut efforts: Option<Vec<&str>> = None;
    let (mut default_model, mut default_effort) = (None, None);
    for raw in payload["data"].as_array().into_iter().flatten().take(64) {
        let Some(id) = raw["model"].as_str() else {
            continue;
        };
        if raw["hidden"] == true {
            continue;
        }
        models.push(json!({"value":id,"name":raw["displayName"].as_str().unwrap_or(id)}));
        let supported = raw["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|choice| choice["reasoningEffort"].as_str())
            .take(64)
            .collect::<Vec<_>>();
        if let Some(efforts) = &mut efforts {
            efforts.retain(|value| supported.contains(value));
        } else {
            efforts = Some(supported);
        }
        if raw["isDefault"] == true {
            default_model = Some(id);
            default_effort = raw["defaultReasoningEffort"].as_str();
        }
    }
    let efforts: Vec<_> = efforts
        .unwrap_or_default()
        .into_iter()
        .map(|key| json!({"value":key,"name":key}))
        .collect();
    acp_catalog(
        "codex",
        &json!({"configOptions":[
            {"id":"model","type":"select","category":"model","name":"Model","currentValue":default_model,"options":models},
            {"id":"thought_level","type":"select","category":"thought_level","name":"Reasoning effort","currentValue":default_effort,"options":efforts}
        ]}),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn a13n_preview_enumerates_options_from_the_discovered_acp_installation() {
        use std::{env, fs, process::Command};

        // Isolate discovery without mutating the environment of parallel tests.
        let fixture = "OWLSPACE_TEST_A13N_PREVIEW";
        if env::var_os(fixture).is_none() {
            let root = tempfile::tempdir().unwrap();
            let program = root.path().join("a13n-harness-ui");
            fs::copy(super::super::protocol_tests::fixture_bin(), &program).unwrap();
            fs::write(program.with_extension("options-preview"), "").unwrap();
            let output = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    concat!(
                        module_path!(),
                        "::a13n_preview_enumerates_options_from_the_discovered_acp_installation"
                    )
                    .trim_start_matches("owlspace_cli::"),
                    "--nocapture",
                ])
                .env(fixture, root.path())
                .env("PATH", root.path())
                .env("HOME", root.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }

        let root = std::path::PathBuf::from(env::var_os(fixture).unwrap());
        let home =
            crate::state::StateHome::open(root.canonicalize().unwrap().join("state")).unwrap();
        let inventory = super::super::qualification::Inventory::load(&home).await;
        let options = preview(
            owlspace_types::fleet::RuntimeCatalogHarness::A13nHarnessUi,
            &inventory,
        )
        .await
        .expect("qualified a13n ACP installation can enumerate options");
        assert!(options.iter().any(|option| option.id == "provider_model"
            && option.current_value.as_deref() == Some("next")));
    }

    #[test]
    fn catalog_strips_opaque_fields_paths_and_privilege_escalation() {
        let opts = acp_catalog(
            "antigravity",
            &json!({"configOptions":[
                {"id":"model","name":"Model","category":"model","type":"select","currentValue":"provider/model","_meta":{"path":"/secret"},"options":[
                    {"group":"group","options":[{"name":"Model","value":"provider/model"},{"name":"Secret","value":"/secret"}]},
                    {"name":"Ref /secret","value":"some-model"}
                ]},
                {"id":"mode","name":"Mode","category":"mode","type":"select","currentValue":"auto","options":[{"name":"Plan","value":"plan"},{"name":"Auto","value":"auto"}]},
                {"id":"approval_policy","name":"Approvals","type":"select","options":[{"name":"Always","value":"always"}]}
            ]}),
        );
        assert_eq!(opts.len(), 2);
        assert_eq!(opts[0].options[0].value, "provider/model");
        assert_eq!(opts[0].options.len(), 1);
        assert_eq!(opts[1].options[0].value, "plan");
        assert_eq!(opts[1].options.len(), 1);
        assert!(opts[1].current_value.is_none());
        assert!(!serde_json::to_string(&opts).unwrap().contains("/secret"));
    }
}
