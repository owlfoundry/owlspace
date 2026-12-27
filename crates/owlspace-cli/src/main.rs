//! `owlspace` command-line interface.

mod automation;
mod cards;
mod channels;
mod collaboration;
mod connectors;
mod daemon_command;
mod definitions;
mod delivery;
mod files;
mod integrate;
mod local;
mod pages;
mod scope;
mod shortcuts;
mod skills;
mod terminal_output;
mod upgrade;

use std::{
    fs::File,
    io::{self, IsTerminal, Read},
    path::Path,
    process::ExitCode,
};

use clap::{Parser, Subcommand, error::ErrorKind};
use owlspace_cli::state::{ProfileAlias, Secret, StateError};
use owlspace_client::ClientError;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

use scope::Context;
use terminal_output::Output;

#[derive(Parser)]
#[command(name = "owlspace", version, about = "OwlSpace command line")]
struct Cli {
    #[command(flatten)]
    options: Options,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent global command-line flags"
)]
struct Options {
    /// Local deployment profile alias.
    #[arg(long, global = true)]
    profile: Option<ProfileAlias>,
    /// Workspace UUID or unique exact name.
    #[arg(long, global = true)]
    workspace: Option<String>,
    /// Board UUID or unique exact name (Card commands).
    #[arg(long, global = true)]
    board: Option<String>,
    /// Channel or DM UUID, or native channel for an integration.
    #[arg(long, global = true)]
    channel: Option<String>,
    /// Select an Agent identity instead of the human Scoped PAT.
    #[arg(long, global = true, conflicts_with = "pat")]
    agent: Option<Uuid>,
    /// Read the selected Agent's credential from stdin instead of the store.
    #[arg(
        long,
        global = true,
        requires = "agent",
        conflicts_with = "agent_secret_env"
    )]
    agent_secret_stdin: bool,
    /// Name of the environment variable containing the selected Agent's credential.
    #[arg(long, global = true, requires = "agent")]
    agent_secret_env: Option<String>,
    /// Select a locally stored all-surface human Scoped PAT by ID.
    #[arg(long, global = true)]
    pat: Option<Uuid>,
    /// Emit one versioned result envelope to stdout.
    #[arg(long, global = true)]
    json: bool,
    /// Approve the requested confirmation, without supplying missing scope.
    #[arg(long, global = true)]
    yes: bool,
    /// Disable prompts and require explicit scope for writes.
    #[arg(long, global = true)]
    non_interactive: bool,
}

impl Options {
    fn human_stdout(&self) -> bool {
        !self.json && io::stdout().is_terminal()
    }

    fn interactive(&self) -> bool {
        !self.non_interactive && io::stdin().is_terminal() && io::stderr().is_terminal()
    }
}

