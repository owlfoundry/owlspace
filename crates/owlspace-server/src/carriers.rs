//! Durable carrier routing and inline revocation state.

use owlspace_types::ws::{CarrierKind, WsCarrier};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::presence;

#[derive(sqlx::FromRow)]
pub(crate) struct CarrierRow {
    pub(crate) organization_id: Uuid,
    pub(crate) workspace_id: Uuid,
    pub(crate) kind: String,
    pub(crate) principal_id: String,
    pub(crate) machine_id: Option<Uuid>,
    pub(crate) account_id: Option<Uuid>,
    pub(crate) bff_session_id: Option<Uuid>,
    pub(crate) credential_version: Option<i64>,
    pub(crate) gateway_url: String,
    pub(crate) connection_epoch: i64,
    pub(crate) state: String,
    pub(crate) pending_expires_at: OffsetDateTime,
    pub(crate) kick_requested_at: Option<OffsetDateTime>,
    pub(crate) kick_lease_until: Option<OffsetDateTime>,
}

impl CarrierRow {
    pub(crate) fn wire(&self) -> WsCarrier {
        WsCarrier {
            kind: if self.kind == "machine" {
                CarrierKind::Machine
            } else {
                CarrierKind::Browser
            },
            workspace_id: self.workspace_id.to_string(),
            principal_id: self.principal_id.clone(),
            machine_id: self.machine_id.map(|id| id.to_string()),
            epoch: self.connection_epoch,
        }
    }
}

pub(crate) async fn kick_browser(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
    organization: Option<Uuid>,
    workspace: Option<Uuid>,
) -> Result<presence::Changes, sqlx::Error> {
    let keys = presence::account_keys(db, account, session, organization, workspace, false).await?;
    presence::lock_workspaces(db, &keys).await?;
    Ok(
        kick_browser_locked(db, account, session, organization, workspace, keys)
            .await?
            .0,
    )
}

pub(crate) async fn kick_browser_locked(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
    organization: Option<Uuid>,
    workspace: Option<Uuid>,
    keys: Vec<presence::Key>,
) -> Result<(presence::Changes, u64), sqlx::Error> {
    let before = presence::Before::capture(db, keys).await?;
    let kicked = sqlx::query("UPDATE ws_connections SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
        WHERE kind = 'browser' AND kick_requested_at IS NULL AND account_id = $1
        AND ($2::uuid IS NULL OR bff_session_id = $2) AND ($3::uuid IS NULL OR organization_id = $3)
        AND ($4::uuid IS NULL OR workspace_id = $4)")
        .bind(account).bind(session).bind(organization).bind(workspace).execute(&mut *db).await?;
    Ok((before.changes(db).await?, kicked.rows_affected()))
}

pub(crate) async fn kick_machine(
    db: &mut PgConnection,
    organization: Uuid,
    machine: Uuid,
    workspace: Option<Uuid>,
    older_than: Option<i64>,
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query("UPDATE ws_connections SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
        WHERE kind = 'machine' AND kick_requested_at IS NULL AND (organization_id, machine_id) = ($1, $2)
        AND ($3::uuid IS NULL OR workspace_id = $3) AND ($4::bigint IS NULL OR connection_epoch < $4)")
        .bind(organization).bind(machine).bind(workspace).bind(older_than).execute(db).await?.rows_affected())
}

pub(crate) async fn kick_owned_machines(
    db: &mut PgConnection,
    account: Uuid,
    organization: Option<Uuid>,
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query("UPDATE ws_connections c SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
        FROM machines m WHERE (c.organization_id, c.machine_id) = (m.organization_id, m.id)
        AND c.kind = 'machine' AND c.kick_requested_at IS NULL AND m.owner_account_id = $1
        AND ($2::uuid IS NULL OR c.organization_id = $2)")
        .bind(account).bind(organization).execute(db).await?.rows_affected())
}
