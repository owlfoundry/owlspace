use owlspace_types::fleet::{
    MachineKind, ReportRuntimeOptionCatalog, RuntimeCatalogHarness, RuntimeConfigOption,
    RuntimeOptionCatalog, RuntimeOptionCatalogRequest, valid_runtime_option_catalog,
};
use sqlx::{PgConnection, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, MachineKindExt, bump_bindings, denied, load_machine};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession},
    authority::WorkspaceScope,
};

impl AuthService {
    pub(super) async fn runtime_option_catalog(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        harness: RuntimeCatalogHarness,
    ) -> Result<RuntimeOptionCatalog> {
        let mut tx = self.begin_read().await?;
        let actor = self.fleet_read(&mut tx, session, scope, machine.id).await?;
        let row = load_machine(&mut tx, machine, false).await?;
        if row.kind != MachineKind::LocalDaemon.as_str() || row.owner_account_id != actor.account_id
        {
            return Err(denied());
        }
        let catalog = read_catalog(&mut tx, machine, harness, row.credential_version).await?;
        tx.commit().await?;
        Ok(catalog)
    }

    pub(super) async fn refresh_runtime_option_catalog(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
        harness: RuntimeCatalogHarness,
    ) -> Result<(RuntimeOptionCatalog, Option<OffsetDateTime>)> {
        let mut tx = self.begin().await?;
        let (caller, actor) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let machine = self
            .lock_settings_machine(&mut tx, scope, id, caller, actor.organization_role)
            .await?;
        let row = load_machine(&mut tx, machine, false).await?;
        if row.kind != MachineKind::LocalDaemon.as_str()
            || row.owner_account_id != caller.account_id
            || !row.credential_active
        {
            return Err(denied());
        }
        let catalog = read_catalog(&mut tx, machine, harness, row.credential_version).await?;
        if catalog != RuntimeOptionCatalog::NotRequested {
            return Ok((catalog, None));
        }
        if pending_catalog(&mut tx, machine, row.credential_version)
            .await?
            .is_some()
        {
            return Ok((RuntimeOptionCatalog::Busy, None));
        }
        sqlx::query(
            "INSERT INTO machine_runtime_option_catalogs
            (organization_id, machine_id, harness, credential_version, request_id, expires_at)
            VALUES ($1,$2,$3,$4,$5,clock_timestamp() + interval '30 seconds')
            ON CONFLICT (organization_id, machine_id, harness) DO UPDATE SET
                credential_version=EXCLUDED.credential_version, request_id=EXCLUDED.request_id,
                expires_at=EXCLUDED.expires_at, options=NULL, settled=false",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(harness.as_str())
        .bind(row.credential_version)
        .bind(Uuid::new_v4())
        .execute(&mut *tx)
        .await?;
        let wake = bump_bindings(&mut tx, machine).await?;
        tx.commit().await?;
        Ok((RuntimeOptionCatalog::Pending, Some(wake)))
    }

    pub(super) async fn report_runtime_option_catalog(
        &self,
        bearer: &str,
        input: ReportRuntimeOptionCatalog,
    ) -> Result<()> {
        if input
            .options
            .as_deref()
            .is_some_and(|options| !valid_runtime_option_catalog(options))
        {
            return Err(AuthError::Invalid);
        }
        let options = input.options.filter(|options| !options.is_empty());
        let mut tx = self.begin().await?;
        let machine = self.fence_machine_credential(&mut tx, bearer).await?;
        let updated = sqlx::query("UPDATE machine_runtime_option_catalogs c SET options=$4, settled=true,
                expires_at=clock_timestamp() + CASE WHEN $4::jsonb IS NULL THEN interval '1 minute' ELSE interval '10 minutes' END
            FROM machines m WHERE (m.organization_id,m.id,m.credential_version)=(c.organization_id,c.machine_id,c.credential_version)
                AND (c.organization_id,c.machine_id,c.request_id)=($1,$2,$3) AND NOT c.settled AND c.expires_at > clock_timestamp()")
            .bind(machine.organization_id).bind(machine.id).bind(input.request_id).bind(options.map(Json))
            .execute(&mut *tx).await?;
        if updated.rows_affected() == 0 {
            return Err(AuthError::Conflict);
        }
        tx.commit().await?;
        Ok(())
    }
}

pub(super) async fn pending_catalog(
    db: &mut PgConnection,
    machine: Machine,
    version: i64,
) -> Result<Option<RuntimeOptionCatalogRequest>> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT request_id,harness FROM machine_runtime_option_catalogs
        WHERE (organization_id,machine_id,credential_version)=($1,$2,$3)
          AND NOT settled AND expires_at > clock_timestamp()",
    )
    .bind(machine.organization_id)
    .bind(machine.id)
    .bind(version)
    .fetch_optional(db)
    .await?;
    row.map(|(request_id, harness)| {
        Ok(RuntimeOptionCatalogRequest {
            request_id,
            harness: RuntimeCatalogHarness::from_id(&harness).ok_or(AuthError::Internal)?,
        })
    })
    .transpose()
}

async fn read_catalog(
    db: &mut PgConnection,
    machine: Machine,
    harness: RuntimeCatalogHarness,
    version: i64,
) -> Result<RuntimeOptionCatalog> {
    type CacheRow = (bool, bool, Option<Json<Vec<RuntimeConfigOption>>>);
    let row: Option<CacheRow> = sqlx::query_as("SELECT settled,expires_at > clock_timestamp(),options
        FROM machine_runtime_option_catalogs WHERE (organization_id,machine_id,harness,credential_version)=($1,$2,$3,$4)
          AND (expires_at > clock_timestamp() OR (NOT settled AND expires_at + interval '1 minute' > clock_timestamp()))")
        .bind(machine.organization_id).bind(machine.id).bind(harness.as_str()).bind(version).fetch_optional(db).await?;
    Ok(match row {
        None => RuntimeOptionCatalog::NotRequested,
        Some((false, true, _)) => RuntimeOptionCatalog::Pending,
        Some((true, true, Some(Json(options)))) => RuntimeOptionCatalog::Ready { options },
        Some(_) => RuntimeOptionCatalog::Unavailable,
    })
}
