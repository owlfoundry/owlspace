use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use owlspace_types::ws::{
    CarrierKind, MachineWsFrame, WakeupRefusalReason, WsAuthRequest, WsCarrier, WsEvent,
    WsEventRequest,
};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AuthError, AuthService, Result, extract::ApiJson};
use crate::{
    authority::{
        AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
    },
    carriers::{CarrierRow, kick_machine},
    config::SecretValue,
    dispatch::{AttemptFence, AttentionBlocker, CarrierFence, DeliveryError, Refusal},
    jobs::{JobRunner, private_routes},
    presence, record_next_wake_at,
};

#[derive(Clone)]
struct CoreWs {
    auth: AuthService,
    gateway_url: Option<String>,
    jobs: JobRunner,
}

pub(crate) fn routes(
    auth: AuthService,
    secret: &SecretValue,
    gateway_url: Option<String>,
    jobs: JobRunner,
) -> Router {
    private_routes(
        Router::new()
            .route("/internal/ws/auth", post(reserve))
            .route("/internal/ws/event", post(event))
            .with_state(CoreWs {
                auth,
                gateway_url,
                jobs,
            }),
        secret,
    )
}

fn id(value: &str) -> Result<Uuid> {
    Uuid::parse_str(value).map_err(|_| AuthError::Invalid)
}

async fn reserve(
    State(ws): State<CoreWs>,
    headers: HeaderMap,
    Json(input): Json<WsAuthRequest>,
) -> Result<Response> {
    if ws.gateway_url.is_none() {
        return Ok(StatusCode::SERVICE_UNAVAILABLE.into_response());
    }
    let (carrier, deadline) = match input {
        WsAuthRequest::Browser { workspace_id } => ws.browser(&headers, id(&workspace_id)?).await?,
        WsAuthRequest::Machine {
            workspace_id,
            generation,
            token,
        } => {
            let generation = id(&generation)?;
            if generation.is_nil() {
                return Err(AuthError::Invalid);
            }
            ws.machine(id(&workspace_id)?, generation, &token).await?
        }
    };
    let mut response = Json(carrier).into_response();
    record_next_wake_at(&mut response, deadline);
    Ok(response)
}

impl CoreWs {
    async fn browser(
        &self,
        headers: &HeaderMap,
        workspace: Uuid,
    ) -> Result<(WsCarrier, OffsetDateTime)> {
        let mut origins = headers.get_all(header::ORIGIN).iter();
        if origins
            .next()
            .is_none_or(|origin| origin.as_bytes() != self.auth.origin.as_bytes())
            || origins.next().is_some()
        {
            return Err(AuthError::BrowserProof);
        }
        let session = self.auth.authenticate(headers).await?;
        let account = session.account_id();
        let mut tx = self.auth.begin().await?;
        self.auth.fence_session(&mut tx, &session).await?;
        let organization_id = sqlx::query_scalar(
            "SELECT w.organization_id FROM workspaces w
            JOIN organization_members om ON om.organization_id = w.organization_id
            WHERE w.id = $1 AND om.account_id = $2 AND om.active",
        )
        .bind(workspace)
        .bind(account)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthorityError::Denied)?;
        let scope = WorkspaceScope {
            organization_id,
            workspace_id: workspace,
        };
        lock_workspace(&mut tx, scope).await?;
        let (recipient, expires_at) = self
            .browser_authority(&mut tx, scope, account, session.id)
            .await?;
        let (epoch, deadline) = sqlx::query_as("INSERT INTO ws_connections
            (organization_id, workspace_id, kind, principal_id, account_id, bff_session_id, gateway_url, authority_expires_at)
            VALUES ($1, $2, 'browser', $3, $4, $5, $6, $7)
            RETURNING connection_epoch, LEAST(pending_expires_at, authority_expires_at)")
            .bind(scope.organization_id).bind(workspace).bind(&recipient).bind(account).bind(session.id)
            .bind(&self.gateway_url).bind(expires_at).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok((
            WsCarrier {
                kind: CarrierKind::Browser,
                workspace_id: workspace.to_string(),
                principal_id: recipient,
                machine_id: None,
                epoch,
            },
            deadline,
        ))
    }

    async fn browser_authority(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        account: Uuid,
        session: Uuid,
    ) -> Result<(String, OffsetDateTime)> {
        let expires_at = self
            .auth
            .check_carrier_session(tx, session, account)
            .await?;
        self.auth
            .authority
            .authorizer()
            .workspace(
                tx,
                HumanCaller {
                    account_id: account,
                },
                scope,
                WorkspaceAction::Read,
            )
            .await?;
        Ok((browser_recipient(tx, scope, account).await?, expires_at))
    }

