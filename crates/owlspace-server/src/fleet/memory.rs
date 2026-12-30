use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::get,
};
use owlspace_types::memory::{MemoryFile, MemoryFileList, MemoryScope, PutMemoryFile};
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::context::{ContextHttpError, ContextTarget};
use crate::{
    auth::{AuthError, AuthService, BrowserMutation, VerifiedSession},
    context_observations::Version,
    memory::{Change, Memory, Owner, Writer},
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

type Result<T, E = ContextHttpError> = std::result::Result<T, E>;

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
        _ => return Err(ContextHttpError::ConflictingPreconditions),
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
