use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use clap::{Args, Subcommand};
use owlspace_cli::state::{
    CredentialIdentity, StateHome,
    integrations::{
        AssetState, HARNESS_CHANNELS, IntegrationExec, IntegrationReport, IntegrationSelection,
    },
};
use owlspace_client::{AgentCredential, ClientError};
use serde_json::json;
use tokio::{io::AsyncReadExt, process::Command as Process, task::JoinSet, time::timeout};
use uuid::Uuid;

use crate::{Failure, Result, daemon_command, encode, read_secret, scope::Context};

#[derive(Subcommand)]
pub(super) enum Command {
    /// Probe local entry points without starting a harness session.
    Discover,
    /// Configure an existing Agent registration and provision its credential.
    Connect {
        #[command(flatten)]
        selection: SelectionArgs,
        /// Preview the live registration and managed paths without provisioning.
        #[arg(long)]
        dry_run: bool,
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
        let (_, channels) = HARNESS_CHANNELS
            .iter()
            .find(|(name, _)| *name == harness)
            .ok_or_else(|| {
                Failure::input(
                    "invalid_harness",
                    "Select a harness from owlspace integrate discover.",
                )
            })?;
        let selection = IntegrationSelection {
            harness,
            channel: channel.unwrap_or(channels[0]).into(),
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
        Command::Discover => return discover().await,
        Command::Connect { selection, dry_run } => {
            return connect(context, selection, dry_run).await;
        }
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
        Command::Connect { .. } | Command::Discover => unreachable!(),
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

async fn connect(context: &mut Context<'_>, args: SelectionArgs, dry_run: bool) -> Result {
    if context.options.agent_secret_env.is_some() {
        return Err(Failure::input(
            "unsupported_secret_source",
            "Use the hidden prompt or --agent-secret-stdin to provision an Agent credential.",
        ));
    }
    let selection = args
        .resolve(context.options.channel.as_deref())?
        .ok_or_else(|| {
            Failure::input(
                "harness_required",
                "Specify --harness from owlspace integrate discover.",
            )
        })?;
    let home = StateHome::discover_read_only()?;
    let profile = context.profile(&home, !dry_run)?;
    let agent = agent_id(context)?;
    let binding = registered_binding(context, &profile, agent, !dry_run).await?;
    let workspace = binding.workspace_id;
    context.scope.workspace_id = Some(workspace);
    let target = profile.state.integration(
        &profile.alias,
        profile.identity.installation_id,
        workspace,
        agent,
    );
    let report = target.inspect()?;
    let mut data = json!({
        "dry_run": dry_run,
        "harness": selection.harness,
        "channel": selection.channel,
        "project_support": {"working_directory": true, "runtime_qualified": false, "mapped_projects": binding.project_mappings.len(), "default_project": binding.default_project.is_some()},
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
    eprintln!(
        "Connect registered Agent: {}",
        json!({"scope": context.scope, "plan": data})
    );
    context.confirm("Provision this Agent credential and install its integration assets?")?;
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
    data["daemon_reload"] = json!(daemon_command::request_reload(&home, &profile.alias).await);
    report_result(&report, data, false)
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

fn paths(harness: &str) -> Option<PathBuf> {
    let names: &[&str] = if harness == "cursor" {
        &["cursor-agent", "cursor"]
    } else {
        &[harness]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path).filter(|dir| dir.is_absolute()) {
        for name in names {
            let candidate = dir.join(name);
            let candidates = if cfg!(windows) {
                vec![
                    candidate.with_extension("exe"),
                    candidate.with_extension("cmd"),
                    candidate.with_extension("bat"),
                ]
            } else {
                vec![candidate]
            };
            if let Some(path) = candidates.into_iter().find(|path| executable(path)) {
                return Some(path);
            }
        }
    }
    None
}

fn executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        metadata.is_file()
    })
}

async fn version(path: &Path) -> Option<String> {
    // Do not run a batch script through Win32's implicit cmd.exe command-line parser.
    if cfg!(windows)
        && !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(OsStr::new("exe")))
    {
        return None;
    }
    timeout(Duration::from_secs(2), async {
        let mut child = Process::new(path)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(512)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        child.wait().await.ok()?.success().then_some(())?;
        String::from_utf8_lossy(&bytes)
            .split_whitespace()
            .find_map(|token| {
                let token = token.trim_start_matches('v');
                let digits = token.split_once('-').map_or(token, |(digits, _)| digits);
                (digits.len() <= 32
                    && digits.split('.').count() >= 2
                    && digits.split('.').all(|part| {
                        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
                    }))
                .then(|| digits.to_owned())
            })
    })
    .await
    .ok()
    .flatten()
}

async fn discover() -> Result {
    let mut probes = JoinSet::new();
    for &(harness, channels) in HARNESS_CHANNELS {
        probes.spawn(async move {
            let entry = (harness != "exec").then(|| paths(harness)).flatten();
            let version = match &entry {
                Some(entry) => version(entry).await,
                None => None,
            };
            (harness, json!({"harness": harness, "installed": entry.is_some(), "entry_point": entry, "version": version, "candidate_channels": channels, "custom": harness == "exec"}))
        });
    }
    let mut results = Vec::new();
    while let Some(result) = probes.join_next().await {
        results.push(result.map_err(|_| {
            Failure::new(
                4,
                "discovery_interrupted",
                "A local harness probe did not complete.",
            )
        })?);
    }
    results.sort_unstable_by_key(|(name, _)| *name);
    Ok(json!({"harnesses": results.into_iter().map(|(_, value)| value).collect::<Vec<_>>() }))
}

pub(super) fn sync_all_profiles(home: &StateHome) -> Result {
    let health = home.sync_integrations()?;
    Ok(json!({"skill_drifted": health.skill_drifted, "warnings": health.warnings.len()}))
}
