use std::net::Ipv4Addr;

use owlspace_types::{
    dispatch::{DeliveryFailureReason, DeliveryLease, DeliveryOutcome},
    fleet::{AgentRuntimeConfig, MachineBinding, MachineBindingAgent, MachineBindingSnapshot},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::TcpListener,
};

use crate::{
    daemon::runtime::{
        self,
        qualification::{Inventory, InventoryState},
    },
    state::{
        AgentConfigs, PendingOutcome, Secret, StateHome,
        integrations::{IntegrationExec, IntegrationSelection},
    },
};

use super::*;

fn local_exec() -> IntegrationSelection {
    IntegrationSelection {
        harness: "exec".into(),
        channel: "exec".into(),
        exec: Some(IntegrationExec {
            executable: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                r#"IFS= read -r turn
printf '%s\n' "$turn" > launched.json
printf '%s\n' '{"type":"running"}' '{"type":"result","outcome":"succeeded"}'"#
                    .into(),
            ],
        }),
    }
}

async fn respond(core: &TcpListener, delivery: Uuid, endpoint: &str, response: &Value) -> Value {
    let (stream, _) = core.accept().await.unwrap();
    let mut stream = BufReader::new(stream);
    let mut request = String::new();
    stream.read_line(&mut request).await.unwrap();
    assert!(
        request.contains(&format!("/deliveries/{delivery}/{endpoint} ")),
        "{request}"
    );
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(stream.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut request_body = vec![0; length];
    stream.read_exact(&mut request_body).await.unwrap();
    let body = response.to_string();
    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    if request_body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&request_body).unwrap()
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the on-disk receipt and Core fixture local to the recovery flow"
)]
async fn cold_inventory_defers_native_receipt_but_replays_saved_terminal_report() {
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().canonicalize().unwrap();
    let home = StateHome::open(cwd.join("state")).unwrap();
    let core = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let alias = "fixture".parse().unwrap();
    let [
        org,
        workspace_id,
        agent,
        delivery_id,
        card_id,
        board_id,
        replay_delivery,
    ] = std::array::from_fn(|_| Uuid::new_v4());
    let profile = home
        .create_trial_profile(
            &alias,
            &format!("http://{}", core.local_addr().unwrap()),
            org,
            workspace_id,
            agent,
            Secret::new("fixture-only".into()),
        )
        .unwrap();
    let operation_id = Uuid::new_v4();
    let claim_generation = Uuid::new_v4();
    let state = home.profile(&alias).unwrap();
    state
        .sync_agents(&MachineBindingSnapshot {
            runtime_option_catalog_request: None,
            organization_id: org,
            machine_id: profile.machine_id,
            binding_version: 1,
            bindings: vec![MachineBinding {
                workspace_id,
                workspace_name: "test".into(),
                default_agent_id: Some(agent),
                default_project_id: None,
                projects: Vec::new(),
                agents: vec![MachineBindingAgent {
                    auto_connect_request_id: None,
                    auto_connect_expires_at: None,
                    auto_connect_harness: None,
                    agent_id: agent,
                    name: "Test Agent".into(),
                    desired_runtime_account: None,
                    runtime_account_policy_revision: None,
                    runtime_account_generation: 0,
                    runtime_account_eligible: true,
                    desired_workspace_directory_mode: None,
                    desired_acp_config_options: None,
                    desired_runtime_config: None,
                }],
            }],
        })
        .unwrap();
    let selection = local_exec();
    state
        .integration(&alias, profile.installation_id, workspace_id, agent)
        .install(Some(&selection))
        .unwrap();
    let key = AttemptKey {
        workspace_id,
        delivery_id,
        attempt_generation: 1,
    };
    let replay = AttemptKey {
        delivery_id: replay_delivery,
        ..key
    };
    let valid_until = OffsetDateTime::now_utc() + ::time::Duration::minutes(5);
    let plan = AttemptPlan {
        offer: WakeupOffer {
            wire_version: owlspace_types::ws::WAKEUP_WIRE_VERSION,
            delivery_id,
            attempt_generation: 1,
            workspace_id,
            machine_id: profile.machine_id,
            target_agent_id: agent,
            purpose: DeliveryPurpose::Work,
            claim_by: valid_until,
            card_id: Some(card_id),
            board_id: Some(board_id),
            channel_id: None,
            thread_epoch: None,
            require_project_root: None,
            automation_run_id: None,
            route: WakeupRoute::Greenfield,
        },
        pin: crate::state::RoutePin {
            mode: owlspace_types::fleet::WorkspaceDirectoryMode::Direct,
            cwd: cwd.clone(),
            project: None,
        },
        applied_binding_version: 1,
        account: crate::state::AccountSelection::default(),
        adapter: selection.harness.clone(),
        channel: selection.channel.clone(),
        runtime_identity: runtime::resolve(&selection, &AgentRuntimeConfig::default(), None)
            .unwrap()
            .probe()
            .unwrap(),
    };
    let receipt = |plan| {
        let mut attempt = Attempt::receipt(agent, valid_until.to_string());
        attempt.plan = Some(plan);
        attempt
    };
    state
        .update_ledger(|ledger| {
            let mut replay_plan = plan.clone();
            replay_plan.offer.delivery_id = replay_delivery;
            ledger.record_receipt(key, receipt(plan))?;
            ledger.record_receipt(replay, receipt(replay_plan))?;
            let fence = owlspace_types::dispatch::DeliveryClaimFence {
                attempt_generation: 1,
                claim_generation,
                carrier_epoch: 1,
            };
            ledger.record_claim(
                replay,
                owlspace_types::dispatch::DeliveryClaimFence { ..fence },
                Some(Uuid::new_v4()),
            )?;
            ledger.queue_outcome(
                replay,
                &fence,
                PendingOutcome {
                    operation_id,
                    outcome: DeliveryOutcome::Failed,
                    failure_reason: Some(DeliveryFailureReason::AcpNativeAgentRequired),
                },
            )
        })
        .unwrap();
    let (publish, settings) = watch::channel(Settings {
        overrides: AgentConfigs::default(),
        inventory: InventoryState::Unprobed,
        directories: crate::daemon::projects::DirectoryInventory::default(),
    });
    let (_applied, applied) = watch::channel(Applied {
        version: Some(1),
        ..Applied::default()
    });
    let (_epoch, epoch) = watch::channel(Some(1));
    let (_epochs, epochs) = watch::channel([(workspace_id, epoch)].into());
    let (_stop, stop) = watch::channel(false);
    let mut engine = Engine::new(Arc::new(Context {
        profile,
        state: home.profile(&alias).unwrap(),
        serial: Arc::default(),
        alias,
        settings,
        applied,
        refresh: watch::channel(Refresh::default()).0,
        epochs,
        draining: Arc::default(),
        stop,
        observed_usage: crate::daemon::runtime::accounts::observed::Observed::default(),
        session_options: crate::daemon::runtime::options::Observed::default(),
    }));
    let replies = tokio::spawn(async move {
        let done = json!({"outcome":"succeeded"});
        let replay = respond(
            &core,
            replay_delivery,
            "complete",
            &json!({"outcome":"failed"}),
        )
        .await;
        assert_eq!(
            replay,
            json!({
                "attempt_generation": 1,
                "carrier_epoch": 1,
                "claim_generation": claim_generation,
                "terminal_operation_id": operation_id,
                "outcome": "failed",
                "failure_reason": "acp_native_agent_required"
            })
        );
        respond(
            &core,
            delivery_id,
            "reconcile",
            &json!({"status":"claimable"}),
        )
        .await;
        let mut claim = serde_json::to_value(DeliveryLease {
            runtime_account: None,
            claim_generation: Uuid::new_v4(),
            lease_until: valid_until,
            run_fence: Some(Uuid::new_v4()),
        })
        .unwrap();
        claim["status"] = json!("held");
        claim["input"] = json!({"kind":"card", "card_id":card_id, "board_id":board_id, "category":"active", "revision":7, "title":"Recovered work", "description_preview":"", "source":{}, "priority":"none", "labels":[], "prerequisites":[]});
        respond(&core, delivery_id, "claim", &claim).await;
        respond(&core, delivery_id, "report", &json!(null)).await;
        respond(&core, delivery_id, "complete", &done).await;
    });

    // A delayed first probe is still in flight. Recover only the persisted outcome.
    time::timeout(Duration::from_secs(5), async {
        engine.recover();
        assert_eq!(engine.jobs.len(), 1);
        assert!(!engine.active.contains_key(&delivery_id));
        engine.jobs.join_next().await.unwrap().unwrap();
        let ledger = state.ledger().unwrap();
        assert!(ledger.attempt(replay).unwrap().is_settled());
        assert_eq!(
            ledger.attempt(key).unwrap().evidence,
            Evidence::ReceiptPersisted
        );
        assert!(!ledger.attempt(key).unwrap().is_settled());
        assert!(!cwd.join("launched.json").exists());

        publish.send_modify(|settings| {
            settings.inventory = InventoryState::Probed(Inventory::default());
        });
        engine.recover();
        engine.jobs.join_next().await.unwrap().unwrap();
        replies.await.unwrap();
    })
    .await
    .unwrap();
    let actual: Value =
        serde_json::from_slice(&std::fs::read(cwd.join("launched.json")).unwrap()).unwrap();
    assert_eq!(actual["delivery_id"], json!(delivery_id));
    assert!(state.ledger().unwrap().attempt(key).unwrap().is_settled());
}
