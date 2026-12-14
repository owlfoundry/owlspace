//! Core extension points for BYO cloud managed Agent providers.

mod a13n;
mod anthropic;
mod catalog;
mod driver;
mod openai;
mod runtime;
mod runtime_store;
pub use anthropic::AnthropicManagedDriver;
pub use driver::*;
pub use openai::OpenAiAgentsDriver;
pub(crate) use runtime::CloudAgentRuntime;
pub(crate) use runtime_store::{fence_pending_claim, fence_worker_mutation, record_intent};
mod runs;
mod secrets;
pub(crate) use runs::{stop_agents, stop_deliveries, stop_machine};

pub(crate) use catalog::validate_binding;
pub(crate) use secrets::{EncryptionKey, KEY_VERSION, Purpose, SecretScope, api_key, base_url};

pub(crate) fn register_builtin_drivers(registry: &mut CloudDriverRegistry) {
    registry.register(a13n::A13nServiceDriver);
    registry.register(AnthropicManagedDriver::default());
    registry.register(OpenAiAgentsDriver::default());
}

mod skills;
pub use skills::{A13nRunSkills, PreparedSkills, SkillSnapshot};

const MAX_PROVIDER_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

async fn decode_provider_json<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T, CloudDriverError> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| CloudDriverError::Unavailable)?
    {
        if chunk.len() > MAX_PROVIDER_RESPONSE_BYTES - body.len() {
            return Err(CloudDriverError::Unavailable);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| CloudDriverError::Unavailable)
}
