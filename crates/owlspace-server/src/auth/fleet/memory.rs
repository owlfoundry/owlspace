use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use owlspace_types::memory::{MemoryFile, MemoryFileList, MemoryScope, PutMemoryFile};
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, BrowserMutation, VerifiedSession},
    authority::{WorkspaceAction, WorkspaceScope},
    memory::{self, Change, Memory, Owner, Writer},
};

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/files", get(list))
        // JSON may encode each content byte as a six-byte escape.
        .route("/file", get(read).put(put).delete(delete).layer(DefaultBodyLimit::max(400 * 1024)))
}

#[derive(Deserialize)]
struct Selector {
    org: Uuid,
    workspace: Uuid,
    scope: MemoryScope,
}

impl Selector {
    async fn authorize(
        &self,
        service: &AuthService,
        session: &VerifiedSession,
        tx: &mut Transaction<'_, Postgres>,
        write: bool,
    ) -> Result<(Memory, Uuid), AuthError> {
        let scope = WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        };
        let account = if write {
            service
                .lock_settings_workspace(tx, session, scope)
                .await?
                .0
                .account_id
        } else {
            let caller = service.recheck_caller(tx, session, None).await?;
            service
                .authority()
                .authorizer()
                .workspace(tx, caller, scope, WorkspaceAction::Read)
                .await?;
            caller.account_id
        };
        let owner = match self.scope {
            MemoryScope::Workspace => Owner::Workspace,
            MemoryScope::Personal => Owner::Personal(account),
        };
        Ok((Memory { scope, owner }, account))
    }
}

#[derive(Deserialize)]
struct FilePath {
    path: String,
}

#[derive(Deserialize)]
struct DeleteFile {
    path: String,
    expected_revision: Option<i64>,
}

#[derive(Debug, thiserror::Error)]
enum HttpError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Memory(#[from] memory::Error),
}

type Result<T, E = HttpError> = std::result::Result<T, E>;

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let error = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Memory(error) => error,
        };
        let (status, code) = match error {
            memory::Error::Database(error) => return AuthError::from(error).into_response(),
            memory::Error::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            memory::Error::Revision => (StatusCode::CONFLICT, "revision_conflict"),
            memory::Error::Full => (StatusCode::CONFLICT, "memory_full"),
            _ => (StatusCode::BAD_REQUEST, "invalid_memory_file"),
        };
        (
            status,
            Json(serde_json::json!({"code": code, "message": error.to_string()})),
        )
            .into_response()
    }
}

async fn list(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(selector): Path<Selector>,
) -> Result<Json<MemoryFileList>> {
    let mut tx = service.begin_read().await?;
    let (memory, _) = selector
        .authorize(&service, &session, &mut tx, false)
        .await?;
    let items = memory.list(&mut tx).await.map_err(AuthError::from)?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(MemoryFileList { items }))
}

async fn read(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(selector): Path<Selector>,
    Query(input): Query<FilePath>,
) -> Result<Json<MemoryFile>> {
    let mut tx = service.begin_read().await?;
    let (memory, _) = selector
        .authorize(&service, &session, &mut tx, false)
        .await?;
    let file = memory.read(&mut tx, &input.path).await?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(file))
}

async fn put(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(selector): Path<Selector>,
    Json(input): Json<PutMemoryFile>,
) -> Result<Json<MemoryFile>> {
    let mut tx = service.begin().await?;
    let (memory, account) = selector
        .authorize(&service, &session, &mut tx, true)
        .await?;
    let file = memory
        .change(
            &mut tx,
            Writer::Human(account),
            &input.path,
            Change::Put {
                content: &input.content,
                expected: input.expected_revision,
            },
        )
        .await?
        .expect("put returns the updated file");
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(file))
}

async fn delete(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(selector): Path<Selector>,
    Query(input): Query<DeleteFile>,
) -> Result<StatusCode> {
    let mut tx = service.begin().await?;
    let (memory, account) = selector
        .authorize(&service, &session, &mut tx, true)
        .await?;
    memory
        .change(
            &mut tx,
            Writer::Human(account),
            &input.path,
            Change::Delete(input.expected_revision),
        )
        .await?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
