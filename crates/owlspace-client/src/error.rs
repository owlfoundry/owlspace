use std::fmt;

use owlspace_types::auth::AuthFailure;
use reqwest::{Response, StatusCode};
use thiserror::Error;

/// Server conflict details. The server-provided code is available for reconciliation,
/// but never appears in diagnostics.
pub struct Conflict {
    code: Option<String>,
    pub current_revision: Option<i64>,
}

impl Conflict {
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }
}

impl fmt::Debug for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Conflict")
            .field("current_revision", &self.current_revision)
            .finish_non_exhaustive()
    }
}

/// Deployment quota rejection. The management URL is intentionally omitted from diagnostics.
pub struct QuotaExceeded {
    pub scope: String,
    pub metric: String,
    pub limit: i64,
    pub current: Option<i64>,
    pub manage_url: Option<String>,
}

impl fmt::Debug for QuotaExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuotaExceeded")
            .field("limit", &self.limit)
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

/// Request failures. Diagnostics deliberately avoid raw URLs, server text and library errors.
#[derive(Debug, Error)]
pub enum ClientError {
    #[error("invalid or insecure OwlSpace origin")]
    InvalidUrl,
    #[error("OwlSpace authorization failed (HTTP {0})")]
    Auth(StatusCode),
    #[error("OwlSpace rejected the operation due to a conflict")]
    Conflict(Conflict),
    #[error("OwlSpace rejected the Kanban operation due to a conflict")]
    KanbanConflict(Conflict),
    #[error("OwlSpace quota exceeded")]
    QuotaExceeded(Box<QuotaExceeded>),
    #[error("OwlSpace resource not found")]
    NotFound,
    #[error("OwlSpace rejected the request as invalid (HTTP {0})")]
    Validation(StatusCode),
    #[error("OwlSpace rate limited the request")]
    RateLimited,
    #[error("OwlSpace transport failed")]
    Transport,
    #[error("OwlSpace rejected the request (HTTP {0})")]
    HttpStatus(StatusCode),
    #[error("OwlSpace returned an invalid protocol message")]
    Protocol,
    #[error("request could have committed; reconcile before retrying")]
    UnknownCommit,
    #[error("credential does not authorize this client scope")]
    CredentialScope,
    #[error("invalid Bearer credential")]
    InvalidCredential,
    #[error("unsafe or invalid file transfer URL")]
    InvalidTransferUrl,
    #[error("local file I/O failed ({0:?})")]
    FileIo(std::io::ErrorKind),
    #[error("file size or SHA-256 did not match the expected payload")]
    FileIntegrity,
    #[error("download destination contains an unsafe path component")]
    UnsafeFilePath,
    #[error("target already exists with different contents")]
    TargetExists,
}

impl From<std::io::Error> for ClientError {
    fn from(error: std::io::Error) -> Self {
        Self::FileIo(error.kind())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Surface {
    General,
    Kanban,
}

#[derive(serde::Deserialize)]
struct ConflictBody {
    code: Option<String>,
    current_revision: Option<i64>,
}

pub(crate) fn status_error(status: StatusCode, body: &[u8], surface: Surface) -> ClientError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ClientError::Auth(status),
        StatusCode::NOT_FOUND => ClientError::NotFound,
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            ClientError::Validation(status)
        }
        StatusCode::TOO_MANY_REQUESTS => ClientError::RateLimited,
        StatusCode::CONFLICT => {
            if let Ok(failure) = serde_json::from_slice::<AuthFailure>(body)
                && failure.code == "quota_exceeded"
                && let (Some(scope), Some(metric), Some(limit)) =
                    (failure.scope, failure.metric, failure.limit)
            {
                return ClientError::QuotaExceeded(Box::new(QuotaExceeded {
                    scope,
                    metric,
                    limit,
                    current: failure.current,
                    manage_url: failure.manage_url.and_then(|value| {
                        let mut url = url::Url::parse(&value).ok()?;
                        if !crate::transport::is_safe_http(&url) {
                            return None;
                        }
                        url.set_query(None);
                        url.set_fragment(None);
                        Some(url.into())
                    }),
                }));
            }
            let parsed = serde_json::from_slice::<ConflictBody>(body).ok();
            let conflict = Conflict {
                current_revision: parsed.as_ref().and_then(|body| body.current_revision),
                code: parsed.and_then(|body| body.code),
            };
            match surface {
                Surface::General => ClientError::Conflict(conflict),
                Surface::Kanban => ClientError::KanbanConflict(conflict),
            }
        }
        _ => ClientError::HttpStatus(status),
    }
}

pub(crate) async fn check_status(
    mut response: Response,
    surface: Surface,
) -> Result<Response, ClientError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let mut body = Vec::new();
    if status == StatusCode::CONFLICT {
        while let Ok(Some(chunk)) = response.chunk().await {
            if body.len() + chunk.len() > 64 * 1024 {
                body.clear();
                break;
            }
            body.extend_from_slice(&chunk);
        }
    }
    Err(status_error(status, &body, surface))
}
