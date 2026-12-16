//! Browser CRUD for the three Instruction namespaces.

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use owlspace_types::{
    instructions::{
        CreateInstructionItem, DeleteInstructionItemQuery, InstructionItem, InstructionItemList,
        UpdateInstructionItem,
    },
    memory::MemoryScope,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use super::context::ContextTarget;
use crate::{
    auth::{AuthError, AuthService, BrowserMutation, VerifiedSession},
    authority::records::{AuditOutcome, audit},
    instructions::{self, Namespace},
    memory::{Owner, Writer},
};

pub(super) fn routes() -> Router<AuthService> {
    [
        (
            "/organizations/{org}/instructions",
            MemoryScope::Organization,
        ),
        (
            "/organizations/{org}/workspaces/{workspace}/instructions",
            MemoryScope::Workspace,
        ),
        (
            "/organizations/{org}/personal/instructions",
            MemoryScope::Personal,
        ),
    ]
    .into_iter()
    .fold(Router::new(), |router, (path, scope)| {
        router.merge(
            Router::new()
                .route(path, get(list).post(create))
                .route(&format!("{path}/{{item}}"), patch(update).delete(delete))
                .layer(Extension(scope))
                .layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
        )
    })
}

#[derive(Deserialize)]
struct Selector {
    org: Uuid,
    workspace: Option<Uuid>,
    item: Option<Uuid>,
}

impl Selector {
    fn target(&self) -> ContextTarget {
        ContextTarget {
            org: self.org,
            workspace: self.workspace,
        }
    }

    fn namespace(&self, scope: MemoryScope, account: Uuid) -> Result<Namespace, AuthError> {
        Ok(Namespace {
            organization_id: self.org,
            owner: match scope {
                MemoryScope::Organization => Owner::Organization,
                MemoryScope::Workspace => {
                    Owner::Workspace(self.workspace.ok_or(AuthError::NotFound)?)
                }
                MemoryScope::Personal => Owner::Personal(account),
            },
        })
    }

    fn item_id(&self) -> Result<Uuid, AuthError> {
        self.item.ok_or(AuthError::NotFound)
    }
}

#[derive(Debug, thiserror::Error)]
enum HttpError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Instruction(#[from] instructions::Error),
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        use instructions::Error;
        let (status, code) = match self {
            Self::Auth(err) => return err.into_response(),
            Self::Instruction(Error::Database(err)) => return AuthError::from(err).into_response(),
            Self::Instruction(Error::NotFound) => (StatusCode::NOT_FOUND, "not_found"),
            Self::Instruction(Error::Revision) => (StatusCode::CONFLICT, "revision_conflict"),
            Self::Instruction(Error::Full) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "instruction_full")
            }
            Self::Instruction(_) => (StatusCode::BAD_REQUEST, "invalid_instruction"),
        };
        (
            status,
            Json(json!({"code":code,"message":self.to_string()})),
        )
            .into_response()
    }
}

async fn list(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Extension(scope): Extension<MemoryScope>,
    Path(path): Path<Selector>,
) -> Result<Json<InstructionItemList>, HttpError> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    path.target().read_as(&auth, &mut tx, caller).await?;
    let items = path
        .namespace(scope, caller.account_id)?
        .list(&mut tx, false)
        .await
        .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(instructions::item_list(items)))
}

async fn create(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Extension(level): Extension<MemoryScope>,
    Path(path): Path<Selector>,
    Json(input): Json<CreateInstructionItem>,
) -> Result<(StatusCode, Json<InstructionItem>), HttpError> {
    let mut tx = auth.begin().await?;
    let target = path.target();
    let caller = auth.fence_session(&mut tx, &session).await?;
    let (scope, actor) = target.write_as(&auth, &mut tx, caller, level).await?;
    let item = path
        .namespace(level, caller.account_id)?
        .create(&mut tx, Writer::Human(caller.account_id), input)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        item.id,
        AuditOutcome::Fleet("instruction.create"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok((StatusCode::CREATED, Json(item)))
}

async fn update(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Extension(level): Extension<MemoryScope>,
    Path(path): Path<Selector>,
    Json(input): Json<UpdateInstructionItem>,
) -> Result<Json<InstructionItem>, HttpError> {
    let mut tx = auth.begin().await?;
    let target = path.target();
    let caller = auth.fence_session(&mut tx, &session).await?;
    let (scope, actor) = target.write_as(&auth, &mut tx, caller, level).await?;
    let namespace = path.namespace(level, caller.account_id)?;
    let current =
        current_item(namespace, &mut tx, path.item_id()?, input.expected_revision).await?;
    let item = namespace
        .update(
            &mut tx,
            Writer::Human(caller.account_id),
            current,
            input.into(),
        )
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        item.id,
        AuditOutcome::Fleet("instruction.update"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(item))
}

async fn delete(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Extension(level): Extension<MemoryScope>,
    Path(path): Path<Selector>,
    Query(input): Query<DeleteInstructionItemQuery>,
) -> Result<StatusCode, HttpError> {
    let mut tx = auth.begin().await?;
    let target = path.target();
    let caller = auth.fence_session(&mut tx, &session).await?;
    let (scope, actor) = target.write_as(&auth, &mut tx, caller, level).await?;
    let namespace = path.namespace(level, caller.account_id)?;
    let item = current_item(namespace, &mut tx, path.item_id()?, input.expected_revision).await?;
    namespace
        .delete(&mut tx, item.id)
        .await
        .map_err(AuthError::from)?;
    audit(
        &mut tx,
        scope,
        actor,
        item.id,
        AuditOutcome::Fleet("instruction.delete"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn current_item(
    namespace: Namespace,
    tx: &mut sqlx::PgConnection,
    id: Uuid,
    expected: i64,
) -> Result<InstructionItem, HttpError> {
    let item = namespace
        .read(tx, id)
        .await
        .map_err(AuthError::from)?
        .ok_or(instructions::Error::NotFound)?;
    if item.revision != expected {
        return Err(instructions::Error::Revision.into());
    }
    Ok(item)
}
