use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Query, Request},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use owlspace_types::auth::AuthFailure;
use serde::de::DeserializeOwned;

pub(super) struct ApiJson<T>(pub T);
pub(super) struct ApiQuery<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for ApiJson<T> {
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        Json::from_request(req, state)
            .await
            .map(|Json(body)| Self(body))
            .map_err(|error| invalid_request(error.status(), error.body_text()))
    }
}

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Query::from_request_parts(parts, state)
            .await
            .map(|Query(query)| Self(query))
            .map_err(|error| invalid_request(error.status(), error.body_text()))
    }
}

pub(super) fn invalid_request(status: StatusCode, message: String) -> Response {
    (
        status,
        Json(AuthFailure {
            code: "invalid_request".into(),
            message: Some(message),
        }),
    )
        .into_response()
}