#[derive(Subcommand)]
enum Command {
    /// Check the deployment's health and Machine capabilities.
    Health {
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        url: String,
    },
    /// Initialize a Machine profile from a one-time enrollment code.
    Enroll(local::Enroll),
    /// Redeem a one-time human Scoped PAT code.
    #[command(subcommand)]
    Auth(local::Auth),
    /// Run or control the per-user Machine daemon.
    Daemon(daemon_command::Daemon),
    /// Check for or install a SHA-256 verified OwlSpace release.
    Upgrade(upgrade::Upgrade),
    /// Remove an owned standalone OwlSpace installation.
    Uninstall {
        /// Explicitly purge local profile data, keeping project directories and external runtimes.
        #[arg(long)]
        purge_data: bool,
    },
    /// Read the local profile, credentials and daemon status without network requests.
    Status,
    /// Diagnose local readiness; probe Core only when requested.
    Doctor {
        #[arg(long)]
        probe: bool,
    },
    /// Inspect or remove local profiles.
    #[command(subcommand)]
    Profile(local::ProfileCommand),
    /// Inspect or publish the local Machine's project directory report.
    #[command(subcommand)]
    Project(local::Project),
    /// Show effective runtime settings or export a local template.
    #[command(subcommand)]
    Config(local::Config),
    /// Discover and manage local Agent runtime integrations.
    #[command(subcommand)]
    Integrate(integrate::Command),
    /// List or sync Skills for a local Agent.
    #[command(subcommand)]
    Skills(skills::Command),
    /// Discover and invoke Workspace connector tools.
    #[command(subcommand)]
    Connectors(connectors::Command),
    /// Use a claimed Agent delivery's fenced input.
    #[command(subcommand)]
    Delivery(delivery::Command),
    /// Transfer and inspect Space Files and Chat Files.
    #[command(subcommand)]
    Fs(files::Command),
    /// Publish and manage Hosted Pages on deployments that support them.
    #[command(subcommand)]
    Page(pages::Command),
    /// Inspect the selected credential's live identity and authority.
    Whoami(collaboration::Identity),
    /// Inspect identity without selecting a Workspace.
    #[command(name = "+whoami")]
    WhoamiShortcut(collaboration::Identity),
    #[command(subcommand)]
    Directory(collaboration::Directory),
    #[command(subcommand)]
    Inbox(collaboration::Inbox),
    #[command(subcommand)]
    WorkspaceProject(collaboration::Project),
    #[command(subcommand)]
    Board(definitions::Board),
    #[command(subcommand)]
    Column(definitions::Column),
    #[command(subcommand)]
    Label(definitions::Label),
    #[command(subcommand)]
    Milestone(definitions::Milestone),
    #[command(subcommand)]
    View(definitions::View),
    /// Read and update Cards.
    #[command(subcommand)]
    Card(cards::Command),
    /// Read and update Channels and their messages.
    #[command(subcommand)]
    Channel(channels::Command),
    /// Manage Schedules and inspect their runs.
    #[command(subcommand)]
    Schedule(automation::Command),
    /// Manage Event Triggers and inspect their runs.
    #[command(subcommand)]
    Trigger(automation::Command),
    /// Send an Agent summary anchored to one Card or automation Run.
    Notify(automation::Notify),
    /// Inspect bindings or instructions. Use the PWA to inspect the full fleet.
    #[command(subcommand)]
    Machine(local::Machine),
}

#[derive(Default, Serialize)]
struct Scope {
    profile: Option<String>,
    origin: Option<String>,
    organization_id: Option<Uuid>,
    machine_id: Option<Uuid>,
    workspace_id: Option<Uuid>,
    board_id: Option<Uuid>,
    card: Option<String>,
    channel_id: Option<Uuid>,
    agent_id: Option<Uuid>,
    pat_id: Option<Uuid>,
}

struct Failure {
    exit: u8,
    reason: &'static str,
    message: String,
    next: Option<&'static str>,
    data: Option<Box<Value>>,
}

type Result<T = Value> = std::result::Result<T, Failure>;

impl Failure {
    fn new(exit: u8, reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            exit,
            reason,
            message: message.into(),
            next: None,
            data: None,
        }
    }

    fn input(reason: &'static str, message: impl Into<String>) -> Self {
        Self::new(2, reason, message)
    }

    fn with_next(mut self, next: &'static str) -> Self {
        self.next = Some(next);
        self
    }

    fn with_data(mut self, data: Value) -> Self {
        self.data = Some(Box::new(data));
        self
    }
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        use ClientError as E;
        let message = error.to_string();
        match error {
            E::InvalidUrl | E::Validation(_) | E::UnsafeFilePath => Self::input("invalid_input", message),
            E::InvalidCredential | E::CredentialScope | E::Auth(_) => Self::new(1, "authorization_failed", message),
            E::Conflict(conflict) | E::KanbanConflict(conflict) => Self::new(1, "conflict", message)
                .with_data(json!({ "current_revision": conflict.current_revision })),
            E::QuotaExceeded(quota) => Self::new(1, "quota_exceeded", message)
                .with_data(json!({ "limit": quota.limit, "current": quota.current })),
            E::NotFound => Self::new(1, "not_found", message),
            E::RateLimited => Self::new(3, "rate_limited", message),
            E::McpAdmissionRejected => Self::new(3, "mcp_admission_rejected", message),
            E::HostedPagesUnavailable => Self::new(3, "capability_unavailable", message),
            E::McpRequestTooLarge => Self::input("mcp_request_too_large", message),
            E::Transport => Self::new(1, "transport_failed", message),
            E::FileIntegrity => Self::new(1, "file_integrity_failed", message),
            E::TargetExists => Self::new(1, "target_exists", message).with_next("Choose another destination or repeat with --force."),
            E::UnknownCommit => Self::new(4, "unknown_commit", message)
                .with_next("Inspect the target and reconcile the outcome before retrying. Do not generate a new operation ID or idempotency key for the same write."),
            _ => Self::new(1, "request_failed", message),
        }
    }
}

