use std::sync::{Arc, Mutex};

use owlspace_server::{
    McpExtensionContext, McpExtensionOutcome, McpExtensionProvider, McpExtensionRechecker,
    McpExtensionTool, McpStaticSkill,
    auth::AuthError,
    authority::{Authority, AuthorityError, WorkspaceAction},
};
use rmcp::model::{CallToolResult, ErrorData, Tool};

use super::*;

#[derive(Default)]
struct RecheckerProbe {
    proof: Arc<Mutex<Option<McpExtensionRechecker>>>,
}

impl McpExtensionProvider for RecheckerProbe {
    fn tools(&self) -> Vec<McpExtensionTool> {
        [
            ("read", true, WorkspaceAction::Read),
            ("write", false, WorkspaceAction::Write),
        ]
        .into_iter()
        .map(|(name, read_only, action)| McpExtensionTool {
            group: "probe",
            definition: Tool::new(
                name,
                "Check the extension authority fence.",
                json!({"type":"object"}).as_object().unwrap().clone(),
            ),
            read_only,
            action,
        })
        .collect()
    }

    fn skills(&self) -> Vec<McpStaticSkill> {
        Vec::new()
    }

    fn is_visible<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<bool, ErrorData>> {
        assert!(context.rechecker().is_none());
        Box::pin(std::future::ready(Ok(true)))
    }

    fn call_tool<'a>(
        &'a self,
        context: McpExtensionContext<'a>,
        request: CallToolRequestParams,
    ) -> futures_util::future::BoxFuture<'a, Result<McpExtensionOutcome, ErrorData>> {
        let proof = context.rechecker();
        if request.name == "probe.read" {
            assert!(proof.is_none());
            return Box::pin(std::future::ready(Ok(McpExtensionOutcome::Complete(
                CallToolResult::success(vec![]),
            ))));
        }
        assert_eq!(request.name, "probe.write");
        let proof = proof.expect("mutating calls expose an owned proof");
        let slot = self.proof.clone();
        Box::pin(std::future::ready(Ok(McpExtensionOutcome::AfterCommit(
            Box::pin(async move {
                *slot.lock().unwrap() = Some(proof);
                Ok(CallToolResult::success(vec![]))
            }),
        ))))
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one credential across discovery, commit, drift, and revocation"
)]
async fn mcp_extension_rechecker_rejects_actor_drift_and_revocation_after_commit() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/app", config(&url)).await;
    let (_, credential, machine, agent) = credentials(&f).await;
    let probe = RecheckerProbe::default();
    let slot = probe.proof.clone();
    let built = ServerBuilder::single_organization(config(&url))
        .with_mcp_extension_provider(probe)
        .build_server()
        .await
        .unwrap();
    let mcp = built.mcp.unwrap();
    let discovery = mcp
        .call_tool(
            &credential,
            CallToolRequestParams::new("discover_tools").with_arguments(
                json!({"group":"probe","detail":"full"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .result
        .unwrap();
    assert!(
        serde_json::to_string(&discovery)
            .unwrap()
            .contains("probe.write")
    );
    let args = json!({"workspace_id":f.scope.workspace_id});
    mcp.call_tool(
        &credential,
        tool_args(("call_read_tool", "probe.read"), &args),
    )
    .await
    .result
    .unwrap();
    mcp.call_tool(
        &credential,
        tool_args(("call_write_tool", "probe.write"), &args),
    )
    .await
    .result
    .unwrap();
    let proof = slot.lock().unwrap().take().unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    proof.recheck(&f.auth, &mut tx).await.unwrap();
    tx.rollback().await.unwrap();

    let other_machine = Uuid::new_v4();
    let org = f.scope.organization_id;
    let workspace = f.scope.workspace_id;
    let mut tx = f.pool.begin().await.unwrap();
    let other = Authority::register_account(&mut tx, Some("mcp-other@example.test"), "Other owner")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,'admin')",
    )
    .bind(org)
    .bind(other)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'local_daemon','Other Machine')")
        .bind(org).bind(other_machine).bind(other).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)")
        .bind(org).bind(workspace).bind(other_machine).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE agents SET owner_account_id=$2,machine_id=$3 WHERE id=$1")
        .bind(agent)
        .bind(other)
        .bind(other_machine)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    // The credential still authorizes the same tool; only the captured actor is stale.
    mcp.call_tool(
        &credential,
        tool_args(("call_write_tool", "probe.write"), &args),
    )
    .await
    .result
    .unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    assert!(matches!(
        proof.recheck(&f.auth, &mut tx).await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE agents SET owner_account_id=$2,machine_id=$3 WHERE id=$1")
        .bind(agent)
        .bind(f.actor.account_id)
        .bind(machine)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE agent_credentials SET revoked_at=clock_timestamp() WHERE agent_id=$1")
        .bind(agent)
        .execute(&f.pool)
        .await
        .unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    assert!(matches!(
        proof.recheck(&f.auth, &mut tx).await,
        Err(AuthError::Unauthorized)
    ));
    tx.rollback().await.unwrap();
}
