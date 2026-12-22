use axum::{
    Router,
    extract::{FromRef, Path, State},
    routing::post,
};
use owlspace_server::{
    auth::{AuthError, AuthService, BrowserMutation},
    authority::WorkspaceDeleted,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use super::*;

#[derive(Clone)]
struct FenceProbe {
    auth: AuthService,
    pool: PgPool,
}

impl FromRef<FenceProbe> for AuthService {
    fn from_ref(probe: &FenceProbe) -> Self {
        probe.auth.clone()
    }
}

async fn check_fence(
    State(probe): State<FenceProbe>,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
    BrowserMutation(session): BrowserMutation,
) -> Result<StatusCode, AuthError> {
    let session = probe.auth.verify_provider_session(session).await?;
    let mut tx = probe.auth.begin().await?;
    let actor = probe
        .auth
        .fence_workspace_write(
            &mut tx,
            &session,
            WorkspaceScope {
                organization_id: org,
                workspace_id: workspace,
            },
        )
        .await?;
    for (sql, id) in [
        (
            "SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE NOWAIT",
            actor.account_id,
        ),
        (
            "SELECT id FROM organizations WHERE id=$1 FOR SHARE NOWAIT",
            org,
        ),
        (
            "SELECT id FROM workspaces WHERE id=$1 FOR UPDATE NOWAIT",
            workspace,
        ),
    ] {
        let err = sqlx::query(sql)
            .bind(id)
            .execute(&probe.pool)
            .await
            .unwrap_err();
        assert_eq!(
            err.as_database_error().unwrap().code().as_deref(),
            Some("55P03")
        );
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

fn config(url: String) -> ServerConfig {
    ServerConfig {
        database_url: Some(browser::secret(url)),
        bootstrap_admin_email: Some("extensions@example.test".into()),
        bootstrap_admin_password: Some(browser::secret(browser::PASSWORD)),
        ..ServerConfig::default()
    }
}

#[tokio::test]
async fn bff_workspace_write_fences_account_org_exclusively_and_workspace_and_denies_suspension() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let probe_pool = pool.clone();
    let app = ServerBuilder::single_organization(config(url))
        .with_quota_policy(TestLimits(FileLimits::default()))
        .with_extension_routes(move |extension| {
            Router::new()
                .route("/test/fence/{org}/{workspace}", post(check_fence))
                .with_state(FenceProbe {
                    auth: extension.auth,
                    pool: probe_pool,
                })
        })
        .build()
        .await
        .unwrap();
    let (owner, _) = browser::login(&app, "extensions@example.test", browser::PASSWORD).await;
    let (org, workspace): (Uuid, Uuid) =
        sqlx::query_as("SELECT id,default_workspace_id FROM organizations WHERE kind='fixed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let path = format!("/test/fence/{org}/{workspace}");
    browser::expect(
        browser::call(&app, Method::POST, &path, Value::Null, Some(&owner)).await,
        StatusCode::NO_CONTENT,
    )
    .await;
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(org)
        .execute(&pool)
        .await
        .unwrap();
    let denied = browser::expect(
        browser::call(&app, Method::POST, &path, Value::Null, Some(&owner)).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert_eq!(denied["code"], "organization_suspended");
}

#[derive(Default)]
struct DeleteProbe {
    calls: AtomicUsize,
    fail: AtomicBool,
}

#[derive(Clone)]
struct DeleteHook(Arc<DeleteProbe>);

impl WorkspaceDeleted for DeleteHook {
    fn deleted<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            self.0.calls.fetch_add(1, Ordering::Relaxed);
            let status: String = sqlx::query_scalar(
                "SELECT status FROM workspaces WHERE (organization_id,id)=($1,$2)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(&mut *db)
            .await?;
            assert_eq!(status, "deleted");
            sqlx::query("INSERT INTO extension_deleted (workspace_id) VALUES ($1)")
                .bind(scope.workspace_id)
                .execute(db)
                .await?;
            if self.0.fail.load(Ordering::Relaxed) {
                return Err(AuthorityError::Invalid(
                    "delete hook rejected the transaction",
                ));
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn workspace_deleted_hook_runs_once_after_retirement_and_rolls_back_with_delete() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    sqlx::query("CREATE TABLE extension_deleted (workspace_id uuid PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    let probe = Arc::new(DeleteProbe::default());
    let app = ServerBuilder::single_organization(config(url))
        .with_workspace_deleted(DeleteHook(probe.clone()))
        .build()
        .await
        .unwrap();
    let (owner, _) = browser::login(&app, "extensions@example.test", browser::PASSWORD).await;
    let org: Uuid = sqlx::query_scalar("SELECT id FROM organizations WHERE kind='fixed'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let root = format!("{}/organizations/{org}/workspaces", browser::BROWSER);
    let created = browser::expect(
        browser::call(
            &app,
            Method::POST,
            &root,
            json!({"name":"Extension lifecycle"}),
            Some(&owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let workspace: Uuid = serde_json::from_value(created["workspace_id"].clone()).unwrap();
    let path = format!("{root}/{workspace}");
    for action in ["archive", "reopen"] {
        browser::expect(
            browser::call(
                &app,
                Method::POST,
                &format!("{path}/{action}"),
                Value::Null,
                Some(&owner),
            )
            .await,
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    assert_eq!(probe.calls.load(Ordering::Relaxed), 0);
    let state = || async {
        sqlx::query_as::<_, (String, bool)>("SELECT w.status, EXISTS(SELECT 1 FROM extension_deleted e WHERE e.workspace_id=w.id) FROM workspaces w WHERE w.id=$1")
            .bind(workspace).fetch_one(&pool).await.unwrap()
    };
    probe.fail.store(true, Ordering::Relaxed);
    browser::expect(
        browser::call(&app, Method::DELETE, &path, Value::Null, Some(&owner)).await,
        StatusCode::BAD_REQUEST,
    )
    .await;
    assert_eq!(probe.calls.load(Ordering::Relaxed), 1);
    assert_eq!(state().await, ("active".into(), false));
    probe.fail.store(false, Ordering::Relaxed);
    for _ in 0..2 {
        browser::expect(
            browser::call(&app, Method::DELETE, &path, Value::Null, Some(&owner)).await,
            StatusCode::NO_CONTENT,
        )
        .await;
    }
    assert_eq!(probe.calls.load(Ordering::Relaxed), 2);
    assert_eq!(state().await, ("deleted".into(), true));
}
