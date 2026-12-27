use std::{collections::BTreeSet, path::PathBuf, time::Duration};

use clap::{Args, Subcommand, ValueEnum};
use owlspace_cli::state::{
    CredentialIdentity, CredentialStoreMode, EnrollmentOptions, LocalProject,
    MAX_PROJECT_DIRECTORIES, ProfileAlias, Secret, StateError, StateHome, StoredPat,
    merge_runtime_config,
};
use owlspace_client::{MachineCredential, OwlSpaceClient, deployment_origin};
use owlspace_types::{
    auth::PatExchange,
    fleet::{AgentRuntimeConfig, ProjectDirectory},
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    Failure, Result, daemon_command, encode, one_time_code,
    scope::{Authority, Context, SelectedProfile, with_workspace},
};

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum StoreMode {
    Auto,
    Os,
    File,
}

impl From<StoreMode> for CredentialStoreMode {
    fn from(value: StoreMode) -> Self {
        match value {
            StoreMode::Auto => Self::Auto,
            StoreMode::Os => Self::Os,
            StoreMode::File => Self::File,
        }
    }
}

#[derive(Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Clap enforces mutually exclusive recovery flags"
)]
pub(super) struct Enroll {
    origin: String,
    #[arg(long, value_enum, default_value = "auto")]
    credential_store: StoreMode,
    #[arg(long)]
    machine_name: Option<String>,
    /// Supply a one-time enrollment code.
    #[arg(long, conflicts_with_all = ["token_stdin", "recover_local", "discard_pending"])]
    token: Option<String>,
    /// Read the one-time enrollment code from stdin.
    #[arg(long)]
    token_stdin: bool,
    /// Activate a journaled enrollment using its already-saved credential.
    #[arg(long, conflicts_with_all = ["token_stdin", "machine_name", "credential_store"])]
    recover_local: bool,
    /// Replace a revoked or pending Machine credential using a fresh recovery code.
    #[arg(long, conflicts_with_all = ["recover_local", "machine_name", "credential_store"])]
    recover_enrollment: bool,
    /// Forget a journaled attempt only after confirming it did not commit in Core.
    #[arg(long, conflicts_with_all = ["recover_local", "recover_enrollment", "token_stdin", "machine_name", "credential_store"])]
    discard_pending: bool,
}

