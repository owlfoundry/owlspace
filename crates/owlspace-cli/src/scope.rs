use std::io::{self, Write};

use owlspace_cli::state::{
    CredentialIdentity, Profile, ProfileAlias, ProfileState, Secret, StateHome,
};
use owlspace_client::{
    AgentCredential, ClientError, MachineClient, MachineCredential, OwlSpaceClient, ScopedPat,
    WorkspaceClient,
};
use owlspace_types::{auth::PatSurface, fleet::MachineBindingSnapshot};
use uuid::Uuid;

use crate::{Failure, Options, Result, Scope, read_secret, secret_text};

pub(super) struct Context<'a> {
    pub options: &'a Options,
    pub scope: Scope,
    pub installation_id: Option<Uuid>,
    pub agent_name: Option<String>,
}

pub(super) struct SelectedProfile {
    pub alias: ProfileAlias,
    pub state: ProfileState,
    pub identity: Profile,
}

impl SelectedProfile {
    pub fn deployment(&self) -> Result<OwlSpaceClient> {
        Ok(OwlSpaceClient::new(self.identity.origin())?)
    }

    pub fn credentials(&self) -> owlspace_cli::state::CredentialStore {
        self.state.credentials_for(&self.identity)
    }

    pub fn machine(&self) -> Result<MachineClient> {
        let secret = self.credentials().get(CredentialIdentity::Machine)?;
        Ok(self
            .deployment()?
            .machine(MachineCredential::new(secret.expose())?))
    }

    pub async fn bindings(&self) -> Result<MachineBindingSnapshot> {
        let snapshot = self.machine()?.get_bindings().await?;
        if snapshot.organization_id != self.identity.organization_id
            || snapshot.machine_id != self.identity.machine_id
        {
            return Err(ClientError::Protocol.into());
        }
        Ok(snapshot)
    }
}

pub(super) enum Workspace {
    Agent(WorkspaceClient<AgentCredential>),
    Pat(WorkspaceClient<ScopedPat>),
}

// Both identities share the same typed endpoint methods. Agent-only and PAT-only
// operations explicitly match the credential variant before making a request.
macro_rules! with_workspace {
    ($workspace:expr, $client:ident => $body:expr) => {
        match $workspace {
            $crate::scope::Workspace::Agent($client) => $body,
            $crate::scope::Workspace::Pat($client) => $body,
        }
    };
}
pub(super) use with_workspace;

#[derive(Clone, Copy)]
pub(super) enum Authority {
    Workspace,
    Agent,
    Human,
}

