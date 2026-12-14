//! Browser package management and daemon/Agent read authorization.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use owlspace_types::skills::{CreateSkill, SkillDetail, SkillFilter, SkillList, UpdateSkill};
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{MACHINE_PREFIX, agents::AGENT_PREFIX, http::bearer, load_machine_credential};
use crate::{
    auth::{AuthError, AuthService, BearerSurface, BrowserMutation, Secret, VerifiedSession},
    authority::{
        HumanCaller, InviteScope, StepUp, WorkspaceAction, WorkspaceScope,
        records::{AuditOutcome, audit},
    },
    dispatch::{DeliveryError, context},
    skills::{Error, Package, Skills},
};

pub(super) fn browser_routes() -> Router<AuthService> {
    // A valid 1 MiB UTF-8 bundle can grow sixfold through JSON escaping.
    let body_limit = DefaultBodyLimit::max(6 * 1024 * 1024 + 128 * 1024);
    Router::new()
        .route("/", get(browser_list).post(create).layer(body_limit))
        .route(
            "/{skill}",
            get(browser_read)
                .put(update)
                .delete(delete)
                .layer(body_limit),
        )
}

pub(super) fn machine_routes() -> Router<AuthService> {
    Router::new()
        .route("/", get(machine_list))
        .route("/{skill}", get(machine_read))
}

#[derive(Deserialize)]
struct Target {
    org: Uuid,
    workspace: Uuid,
}

impl Target {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
    }
}

#[derive(Deserialize, Default)]
struct ListQuery {
    #[serde(default)]
    scope: SkillFilter,
    delivery_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct ReadQuery {
    delivery_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct DeleteQuery {
    expected_revision: Option<i64>,
}

#[derive(Debug, thiserror::Error)]
enum HttpError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Skill(#[from] Error),
}

type Result<T> = std::result::Result<T, HttpError>;

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let error = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Skill(Error::Database(error)) => return AuthError::from(error).into_response(),
            Self::Skill(error) => error,
        };
        let (status, code) = match error {
            Error::NotFound => (StatusCode::NOT_FOUND, "skill_not_found"),
            Error::Exists => (StatusCode::CONFLICT, "skill_slug_exists"),
            Error::Revision => (StatusCode::CONFLICT, "revision_conflict"),
            Error::Full => (StatusCode::CONFLICT, "skill_scope_full"),
            _ => (StatusCode::BAD_REQUEST, "invalid_skill"),
        };
        (
            status,
            Json(serde_json::json!({"code": code, "message": error.to_string()})),
        )
            .into_response()
    }
}

async fn browser_reader<'a>(
    auth: &'a AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
) -> Result<(Transaction<'a, Postgres>, Skills)> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session, None).await?;
    auth.authority()
        .authorizer()
        .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
        .await
        .map_err(AuthError::from)?;
    Ok((
        tx,
        Skills {
            scope,
            personal: Some(caller.account_id),
        },
    ))
}

async fn browser_list(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<Target>,
    Query(query): Query<ListQuery>,
) -> Result<Json<SkillList>> {
    let (tx, skills) = browser_reader(&auth, &session, target.scope()).await?;
    list(tx, skills, query.scope).await
}

async fn browser_read(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace, skill)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Json<SkillDetail>> {
    let (tx, skills) = browser_reader(&auth, &session, Target { org, workspace }.scope()).await?;
    read(tx, skills, skill).await
}

async fn machine_reader<'a>(
    auth: &'a AuthService,
    scope: WorkspaceScope,
    token: &str,
    delivery: Option<Uuid>,
) -> Result<(Transaction<'a, Postgres>, Skills)> {
    if token.starts_with(AGENT_PREFIX)
        && let Some(id) = delivery
    {
        let claim = context::claimed(auth, scope, token, id, WorkspaceAction::Read)
            .await
            .map_err(|error| match error {
                DeliveryError::Credential(error) => error,
                DeliveryError::Database(error) => error.into(),
                _ => AuthError::NotFound,
            })?;
        return Ok((
            claim.tx,
            Skills {
                scope,
                personal: claim.access.personal_instructions.then_some(claim.owner),
            },
        ));
    }
    let mut tx = auth.begin_read().await?;
    let personal = if token.starts_with(MACHINE_PREFIX) {
        let secret = Secret::parse(token, MACHINE_PREFIX)?;
        let (machine, owner) = load_machine_credential(&mut tx, &secret).await?;
        if machine.organization_id != scope.organization_id {
            return Err(AuthError::NotFound.into());
        }
        super::attached(&mut tx, scope, machine.id).await?;
        let caller = HumanCaller {
            account_id: owner,
            step_up: StepUp::Absent,
        };
        auth.authority()
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await
            .map_err(AuthError::from)?;
        Some(owner)
    } else if token.starts_with(AGENT_PREFIX) {
        auth.agent_identity(&mut tx, token, scope, WorkspaceAction::Read)
            .await?;
        None
    } else {
        Some(
            auth.delegated_identity(
                &mut tx,
                token,
                BearerSurface::Machine,
                scope,
                WorkspaceAction::Read,
            )
            .await?
            .account_id,
        )
    };
    Ok((tx, Skills { scope, personal }))
}