    async fn machine(
        &self,
        workspace: Uuid,
        generation: Uuid,
        token: &str,
    ) -> Result<(WsCarrier, OffsetDateTime)> {
        let mut tx = self.auth.begin().await?;
        let (organization, machine, version) = self
            .auth
            .machine_ws_admit(&mut tx, workspace, token)
            .await?;
        let id = machine.to_string();
        let (epoch, deadline) = sqlx::query_as("INSERT INTO ws_connections
            (organization_id, workspace_id, kind, principal_id, machine_id, credential_version, gateway_url, daemon_generation)
            VALUES ($1, $2, 'machine', $3, $4, $5, $6, $7) RETURNING connection_epoch, pending_expires_at")
            .bind(organization).bind(workspace).bind(&id).bind(machine).bind(version)
            .bind(&self.gateway_url).bind(generation).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok((
            WsCarrier {
                kind: CarrierKind::Machine,
                workspace_id: workspace.to_string(),
                principal_id: id.clone(),
                machine_id: Some(id),
                epoch,
            },
            deadline,
        ))
    }

    async fn accept(&self, input: WsEventRequest) -> Result<(StatusCode, Option<OffsetDateTime>)> {
        let workspace = id(&input.carrier.workspace_id)?;
        let mut tx = self.auth.begin().await?;
        let Some(row) = self
            .lookup(&mut tx, workspace, input.carrier.epoch, false)
            .await?
            .filter(|r| r.wire() == input.carrier)
        else {
            return Ok((
                if input.event == WsEvent::WsClosed {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::GONE
                },
                None,
            ));
        };
        let scope = WorkspaceScope {
            organization_id: row.organization_id,
            workspace_id: workspace,
        };
        let key = row
            .account_id
            .map(|account| presence::Key::new(scope, account));
        if input.event == WsEvent::WsClosed {
            Self::close(tx, scope, row.connection_epoch, key).await?;
            return Ok((StatusCode::NO_CONTENT, None));
        }
        self.recheck(&mut tx, scope, &row).await?;
        let Some(row) = self
            .lookup(&mut tx, workspace, row.connection_epoch, true)
            .await?
            .filter(|r| r.kick_requested_at.is_none())
        else {
            return Ok((StatusCode::GONE, None));
        };
        let mut wake = None;
        let mut before = presence::Before::default();
        match input.event {
            WsEvent::WsOpen if row.state == "open" => (),
            WsEvent::WsOpen => {
                let now = OffsetDateTime::now_utc();
                if row.pending_expires_at <= now {
                    return Ok((StatusCode::GONE, None));
                }
                if let Some(machine) = row.machine_id {
                    let newer: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ws_connections
                        WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)
                        AND state = 'open' AND kick_requested_at IS NULL AND connection_epoch > $4)")
                        .bind(scope.organization_id).bind(workspace).bind(machine).bind(row.connection_epoch).fetch_one(&mut *tx).await?;
                    if newer {
                        return Ok((StatusCode::GONE, None));
                    }
                    let kicked = kick_machine(
                        &mut tx,
                        scope.organization_id,
                        machine,
                        Some(workspace),
                        Some(row.connection_epoch),
                    )
                    .await?;
                    let changed = sqlx::query("UPDATE machines SET binding_retry_at = statement_timestamp(), binding_lease_until = NULL, binding_retry_count = 0
                        WHERE (organization_id, id) = ($1, $2) AND binding_version > acked_binding_version")
                        .bind(scope.organization_id).bind(machine).execute(&mut *tx).await?.rows_affected();
                    let due = crate::dispatch::wake_carrier(&mut tx, scope, machine).await?;
                    if kicked != 0 || changed != 0 || due {
                        wake = Some(now);
                    }
                }
                if let Some(key) = key {
                    before = presence::Before::capture(&mut tx, vec![key]).await?;
                }
                sqlx::query("UPDATE ws_connections SET state = 'open' WHERE (organization_id, workspace_id, connection_epoch) = ($1, $2, $3)")
                    .bind(scope.organization_id).bind(workspace).bind(row.connection_epoch).execute(&mut *tx).await?;
            }
            WsEvent::MachineFrame { frame } => {
                let Some(machine) = row.machine_id.filter(|_| row.state == "open") else {
                    return Ok((StatusCode::FORBIDDEN, None));
                };
                if let MachineWsFrame::BindingAck { binding_version } = frame {
                    if !binding_ack(&mut tx, scope, machine, binding_version).await? {
                        return Ok((StatusCode::FORBIDDEN, None));
                    }
                } else {
                    // The delivery transaction rechecks the current carrier under its own locks.
                    // Release the admission transaction before entering that lock order.
                    tx.commit().await?;
                    let status = self
                        .delivery_event(scope, machine, row.connection_epoch, frame)
                        .await?;
                    return Ok((status, None));
                }
            }
            WsEvent::WsClosed => unreachable!("handled before checking live authority"),
        }
        before.changes(&mut tx).await?.commit(tx).await?;
        Ok((StatusCode::NO_CONTENT, wake))
    }

