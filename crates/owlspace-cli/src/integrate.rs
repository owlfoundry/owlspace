use clap::{Args, Subcommand};
use owlspace_cli::{
    default_channel,
    state::{
        CredentialIdentity, ProfileAlias, Secret, StateHome,
        integrations::{AssetState, IntegrationExec, IntegrationReport, IntegrationSelection},
    },
};
use owlspace_client::{AgentCredential, ClientError};
use owlspace_types::fleet::AgentConnectExchange;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{Failure, Result, daemon_command, encode, one_time_code, read_secret, scope::Context};

#[derive(Subcommand)]
pub(super) enum Command {
    /// Probe local entry points without starting a harness session.
    Discover,
    /// Configure an existing Agent registration and provision its credential.
    Connect(ConnectArgs),
    /// Inspect cached evidence or explicitly exercise a local channel.
    Qualify {
        #[command(flatten)]
        selection: SelectionArgs,
        /// Run bounded synthetic turns in a temporary working directory (may incur usage).
        #[arg(long)]
        exercise_turn: bool,
    },
    /// Install the scoped Skill and hook files; preserve unowned assets.
    Install(SelectionArgs),
    /// Show asset ownership and content differences without writing.
    Diff,
    /// Check the scoped integration without writing.
    Doctor,
    /// Refresh still-owned, unmodified integration assets.
    Sync,
    /// Remove still-owned, unmodified assets, keeping the Agent credential.
    Uninstall {
        /// Show what would be removed without writing anything.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
pub(super) struct ConnectArgs {
    #[command(flatten)]
    selection: SelectionArgs,
    /// Select the local profile enrolled for this Machine UUID.
    #[arg(long)]
    machine: Option<Uuid>,
    /// Provision from a one-time Agent connection code.
    #[arg(long, conflicts_with_all = ["token_stdin", "agent_secret_stdin", "agent_secret_env"])]
    token: Option<String>,
    /// Read the one-time Agent connection code from stdin.
    #[arg(long, conflicts_with_all = ["agent_secret_stdin", "agent_secret_env"])]
    token_stdin: bool,
    /// Preview the live registration and managed paths without provisioning.
    #[arg(long)]
    dry_run: bool,
    /// Exercise synthetic turns with the configured provider (may incur usage).
    #[arg(long, conflicts_with = "dry_run")]
    exercise_turn: bool,
}

#[derive(Args)]
pub(super) struct SelectionArgs {
    /// Harness ID reported by integrate discover, or exec.
    #[arg(long)]
    harness: Option<String>,
    /// Local executable for custom exec. Never include a secret.
    #[arg(long)]
    exec_bin: Option<String>,
    /// Literal custom exec argument (repeatable). Never include a secret.
    #[arg(long, allow_hyphen_values = true)]
    exec_arg: Vec<String>,
}

impl SelectionArgs {
    fn resolve(self, channel: Option<&str>) -> Result<Option<IntegrationSelection>> {
        let Some(harness) = self.harness else {
            if channel.is_some() || self.exec_bin.is_some() || !self.exec_arg.is_empty() {
                return Err(Failure::input(
                    "harness_required",
                    "Select --harness when specifying integration channel or executable options.",
                ));
            }
            return Ok(None);
        };
        let default = default_channel(&harness).ok_or_else(|| {
            Failure::input(
                "invalid_harness",
                "Select a harness from owlspace integrate discover.",
            )
        })?;
        let selection = IntegrationSelection {
            harness,
            channel: channel.unwrap_or(default).into(),
            exec: match (self.exec_bin, self.exec_arg) {
                (Some(executable), args) => Some(IntegrationExec { executable, args }),
                (None, args) if args.is_empty() => None,
                (None, _) => {
                    return Err(Failure::input(
                        "exec_bin_required",
                        "--exec-arg requires --exec-bin.",
                    ));
                }
            },
        };
        selection.validate().map_err(|_| Failure::input("invalid_integration_selection", "Choose a supported harness and channel. Set --exec-bin only for the exec harness and keep credentials out of exec arguments."))?;
        Ok(Some(selection))
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let command = match command {
        Command::Discover => {
            return Ok(
                owlspace_cli::daemon::discover_harnesses(&StateHome::discover_read_only()?).await?,
            );
        }
        Command::Qualify {
            selection,
            exercise_turn,
        } => {
            let selection = required_selection(selection, context.options.channel.as_deref())?;
            let home = if exercise_turn {
                StateHome::discover()?
            } else {
                StateHome::discover_read_only()?
            };
            let evidence =
                owlspace_cli::daemon::qualify_harness(&home, selection, exercise_turn).await?;
            if exercise_turn {
                let _ = owlspace_cli::daemon::ipc::call(
                    &home,
                    &owlspace_cli::daemon::ipc::Request::Reload {
                        cancel_removal: None,
                    },
                )
                .await;
            }
            return Ok(evidence);
        }
        Command::Connect(args) => return connect(context, args).await,
        command => command,
    };
    let write = matches!(
        command,
        Command::Install(_) | Command::Sync | Command::Uninstall { dry_run: false }
    );
    let home = StateHome::discover_read_only()?;
    let profile = context.profile(&home, write)?;
    let workspace = context
        .options
        .workspace
        .as_deref()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| {
            Failure::input(
                "workspace_required",
                "Specify --workspace with the Workspace UUID for a local integration.",
            )
        })?;
    let agent = agent_id(context)?;
    context.scope.workspace_id = Some(workspace);
    let target = profile.state.integration(
        &profile.alias,
        profile.identity.installation_id,
        workspace,
        agent,
    );
    let doctor = matches!(command, Command::Doctor);
    let report = match command {
        Command::Install(selection) => {
            let selection = selection.resolve(context.options.channel.as_deref())?;
            target.install(selection.as_ref())?
        }
        Command::Sync => target.sync()?,
        Command::Uninstall { dry_run: false } => target.uninstall()?,
        Command::Uninstall { dry_run: true } => {
            let report = target.inspect()?;
            let would_remove: Vec<_> = report
                .files
                .iter()
                .filter(|file| {
                    matches!(
                        file.state,
                        AssetState::Current | AssetState::UpdateAvailable
                    )
                })
                .map(|file| file.path)
                .collect();
            let data = json!({"plan": report, "would_remove": would_remove, "dry_run": true, "skill_drifted": report.skill_drifted});
            return report_result(&report, data, false);
        }
        Command::Diff | Command::Doctor => target.inspect()?,
        Command::Connect { .. } | Command::Discover | Command::Qualify { .. } => unreachable!(),
    };
    let mut data = encode(&report)?;
    if let Some(selection) = target.selection()? {
        data["harness"] = json!(selection.harness);
        data["channel"] = json!(selection.channel);
    }
    report_result(&report, data, doctor)
}

fn agent_id(context: &mut Context<'_>) -> Result<Uuid> {
    let agent = context
        .options
        .agent
        .ok_or_else(|| Failure::input("agent_required", "Specify the registered --agent UUID."))?;
    context.scope.agent_id = Some(agent);
    Ok(agent)
}

fn report_result(report: &IntegrationReport, data: serde_json::Value, doctor: bool) -> Result {
    if report.skill_drifted {
        let paths: Vec<_> = report
            .files
            .iter()
            .filter(|file| matches!(file.state, AssetState::Conflict | AssetState::Drifted))
            .map(|file| file.path)
            .collect();
        return Err(Failure::new(
            3,
            "skill_drifted",
            format!(
                "Preserved unowned or modified integration assets: {}.",
                paths.join(", ")
            ),
        )
        .with_next(
            "Review the paths with owlspace integrate diff before replacing or removing them.",
        )
        .with_data(data));
    }
    if !report.configured {
        return Err(Failure::new(
            3,
            "integration_missing",
            "No local integration is configured for this Agent.",
        )
        .with_next("Run owlspace integrate connect for this Agent.")
        .with_data(data));
    }
    if doctor
        && report
            .files
            .iter()
            .any(|file| file.state == AssetState::Missing)
    {
        return Err(Failure::new(
            3,
            "integration_asset_missing",
            "An integration asset is missing.",
        )
        .with_next("Run owlspace integrate install to restore missing managed files.")
        .with_data(data));
    }
    Ok(data)
}

fn required_selection(args: SelectionArgs, channel: Option<&str>) -> Result<IntegrationSelection> {
    args.resolve(channel)?.ok_or_else(|| {
        Failure::input(
            "harness_required",
            "Specify --harness from owlspace integrate discover.",
        )
    })
}

fn available_harnesses(discovery: &Value) -> Vec<String> {
    discovery["harnesses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|harness| harness["installed"] == true && harness["custom"] == false)
        .filter_map(|harness| harness["harness"].as_str().map(str::to_owned))
        .collect()
}

async fn connect_selection(
    context: &Context<'_>,
    home: &StateHome,
    mut args: SelectionArgs,
) -> Result<IntegrationSelection> {
    if args.harness.is_none() && args.exec_bin.is_none() && args.exec_arg.is_empty() {
        let discovery = owlspace_cli::daemon::discover_harnesses(home).await?;
        let available = available_harnesses(&discovery);
        if available.is_empty() || (available.len() > 1 && !context.options.interactive()) {
            let detected = if available.is_empty() {
                "none".to_owned()
            } else {
                available.join(", ")
            };
            return Err(Failure::input(
                "harness_required",
                format!("Specify --harness. Detected harnesses: {detected}."),
            ));
        }
        args.harness = Some(context.choose("harness", available, String::clone, true)?);
    }
    required_selection(args, context.options.channel.as_deref())
}

async fn connect(context: &mut Context<'_>, args: ConnectArgs) -> Result {
    let ConnectArgs {
        selection,
        machine,
        token,
        token_stdin,
        dry_run,
        exercise_turn,
    } = args;
    let home = StateHome::discover_read_only()?;
    let profile = if let Some(machine) = machine {
        context.machine_profile(&home, machine)?
    } else {
        context.setup_profile(&home, !dry_run)?
    };
    let code = if token.is_some() || (token_stdin && !dry_run) {
        Some(one_time_code(
            token.as_deref(),
            token_stdin,
            context.options.interactive(),
            "Agent connection code: ",
            "owls_aconn_",
        )?)
    } else {
        None
    };
    if context.options.agent_secret_env.is_some() {
        return Err(Failure::input(
            "unsupported_secret_source",
            "Use the hidden prompt or --agent-secret-stdin to provision an Agent credential.",
        ));
    }
    let selection = connect_selection(context, &home, selection).await?;
    let agent = agent_id(context)?;
    let binding = registered_binding(context, &profile, agent, !dry_run).await?;
    if context.options.human_stdout() {
        context.agent_name = binding
            .agents
            .iter()
            .find(|entry| entry.agent_id == agent)
            .map(|entry| entry.name.clone());
    }
    let workspace = binding.workspace_id;
    context.scope.workspace_id = Some(workspace);
    let target = profile.state.integration(
        &profile.alias,
        profile.identity.installation_id,
        workspace,
        agent,
    );
    let report = target.inspect()?;
    let evidence = owlspace_cli::daemon::qualify_harness(&home, selection.clone(), false).await?;
    let mut data = json!({
        "qualification": evidence,
        "dry_run": dry_run,
        "harness": selection.harness,
        "channel": selection.channel,
        "project_support": {"working_directory": true, "runtime_qualified": evidence["qualified_for_unattended"], "mapped_projects": binding.projects.iter().filter(|project| !project.mappings.is_empty()).count(), "default_project": binding.default_project_id.is_some()},
        "managed_root": format!("profiles/{}/integrations/{workspace}/{agent}", profile.alias),
        "manifest": "integrate.json",
        "assets": report,
        "skill_drifted": report.skill_drifted,
    });
    if report.skill_drifted {
        return report_result(&report, data, false);
    }
    if dry_run {
        return Ok(data);
    }
    print_connect_plan(context, &profile.alias, agent, &data);
    if code.is_none() {
        context.confirm("Provision this Agent credential and install its integration assets?")?;
    }
    if exercise_turn {
        let evidence =
            owlspace_cli::daemon::qualify_harness(&home, selection.clone(), true).await?;
        data["project_support"]["runtime_qualified"] = evidence["qualified_for_unattended"].clone();
        data["qualification"] = evidence;
    }
    let secret = provision_secret(context, &profile, workspace, agent, code).await?;
    profile.credentials().put(
        CredentialIdentity::Agent {
            workspace_id: workspace,
            agent_id: agent,
        },
        secret,
    )?;
    let report = target.install(Some(&selection))?;
    data["assets"] = encode(&report)?;
    data["skill_drifted"] = json!(report.skill_drifted);
    crate::upgrade::warn_multiple_origins(&home, &profile.alias, profile.identity.origin());
    data["daemon_reload"] = json!(daemon_command::request_reload(&home, &profile.alias).await);
    report_result(&report, data, false)
}

fn print_connect_plan(context: &Context<'_>, alias: &ProfileAlias, agent: Uuid, data: &Value) {
    if context.options.human_stdout() {
        let name = context
            .agent_name
            .as_deref()
            .map_or_else(|| agent.to_string(), crate::terminal_output::terminal_label);
        eprintln!("Connecting agent {name} on profile {alias}…");
    } else {
        eprintln!(
            "Connect registered Agent: {}",
            json!({"scope": context.scope, "plan": data})
        );
    }
}

async fn provision_secret(
    context: &Context<'_>,
    profile: &crate::scope::SelectedProfile,
    workspace: Uuid,
    agent: Uuid,
    code: Option<Secret>,
) -> Result<Secret> {
    if let Some(code) = code {
        let issued = profile
            .machine()?
            .exchange_agent_connect_code(
                profile.identity.organization_id,
                workspace,
                agent,
                &AgentConnectExchange {
                    code: code.expose().into(),
                },
            )
            .await?;
        if issued.agent_id != agent || !issued.credential.starts_with("owls_agent_") {
            return Err(ClientError::Protocol.into());
        }
        crate::secret_text(&issued.credential)
    } else {
        let secret = read_secret(
            context.options.agent_secret_stdin,
            context.options.interactive(),
            "Agent credential: ",
        )?;
        if !secret.expose().starts_with("owls_agent_") {
            return Err(ClientError::CredentialScope.into());
        }
        profile
            .deployment()?
            .workspace_agent(
                profile.identity.organization_id,
                workspace,
                AgentCredential::new(secret.expose())?,
            )
            .agent_instructions(profile.identity.machine_id, agent)
            .await?;
        Ok(secret)
    }
}

async fn registered_binding(
    context: &Context<'_>,
    profile: &crate::scope::SelectedProfile,
    agent: Uuid,
    write: bool,
) -> Result<owlspace_types::fleet::MachineBinding> {
    let requested = context.options.workspace.as_deref();
    if write && !context.options.interactive() && requested.is_none() {
        return Err(Failure::input(
            "workspace_required",
            "A non-interactive connect requires --workspace.",
        ));
    }
    let workspace_id = requested.and_then(|value| value.parse::<Uuid>().ok());
    let snapshot = profile.bindings().await?;
    let candidates: Vec<_> = snapshot
        .bindings
        .into_iter()
        .filter(|binding| {
            workspace_id.map_or_else(
                || requested.is_none_or(|name| name == binding.workspace_name),
                |id| binding.workspace_id == id,
            )
        })
        .filter(|binding| {
            binding
                .agents
                .iter()
                .any(|candidate| candidate.agent_id == agent)
        })
        .collect();
    if candidates.is_empty() {
        return Err(Failure::new(
            3,
            "agent_not_registered",
            "The Machine's live bindings do not include this Agent in the requested Workspace.",
        )
        .with_next(
            "Register the Agent on this Machine in the OwlSpace PWA, then repeat connect.",
        ));
    }
    context.choose(
        "Workspace",
        candidates,
        |binding| {
            format!(
                "{} ({})",
                binding.workspace_name.escape_debug(),
                binding.workspace_id
            )
        },
        write,
    )
}

pub(super) fn sync_all_profiles(home: &StateHome) -> Result {
    let health = home.sync_integrations()?;
    Ok(json!({"skill_drifted": health.skill_drifted, "warnings": health.warnings.len()}))
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    #[test]
    fn automatic_selection_uses_only_installed_non_custom_harnesses() {
        let discovery = json!({"harnesses":[
            {"harness":"exec","installed":true,"custom":true},
            {"harness":"codex","installed":false,"custom":false},
            {"harness":"claude","installed":true,"custom":false},
        ]});
        assert_eq!(available_harnesses(&discovery), ["claude"]);
    }
}