impl Context<'_> {
    pub fn record_profile(&mut self, alias: &ProfileAlias, profile: &Profile) {
        self.installation_id = Some(profile.installation_id);
        self.scope.profile = Some(alias.to_string());
        self.scope.origin = Some(profile.origin().into());
        self.scope.organization_id = Some(profile.organization_id);
        self.scope.machine_id = Some(profile.machine_id);
    }

    pub fn profile(&mut self, home: &StateHome, write: bool) -> Result<SelectedProfile> {
        self.resolve_profile(home, write, false)
    }

    pub fn setup_profile(&mut self, home: &StateHome, write: bool) -> Result<SelectedProfile> {
        self.resolve_profile(home, write, true)
    }

    pub fn machine_profile(&mut self, home: &StateHome, machine: Uuid) -> Result<SelectedProfile> {
        if let Some(alias) = self.options.profile.clone() {
            self.scope.profile = Some(alias.to_string());
            let state = home.profile(&alias)?;
            let identity = state.profile()?;
            if identity.machine_id != machine {
                return Err(Failure::input(
                    "machine_profile_mismatch",
                    "The explicit --profile does not match --machine.",
                ));
            }
            self.record_profile(&alias, &identity);
            return Ok(SelectedProfile {
                alias,
                state,
                identity,
            });
        }
        self.scope.machine_id = Some(machine);
        let mut selected = None;
        for alias in home.profiles()? {
            let state = home.profile(&alias)?;
            let identity = state.profile()?;
            if identity.machine_id == machine {
                if selected.is_some() {
                    return Err(Failure::input(
                        "machine_profile_ambiguous",
                        "Multiple local profiles match --machine. Select one explicitly with --profile.",
                    ));
                }
                selected = Some(SelectedProfile {
                    alias,
                    state,
                    identity,
                });
            }
        }
        let profile = selected.ok_or_else(|| {
            Failure::input(
                "machine_profile_missing",
                "No enrolled local profile matches --machine.",
            )
        })?;
        self.record_profile(&profile.alias, &profile.identity);
        Ok(profile)
    }

    fn resolve_profile(
        &mut self,
        home: &StateHome,
        write: bool,
        allow_implicit: bool,
    ) -> Result<SelectedProfile> {
        if write && !allow_implicit && !self.options.interactive() && self.options.profile.is_none()
        {
            return Err(Failure::input(
                "profile_required",
                "A non-interactive write requires --profile.",
            ));
        }
        let alias = if let Some(alias) = &self.options.profile {
            alias.clone()
        } else if let Some(active) = home.config()?.active_profile {
            active.parse()?
        } else {
            let profiles = home.profiles()?;
            self.choose("profile", profiles, ProfileAlias::to_string, write)?
        };
        self.scope.profile = Some(alias.to_string());
        let state = home.profile(&alias)?;
        let identity = state.profile()?;
        self.record_profile(&alias, &identity);
        Ok(SelectedProfile {
            alias,
            state,
            identity,
        })
    }

    pub async fn workspace_id(&mut self, profile: &SelectedProfile, write: bool) -> Result<Uuid> {
        let requested = self.options.workspace.as_deref();
        if write && !self.options.interactive() && requested.is_none() {
            return Err(Failure::input(
                "workspace_required",
                "A non-interactive Workspace write requires --workspace.",
            ));
        }
        let id = if let Some(id) = requested.and_then(|value| value.parse::<Uuid>().ok()) {
            id
        } else {
            let bindings = profile.bindings().await?;
            let matches = bindings
                .bindings
                .into_iter()
                .filter(|binding| requested.is_none_or(|name| name == binding.workspace_name))
                .collect();
            self.choose(
                "Workspace",
                matches,
                |binding| {
                    format!(
                        "{} ({})",
                        binding.workspace_name.escape_debug(),
                        binding.workspace_id
                    )
                },
                write,
            )?
            .workspace_id
        };
        self.scope.workspace_id = Some(id);
        Ok(id)
    }

    pub fn agent_secret(
        &self,
        profile: &SelectedProfile,
        workspace: Uuid,
        agent: Uuid,
    ) -> Result<Secret> {
        let secret = if self.options.agent_secret_stdin {
            read_secret(true, false, "")?
        } else if let Some(env) = &self.options.agent_secret_env {
            secret_text(&std::env::var(env).map_err(|_| {
                Failure::input(
                    "agent_secret_missing",
                    "The requested Agent secret environment variable is unavailable.",
                )
            })?)?
        } else {
            profile.credentials().get(CredentialIdentity::Agent {
                workspace_id: workspace,
                agent_id: agent,
            })?
        };
        if !secret.expose().starts_with("owls_agent_") {
            return Err(ClientError::CredentialScope.into());
        }
        Ok(secret)
    }

    pub async fn workspace(&mut self, write: bool, authority: Authority) -> Result<Workspace> {
        if matches!(authority, Authority::Agent) && self.options.agent.is_none() {
            return Err(Failure::input(
                "agent_required",
                "This command requires an explicit --agent and Agent credential.",
            ));
        }
        if matches!(authority, Authority::Human) && self.options.agent.is_some() {
            return Err(ClientError::CredentialScope.into());
        }
        let home = StateHome::discover_read_only()?;
        let profile = self.profile(&home, write)?;
        let workspace = self.workspace_id(&profile, write).await?;
        let deployment = profile.deployment()?;
        let organization = profile.identity.organization_id;
        if let Some(agent) = self.options.agent {
            self.scope.agent_id = Some(agent);
            let secret = self.agent_secret(&profile, workspace, agent)?;
            return Ok(Workspace::Agent(deployment.workspace_agent(
                organization,
                workspace,
                AgentCredential::new(secret.expose())?,
            )));
        }
        let pat = self.pat(&profile, Some(workspace), write)?;
        Ok(Workspace::Pat(deployment.workspace_pat(
            organization,
            workspace,
            pat,
        )?))
    }

    pub fn pat(
        &mut self,
        profile: &SelectedProfile,
        workspace: Option<Uuid>,
        write: bool,
    ) -> Result<ScopedPat> {
        let candidates: Vec<_> = profile
            .state
            .pats()?
            .into_iter()
            .filter(|pat| {
                pat.metadata.organization_id == profile.identity.organization_id
                    && pat.metadata.surface == PatSurface::All
                    && workspace.is_none_or(|id| {
                        pat.metadata
                            .workspaces
                            .iter()
                            .any(|entry| entry.workspace_id == id)
                    })
                    && self.options.pat.is_none_or(|id| id == pat.metadata.id)
            })
            .collect();
        if candidates.is_empty() {
            return Err(Failure::new(1, "pat_unavailable", "No matching all-surface Scoped PAT is stored for this scope.")
                .with_next("Select a provisioned --pat, run owlspace auth exchange, or explicitly select an authorized --agent where supported."));
        }
        let selected = self.choose("PAT", candidates, |pat| pat.metadata.id.to_string(), write)?;
        self.scope.pat_id = Some(selected.metadata.id);
        let secret = profile.state.pat_secret(&profile.identity, &selected)?;
        Ok(ScopedPat::new(secret.expose(), &selected.metadata)?)
    }

    pub async fn board<C>(&mut self, client: &WorkspaceClient<C>, write: bool) -> Result<Uuid> {
        let requested = self.options.board.as_deref();
        if write && !self.options.interactive() && requested.is_none() {
            return Err(Failure::input(
                "board_required",
                "A non-interactive write to a Board route requires --board.",
            ));
        }
        let id = if let Some(id) = requested.and_then(|value| value.parse::<Uuid>().ok()) {
            id
        } else {
            let boards = client
                .list_boards()
                .await?
                .into_iter()
                .filter(|board| requested.is_none_or(|name| name == board.fields.name))
                .collect();
            self.choose(
                "Board",
                boards,
                |board| format!("{} ({})", board.fields.name.escape_debug(), board.id),
                write,
            )?
            .id
        };
        self.scope.board_id = Some(id);
        Ok(id)
    }

    pub fn channel(&mut self) -> Result<Uuid> {
        let channel = self
            .options
            .channel
            .as_deref()
            .ok_or_else(|| {
                Failure::input(
                    "channel_required",
                    "This command requires an explicit --channel UUID.",
                )
            })?
            .parse()
            .map_err(|_| {
                Failure::input(
                    "invalid_channel",
                    "--channel must be a Channel or DM UUID for this command.",
                )
            })?;
        self.scope.channel_id = Some(channel);
        Ok(channel)
    }

    pub fn choose<T>(
        &self,
        kind: &str,
        mut matches: Vec<T>,
        label: impl Fn(&T) -> String,
        write: bool,
    ) -> Result<T> {
        if matches.len() == 1 {
            return Ok(matches.swap_remove(0));
        }
        if matches.is_empty() {
            return Err(Failure::input(
                "scope_missing",
                format!("No matching {kind}; specify the exact name or ID."),
            ));
        }
        if !write || !self.options.interactive() {
            return Err(Failure::input(
                "scope_ambiguous",
                format!(
                    "Multiple {kind} matches; select one explicitly: {}.",
                    matches.iter().map(label).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
        eprintln!("Select a {kind}:");
        for (index, item) in matches.iter().enumerate() {
            eprintln!("  {}: {}", index + 1, label(item));
        }
        eprint!("Selection: ");
        let index = read_line()?
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|index| index.checked_sub(1));
        if let Some(index) = index.filter(|index| *index < matches.len()) {
            return Ok(matches.swap_remove(index));
        }
        Err(Failure::input(
            "scope_ambiguous",
            "Select one of the listed results.",
        ))
    }

    pub fn confirm(&self, prompt: &str) -> Result<()> {
        if self.options.yes {
            return Ok(());
        }
        if !self.options.interactive() {
            return Err(Failure::input(
                "confirmation_required",
                "This operation requires --yes without a terminal.",
            ));
        }
        eprint!("{prompt} [y/N] ");
        if read_line()?.trim().eq_ignore_ascii_case("y") {
            return Ok(());
        }
        Err(Failure::new(3, "not_confirmed", "Operation not confirmed."))
    }

    pub fn announce(&self, action: &str) {
        eprintln!(
            "{action}: {}",
            serde_json::to_value(&self.scope).expect("scope only contains JSON primitives")
        );
    }
}

fn read_line() -> Result<String> {
    let failure = || Failure::input("prompt_failed", "Could not read a terminal selection.");
    io::stderr().flush().map_err(|_| failure())?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|_| failure())?;
    Ok(line)
}
