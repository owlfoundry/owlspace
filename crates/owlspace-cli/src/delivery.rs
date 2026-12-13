use clap::Subcommand;
use owlspace_cli::{
    daemon::ipc::{self, DeliveryInputFetched, Request},
    state::StateHome,
};
use owlspace_client::DeliveryInputQuery;
use uuid::Uuid;

use crate::{
    Failure, Result, encode,
    scope::{Authority, Context, Workspace},
};

#[derive(Subcommand)]
pub(super) enum Command {
    /// Read one page of a claimed delivery as its registered Agent.
    Input {
        #[arg(long)]
        delivery: Uuid,
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        attempt_generation: i64,
        #[arg(long)]
        claim_generation: Uuid,
        #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
        carrier_epoch: i64,
        #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
        cursor: Option<i64>,
    },
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let Command::Input {
        delivery,
        attempt_generation,
        claim_generation,
        carrier_epoch,
        cursor,
    } = command;
    let Workspace::Agent(client) = context.workspace(false, Authority::Agent).await? else {
        return Err(Failure::input(
            "agent_required",
            "Delivery input requires the claimed Agent's credential.",
        ));
    };
    let input = client
        .delivery_input(
            delivery,
            &DeliveryInputQuery {
                attempt_generation,
                claim_generation,
                carrier_epoch,
                cursor,
            },
        )
        .await?;
    if let (Ok(home), Some(alias), Some(installation_id), Some(workspace_id), Some(agent_id)) = (
        StateHome::discover_read_only(),
        context
            .scope
            .profile
            .as_deref()
            .and_then(|alias| alias.parse().ok()),
        context.installation_id,
        context.scope.workspace_id,
        context.scope.agent_id,
    ) {
        // Windows ACL verification invokes PowerShell per state path before opening the pipe.
        let ipc_timeout = if cfg!(windows) {
            std::time::Duration::from_secs(10)
        } else {
            std::time::Duration::from_secs(2)
        };
        let _ = tokio::time::timeout(
            ipc_timeout,
            ipc::call(
                &home,
                &Request::DeliveryInputFetched(DeliveryInputFetched {
                    alias,
                    installation_id,
                    workspace_id,
                    agent_id,
                    delivery_id: delivery,
                    attempt_generation,
                    claim_generation,
                    carrier_epoch,
                }),
            ),
        )
        .await;
    }
    encode(input)
}
