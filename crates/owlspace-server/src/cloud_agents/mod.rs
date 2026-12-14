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