impl From<StateError> for Failure {
    fn from(error: StateError) -> Self {
        use StateError as E;
        let message = error.to_string();
        match error {
            E::Client(error) => error.into(),
            E::EnrollmentUncertain { machine_id } | E::PendingEnrollment { machine_id, .. } => Self::new(4, "unknown_commit", message)
                .with_data(json!({"machine_id": machine_id}))
                .with_next("Use enroll with the same origin and --profile, plus --recover-local if the credential was saved. Otherwise reconcile the Machine in the PWA: if committed, revoke the unusable credential, issue a replacement recovery code for that Machine, and use --recover-enrollment; if confirmed not committed, use --discard-pending --yes before starting a new enrollment. Never replay an attempted code."),
            E::CredentialRecoveryUncertain { machine_id } => Self::new(4, "unknown_commit", message)
                .with_data(json!({"machine_id": machine_id}))
                .with_next("Check this Machine's credential status in the PWA. If a replacement credential committed and is unusable locally, revoke it, issue a fresh recovery code for the same Machine, and run enroll --recover-enrollment on this host. Never replay the attempted code."),
            E::PurgeProfile { alias, source } => {
                let mut failure = Self::from(*source);
                failure.message = message;
                failure.next.get_or_insert("Finish any operation on this profile or repair its local state before retrying --purge-data. Keep its recovery records and credentials until reconciled.");
                let mut data = failure.data.take().map_or_else(|| json!({}), |data| *data);
                data["affected_profiles"] = json!([{ "alias": alias }]);
                failure.with_data(data)
            }
            E::ProfileRecoveryPending => Self::new(3, "profile_recovery_pending", message)
                .with_next("Reconcile the pending deliveries before retrying profile removal."),
            E::ProfileLedgerUnreadable => Self::new(3, "profile_ledger_unreadable", message)
                .with_next("Restore access to a valid recovery ledger before retrying profile removal.") ,
            E::EnrollmentMismatch | E::InvalidAlias | E::ProjectSelection => Self::input("invalid_input", message),
            E::AliasCollision => Self::new(1, "profile_alias_collision", message)
                .with_next("Use --profile to choose a different profile name."),
            E::ProfileMissing => Self::input("profile_missing", message),
            E::FileConsentRequired => Self::input("file_consent_required", message)
                .with_next("Use --credential-store file to explicitly allow a user-only credential file."),
            E::CredentialStoreUnavailable | E::CredentialMissing | E::Locked => Self::new(3, "local_state_blocked", message),
            E::ProjectReportCommitted => Self::new(1, "local_save_failed", message)
                .with_next("Inspect the Machine's reported project directories in the PWA and reconcile local state."),
            _ => Self::new(1, "local_state_failed", message),
        }
    }
}

fn encode(value: impl Serialize) -> Result {
    serde_json::to_value(value).map_err(|_| {
        Failure::new(
            1,
            "output_encoding_failed",
            "Could not encode the command result.",
        )
    })
}

fn display(scope: &Scope, output: Output, result: Result, agent: Option<&str>) -> ExitCode {
    let (exit, reasons, next, data) = match result {
        Ok(data) => (0, Vec::new(), None, data),
        Err(err) => {
            eprintln!("{}", err.message);
            if let Some(next) = err.next {
                eprintln!("{next}");
            }
            let data = err.data.map_or(Value::Null, |value| *value);
            (err.exit, vec![err.reason], err.next, data)
        }
    };
    if let Some(stdout) = output.stdout(scope, exit, &reasons, next, &data, agent) {
        println!("{stdout}");
    }
    ExitCode::from(exit)
}

fn read_secret_stdin() -> Result<String> {
    let mut text = String::new();
    io::stdin()
        .take(8193)
        .read_to_string(&mut text)
        .map_err(|_| {
            Failure::input(
                "secret_input_failed",
                "Could not read the secret from stdin.",
            )
        })?;
    Ok(text)
}

fn read_secret(stdin: bool, interactive: bool, prompt: &str) -> Result<Secret> {
    let text = if stdin {
        read_secret_stdin()?
    } else if interactive {
        rpassword::prompt_password(prompt).map_err(|_| {
            Failure::input(
                "secret_input_failed",
                "Could not read a secret from the terminal.",
            )
        })?
    } else {
        return Err(Failure::input(
            "secret_input_required",
            "Use the command's stdin option to supply a secret non-interactively.",
        ));
    };
    secret_text(&text)
}

