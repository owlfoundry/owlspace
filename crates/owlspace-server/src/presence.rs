//! Human presence is derived from Browser carriers and account preferences.

use std::collections::BTreeSet;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::{authority::WorkspaceScope, jobs::JobRunner};

// Use the same SQL projection for the roster and for before/after transition checks. An elapsed
// authority deadline stops counting when the carrier is marked for kick, not before that write.
macro_rules! visible_sql {
    ($org:literal, $workspace:literal, $account:literal) => {
        concat!(
            "NOT COALESCE((SELECT appear_offline FROM notification_preferences WHERE account_id = ",
            $account,
            "), false) AND EXISTS (SELECT 1 FROM ws_connections c
        WHERE (c.organization_id, c.workspace_id, c.account_id) = (",
            $org,
            ", ",
            $workspace,
            ", ",
            $account,
            ") AND c.kind = 'browser' AND c.state = 'open' AND c.kick_requested_at IS NULL)"
        )
    };
}
pub(crate) use visible_sql;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, sqlx::FromRow)]
pub(crate) struct Key {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    #[sqlx(rename = "account_id")]
    pub account: Uuid,
}

impl Key {
    pub(crate) const fn new(scope: WorkspaceScope, account: Uuid) -> Self {
        Self {
            organization_id: scope.organization_id,
            workspace_id: scope.workspace_id,
            account,
        }
    }
}

/// Lock every affected Workspace in ID order after acquiring the affected accounts.
pub(crate) async fn lock_workspaces(db: &mut PgConnection, keys: &[Key]) -> sqlx::Result<()> {
    let workspaces: Vec<_> = keys.iter().map(|key| key.workspace_id).collect();
    lock_workspace_ids(db, &workspaces).await
}

pub(crate) async fn lock_workspace_ids(
    db: &mut PgConnection,
    workspaces: &[Uuid],
) -> sqlx::Result<()> {
    sqlx::query("SELECT id FROM workspaces WHERE id = ANY($1) ORDER BY id FOR UPDATE")
        .bind(workspaces)
        .fetch_all(db)
        .await?;
    Ok(())
}

