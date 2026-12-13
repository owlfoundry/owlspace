use clap::Subcommand;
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
    encode(
        client
            .delivery_input(
                delivery,
                &DeliveryInputQuery {
                    attempt_generation,
                    claim_generation,
                    carrier_epoch,
                    cursor,
                },
            )
            .await?,
    )
}