fn one_time_code(
    value: Option<&str>,
    stdin: bool,
    interactive: bool,
    prompt: &str,
    prefix: &str,
) -> Result<Secret> {
    let code = match value {
        Some(value) => secret_text(value)?,
        None => read_secret(stdin, interactive, prompt)?,
    };
    let valid = |prefix| {
        code.expose()
            .strip_prefix(prefix)
            .is_some_and(|suffix| !suffix.is_empty())
    };
    if valid(prefix) {
        return Ok(code);
    }
    if prefix == "owls_aconn_" && code.expose().starts_with("owls_agent_") {
        return Err(Failure::input(
            "invalid_connect_code",
            "--token accepts a one-time Agent connection code. Use a hidden prompt or --agent-secret-stdin for an existing Agent credential.",
        ));
    }
    Err(Failure::input(
        "invalid_setup_code",
        "Supply a valid one-time code for this command.",
    ))
}

fn secret_text(value: &str) -> Result<Secret> {
    let token = value.trim_end_matches(['\r', '\n']);
    if token.is_empty() || value.len() > 8192 || !token.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(Failure::input(
            "invalid_secret_input",
            "Expected one nonempty secret without whitespace.",
        ));
    }
    Ok(Secret::new(token.into()))
}

fn wire_enum<T: DeserializeOwned>(value: &str) -> std::result::Result<T, String> {
    serde_json::from_value(Value::String(value.replace('-', "_"))).map_err(|err| err.to_string())
}

fn request_file<T: DeserializeOwned>(path: &Path) -> Result<T> {
    // Request files contain the documented public API DTO, not a custom CLI dialect.
    let file = File::open(path).map_err(|_| {
        Failure::input(
            "invalid_request_file",
            "Could not open the JSON request file.",
        )
    })?;
    serde_json::from_reader(file).map_err(|_| {
        Failure::input(
            "invalid_request_file",
            "The request file does not match the required JSON request schema.",
        )
    })
}

impl Command {
    async fn run(self, context: &mut Context<'_>) -> Result {
        match self {
            Self::Health { url } => local::health(context, &url).await,
            Self::Enroll(args) => local::enroll(context, args).await,
            Self::Auth(args) => local::auth(context, args).await,
            Self::Daemon(args) => daemon_command::run(args).await,
            Self::Upgrade(args) => upgrade::run(args, context).await,
            Self::Uninstall { purge_data } => daemon_command::uninstall(context, purge_data).await,
            Self::Status => local::diagnose(context, false, false).await,
            Self::Doctor { probe } => local::diagnose(context, true, probe).await,
            Self::Profile(args) => local::profile(context, args).await,
            Self::Project(args) => local::project(context, args).await,
            Self::Config(args) => local::config(context, args).await,
            Self::Integrate(args) => integrate::run(context, args).await,
            Self::Skills(args) => skills::run(context, args).await,
            Self::Connectors(args) => connectors::run(context, args).await,
            Self::Delivery(args) => delivery::run(context, args).await,
            Self::Fs(args) => files::run(context, args).await,
            Self::Page(args) => pages::run(context, args).await,
            Self::Whoami(args) | Self::WhoamiShortcut(args) => {
                collaboration::whoami(context, args).await
            }
            Self::Directory(args) => collaboration::directory(context, args).await,
            Self::Inbox(args) => collaboration::inbox(context, args).await,
            Self::WorkspaceProject(args) => collaboration::projects(context, args).await,
            Self::Board(args) => definitions::board(context, args).await,
            Self::Column(args) => definitions::column(context, args).await,
            Self::Label(args) => definitions::label(context, args).await,
            Self::Milestone(args) => definitions::milestone(context, args).await,
            Self::View(args) => definitions::view(context, args).await,
            Self::Card(args) => cards::run(context, args).await,
            Self::Channel(args) => channels::run(context, args).await,
            Self::Schedule(args) => {
                automation::run(context, args, automation::Kind::Schedule).await
            }
            Self::Trigger(args) => automation::run(context, args, automation::Kind::Trigger).await,
            Self::Notify(args) => automation::notify(context, args).await,
            Self::Machine(args) => local::machine(context, args).await,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    #[cfg(windows)]
    if args.get(1).is_some_and(|arg| arg == "__pty-helper") {
        return match tokio::task::spawn_blocking(move || {
            owlspace_cli::daemon::pty_helper(args.into_iter().skip(2).collect())
        })
        .await
        {
            Ok(Ok(())) => ExitCode::SUCCESS,
            Ok(Err(err)) => {
                eprintln!("pty helper failed: {}", err.kind());
                ExitCode::FAILURE
            }
            Err(_) => {
                eprintln!("pty helper join failed");
                ExitCode::FAILURE
            }
        };
    }
    let json_output = args
        .iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json");
    let cli = match Cli::try_parse_from(args.iter().cloned()) {
        Ok(cli) => cli,
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            let _ = err.print();
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            // Parser errors may quote a pasted secret in an unexpected argument.
            return display(
                &Scope::default(),
                Output::for_command(json_output, false, None),
                Err(Failure::input(
                    "cli_usage",
                    format!(
                        "Invalid command options ({:?}); see owlspace --help or the command's --help.",
                        err.kind()
                    ),
                )),
                None,
            );
        }
    };
    if matches!(&cli.command, Command::Upgrade(upgrade) if upgrade.needs_helper()) {
        return upgrade::run_helper(args, json_output).await;
    }
    let output = Output::for_command(
        cli.options.json,
        cli.options.human_stdout(),
        Some(&cli.command),
    );
    let mut context = Context {
        options: &cli.options,
        scope: Scope::default(),
        installation_id: None,
        agent_name: None,
    };
    let result = cli.command.run(&mut context).await;
    display(
        &context.scope,
        output,
        result,
        context.agent_name.as_deref(),
    )
}

#[test]
fn command_tree_is_valid() {
    use clap::CommandFactory;

    Cli::command().debug_assert();
}

#[cfg(test)]
mod one_line_tests {
    use super::*;

