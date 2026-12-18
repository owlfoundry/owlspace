//! Browser package management and daemon/Agent read authorization.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use owlspace_types::{
    memory::MemoryScope,
    skills::{CreateSkill, SkillDetail, SkillFilter, SkillList, SkillScope, UpdateSkill},
};
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    MACHINE_PREFIX, agents::AGENT_PREFIX, context::ContextTarget, http::bearer,
    load_machine_credential,
};
use crate::{
    auth::{AuthError, AuthService, BearerSurface, BrowserMutation, Secret, VerifiedSession},
    authority::{
        HumanCaller, WorkspaceAction, WorkspaceScope,
        records::{AuditOutcome, audit},
    },
    dispatch::{DeliveryError, context},
    skills::{Error, Package, Skills},
};

pub(super) fn browser_routes() -> Router<AuthService> {
    // Allow transport overhead and base64 for heavily escaped package content.
    let body_limit = DefaultBodyLimit::max(16 * 1024 * 1024);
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
struct SkillTarget {
    org: Uuid,
    workspace: Option<Uuid>,
    skill: Uuid,
}

impl SkillTarget {
    const fn context(&self) -> ContextTarget {
        ContextTarget {
            org: self.org,
            workspace: self.workspace,
        }
    }
}

const fn level(scope: SkillScope) -> MemoryScope {
    match scope {
        SkillScope::Organization => MemoryScope::Organization,
        SkillScope::Workspace => MemoryScope::Workspace,
        SkillScope::Personal => MemoryScope::Personal,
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
    target: ContextTarget,
) -> Result<(Transaction<'a, Postgres>, Skills)> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session).await?;
    target.read_as(auth, &mut tx, caller).await?;
    Ok((
        tx,
        Skills {
            organization_id: target.org,
            workspace_id: target.workspace,
            personal: Some(caller.account_id),
        },
    ))
}

async fn browser_list(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<ContextTarget>,
    Query(query): Query<ListQuery>,
) -> Result<Json<SkillList>> {
    if target.workspace.is_none() && query.scope == SkillFilter::Workspace {
        return Err(AuthError::NotFound.into());
    }
    let (tx, skills) = browser_reader(&auth, &session, target).await?;
    list(tx, skills, query.scope).await
}

async fn browser_read(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<SkillTarget>,
) -> Result<Json<SkillDetail>> {
    let (tx, skills) = browser_reader(&auth, &session, target.context()).await?;
    read(tx, skills, target.skill).await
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
        let claim = context::claimed(auth, scope, token, id, None)
            .await
            .map_err(|error| match error {
                DeliveryError::Credential(error) => error,
                DeliveryError::Database(error) => error.into(),
                _ => AuthError::NotFound,
            })?;
        return Ok((
            claim.tx,
            Skills::workspace(
                scope,
                claim
                    .access
                    .personal_instructions
                    .then_some(claim.agent.owner_account_id),
            ),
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
        let caller = HumanCaller { account_id: owner };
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
    Ok((tx, Skills::workspace(scope, personal)))
}

async fn machine_list(
    State(auth): State<AuthService>,
    headers: HeaderMap,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListQuery>,
) -> Result<Json<SkillList>> {
    let (tx, skills) = machine_reader(
        &auth,
        WorkspaceScope {
            organization_id: org,
            workspace_id: workspace,
        },
        bearer(&headers)?,
        query.delivery_id,
    )
    .await?;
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
        WorkspaceScope {
            organization_id: org,
            workspace_id: workspace,
        },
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
    Path(target): Path<ContextTarget>,
    Json(input): Json<CreateSkill>,
) -> Result<(StatusCode, Json<SkillDetail>)> {
    let package = Package::parse(input.files)?;
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session).await?;
    let (scope, actor, limits) = target
        .write_with_limits(&auth, &mut tx, caller, level(input.scope))
        .await?;
    let skills = Skills {
        organization_id: target.org,
        workspace_id: target.workspace,
        personal: Some(caller.account_id),
    };
    if let Some(limit) = limits.max_skill_bytes_per_namespace
        && let Some((current, projected)) = skills
            .byte_quota_usage(&mut tx, input.scope, 0, &package)
            .await?
        && projected > limit
    {
        let error = limits.namespace_rejection(
            target.org,
            input.scope.as_str(),
            "max_skill_bytes_per_namespace",
            limit,
            Some(current),
        );
        let workspace = target
            .workspace
            .filter(|_| input.scope == SkillScope::Workspace);
        return Err(auth
            .rollback_authority_error(tx, workspace, error.into())
            .await
            .into());
    }
    let detail = skills
        .create(&mut tx, input.scope, caller.account_id, package)
        .await?;
    audit(
        &mut tx,
        scope,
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
    Path(target): Path<SkillTarget>,
    Json(input): Json<UpdateSkill>,
) -> Result<Json<SkillDetail>> {
    let package = Package::parse(input.files)?;
    let mut tx = auth.begin().await?;
    let location = target.context();
    let caller = auth.fence_session(&mut tx, &session).await?;
    location.read_as(&auth, &mut tx, caller).await?;
    let skills = Skills {
        organization_id: target.org,
        workspace_id: target.workspace,
        personal: Some(caller.account_id),
    };
    let summary = skills.summary(&mut tx, target.skill).await?;
    let (scope, actor, limits) = location
        .write_with_limits(&auth, &mut tx, caller, level(summary.scope))
        .await?;
    let current = skills
        .check_revision(&mut tx, target.skill, input.expected_revision)
        .await?;
    if let Some(limit) = limits.max_skill_bytes_per_namespace
        && let Some((namespace_bytes, projected)) = skills
            .byte_quota_usage(&mut tx, current.scope, current.total_bytes, &package)
            .await?
        && projected > limit
    {
        let error = limits.namespace_rejection(
            location.org,
            current.scope.as_str(),
            "max_skill_bytes_per_namespace",
            limit,
            Some(namespace_bytes),
        );
        let workspace = location
            .workspace
            .filter(|_| current.scope == SkillScope::Workspace);
        return Err(auth
            .rollback_authority_error(tx, workspace, error.into())
            .await
            .into());
    }
    let detail = skills
        .update(&mut tx, &current, caller.account_id, package)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        target.skill,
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
    Path(target): Path<SkillTarget>,
    Query(input): Query<DeleteQuery>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let location = target.context();
    let caller = auth.fence_session(&mut tx, &session).await?;
    location.read_as(&auth, &mut tx, caller).await?;
    let skills = Skills {
        organization_id: target.org,
        workspace_id: target.workspace,
        personal: Some(caller.account_id),
    };
    let summary = skills.summary(&mut tx, target.skill).await?;
    let (scope, actor) = location
        .write_as(&auth, &mut tx, caller, level(summary.scope))
        .await?;
    skills
        .delete(&mut tx, target.skill, input.expected_revision)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        target.skill,
        AuditOutcome::Fleet("skill.delete"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
