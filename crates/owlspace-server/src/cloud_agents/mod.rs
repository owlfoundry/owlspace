//! Core extension points for BYO cloud managed Agent providers.

mod catalog;
mod runs;
mod secrets;
pub(crate) use runs::{stop_agents, stop_deliveries, stop_machine};

pub(crate) use catalog::validate_binding;
pub(crate) use secrets::{EncryptionKey, KEY_VERSION, Purpose, SecretScope, api_key, base_url};

use std::{future::Future, pin::Pin};

use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderCatalog, CloudProviderKind};
use uuid::Uuid;

use crate::{authority::WorkspaceScope, config::SecretValue};

/// One fencing snapshot of a provider connection, for use outside database transactions.
pub struct CloudProviderConnection {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub provider_kind: CloudProviderKind,
    /// Preserve the configured path prefix when building A13N provider endpoints.
    pub base_url: String,
    pub external_scope_id: Option<String>,
    pub api_key: SecretValue,
}

/// The expected identity of the Agent configured as the provider's Remote MCP client.
pub struct CloudBindingVerification<'a> {
    pub scope: WorkspaceScope,
    pub agent_id: Uuid,
    pub mcp_url: &'a str,
    pub binding: &'a CloudAgentBinding,
}

/// Redacted provider failure; never forward provider bodies or credentials to Browser clients.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloudProviderError {
    Unavailable,
    Rejected,
}

pub type CloudProviderFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, CloudProviderError>> + Send + 'a>>;

/// Read-only provider operations. Use the API key only at the configured origin;
/// do not forward authenticated requests across origin-changing redirects.
pub trait CloudCatalogFetcher: Send + Sync + 'static {
    fn fetch<'a>(
        &'a self,
        connection: &'a CloudProviderConnection,
    ) -> CloudProviderFuture<'a, CloudProviderCatalog>;

    /// Verify that the selected remote Agent authenticates to the expected MCP resource as
    /// the registered OwlSpace principal. Catalog membership alone is not proof.
    fn verify_binding<'a>(
        &'a self,
        _connection: &'a CloudProviderConnection,
        _request: CloudBindingVerification<'a>,
    ) -> CloudProviderFuture<'a, ()> {
        Box::pin(async { Err(CloudProviderError::Unavailable) })
    }
}