pub(crate) async fn account_keys(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
    organization: Option<Uuid>,
    workspace: Option<Uuid>,
    open_only: bool,
) -> sqlx::Result<Vec<Key>> {
    sqlx::query_as("SELECT DISTINCT c.organization_id, c.workspace_id, c.account_id
        FROM ws_connections c JOIN workspaces w ON (w.organization_id, w.id) = (c.organization_id, c.workspace_id)
        WHERE c.account_id = $1 AND c.kind = 'browser' AND c.kick_requested_at IS NULL
          AND ($2::uuid IS NULL OR c.bff_session_id = $2) AND ($3::uuid IS NULL OR c.organization_id = $3)
          AND ($4::uuid IS NULL OR c.workspace_id = $4)
          AND (NOT $5 OR (c.state = 'open' AND w.status IN ('active', 'archived')))")
        .bind(account).bind(session).bind(organization).bind(workspace).bind(open_only).fetch_all(db).await
}

pub(crate) async fn workspace_keys(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> sqlx::Result<Vec<Key>> {
    sqlx::query_as("SELECT DISTINCT organization_id, workspace_id, account_id FROM ws_connections
        WHERE (organization_id, workspace_id) = ($1, $2) AND kind = 'browser' AND kick_requested_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_all(db).await
}

#[derive(Default)]
pub(crate) struct Before {
    keys: Vec<Key>,
    online: BTreeSet<Key>,
}

impl Before {
    pub(crate) async fn capture(db: &mut PgConnection, keys: Vec<Key>) -> sqlx::Result<Self> {
        let online = visible(db, &keys).await?;
        Ok(Self { keys, online })
    }

    pub(crate) async fn changes(self, db: &mut PgConnection) -> sqlx::Result<Changes> {
        let online = visible(db, &self.keys).await?;
        Ok(Changes(
            self.online
                .symmetric_difference(&online)
                .map(|key| (key.workspace_id, key.organization_id))
                .collect(),
        ))
    }
}

async fn visible(db: &mut PgConnection, keys: &[Key]) -> sqlx::Result<BTreeSet<Key>> {
    if keys.is_empty() {
        return Ok(BTreeSet::new());
    }
    let orgs: Vec<_> = keys.iter().map(|key| key.organization_id).collect();
    let workspaces: Vec<_> = keys.iter().map(|key| key.workspace_id).collect();
    let accounts: Vec<_> = keys.iter().map(|key| key.account).collect();
    Ok(sqlx::query_as(concat!(
        "SELECT k.* FROM unnest($1::uuid[],$2::uuid[],$3::uuid[]) AS k(organization_id,workspace_id,account_id) WHERE ",
        visible_sql!("k.organization_id", "k.workspace_id", "k.account_id")
    )).bind(orgs).bind(workspaces).bind(accounts).fetch_all(db).await?.into_iter().collect())
}

/// A Workspace presence invalidation accumulated by an authority mutation.
#[derive(Debug, Default)]
pub struct Changes(BTreeSet<(Uuid, Uuid)>);

impl Changes {
    /// Commit the mutation and queue its invalidations on the Core request.
    /// Outside the Core request, commit the transaction and call [`Self::publish`] directly.
    ///
    /// # Errors
    /// Returns the database error if the commit fails.
    pub async fn commit(self, tx: Transaction<'_, Postgres>) -> sqlx::Result<()> {
        tx.commit().await?;
        if !self.0.is_empty() {
            spawn_after_commit(move |jobs| async move { self.publish(&jobs).await });
        }
        Ok(())
    }

    pub(crate) async fn commit_with_auth(
        self,
        tx: Transaction<'_, Postgres>,
        auth: &crate::auth::AuthService,
    ) -> sqlx::Result<()> {
        if self.0.is_empty() || request_jobs().is_some() {
            return self.commit(tx).await;
        }
        tx.commit().await?;
        // Trusted host commands have no request task to own an asynchronous callback.
        if tokio::time::timeout(
            std::time::Duration::from_secs(2),
            self.publish_with_auth(auth),
        )
        .await
        .is_err()
        {
            tracing::warn!("timed out publishing committed Workspace presence invalidation");
        }
        Ok(())
    }

    pub(crate) fn include(&mut self, scope: WorkspaceScope) {
        self.0.insert((scope.workspace_id, scope.organization_id));
    }

    pub(crate) fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// Publish best-effort invalidations for an already committed mutation.
    pub async fn publish(self, jobs: &JobRunner) {
        self.publish_with_auth(jobs.auth()).await;
    }

    async fn publish_with_auth(self, auth: &crate::auth::AuthService) {
        for (workspace_id, organization_id) in self.0 {
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            if let Err(error) = auth
                .push_workspace_hint(
                    scope,
                    owlspace_types::BrowserWsHint {
                        scope: "workspace".into(),
                        seq: None,
                    },
                )
                .await
            {
                tracing::warn!(%error, "could not publish Workspace presence invalidation");
            }
        }
    }
}

// Callback latency must not hold open the request (in particular WsOpen).
pub(crate) fn spawn_after_commit<F, Fut>(work: F)
where
    F: FnOnce(JobRunner) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    if let Some(jobs) = request_jobs() {
        tokio::spawn(work(jobs));
    }
}

pub(crate) fn request_jobs() -> Option<JobRunner> {
    REQUEST_JOBS.try_with(Clone::clone).ok()
}

tokio::task_local! {
    static REQUEST_JOBS: JobRunner;
}

// Nested authentication can commit a revocation even when the enclosing request fails. Record
// hints only after a successful commit, independently of the final HTTP status.
pub(crate) async fn publish_committed(
    State(jobs): State<JobRunner>,
    request: Request,
    next: Next,
) -> Response {
    with_request_jobs(jobs, next.run(request)).await
}

pub(crate) async fn with_request_jobs<T>(
    jobs: JobRunner,
    work: impl std::future::Future<Output = T>,
) -> T {
    REQUEST_JOBS.scope(jobs, work).await
}
