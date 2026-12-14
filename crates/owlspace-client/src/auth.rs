use std::fmt;

use owlspace_types::auth::{IssuedPat, PatExchange, PatSurface};
use reqwest::header::HeaderValue;
use uuid::Uuid;

use crate::error::Surface;
use crate::{ClientError, OwlSpaceClient};

pub(crate) fn bearer(secret: &str) -> Result<HeaderValue, ClientError> {
    if secret.is_empty() || !secret.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(ClientError::InvalidCredential);
    }
    let mut value = HeaderValue::from_str(&format!("Bearer {secret}"))
        .map_err(|_| ClientError::InvalidCredential)?;
    value.set_sensitive(true);
    Ok(value)
}

macro_rules! credential {
    ($name:ident, $documentation:literal) => {
        #[doc = $documentation]
        #[derive(Clone)]
        pub struct $name(pub(crate) HeaderValue);

        impl $name {
            /// Construct a credential from its raw secret.
            ///
            /// # Errors
            /// Returns an error if the token cannot be represented as a Bearer credential.
            pub fn new(secret: &str) -> Result<Self, ClientError> {
                bearer(secret).map(Self)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "([REDACTED])"))
            }
        }
    };
}

credential!(
    MachineCredential,
    "Bearer credential for the Machine transport only."
);
credential!(AgentCredential, "Bearer credential for a registered Agent.");

/// An all-surface human Scoped PAT, constrained to its issued Organization and Workspaces.
#[derive(Clone)]
pub struct ScopedPat {
    pub(crate) header: HeaderValue,
    pub(crate) organization_id: Uuid,
    pub(crate) workspaces: Vec<Uuid>,
}

impl ScopedPat {
    /// Validate a stored or newly issued PAT against its issued metadata.
    ///
    /// # Errors
    /// Rejects invalid tokens and MCP-only tokens.
    pub fn new(
        secret: &str,
        metadata: &owlspace_types::auth::PatMetadata,
    ) -> Result<Self, ClientError> {
        if metadata.surface != PatSurface::All {
            return Err(ClientError::CredentialScope);
        }
        Ok(Self {
            header: bearer(secret)?,
            organization_id: metadata.organization_id,
            workspaces: metadata
                .workspaces
                .iter()
                .map(|entry| entry.workspace_id)
                .collect(),
        })
    }
}

impl fmt::Debug for ScopedPat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ScopedPat([REDACTED])")
    }
}

impl OwlSpaceClient {
    /// Exchange a one-time CLI setup code for an issued PAT.
    ///
    /// # Errors
    /// Returns the request failure; reconcile an unknown outcome before trying again.
    pub async fn exchange_pat_code(&self, request: &PatExchange) -> Result<IssuedPat, ClientError> {
        crate::transport::json(
            self.request(reqwest::Method::POST, "/api/machine/pat-exchange")
                .json(request),
            Surface::General,
        )
        .await
    }
}