async fn machine_list(
    State(auth): State<AuthService>,
    headers: HeaderMap,
    Path(target): Path<Target>,
    Query(query): Query<ListQuery>,
) -> Result<Json<SkillList>> {
    let (tx, skills) =
        machine_reader(&auth, target.scope(), bearer(&headers)?, query.delivery_id).await?;
    list(tx, skills, query.scope).await
}

async fn machine_read(
    State(auth): State<AuthService>,
    headers: HeaderMap,
    Path((org, workspace, skill)): Path<(Uuid, Uuid, Uuid)>,
    Query(query): Query<ReadQuery>,
) -> Result<Json<SkillDetail>> {
    let (tx, skills) = machine_reader(
        &auth,
        Target { org, workspace }.scope(),
        bearer(&headers)?,
        query.delivery_id,
    )
    .await?;
    read(tx, skills, skill).await
}

async fn list(
    mut tx: Transaction<'_, Postgres>,
    skills: Skills,
    filter: SkillFilter,
) -> Result<Json<SkillList>> {
    let items = skills
        .list(&mut tx, filter)
        .await
        .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(SkillList { items }))
}

async fn read(
    mut tx: Transaction<'_, Postgres>,
    skills: Skills,
    skill: Uuid,
) -> Result<Json<SkillDetail>> {
    let result = skills.detail(&mut tx, skill).await?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(result))
}

async fn create(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
    Json(input): Json<CreateSkill>,
) -> Result<(StatusCode, Json<SkillDetail>)> {
    let package = Package::parse(input.files)?;
    let scope = target.scope();
    let mut tx = auth.begin().await?;
    let (caller, actor) = auth
        .lock_settings_workspace(&mut tx, &session, scope)
        .await?;
    let skills = Skills {
        scope,
        personal: Some(caller.account_id),
    };
    let detail = skills
        .create(&mut tx, input.scope, caller.account_id, package)
        .await?;
    audit(
        &mut tx,
        InviteScope::Workspace(scope),
        actor,
        detail.summary.id,
        AuditOutcome::Fleet("skill.create"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok((StatusCode::CREATED, Json(detail)))
}

async fn update(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, skill)): Path<(Uuid, Uuid, Uuid)>,
    Json(input): Json<UpdateSkill>,
) -> Result<Json<SkillDetail>> {
    let package = Package::parse(input.files)?;
    let scope = Target { org, workspace }.scope();
    let mut tx = auth.begin().await?;
    let (caller, actor) = auth
        .lock_settings_workspace(&mut tx, &session, scope)
        .await?;
    let skills = Skills {
        scope,
        personal: Some(caller.account_id),
    };
    let detail = skills
        .update(
            &mut tx,
            skill,
            caller.account_id,
            package,
            input.expected_revision,
        )
        .await?;
    audit(
        &mut tx,
        InviteScope::Workspace(scope),
        actor,
        skill,
        AuditOutcome::Fleet("skill.update"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(detail))
}

async fn delete(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, skill)): Path<(Uuid, Uuid, Uuid)>,
    Query(input): Query<DeleteQuery>,
) -> Result<StatusCode> {
    let scope = Target { org, workspace }.scope();
    let mut tx = auth.begin().await?;
    let (caller, actor) = auth
        .lock_settings_workspace(&mut tx, &session, scope)
        .await?;
    let skills = Skills {
        scope,
        personal: Some(caller.account_id),
    };
    skills
        .delete(&mut tx, skill, input.expected_revision)
        .await?;
    audit(
        &mut tx,
        InviteScope::Workspace(scope),
        actor,
        skill,
        AuditOutcome::Fleet("skill.delete"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
