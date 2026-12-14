use clap::Subcommand;
use owlspace_cli::state::{CredentialIdentity, StateError, StateHome, skills::SkillSource};
use owlspace_types::skills::SkillFilter;
use uuid::Uuid;

use crate::{Context, Failure, Result, encode};

#[derive(Subcommand)]
pub(super) enum Command {
    /// List Skills as the Machine operator, or as the Agent for a claimed delivery.
    List {
        /// Use the Agent credential and the named delivery's Personal Skill eligibility.
        #[arg(long)]
        delivery: Option<Uuid>,
    },
    /// Materialize Skills in the selected Agent's private integration directory.
    Sync,
    /// Read a Skill package as the Agent for a claimed delivery.
    Read {
        #[arg(long)]
        delivery: Uuid,
        #[arg(long)]
        skill: Uuid,
    },
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let agent = context
        .options
        .agent
        .ok_or_else(|| Failure::input("agent_required", "Specify the registered --agent UUID."))?;
    context.scope.agent_id = Some(agent);
    let home = StateHome::discover_read_only()?;
    let profile = context.profile(&home, false)?;
    let workspace = context
        .workspace_id(&profile, matches!(command, Command::Sync))
        .await?;
    let delivery_id = match command {
        Command::List { delivery } => delivery,
        Command::Read { delivery, .. } => Some(delivery),
        Command::Sync => None,
    };
    let (token, workspace_only) = if delivery_id.is_some()
        || context.options.agent_secret_stdin
        || context.options.agent_secret_env.is_some()
    {
        (
            context.agent_secret(&profile, workspace, agent)?,
            delivery_id.is_none(),
        )
    } else {
        match profile.credentials().get(CredentialIdentity::Machine) {
            Ok(token) => (token, false),
            Err(StateError::CredentialMissing) => {
                (context.agent_secret(&profile, workspace, agent)?, true)
            }
            Err(error) => return Err(error.into()),
        }
    };
    let source = SkillSource {
        client: profile.deployment()?,
        org: profile.identity.organization_id,
        workspace,
        token,
        delivery_id,
    };
    match command {
        Command::List { .. } => encode(
            source
                .list(workspace_only.then_some(SkillFilter::Workspace))
                .await?,
        ),
        Command::Read { skill, .. } => encode(source.get(skill).await?),
        Command::Sync => encode(
            profile
                .state
                .integration(
                    &profile.alias,
                    profile.identity.installation_id,
                    workspace,
                    agent,
                )
                .sync_skills(source, workspace_only)
                .await?,
        ),
    }
}