    async fn close(
        mut tx: Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        epoch: i64,
        key: Option<presence::Key>,
    ) -> Result<()> {
        let before = if let Some(key) = key {
            lock_accounts(&mut tx, &[key.account]).await?;
            lock_workspace(&mut tx, scope).await?;
            presence::Before::capture(&mut tx, vec![key]).await?
        } else {
            presence::Before::default()
        };
        sqlx::query("DELETE FROM ws_connections WHERE (organization_id, workspace_id, connection_epoch) = ($1, $2, $3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(epoch).execute(&mut *tx).await?;
        before.changes(&mut tx).await?.commit(tx).await?;
        Ok(())
    }

    async fn delivery_event(
        &self,
        scope: WorkspaceScope,
        machine_id: Uuid,
        carrier_epoch: i64,
        frame: MachineWsFrame,
    ) -> Result<StatusCode> {
        let (delivery_id, attempt_generation, refusal) = match frame {
            MachineWsFrame::Receipt {
                delivery_id,
                attempt_generation,
            } => (delivery_id, attempt_generation, None),
            MachineWsFrame::NotAccepted {
                delivery_id,
                attempt_generation,
                folders_revision,
                reason,
                confirmed_incompatible,
                blocker_delivery_id,
                blocker_claim_generation,
            } => (
                delivery_id,
                attempt_generation,
                Some((
                    folders_revision,
                    match (reason, blocker_delivery_id, blocker_claim_generation) {
                        (WakeupRefusalReason::Capacity, None, None) => Refusal::Capacity,
                        (WakeupRefusalReason::Draining, None, None) => Refusal::Draining,
                        (WakeupRefusalReason::Incompatible, None, None) => {
                            if confirmed_incompatible == Some(true) {
                                Refusal::ConfirmedIncompatible
                            } else {
                                Refusal::Incompatible
                            }
                        }
                        (WakeupRefusalReason::FoldersUnavailable, None, None) => {
                            Refusal::FoldersUnavailable
                        }
                        (WakeupRefusalReason::MultiRootUnsupported, None, None) => {
                            Refusal::MultiRootUnsupported
                        }
                        (
                            WakeupRefusalReason::Deferred,
                            Some(delivery_id),
                            Some(claim_generation),
                        ) => Refusal::Deferred(AttentionBlocker {
                            delivery_id,
                            claim_generation,
                        }),
                        _ => return Err(AuthError::Invalid),
                    },
                )),
            ),
            MachineWsFrame::BindingAck { .. } => {
                unreachable!("binding acknowledgement handled separately")
            }
        };
        let fence = CarrierFence {
            attempt: AttemptFence {
                workspace: scope,
                delivery_id,
                attempt_generation,
            },
            machine_id,
            carrier_epoch,
        };
        let service = self.jobs.dispatch();
        let result = match refusal {
            None => service.receipt(fence).await,
            Some((revision, refusal)) => service.not_accepted(fence, revision, refusal).await,
        };
        match result {
            Ok(_) => Ok(StatusCode::NO_CONTENT),
            Err(DeliveryError::Stale | DeliveryError::NotFound) => Ok(StatusCode::FORBIDDEN),
            Err(DeliveryError::Database(error)) => Err(error.into()),
            Err(error) => {
                tracing::error!(%error, "failed to record Machine transport disposition");
                Err(AuthError::Internal)
            }
        }
    }

    async fn lookup(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        workspace: Uuid,
        epoch: i64,
        lock: bool,
    ) -> Result<Option<CarrierRow>> {
        let mut query =
            sqlx::QueryBuilder::new("SELECT * FROM ws_connections WHERE workspace_id = ");
        query
            .push_bind(workspace)
            .push(" AND connection_epoch = ")
            .push_bind(epoch)
            .push(" AND gateway_url = ")
            .push_bind(&self.gateway_url);
        if lock {
            query.push(" FOR UPDATE");
        }
        Ok(query.build_query_as().fetch_optional(&mut **tx).await?)
    }

    async fn recheck(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        row: &CarrierRow,
    ) -> Result<()> {
        if let (Some(machine), Some(version)) = (row.machine_id, row.credential_version) {
            return self
                .auth
                .recheck_machine_carrier(tx, scope, machine, version)
                .await;
        }
        let (Some(account), Some(session)) = (row.account_id, row.bff_session_id) else {
            return Err(AuthError::Unauthorized);
        };
        lock_accounts(tx, &[account]).await?;
        lock_workspace(tx, scope).await?;
        let (recipient, _) = self.browser_authority(tx, scope, account, session).await?;
        if recipient != row.principal_id {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }
}

async fn binding_ack(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
    binding_version: i64,
) -> Result<bool> {
    if binding_version < 0 {
        return Err(AuthError::Invalid);
    }
    let changed = sqlx::query("UPDATE machines SET acked_binding_version = GREATEST(acked_binding_version, $3),
                    binding_retry_at = CASE WHEN binding_version = $3 THEN NULL ELSE binding_retry_at END,
                    binding_lease_until = CASE WHEN binding_version = $3 THEN NULL ELSE binding_lease_until END,
                    binding_retry_count = CASE WHEN binding_version = $3 THEN 0 ELSE binding_retry_count END
                    WHERE (organization_id, id) = ($1, $2) AND $3 <= binding_version")
                    .bind(scope.organization_id).bind(machine).bind(binding_version).execute(&mut **tx).await?.rows_affected();
    Ok(changed != 0)
}

async fn event(State(ws): State<CoreWs>, ApiJson(input): ApiJson<WsEventRequest>) -> Response {
    match ws.accept(input).await {
        Ok((status, wake)) => {
            let mut response = status.into_response();
            if let Some(wake) = wake {
                record_next_wake_at(&mut response, wake);
            }
            response
        }
        Err(AuthError::Unauthorized | AuthError::Authority(AuthorityError::Denied)) => {
            StatusCode::GONE.into_response()
        }
        Err(error) => error.into_response(),
    }
}

async fn browser_recipient(
    db: &mut sqlx::PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> Result<String> {
    let member:Option<Uuid>=sqlx::query_scalar("SELECT id FROM members WHERE (organization_id,workspace_id,account_id)=($1,$2,$3) AND active")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).fetch_optional(db).await?;
    Ok(member.map_or_else(|| format!("account:{account}"), |id| id.to_string()))
}

#[derive(sqlx::FromRow)]
pub(crate) struct BrowserCarrier {
    pub principal_id: String,
    pub gateway_url: String,
    pub connection_epoch: i64,
    pub inbox: bool,
}

impl AuthService {
    /// Re-admit current Browser sessions and resource visibility in one post-commit snapshot.
    pub(crate) async fn authorized_browser_carriers(
        &self,
        scope: WorkspaceScope,
        channel: Option<Uuid>,
        inbox: &[Uuid],
    ) -> Result<Vec<BrowserCarrier>> {
        const FACTS: &str = crate::authority::workspace_authority_sql!(@select
            "ANY(ARRAY(SELECT DISTINCT account_id FROM live))", "$4", ", a.id AS account_id, m.id AS member_id",
            " AND (w.organization_id,w.id)=($1,$2)"
        );
        let visible = crate::channels::read_sql("c", "reader.account_id", "reader.kind");
        let reader = crate::authority::human_reader_sql("facts");
        let provider = self
            .owlauth
            .as_ref()
            .map(|provider| provider.session_issuer());
        // The route carries only exact epochs; session tokens and per-account authority
        // facts stay in the database. Archived Workspaces remain readable.
        let carriers = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "WITH live AS MATERIALIZED (
                SELECT c.account_id,c.principal_id,c.gateway_url,c.connection_epoch
                FROM ws_connections c
                JOIN bff_sessions s ON (s.id,s.account_id)=(c.bff_session_id,c.account_id)
                LEFT JOIN local_credentials l ON l.account_id=s.account_id
                WHERE (c.organization_id,c.workspace_id)=($1,$2) AND c.kind='browser' AND c.state='open'
                  AND c.kick_requested_at IS NULL AND c.authority_expires_at>statement_timestamp()
                  AND s.revoked_at IS NULL AND s.expires_at>statement_timestamp()
                  AND (s.refresh_deadline IS NULL OR s.refresh_deadline>statement_timestamp())
                  AND CASE WHEN s.password_version IS NULL THEN (s.owlauth_project_id,s.owlauth_app_id)=($6,$7)
                      ELSE $5 AND s.password_version=l.password_version AND NOT l.must_change_password END
             ), readers AS (
                SELECT facts.account_id,facts.member_id,{reader} AS kind FROM ({FACTS}) facts
             ) SELECT c.gateway_url,c.principal_id,c.connection_epoch,c.account_id=ANY($8) AS inbox
               FROM live c JOIN readers reader USING (account_id)
               WHERE c.principal_id=COALESCE(reader.member_id::text,'account:'||reader.account_id::text)
                 AND reader.kind IS NOT NULL AND ($3::uuid IS NULL OR EXISTS (
                     SELECT 1 FROM channels c WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND {visible}))"
        )))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel)
        .bind(self.authority.authorizer().single_organization()).bind(self.local_password.enabled())
        .bind(provider.map(|(project, _)| project)).bind(provider.map(|(_, app)| app))
        .bind(inbox).fetch_all(&self.pool).await?;
        Ok(carriers)
    }
}
