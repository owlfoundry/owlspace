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

use super::context::ContextTarget;
use crate::{
    auth::{AuthError, AuthService, BrowserMutation, VerifiedSession},
    context_observations::Version,
    memory::{self, Change, Memory, Owner, Writer},
};

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/files", get(list))
        // JSON may encode each content byte as a six-byte escape.
        .route("/file", get(read).put(put).delete(delete).layer(DefaultBodyLimit::max(2 * 1024 * 1024)))
}

#[derive(Deserialize)]
struct Selector {
    org: Uuid,
    workspace: Option<Uuid>,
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
        let target = ContextTarget {
            org: self.org,
            workspace: self.workspace,
        };
        let caller = if write {
            let caller = service.fence_session(tx, session).await?;
            target.write_as(service, tx, caller, self.scope).await?;
            caller
        } else {
            let caller = service.recheck_caller(tx, session).await?;
            target.read_as(service, tx, caller).await?;
            caller
        };
        let owner = match self.scope {
            MemoryScope::Organization => Owner::Organization,
            MemoryScope::Workspace => Owner::Workspace(self.workspace.ok_or(AuthError::NotFound)?),
            MemoryScope::Personal => Owner::Personal(caller.account_id),
        };
        Ok((
            Memory {
                organization_id: self.org,
                owner,
            },
            caller.account_id,
        ))
    }
}

#[derive(Deserialize)]
struct FilePath {
    path: String,
}

#[derive(Deserialize)]
struct DeleteFile {
    path: String,
    expected_file_id: Uuid,
    expected_revision: i64,
}

#[derive(Debug, thiserror::Error)]
enum HttpError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Memory(#[from] memory::Error),
    #[error(
        "an update requires expected_file_id and expected_revision together; creation accepts neither"
    )]
    ConflictingPreconditions,
}

type Result<T, E = HttpError> = std::result::Result<T, E>;

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Memory(memory::Error::Database(error)) => {
                return AuthError::from(error).into_response();
            }
            Self::Memory(memory::Error::Forbidden) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::Memory(memory::Error::NotFound) => (StatusCode::NOT_FOUND, "not_found"),
            Self::Memory(memory::Error::Revision) => (StatusCode::CONFLICT, "revision_conflict"),
            Self::Memory(memory::Error::Exists) => (StatusCode::CONFLICT, "memory_exists"),
            Self::Memory(memory::Error::Full) => (StatusCode::CONFLICT, "memory_full"),
            _ => (StatusCode::BAD_REQUEST, "invalid_memory_file"),
        };
        (
            status,
            Json(serde_json::json!({"code": code, "message": self.to_string()})),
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
    let change = match (input.expected_file_id, input.expected_revision) {
        (None, None) => Change::Create(&input.content),
        (Some(id), Some(revision)) if !input.create_only => Change::Put {
            content: &input.content,
            expected: Version { id, revision },
        },
        _ => return Err(HttpError::ConflictingPreconditions),
    };
    let mut tx = service.begin().await?;
    let (memory, account) = selector
        .authorize(&service, &session, &mut tx, true)
        .await?;
    let file = memory
        .change(&mut tx, Writer::Human(account), &input.path, change)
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
            Change::Delete(Some(Version {
                id: input.expected_file_id,
                revision: input.expected_revision,
            })),
        )
        .await?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
