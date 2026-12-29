use owlspace_types::fleet::{
    AgentRuntimeConfig, WorkspaceDirectoryMode, supports_isolated_runtime,
};

use crate::{
    harnesses::{self, Protocol},
    state::{integrations::IntegrationSelection, qualifications::Installation},
};

use super::{
    RuntimeAdapter, acp::Acp, claude::Claude, codex::Codex, exec::Exec, native::Launch,
    openclaw::OpenClaw, options::allowed_extra, pi::Pi,
};

pub(in crate::daemon) fn resolve(
    selection: &IntegrationSelection,
    config: &AgentRuntimeConfig,
    installation: Option<&Installation>,
) -> Option<Box<dyn RuntimeAdapter>> {
    let harness = harnesses::find(&selection.harness)?;
    let channel = harness.channel(&selection.channel)?;
    if config.workspace_directory_mode == Some(WorkspaceDirectoryMode::Isolated)
        && !supports_isolated_runtime(harness.canonical_id, Some(channel.canonical_id))
    {
        return None;
    }
    if !config.acp_config_options.is_empty()
        && (channel.protocol != Protocol::AcpV1
            || !config
                .acp_config_options
                .iter()
                .all(|(id, value)| allowed_extra(harness.canonical_id, id, value)))
    {
        return None;
    }
    if channel.protocol == Protocol::Exec {
        return Some(Box::new(Exec(selection.exec.clone()?)));
    }
    let installation = installation?;
    if installation.harness != harness.canonical_id
        || installation.channel != channel.canonical_id
        || installation.launch_digest != channel.launch_digest()
    {
        return None;
    }
    let launch = Launch {
        harness: harness.canonical_id,
        channel,
        candidates: harness.candidates,
        installation: Some(installation.clone()),
        args: channel.launch_args(config.model.as_deref(), config.reasoning_effort.as_deref()),
        model: config.model.clone(),
        effort: config.reasoning_effort.clone(),
        acp_config_options: config.acp_config_options.clone(),
        workspace_directory_mode: config.workspace_directory_mode,
    };
    Some(match channel.protocol {
        Protocol::ClaudeStream | Protocol::ClaudePty => Box::new(Claude(launch)),
        Protocol::CodexAppServer => Box::new(Codex(launch)),
        Protocol::AcpV1 => Box::new(Acp(launch)),
        Protocol::PiRpc => Box::new(Pi(launch)),
        Protocol::OpenClawGatewayV3 => Box::new(OpenClaw(launch)),
        Protocol::OpenClawOneShot if launch.model.is_none() => Box::new(OpenClaw(launch)),
        Protocol::OpenClawOneShot | Protocol::Exec => return None,
    })
}
