use std::path::PathBuf;

use clap::{Args, Subcommand};
use owlspace_client::{ClientError, RunQuery, WorkspaceClient};
use owlspace_types::{
    automation::AutomationFence,
    kanban::{
        CardIdentifier, CardNotifyRequest, NotifyFence, NotifyRequest, ScheduleRunNotifyRequest,
        TriggerRunNotifyRequest,
    },
};
use uuid::Uuid;

use crate::{
    Failure, Result, cards, encode, request_file,
    scope::{Authority, Context, Workspace, with_workspace},
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Schedule,
    Trigger,
}

#[derive(Subcommand)]
pub(super) enum Command {
    List,
    Show {
        id: Uuid,
    },
    /// Create from a JSON `ScheduleFields` or `EventTriggerFields` request.
    Create {
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        idempotency_key: String,
    },
    /// Update from a JSON `UpdateSchedule` or `UpdateEventTrigger` request with its expected revision.
    Update {
        id: Uuid,
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        idempotency_key: String,
    },
    Delete(Change),
    Pause(Change),
    Resume(Change),
    Run {
        id: Uuid,
    },
    Runs {
        id: Uuid,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        cursor: Option<String>,
    },
}

#[derive(Args)]
pub(super) struct Change {
    id: Uuid,
    #[arg(long)]
    expected_revision: i64,
    #[arg(long)]
    idempotency_key: String,
}

impl Change {
    fn fence(&self) -> AutomationFence {
        AutomationFence {
            expected_revision: self.expected_revision,
        }
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command, kind: Kind) -> Result {
    let write = !matches!(
        command,
        Command::List | Command::Show { .. } | Command::Runs { .. } | Command::Run { .. }
    );
    let workspace = context.workspace(write, Authority::Workspace).await?;
    if write {
        context.announce(if matches!(kind, Kind::Schedule) {
            "Write Schedule"
        } else {
            "Write Event Trigger"
        });
    }
    with_workspace!(&workspace, client => execute(client, command, kind).await)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the two typed automation endpoint mappings in one match"
)]
async fn execute<C>(client: &WorkspaceClient<C>, command: Command, kind: Kind) -> Result {
    match (kind, command) {
        (Kind::Schedule, Command::List) => encode(client.list_schedules().await?),
        (Kind::Trigger, Command::List) => encode(client.list_event_triggers().await?),
        (Kind::Schedule, Command::Show { id }) => encode(client.get_schedule(id).await?),
        (Kind::Trigger, Command::Show { id }) => encode(client.get_event_trigger(id).await?),
        (Kind::Schedule, Command::Run { id }) => encode(client.get_schedule_run(id).await?),
        (Kind::Trigger, Command::Run { id }) => encode(client.get_trigger_run(id).await?),
        (Kind::Schedule, Command::Runs { id, limit, cursor }) => encode(
            client
                .list_schedule_runs(
                    id,
                    &RunQuery {
                        limit,
                        cursor: cursor.as_deref(),
                    },
                )
                .await?,
        ),
        (Kind::Trigger, Command::Runs { id, limit, cursor }) => encode(
            client
                .list_trigger_runs(
                    id,
                    &RunQuery {
                        limit,
                        cursor: cursor.as_deref(),
                    },
                )
                .await?,
        ),
        (
            Kind::Schedule,
            Command::Create {
                request,
                idempotency_key,
            },
        ) => encode(
            client
                .create_schedule(&idempotency_key, &request_file(&request)?)
                .await?,
        ),
        (
            Kind::Trigger,
            Command::Create {
                request,
                idempotency_key,
            },
        ) => encode(
            client
                .create_event_trigger(&idempotency_key, &request_file(&request)?)
                .await?,
        ),
        (
            Kind::Schedule,
            Command::Update {
                id,
                request,
                idempotency_key,
            },
        ) => encode(
            client
                .update_schedule(id, &idempotency_key, &request_file(&request)?)
                .await?,
        ),
        (
            Kind::Trigger,
            Command::Update {
                id,
                request,
                idempotency_key,
            },
        ) => encode(
            client
                .update_event_trigger(id, &idempotency_key, &request_file(&request)?)
                .await?,
        ),
        (Kind::Schedule, Command::Delete(args)) => encode(
            client
                .delete_schedule(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
        (Kind::Trigger, Command::Delete(args)) => encode(
            client
                .delete_event_trigger(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
        (Kind::Schedule, Command::Pause(args)) => encode(
            client
                .pause_schedule(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
        (Kind::Trigger, Command::Pause(args)) => encode(
            client
                .pause_event_trigger(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
        (Kind::Schedule, Command::Resume(args)) => encode(
            client
                .resume_schedule(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
        (Kind::Trigger, Command::Resume(args)) => encode(
            client
                .resume_event_trigger(args.id, &args.idempotency_key, &args.fence())
                .await?,
        ),
    }
}

#[derive(Args)]
pub(super) struct Notify {
    #[command(flatten)]
    anchor: NotifyAnchor,
    #[arg(long)]
    title: Option<String>,
    #[arg(long)]
    summary: String,
    #[arg(long)]
    needs_attention: bool,
    #[arg(long)]
    attempt_generation: Option<i64>,
    #[arg(long)]
    claim_generation: Option<Uuid>,
    #[arg(long)]
    carrier_epoch: Option<i64>,
    #[arg(long)]
    idempotency_key: String,
}

#[derive(Args)]
#[group(id = "notify_anchor", required = true, multiple = false)]
struct NotifyAnchor {
    #[arg(long, value_parser = cards::card_id)]
    card: Option<String>,
    #[arg(long)]
    schedule_run: Option<Uuid>,
    #[arg(long)]
    trigger_run: Option<Uuid>,
}

pub(super) async fn notify(context: &mut Context<'_>, args: Notify) -> Result {
    let Notify {
        anchor,
        title,
        summary,
        needs_attention,
        attempt_generation,
        claim_generation,
        carrier_epoch,
        idempotency_key,
    } = args;
    let request = if let Some(card) = anchor.card {
        if attempt_generation.is_some()
            || claim_generation.is_some()
            || carrier_epoch.is_some()
            || needs_attention
        {
            return Err(Failure::input(
                "notify_fence_not_applicable",
                "A delivery fence and --needs-attention apply only to run notifications.",
            ));
        }
        NotifyRequest::Card(CardNotifyRequest {
            card_id: CardIdentifier::Text(card),
            title,
            summary,
        })
    } else {
        let (Some(attempt_generation), Some(claim_generation)) =
            (attempt_generation, claim_generation)
        else {
            return Err(Failure::input(
                "notify_fence_required",
                "A run notification requires --attempt-generation and --claim-generation.",
            ));
        };
        let fence = NotifyFence {
            attempt_generation,
            claim_generation,
            carrier_epoch,
        };
        if let Some(schedule_run_id) = anchor.schedule_run {
            NotifyRequest::ScheduleRun(ScheduleRunNotifyRequest {
                schedule_run_id,
                title,
                summary,
                needs_attention,
                fence,
            })
        } else {
            let trigger_run_id = anchor
                .trigger_run
                .expect("one notification anchor selected");
            NotifyRequest::TriggerRun(TriggerRunNotifyRequest {
                trigger_run_id,
                title,
                summary,
                needs_attention,
                fence,
            })
        }
    };
    let Workspace::Agent(client) = context.workspace(true, Authority::Agent).await? else {
        return Err(ClientError::CredentialScope.into());
    };
    context.announce("Send Agent notification");
    encode(client.agent_notify(&idempotency_key, &request).await?)
}