    #[test]
    fn accepts_one_time_flags_and_rejects_conflicting_secret_sources() {
        for args in [
            &[
                "owlspace",
                "enroll",
                "https://example.test",
                "--token",
                "owls_enroll_test",
            ][..],
            &[
                "owlspace",
                "enroll",
                "https://example.test",
                "--recover-enrollment",
                "--token",
                "owls_enroll_test",
            ],
            &["owlspace", "auth", "exchange", "--code", "owls_setup_test"],
        ] {
            assert!(Cli::try_parse_from(args).is_ok());
        }
        for args in [
            &[
                "owlspace",
                "enroll",
                "https://example.test",
                "--token",
                "owls_enroll_test",
                "--recover-local",
            ][..],
            &[
                "owlspace",
                "auth",
                "exchange",
                "--code",
                "owls_setup_test",
                "--code-stdin",
            ],
            &[
                "owlspace",
                "integrate",
                "connect",
                "--token",
                "owls_aconn_test",
                "--agent-secret-env",
                "AGENT",
            ],
            &[
                "owlspace",
                "integrate",
                "connect",
                "--token-stdin",
                "--agent-secret-stdin",
            ],
        ] {
            assert_eq!(
                Cli::try_parse_from(args).err().unwrap().kind(),
                ErrorKind::ArgumentConflict
            );
        }
    }

    #[test]
    fn rejects_long_lived_credential_in_connect_token_without_echo() {
        let leaked = "owls_agent_private_example";
        let error = one_time_code(Some(leaked), false, false, "", "owls_aconn_")
            .err()
            .unwrap();
        assert_eq!(error.reason, "invalid_connect_code");
        assert!(!error.message.contains(leaked));
        assert!(error.message.contains("--agent-secret-stdin"));
    }

    #[test]
    fn unknown_commit_guidance_separates_pending_enrollment_from_active_recovery() {
        let machine_id = Uuid::new_v4();
        let active = Failure::from(StateError::CredentialRecoveryUncertain { machine_id });
        assert_eq!(active.exit, 4);
        assert_eq!(active.reason, "unknown_commit");
        assert_eq!(
            active.data.as_deref().unwrap()["machine_id"],
            machine_id.to_string()
        );
        let active_next = active.next.unwrap();
        assert!(active_next.contains("--recover-enrollment"));
        assert!(active_next.contains("Never replay"));
        assert!(!active_next.contains("--discard-pending"));
        assert!(!active_next.contains("--recover-local"));

        let pending = Failure::from(StateError::EnrollmentUncertain { machine_id });
        assert_eq!(pending.exit, 4);
        assert_eq!(pending.reason, "unknown_commit");
        assert!(pending.next.unwrap().contains("--discard-pending"));
    }
}
