use std::collections::HashSet;

use owlspace_types::cloud_agents::{
    A13nEnvironmentSelection as Env, AnthropicSessionResource, CloudAgentBinding as Binding,
    CloudCatalogResource, CloudProviderCatalog as Catalog, OpenaiEnvironmentSelection,
};

use crate::auth::{AuthError, Result};

fn has(resources: &[CloudCatalogResource], expected: &str) -> bool {
    resources.iter().any(|resource| resource.id == expected)
}

fn mount_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 63
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn distinct<'a>(values: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    values.into_iter().all(|value| seen.insert(value))
}

fn id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_whitespace)
}

fn valid_resource(resource: &AnthropicSessionResource) -> bool {
    match resource {
        AnthropicSessionResource::GitHubRepository { url, .. } => {
            url::Url::parse(url).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.host_str() == Some("github.com")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
        }
        AnthropicSessionResource::File { file_id, .. } => id(file_id),
        AnthropicSessionResource::MemoryStore {
            memory_store_id, ..
        } => id(memory_store_id),
    }
}

fn valid_a13n_environment(
    selection: &Env,
    environments: &[CloudCatalogResource],
    templates: &[CloudCatalogResource],
) -> bool {
    match selection {
        Env::ThreadInstance { environment_id } | Env::RunExisting { environment_id } => {
            has(environments, environment_id)
        }
        Env::RunFresh { template_id } => has(templates, template_id),
        Env::AgentDefault | Env::RunNone => true,
    }
}

fn valid_openai_environment(
    environment: Option<&OpenaiEnvironmentSelection>,
    templates: &[CloudCatalogResource],
) -> bool {
    match environment {
        Some(OpenaiEnvironmentSelection::Template {
            environment_template_id,
            ..
        }) => has(templates, environment_template_id),
        Some(OpenaiEnvironmentSelection::SelfHosted {
            workspace_directory,
            ..
        }) => !workspace_directory.is_empty(),
        None => true,
    }
}

pub(crate) fn validate_binding(binding: &Binding, catalog: &Catalog) -> Result<()> {
    let valid = match (binding, catalog) {
        (
            Binding::A13nService {
                remote_agent_id,
                revision_id,
                environment,
                extra_environment_mounts,
                browser_ids,
                memory_mounts,
            },
            Catalog::A13nService {
                agents,
                environments,
                environment_templates,
                browsers,
                memories,
                ..
            },
        ) => {
            id(remote_agent_id)
                && agents.iter().any(|agent| {
                    agent.id == *remote_agent_id
                        && revision_id
                            .as_ref()
                            .is_none_or(|revision| has(&agent.revisions, revision))
                })
                && valid_a13n_environment(environment, environments, environment_templates)
                && distinct(
                    extra_environment_mounts
                        .iter()
                        .map(|mount| mount.name.as_str()),
                )
                && extra_environment_mounts.iter().all(|mount| {
                    mount.name != "workspace"
                        && mount_name(&mount.name)
                        && has(environments, &mount.environment_id)
                })
                && distinct(browser_ids.iter().map(String::as_str))
                && browser_ids.iter().all(|browser| has(browsers, browser))
                && distinct(memory_mounts.iter().map(|mount| mount.name.as_str()))
                && distinct(memory_mounts.iter().map(|mount| mount.memory_id.as_str()))
                && memory_mounts
                    .iter()
                    .all(|mount| mount_name(&mount.name) && has(memories, &mount.memory_id))
        }
        (
            Binding::AnthropicManaged {
                remote_agent_id,
                version,
                environment_id,
                vault_ids,
                resources,
            },
            Catalog::AnthropicManaged {
                agents,
                environments,
                vaults,
            },
        ) => {
            id(remote_agent_id)
                && agents.iter().any(|agent| {
                    agent.id == *remote_agent_id
                        && version
                            .is_none_or(|version| version > 0 && agent.versions.contains(&version))
                })
                && id(environment_id)
                && environments
                    .iter()
                    .any(|environment| environment.id == *environment_id)
                && vault_ids.iter().all(|vault| has(vaults, vault))
                && resources
                    .as_ref()
                    .is_none_or(|resources| resources.iter().all(valid_resource))
        }
        (
            Binding::OpenaiAgents {
                remote_agent_id,
                environment,
                vault_ids,
            },
            Catalog::OpenaiAgents {
                agents,
                environment_templates,
                vaults,
            },
        ) => {
            id(remote_agent_id)
                && has(agents, remote_agent_id)
                && valid_openai_environment(environment.as_ref(), environment_templates)
                && vault_ids.iter().all(|vault| has(vaults, vault))
        }
        _ => false,
    };
    valid.then_some(()).ok_or(AuthError::Invalid)
}