#[derive(Subcommand)]
pub(super) enum Auth {
    Exchange {
        #[arg(long, value_enum, default_value = "auto")]
        credential_store: StoreMode,
        /// Supply a one-time PAT exchange code.
        #[arg(long, conflicts_with = "code_stdin")]
        code: Option<String>,
        /// Read the one-time exchange code from stdin.
        #[arg(long)]
        code_stdin: bool,
        /// Explicitly permit a local development deployment over loopback HTTP.
        #[arg(long)]
        allow_loopback_http: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum ProfileCommand {
    List,
    /// Set the default CLI profile for commands that allow implicit selection.
    Use {
        #[arg(required_unless_present = "clear", conflicts_with = "clear")]
        alias: Option<ProfileAlias>,
        /// Clear the default profile.
        #[arg(long)]
        clear: bool,
    },
    /// Remove local state without revoking the remote registration.
    Remove {
        alias: ProfileAlias,
        /// Also delete the user-owned runtime overrides for this profile.
        #[arg(long)]
        purge_data: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum Project {
    List,
    Add {
        path: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    Remove {
        project: String,
    },
}

#[derive(Clone, Copy, Subcommand)]
pub(super) enum Config {
    Show,
    Export {
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub(super) enum Machine {
    /// Read this profile's Machine binding projection, using its Machine Credential.
    Bindings,
    /// Read authorized instructions, using a Workspace Agent or all-surface Scoped PAT.
    Instructions {
        /// Read a specific Machine's instructions instead of the enrolled Machine's.
        #[arg(long)]
        machine: Option<Uuid>,
        /// Read instructions for this Agent on the selected Machine.
        #[arg(long)]
        target_agent: Option<Uuid>,
        /// Read Workspace instructions instead of Machine instructions.
        #[arg(long, conflicts_with_all = ["machine", "target_agent"])]
        workspace_only: bool,
    },
}

const FLEET_GUIDANCE: &str = "Use the PWA to inspect the full authorized fleet.";
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) async fn health(context: &mut Context<'_>, url: &str) -> Result {
    let client = OwlSpaceClient::new(url)?;
    context.scope.origin = Some(client.base_url().to_string());
    let (health, capabilities) = tokio::try_join!(client.health(), client.capabilities())?;
    Ok(json!({"health": health, "capabilities": capabilities}))
}

fn consent_to_file(context: &Context<'_>, mode: StoreMode) -> Result<bool> {
    // Only macOS and Windows build a native credential backend. On Linux the operator
    // may explicitly choose a file or consent to Auto's fallback at the terminal.
    if matches!(mode, StoreMode::Auto)
        && !cfg!(any(target_os = "macos", target_os = "windows"))
        && context.options.interactive()
        && !context.options.yes
    {
        context
            .confirm("No OS credential backend is configured. Use a private credential file?")?;
        return Ok(true);
    }
    Ok(false)
}

pub(super) async fn enroll(context: &mut Context<'_>, args: Enroll) -> Result {
    let mut alias = context
        .options
        .profile
        .clone()
        .unwrap_or_else(|| "default".parse().expect("valid built-in profile alias"));
    let origin = deployment_origin(&args.origin)?;
    context.scope.profile = Some(alias.to_string());
    context.scope.origin = Some(origin.to_string());
    if args.recover_local {
        let home = StateHome::discover_read_only()?;
        if home.enrollment_origin(&alias)? != origin.as_str() {
            return Err(StateError::EnrollmentMismatch.into());
        }
        context.announce("Recover local enrollment");
        let profile = home.recover_enrollment(&alias)?.profile()?;
        context.record_profile(&alias, &profile);
        return activation(&home, &alias, profile).await;
    }
    if args.discard_pending {
        let home = StateHome::discover_read_only()?;
        let pending = home.pending_enrollment_profile(&alias)?;
        if pending.origin() != origin.as_str() {
            return Err(StateError::EnrollmentMismatch.into());
        }
        context.record_profile(&alias, &pending);
        context.announce("Discard pending enrollment locally");
        context.confirm("Confirm in the PWA that this Machine enrollment did not commit. Discard its local journal?")?;
        home.discard_uncommitted_enrollment(&alias, pending.machine_id)?;
        return Ok(json!({"discarded_pending": true, "machine_id": pending.machine_id}));
    }
    if args.recover_enrollment {
        return recover_enrollment_command(context, &args, origin.as_str()).await;
    }
    let file_consent = consent_to_file(context, args.credential_store)?;
    let code = one_time_code(
        args.token.as_deref(),
        args.token_stdin,
        context.options.interactive(),
        "Enrollment code: ",
        "owls_enroll_",
    )?;
    let home = StateHome::discover()?;
    let automatic_alias = context.options.profile.is_none();
    if automatic_alias {
        alias = home
            .enrollment_alias(origin.as_str(), &code)
            .map_err(|error| enrollment_failure(context, error))?;
        context.scope.profile = Some(alias.to_string());
    }
    let default_name = if args.machine_name.is_none() {
        machine_hostname().await
    } else {
        None
    };
    let options = EnrollmentOptions {
        alias: &alias,
        automatic_alias,
        origin: origin.as_str(),
        organization_id: None,
        name: args
            .machine_name
            .as_deref()
            .or(default_name.as_deref())
            .unwrap_or(alias.as_str()),
        backend: args.credential_store.into(),
        file_consent,
        recovery_machine_id: None,
    };
    let state = home
        .enroll_from_code(&options, &code, |approval| {
            context.scope.organization_id = Some(approval.organization_id);
            context.announce("Enroll Machine");
        })
        .await
        .map_err(|error| enrollment_failure(context, error))?;
    let profile = state.profile()?;
    context.record_profile(&alias, &profile);
    activation(&home, &alias, profile).await
}

async fn recover_enrollment_command(
    context: &mut Context<'_>,
    args: &Enroll,
    origin: &str,
) -> Result {
    let explicit_alias = context.options.profile.clone();
    context.scope.profile = explicit_alias.as_ref().map(ToString::to_string);
    let code = one_time_code(
        args.token.as_deref(),
        args.token_stdin,
        context.options.interactive(),
        "Replacement recovery code: ",
        "owls_enroll_",
    )?;
    let home = StateHome::discover_read_only()?;
    let (matched_alias, state) = home
        .recover_machine_from_code(
            explicit_alias.as_ref(),
            origin,
            &code,
            |matched_alias, approval| {
                context.scope.profile = Some(matched_alias.to_string());
                context.scope.organization_id = Some(approval.organization_id);
                context.scope.machine_id = approval.recovery_machine_id;
                context.announce("Recover Machine enrollment");
            },
        )
        .await
        .map_err(|error| enrollment_failure(context, error))?;
    let profile = state.profile()?;
    context.record_profile(&matched_alias, &profile);
    activation(&home, &matched_alias, profile).await
}

fn enrollment_failure(context: &mut Context<'_>, error: StateError) -> Failure {
    if let StateError::PendingEnrollment {
        alias,
        origin,
        machine_id,
    } = &error
    {
        context.scope.profile = Some(alias.to_string());
        context.scope.origin = Some(origin.clone());
        context.scope.machine_id = Some(*machine_id);
        context.scope.organization_id = None;
    } else if let StateError::EnrollmentUncertain { machine_id }
    | StateError::CredentialRecoveryUncertain { machine_id } = &error
    {
        context.scope.machine_id = Some(*machine_id);
    }
    error.into()
}

async fn machine_hostname() -> Option<String> {
    let mut command = tokio::process::Command::new("hostname");
    command
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(1), command.output())
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| clean_hostname(&String::from_utf8_lossy(&output.stdout)))
        .flatten()
}

fn clean_hostname(value: &str) -> Option<String> {
    let safe: String = value.chars().filter(|c| !c.is_control()).collect();
    let name: String = safe.trim().chars().take(128).collect();
    (!name.is_empty()).then_some(name)
}

async fn activation(
    home: &StateHome,
    alias: &ProfileAlias,
    profile: owlspace_cli::state::Profile,
) -> Result {
    crate::upgrade::warn_multiple_origins(home, alias, profile.origin());
    let mut data = encode(profile)?;
    data["daemon_reload"] = json!(daemon_command::request_reload(home, alias).await);
    Ok(data)
}

pub(super) async fn auth(context: &mut Context<'_>, command: Auth) -> Result {
    let Auth::Exchange {
        credential_store,
        code,
        code_stdin,
        allow_loopback_http,
    } = command;
    let home = StateHome::discover_read_only()?;
    let profile = context.setup_profile(&home, true)?;
    let deployment = profile.deployment()?;
    if deployment.base_url().scheme() != "https" && !allow_loopback_http {
        return Err(Failure::input(
            "https_required",
            "PAT exchange requires HTTPS (use --allow-loopback-http for local development).",
        ));
    }
    let file_consent = consent_to_file(context, credential_store)?;
    let code = one_time_code(
        code.as_deref(),
        code_stdin,
        context.options.interactive(),
        "PAT exchange code: ",
        "owls_setup_",
    )?;
    context.announce("Exchange PAT code");
    let backend = profile
        .state
        .pat_backend(credential_store.into(), file_consent)?;
    let issued = deployment
        .exchange_pat_code(&PatExchange {
            code: code.expose().into(),
        })
        .await?;
    let pat = StoredPat {
        metadata: issued.pat,
        backend,
    };
    let data = encode(&pat)?;
    if profile
        .state
        .save_pat(
            profile.identity.installation_id,
            pat,
            Secret::new(issued.token),
        )
        .is_err()
    {
        return Err(Failure::new(
            1,
            "pat_issued_local_save_failed",
            "Core issued a PAT, but it could not be saved locally.",
        )
        .with_next("Reconcile or revoke the issued PAT in the PWA before requesting another code.")
        .with_data(data));
    }
    Ok(data)
}

pub(super) async fn profile(context: &mut Context<'_>, command: ProfileCommand) -> Result {
    let home = StateHome::discover_read_only()?;
    match command {
        ProfileCommand::List => {
            let active = home.config()?.active_profile;
            let profiles = home.profiles()?.into_iter().map(|alias| {
                let profile = home.profile(&alias)?.profile()?;
                let selected = active.as_deref() == Some(alias.as_str());
                Ok(if context.options.json {
                    json!({"alias": alias, "active": selected, "profile": profile})
                } else {
                    json!({"alias": alias, "active": selected, "name": profile.name, "origin": profile.origin(), "organization_id": profile.organization_id, "machine_id": profile.machine_id})
                })
            }).collect::<Result<Vec<_>>>()?;
            Ok(json!({"profiles": profiles}))
        }
        ProfileCommand::Use { alias, .. } => {
            if context
                .options
                .profile
                .as_ref()
                .is_some_and(|profile| Some(profile) != alias.as_ref())
            {
                return Err(Failure::input(
                    "profile_mismatch",
                    "The profile argument and --profile do not match.",
                ));
            }
            if let Some(alias) = &alias {
                context.scope.profile = Some(alias.to_string());
            }
            let profile = home.set_active_profile(alias.as_ref())?;
            if let (Some(alias), Some(profile)) = (&alias, &profile) {
                context.record_profile(alias, profile);
            }
            Ok(json!({"active_profile": alias}))
        }
        ProfileCommand::Remove { alias, purge_data } => {
            if context
                .options
                .profile
                .as_ref()
                .is_some_and(|selected| selected != &alias)
            {
                return Err(Failure::input(
                    "profile_mismatch",
                    "The profile argument and --profile do not match.",
                ));
            }
            let profile = home.profile(&alias)?.profile()?;
            context.record_profile(&alias, &profile);
            context.confirm(if purge_data {
                "Remove this local profile, its stored credentials, and user-owned agents.local.toml? Remote credentials are not revoked."
            } else {
                "Remove this local profile and its stored credentials? User-owned agents.local.toml is kept. Remote credentials are not revoked."
            })?;
            context.announce(if purge_data {
                "Remove local profile and purge runtime overrides"
            } else {
                "Remove local profile"
            });
            daemon_command::remove_profile(&home, &alias, profile.installation_id, purge_data)
                .await?;
            Ok(
                json!({"removed": alias.as_str(), "runtime_overrides": if purge_data { "purged" } else { "preserved" }, "remote_revocation": "not_attempted", "next_action": "Revoke obsolete remote credentials in the PWA."}),
            )
        }
    }
}

pub(super) async fn diagnose(context: &mut Context<'_>, doctor: bool, probe: bool) -> Result {
    let home = StateHome::discover_read_only()?;
    let mut daemon = daemon_command::status(&home).await?;
    if doctor {
        daemon_command::check_linger(&mut daemon).await;
        if !context.options.json {
            daemon_command::print_linger_hint(&daemon);
        }
    }
    let upgrade = crate::upgrade::status(&home)?;
    if context.options.profile.is_none()
        && home.profiles()?.is_empty()
        && home.config()?.active_profile.is_none()
    {
        let data = json!({"daemon": daemon, "upgrade": upgrade, "integrations": home.integration_health(None), "profile": observation("missing", "profile_missing", Some("Enroll a Machine profile."))});
        return if doctor {
            Err(
                Failure::new(3, "profile_missing", "No enrolled profile found.")
                    .with_next("Enroll a Machine profile.")
                    .with_data(data),
            )
        } else {
            Ok(data)
        };
    }
    let profile = context.profile(&home, false)?;
    let credentials = profile.credentials();
    let credential = credentials
        .get(CredentialIdentity::Machine)
        .map_err(Failure::from)
        .and_then(|secret| Ok(MachineCredential::new(secret.expose())?));
    let loader = profile.state.synced_agents()?;
    let local = profile.state.local_agents()?;
    let live = daemon["profiles"].as_array().and_then(|profiles| {
        profiles
            .iter()
            .find(|entry| entry["alias"] == profile.alias.as_str())
    });
    let carrier = if daemon["state"] == "running" {
        live.map_or_else(|| json!("inactive"), |entry| entry["condition"].clone())
    } else {
        json!("not_running")
    };
    let connected = carrier_connected(live);
    let data = json!({
        "installation": {"version": env!("CARGO_PKG_VERSION"), "executable": std::env::current_exe().ok()},
        "daemon": daemon,
        "upgrade": upgrade,
        "integrations": home.integration_health(Some(&profile.alias)),
        "profile": profile.identity,
        "credential": {"backend": credentials.backend(), "available": credential.is_ok(), "observation": if credential.is_ok() {
            observation("available", "credential_found", None)
        } else { observation("blocked", "credential_unavailable", Some("Unlock the credential store or repair the enrollment.")) }},
        "binding": {"version": loader.as_ref().map(|value| value.binding_version), "carrier": carrier},
        "adapter": {"local_override": local.is_some(), "remote_desired": loader.is_some(), "state": "untested"},
        "project": observation("untested", "no_active_route", None),
        "ready_to_receive": false,
        "ledger": {"delivery_count": profile.state.ledger()?.delivery_count()},
    });
    if probe {
        return diagnose_probe(&profile, data).await;
    }
    if doctor {
        if let Err(error) = credential {
            return Err(error.with_data(data));
        }
        if daemon["state"] != "running" {
            return Err(Failure::new(
                3,
                "daemon_unavailable",
                "The Machine daemon is not running.",
            )
            .with_next("Start it with owlspace daemon or owlspace daemon start.")
            .with_data(data));
        }
        if !connected {
            return Err(Failure::new(
                3,
                "carrier_unavailable",
                "No active carrier is reported for the selected profile.",
            )
            .with_next("Check daemon status and use doctor --probe to check Core reachability.")
            .with_data(data));
        }
    }
    Ok(data)
}

async fn diagnose_probe(profile: &SelectedProfile, mut data: serde_json::Value) -> Result {
    let deployment = profile.deployment()?;
    let (health, capabilities, bindings) = tokio::join!(
        bounded(deployment.health()),
        bounded(deployment.capabilities()),
        bounded(profile.bindings()),
    );
    data["probe"] = json!({
        "health": probe_observation(&health),
        "capabilities": probe_observation(&capabilities),
        "bindings": probe_observation(&bindings),
        "binding_version": bindings.as_ref().ok().map(|snapshot| snapshot.binding_version),
    });
    if let Some(error) = health
        .err()
        .or_else(|| capabilities.err())
        .or_else(|| bindings.err())
    {
        return Err(error.with_data(data));
    }
    Ok(data)
}

fn carrier_connected(live: Option<&serde_json::Value>) -> bool {
    live.and_then(|entry| entry["carriers"].as_array())
        .is_some_and(|carriers| {
            carriers
                .iter()
                .any(|carrier| carrier["epoch"].as_i64().is_some_and(|epoch| epoch > 0))
        })
}

fn observation(state: &str, reason: &str, next: Option<&str>) -> serde_json::Value {
    json!({"state": state, "reason": reason, "observed_at": null, "next_action": next})
}

async fn bounded<T, E: Into<Failure>>(
    future: impl Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    tokio::time::timeout(PROBE_TIMEOUT, future)
        .await
        .map_err(|_| {
            Failure::new(
                3,
                "probe_timed_out",
                "A read-only probe exceeded its five-second deadline.",
            )
        })?
        .map_err(Into::into)
}

fn probe_observation<T>(result: &Result<T>) -> serde_json::Value {
    match result {
        Ok(_) => observation("reachable", "probe_succeeded", None),
        Err(error) => observation("failed", error.reason, error.next),
    }
}

pub(super) async fn config(context: &mut Context<'_>, command: Config) -> Result {
    let home = StateHome::discover_read_only()?;
    let profile = context.profile(&home, matches!(command, Config::Export { .. }))?;
    match command {
        Config::Show => {
            let synced = profile.state.synced_agents()?.unwrap_or_default();
            let local = profile.state.local_agents()?.unwrap_or_default();
            let workspace = context
                .options
                .workspace
                .as_ref()
                .map(|scope| {
                    if let Ok(id) = scope.parse::<Uuid>() {
                        return Ok(id);
                    }
                    let matching = synced
                        .workspace_names
                        .iter()
                        .filter_map(|(id, name)| (scope == name).then_some(*id))
                        .collect();
                    context.choose("local Workspace", matching, Uuid::to_string, false)
                })
                .transpose()?;
            context.scope.workspace_id = workspace;
            let ids: BTreeSet<_> = local
                .workspaces
                .keys()
                .chain(synced.configs.workspaces.keys())
                .copied()
                .collect();
            let mut agents = Vec::new();
            for id in ids
                .into_iter()
                .filter(|id| workspace.is_none_or(|requested| *id == requested))
            {
                let local_agents = local.workspaces.get(&id);
                let remote_agents = synced.configs.workspaces.get(&id);
                let keys: BTreeSet<_> = local_agents
                    .into_iter()
                    .chain(remote_agents)
                    .flat_map(|agents| agents.keys())
                    .collect();
                for agent in keys {
                    let config = merge_runtime_config(
                        local_agents.and_then(|map| map.get(agent)),
                        remote_agents.and_then(|map| map.get(agent)),
                        &AgentRuntimeConfig::default(),
                    );
                    agents.push(json!({"workspace_id": id, "agent_id": agent, "effective": config.config, "config_source": config.source}));
                }
            }
            Ok(json!({"agents": agents}))
        }
        Config::Export { force } => {
            context.announce("Export local Agent configuration");
            profile
                .state
                .export_local_agents_pinned(profile.identity.installation_id, force)?;
            let reload = daemon_command::request_reload(&home, &profile.alias).await;
            Ok(
                json!({"profile": profile.alias.as_str(), "file": "agents.local.toml", "daemon_reload": reload}),
            )
        }
    }
}

pub(super) async fn machine(context: &mut Context<'_>, command: Machine) -> Result {
    match command {
        Machine::Bindings => {
            let home = StateHome::discover_read_only()?;
            let profile = context.profile(&home, false)?;
            Ok(json!({"snapshot": profile.bindings().await?, "fleet_guidance": FLEET_GUIDANCE}))
        }
        Machine::Instructions {
            machine,
            target_agent,
            workspace_only,
        } => {
            let workspace = context.workspace(false, Authority::Workspace).await?;
            let id = machine
                .or(context.scope.machine_id)
                .expect("selected profile has a Machine ID");
            if !workspace_only {
                context.scope.machine_id = Some(id);
            }
            let instructions = with_workspace!(&workspace, client => {
                if workspace_only { client.workspace_instructions().await? }
                else if let Some(agent) = target_agent { client.agent_instructions(id, agent).await? }
                else { client.machine_instructions(id).await? }
            });
            Ok(json!({"instructions": instructions.instructions, "fleet_guidance": FLEET_GUIDANCE}))
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "share the Machine and scope resolution across project commands"
)]
pub(super) async fn project(context: &mut Context<'_>, command: Project) -> Result {
    let home = StateHome::discover_read_only()?;
    let write = !matches!(command, Project::List);
    let profile = context.profile(&home, write)?;
    let managed = write && daemon_command::daemon_manages(&home, &profile.alias).await?;
    let workspace = if let Some(requested) = context.options.workspace.as_deref().filter(|_| write)
    {
        let id = context.workspace_id(&profile, true).await?;
        if requested.parse::<Uuid>().is_ok()
            && !profile
                .bindings()
                .await?
                .bindings
                .iter()
                .any(|binding| binding.workspace_id == id)
        {
            return Err(Failure::input(
                "workspace_not_bound",
                "The Machine is not attached to the selected Workspace.",
            ));
        }
        Some(id)
    } else {
        None
    };
    match command {
        Project::List => encode(profile.state.projects()?),
        Project::Add { path, name } => {
            let path = path.canonicalize().map_err(|_| {
                Failure::input(
                    "invalid_project_path",
                    "Project path must identify an existing directory.",
                )
            })?;
            let name = name.or_else(|| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            });
            let name = name.filter(|name| {
                !name.trim().is_empty()
                    && name.chars().count() <= 128
                    && !name.chars().any(char::is_control)
            });
            let name = name.ok_or_else(|| {
                Failure::input(
                    "invalid_project_name",
                    "Specify a nonempty project name up to 128 characters.",
                )
            })?;
            let directory = path.to_str().filter(|path| {
                path.len() <= owlspace_types::fleet::MAX_PROJECT_PATH_BYTES
                    && !path.chars().any(char::is_control)
            });
            let directory = directory.filter(|_| path.is_dir()).ok_or_else(|| {
                Failure::input(
                    "invalid_project_path",
                    "Project path must be an existing directory with a UTF-8 path of at most 2,048 bytes.",
                )
            })?;
            let project = LocalProject {
                workspace_id: workspace,
                directory: ProjectDirectory {
                    name,
                    path: directory.into(),
                },
            };
            context.announce("Publish Machine project directories");
            let edit = |projects: &mut Vec<LocalProject>| {
                if projects.len() >= MAX_PROJECT_DIRECTORIES
                    || projects
                        .iter()
                        .any(|other| other.directory.path == project.directory.path)
                {
                    return Err(StateError::ProjectSelection);
                }
                projects.push(project.clone());
                Ok(project)
            };
            let added = if managed {
                profile
                    .state
                    .stage_projects(profile.identity.installation_id, edit)
                    .await?
            } else {
                profile
                    .state
                    .update_projects(&profile.machine()?, profile.identity.installation_id, edit)
                    .await?
            };
            let mut data = encode(added)?;
            data["daemon_reload"] =
                json!(daemon_command::request_reload(&home, &profile.alias).await);
            Ok(data)
        }
        Project::Remove { project } => {
            let is_id = project.parse::<Uuid>();
            let match_paths: BTreeSet<_> = if let Ok(id) = is_id {
                let snapshot = profile.bindings().await?;
                snapshot
                    .bindings
                    .into_iter()
                    .filter(|binding| workspace.is_none_or(|id| id == binding.workspace_id))
                    .flat_map(|binding| binding.projects)
                    .filter(|project| project.project_id == id)
                    .flat_map(|project| project.mappings.into_values())
                    .collect()
            } else {
                BTreeSet::from([project])
            };
            let selections = profile
                .state
                .projects()?
                .into_iter()
                .filter(|entry| {
                    workspace.is_none_or(|id| {
                        entry.workspace_id.is_none_or(|configured| configured == id)
                    }) && (match_paths.contains(&entry.directory.path)
                        || (is_id.is_err() && match_paths.contains(&entry.directory.name)))
                })
                .collect();
            let selected = context.choose(
                "project",
                selections,
                |entry| {
                    format!(
                        "{} ({})",
                        entry.directory.name.escape_debug(),
                        entry.directory.path.escape_debug()
                    )
                },
                true,
            )?;
            context.announce("Remove from Machine project directory report");
            let edit = |projects: &mut Vec<LocalProject>| {
                let index = projects
                    .iter()
                    .position(|entry| {
                        entry.directory == selected.directory
                            && entry.workspace_id == selected.workspace_id
                    })
                    .ok_or(StateError::ProjectSelection)?;
                Ok(projects.remove(index))
            };
            let removed = if managed {
                profile
                    .state
                    .stage_projects(profile.identity.installation_id, edit)
                    .await?
            } else {
                profile
                    .state
                    .update_projects(&profile.machine()?, profile.identity.installation_id, edit)
                    .await?
            };
            let mut data = encode(removed)?;
            data["daemon_reload"] =
                json!(daemon_command::request_reload(&home, &profile.alias).await);
            Ok(data)
        }
    }
}
