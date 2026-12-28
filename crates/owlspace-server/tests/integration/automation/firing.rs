use std::{collections::BTreeSet, sync::Arc};

use owlspace_server::{
    BuiltServer, NEXT_WAKE_AT_HEADER, SchedulerMode, ServerBuilder, ServerConfig, ServerMode,
    authority::WorkspaceScope,
    dispatch::{
        Availability, DeliveryTransport, ExecutionTarget, ExecutorFuture, ManagedAgentExecutor,
        ManagedClaim, Offer, UnavailableReason,
    },
    kanban::{Card, CardAction, CommentContent, CommentEdit, CommentTarget, links::CardLinkScope},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::{Notify, Semaphore};
use tower::ServiceExt as _;

use super::*;
use crate::{common::auth::secret, kanban::rev};

async fn core(url: &str, executor: Option<Executor>) -> BuiltServer {
    let mut builder = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url.to_owned())),
        mode: ServerMode::Core,
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("automation-integration-private")),
        ..ServerConfig::default()
    });
    if let Some(executor) = executor {
        builder = builder.with_managed_agent_executor(executor);
    }
    builder.build_server().await.unwrap()
}

async fn open_carrier(f: &Fixture, agent: &AgentCredentialIssued) {
    let machine = machine(f, agent).await;
    sqlx::query("INSERT INTO machine_credentials (id, organization_id, machine_id, verifier, credential_version)
        SELECT gen_random_uuid(), organization_id, id, decode(repeat('00', 32), 'hex'), credential_version
        FROM machines WHERE id = $1")
        .bind(machine).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO ws_connections (organization_id, workspace_id, kind, principal_id, machine_id,
        credential_version, daemon_generation, gateway_url, state)
        SELECT organization_id, $2, 'machine', id::text, id, credential_version, gen_random_uuid(), 'http://127.0.0.1:1', 'open'
        FROM machines WHERE id = $1")
        .bind(machine).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
}

async fn machine(f: &Fixture, agent: &AgentCredentialIssued) -> Uuid {
    sqlx::query_scalar("SELECT machine_id FROM agents WHERE id=$1")
        .bind(agent.agent_id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

fn once(target_ids: impl Into<Vec<Uuid>>) -> ScheduleFields {
    ScheduleFields {
        timing: Timing::Once {
            once_at: OffsetDateTime::now_utc() - Duration::minutes(1),
        },
        ..definition(target_ids)
    }
}

pub(super) async fn due(f: &Fixture, id: Uuid) -> OffsetDateTime {
    sqlx::query_scalar(
        "UPDATE schedules SET next_run_at = clock_timestamp() - interval '30 seconds'
        WHERE id = $1 RETURNING next_run_at",
    )
    .bind(id)
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

async fn count(f: &Fixture, query: &str, id: Uuid) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(query))
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn tick_until_count(
    f: &Fixture,
    jobs: &owlspace_server::jobs::JobRunner,
    query: &str,
    id: Uuid,
    expected: i64,
) {
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            let outcome = jobs.run_due_jobs(None).await.unwrap();
            if count(f, query, id).await == expected {
                return;
            }
            // Honor short contention backoff without assuming all work is admitted
            // in the tick that visits the end of a fairness scan.
            let millis = outcome.next_wake_at.map_or(50, |wake| {
                (wake - OffsetDateTime::now_utc())
                    .whole_milliseconds()
                    .clamp(10, 250)
            });
            tokio::time::sleep(std::time::Duration::from_millis(
                u64::try_from(millis).unwrap(),
            ))
            .await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("expected {expected} rows for {id}: {query}"));
}

async fn latest_schedule_run(
    f: &Fixture,
    schedule: Uuid,
) -> (Uuid, String, Option<Uuid>, Option<String>) {
    sqlx::query_as(
        "SELECT id, state, selected_agent_id, reason FROM schedule_runs
        WHERE schedule_id = $1 ORDER BY scheduled_for DESC LIMIT 1",
    )
    .bind(schedule)
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn concurrent_due_passes_keep_one_occurrence_and_skip_overlaps() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    open_carrier(&f, &flow).await;
    let jobs = core(&url, None).await.jobs.unwrap();
    let jobs2 = core(&url, None).await.jobs.unwrap();
    let schedules = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let schedule = schedules
        .create(f.scope, caller, &once([flow.agent_id]), "once")
        .await
        .unwrap();
    let (left, right) = tokio::join!(jobs.run_due_jobs(None), jobs2.run_due_jobs(None));
    left.unwrap();
    right.unwrap();
    let configured = schedules.get(f.scope, caller, schedule.id).await.unwrap();
    assert_eq!(
        (configured.state, configured.next_run_at),
        (State::Completed, None)
    );
    let (run, state, selected, _) = latest_schedule_run(&f, schedule.id).await;
    assert_eq!((state.as_str(), selected), ("pending", Some(flow.agent_id)));
    let delivery: (String, Uuid, String) = sqlx::query_as(
        "SELECT state, target_agent_id, route_mode FROM deliveries WHERE schedule_run_id = $1",
    )
    .bind(run)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        (delivery.0.as_str(), delivery.1, delivery.2.as_str()),
        ("offered", flow.agent_id, "greenfield")
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id = $1",
            schedule.id
        )
        .await,
        1
    );

    let recurring = schedules
        .create(f.scope, caller, &definition([flow.agent_id]), "recurring")
        .await
        .unwrap();
    let slot = due(&f, recurring.id).await;
    let (left, right) = tokio::join!(jobs.run_due_jobs(None), jobs2.run_due_jobs(None));
    left.unwrap();
    right.unwrap();
    let configured = schedules.get(f.scope, caller, recurring.id).await.unwrap();
    let origin = configured.interval_origin.unwrap();
    assert_eq!(
        configured.next_run_at,
        Some(origin + Duration::seconds(120))
    );
    let first_slot: OffsetDateTime =
        sqlx::query_scalar("SELECT scheduled_for FROM schedule_runs WHERE schedule_id = $1")
            .bind(recurring.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(first_slot, slot);
    sqlx::query("UPDATE schedules SET next_run_at = clock_timestamp() WHERE id = $1")
        .bind(recurring.id)
        .execute(&f.pool)
        .await
        .unwrap();
    tick_until_count(
        &f,
        &jobs,
        "SELECT count(*) FROM schedule_runs WHERE schedule_id=$1",
        recurring.id,
        2,
    )
    .await;
    let (run, state, selected, _) = latest_schedule_run(&f, recurring.id).await;
    assert_eq!((state.as_str(), selected), ("skipped_overlap", None));
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE schedule_run_id = $1",
            run
        )
        .await,
        0
    );
    let configured = schedules.get(f.scope, caller, recurring.id).await.unwrap();
    assert_eq!(configured.state, State::Active);
    assert_eq!(configured.consecutive_failures, 0);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the same two candidates distinguish three firing outcomes"
)]
async fn falls_back_for_missing_carriers_but_denial_pauses_the_schedule() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let offline = target(&f).await;
    let online = target(&f).await;
    open_carrier(&f, &online).await;
    let schedules = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let choices = [offline.agent_id, online.agent_id];
    let schedule = schedules
        .create(f.scope, caller, &once(choices), "fallback")
        .await
        .unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
    let (_, state, selected, _) = latest_schedule_run(&f, schedule.id).await;
    assert_eq!(
        (state.as_str(), selected),
        ("pending", Some(online.agent_id))
    );

    let no_carrier = schedules
        .create(
            f.scope,
            caller,
            &ScheduleFields {
                failure_limit: 1,
                ..definition([offline.agent_id])
            },
            "offline",
        )
        .await
        .unwrap();
    due(&f, no_carrier.id).await;
    f.jobs.run_due_jobs(None).await.unwrap();
    let (run, state, selected, _) = latest_schedule_run(&f, no_carrier.id).await;
    assert_eq!(
        (state.as_str(), selected),
        ("skipped_no_available_target", None)
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM notifications WHERE anchor_id = $1",
            no_carrier.id
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE schedule_run_id = $1",
            run
        )
        .await,
        0
    );
    let configured = schedules.get(f.scope, caller, no_carrier.id).await.unwrap();
    assert_eq!(
        (configured.state, configured.consecutive_failures),
        (State::Active, 0)
    );

    let denied = schedules
        .create(
            f.scope,
            caller,
            &ScheduleFields {
                failure_limit: 1,
                ..definition(choices)
            },
            "denied",
        )
        .await
        .unwrap();
    due(&f, denied.id).await;
    sqlx::query("DELETE FROM group_machines WHERE machine_id = $1")
        .bind(machine(&f, &offline).await)
        .execute(&f.pool)
        .await
        .unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
    let (run, state, selected, reason) = latest_schedule_run(&f, denied.id).await;
    assert_eq!(
        (state.as_str(), selected, reason.as_deref()),
        ("failed", None, Some("authority_denied"))
    );
    let configured = schedules.get(f.scope, caller, denied.id).await.unwrap();
    assert_eq!(
        (
            configured.state,
            configured.consecutive_failures,
            configured.next_run_at
        ),
        (State::Paused, 1, None)
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE schedule_run_id = $1",
            run
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM notifications WHERE anchor_id = $1 AND category='system'",
            denied.id
        )
        .await,
        2
    );
    assert_eq!(count(&f, "SELECT count(*) FROM audit_events WHERE target_id = $1 AND operation='schedule.circuit_pause'
        AND actor_account_id IS NULL AND actor_principal_id IS NULL", denied.id).await, 1);
}

#[derive(Clone)]
struct Executor {
    handled: BTreeSet<Uuid>,
    offline: Uuid,
    blocked: Option<(Arc<Semaphore>, Arc<Notify>)>,
}

impl ManagedAgentExecutor for Executor {
    fn handles_machine(&self, _: WorkspaceScope, machine: Uuid) -> bool {
        self.handled.contains(&machine)
    }

    fn check_availability(&self, target: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async move {
            if target.machine_id == self.offline {
                if let Some((entered, release)) = &self.blocked {
                    entered.add_permits(1);
                    release.notified().await;
                }
                Availability::Unavailable(UnavailableReason::Offline)
            } else {
                Availability::Available
            }
        })
    }

    fn deliver(&self, _: Offer, _: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        Box::pin(async { DeliveryTransport::Delivered })
    }
}

#[tokio::test]
async fn managed_probe_leaves_locks_free_and_stale_revision_cannot_reserve() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let offline = target(&f).await;
    let online = target(&f).await;
    let choices = [offline.agent_id, online.agent_id];
    let schedules = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let fields = once(choices);
    let schedule = schedules
        .create(f.scope, caller, &fields, "managed")
        .await
        .unwrap();
    let (entered, release) = (Arc::new(Semaphore::new(0)), Arc::new(Notify::new()));
    let offline_machine = machine(&f, &offline).await;
    let online_machine = machine(&f, &online).await;
    let mut executor = Executor {
        handled: BTreeSet::from([offline_machine, online_machine]),
        offline: offline_machine,
        blocked: Some((entered.clone(), release.clone())),
    };
    let jobs = core(&url, Some(executor.clone())).await.jobs.unwrap();
    let pass = tokio::spawn(async move { jobs.run_due_jobs(None).await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(3), entered.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        f.board("Same-Workspace mutation").await;
        schedules
            .update(f.scope, caller, schedule, &fields, "replace-during-probe")
            .await
            .unwrap();
    })
    .await
    .expect("the probe owns neither account nor Workspace/config row locks");
    release.notify_one();
    assert_eq!(pass.await.unwrap().processed, 0);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id = $1",
            schedule.id
        )
        .await,
        0
    );
    executor.blocked = None;
    let jobs = core(&url, Some(executor)).await.jobs.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let (run, state, selected, _) = latest_schedule_run(&f, schedule.id).await;
    assert_eq!(
        (state.as_str(), selected),
        ("pending", Some(online.agent_id))
    );
    let route: (String, Option<Uuid>, i64) = sqlx::query_as(
        "SELECT route_mode, project_id, source_revision FROM deliveries WHERE schedule_run_id = $1",
    )
    .bind(run)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(route, ("managed".into(), None, 2));
}

pub(super) async fn comment(
    f: &Fixture,
    caller: Caller<'_>,
    card: &Card,
    edit: Option<Uuid>,
    key: &str,
) -> owlspace_server::kanban::Committed {
    let origin = "https://owlspace.test".parse().unwrap();
    f.kanban()
        .write_comment(
            None,
            f.scope,
            caller,
            CommentEdit {
                target: edit.map_or(
                    CommentTarget::Create {
                        card: rev(card.id, card.revision),
                    },
                    |id| CommentTarget::Edit {
                        card_id: card.id,
                        comment: rev(id, 1),
                    },
                ),
                idempotency_key: key,
                content: CommentContent {
                    body: key.into(),
                    mentioned_account_ids: BTreeSet::new(),
                    mentioned_agent_ids: BTreeSet::new(),
                    explicit: None,
                },
                link_scope: CardLinkScope {
                    origin: &origin,
                    base_path: "",
                    organization: None,
                    workspace: "default",
                },
                attachments: Vec::new(),
            },
        )
        .await
        .unwrap()
}

pub(super) async fn match_trigger(
    f: &Fixture,
    event: &str,
    candidates: impl Into<Vec<Uuid>>,
) -> Revision {
    EventTriggers::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &EventTriggerFields {
                event_type: event.into(),
                ..trigger(candidates)
            },
            event,
        )
        .await
        .unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise all seven real Kanban source paths in one Workspace"
)]
async fn matches_only_kanban_source_events_and_recovers_after_core_restart() {
    use owlspace_server::{
        channels::{self, Channels},
        kanban::Selection,
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    open_carrier(&f, &flow).await;
    let actor = target(&f).await;
    let caller = human(f.owner);
    let triggers = EventTriggers::new(&f.auth);
    let board = f.board("Origin Board").await;
    let destination = f.board("Destination Board").await;
    let column = f.location(destination, Category::Backlog).await.column.id;
    for event in EVENT_TYPES {
        match_trigger(&f, event, [flow.agent_id]).await;
    }
    let filtered = triggers
        .create(
            f.scope,
            caller,
            &EventTriggerFields {
                event_type: "card.moved".into(),
                board_id: Some(destination),
                to_column_id: Some(column),
                ..trigger([flow.agent_id])
            },
            "entered-destination",
        )
        .await
        .unwrap();
    let excluded = triggers
        .create(
            f.scope,
            caller,
            &EventTriggerFields {
                event_type: "card.commented".into(),
                ..trigger([flow.agent_id, actor.agent_id])
            },
            "self-excluding",
        )
        .await
        .unwrap();
    let card = f.create(caller, board, "All event types").await;
    let created: (Uuid, Option<Uuid>, String, String, Value, String) = sqlx::query_as(
        "SELECT r.source_event_id,
        r.live_event_id, r.instructions, r.state, r.source_event_payload, r.source_actor_kind
        FROM trigger_runs r JOIN workspace_events e ON r.live_event_id = e.event_id
        WHERE r.card_id = $1 AND source_event_type = 'card.created'",
    )
    .bind(card.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(created.1, Some(created.0));
    assert_eq!(created.2, "private trigger instructions");
    assert_eq!(created.3, "pending_selection");
    assert_eq!(created.4["board_id"], json!(board));
    assert_eq!(created.5, "member");

    let card = f
        .move_to(&card, f.location(destination, Category::Backlog).await)
        .await;
    let card = f
        .move_to(&card, f.location(destination, Category::Backlog).await)
        .await;
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1",
            filtered.id
        )
        .await,
        1
    );
    let board_id: Uuid =
        sqlx::query_scalar("SELECT board_id FROM trigger_runs WHERE trigger_id = $1")
            .bind(filtered.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(board_id, destination);
    let posted = comment(&f, Caller::Agent(&actor.credential), &card, None, "posted").await;
    assert!(posted.next_wake_at.is_some());
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1",
            excluded.id
        )
        .await,
        0
    );
    comment(&f, caller, &card, Some(posted.id), "edited").await;
    f.kanban()
        .soft_delete_comment(f.scope, caller, card.id, rev(posted.id, 2))
        .await
        .unwrap();
    let card = f.move_default(&card, Category::Ready).await;
    assert_eq!(count(&f, "SELECT count(*) FROM trigger_runs WHERE source_event_type = 'card.ready_unassigned' AND card_id = $1", card.id).await, 1);

    let assigned = f.create(caller, destination, "Assigned to human").await;
    let principal: Uuid = sqlx::query_scalar(
        "SELECT p.id FROM principals p JOIN members m
        ON (p.organization_id,p.workspace_id,p.member_id)=(m.organization_id,m.workspace_id,m.id)
        WHERE m.account_id=$1 AND m.workspace_id=$2",
    )
    .bind(f.owner)
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    let assigned = f
        .action(
            caller,
            &assigned,
            CardAction::ReplaceAssignees {
                principal_ids: vec![principal],
                execution: Selection::Keep,
            },
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let assigned = f.move_default(&assigned, Category::Ready).await;
    assert_eq!(count(&f, "SELECT count(*) FROM trigger_runs WHERE source_event_type = 'card.ready_unassigned' AND card_id = $1", assigned.id).await, 0);

    let upstream = f.create(caller, board, "Prerequisite").await;
    let upstream = f.move_default(&upstream, Category::Cancelled).await;
    let dependent = f.create(caller, destination, "Dependent").await;
    let dependent = f
        .action(caller, &dependent, CardAction::AddPrerequisite(upstream.id))
        .await
        .unwrap()
        .card
        .unwrap();
    let dependent = f.move_default(&dependent, Category::Ready).await;
    let worker = f.agent(DeliveryPurpose::Work).await;
    grant_machine(&f, worker.agent_id).await;
    let (dependent, _) = f.claim(&dependent, &worker).await;
    f.action(caller, &upstream, CardAction::Reopen)
        .await
        .unwrap();
    assert_eq!(count(&f, "SELECT count(*) FROM trigger_runs WHERE source_event_type = 'card.prerequisite_reopened' AND card_id = $1", dependent.id).await, 1);

    let channels = Channels::new(&f.auth);
    let channel = channels
        .create(
            f.scope,
            channels::Caller::Human(owlspace_server::authority::HumanCaller {
                account_id: f.owner,
            }),
            channels::Kind::Public,
            channels::ChannelFields {
                name: "Progress".into(),
                ..channels::ChannelFields::default()
            },
        )
        .await
        .unwrap();
    let sources: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT source_event_type FROM trigger_runs WHERE workspace_id = $1",
    )
    .bind(f.scope.workspace_id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        sources.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(EVENT_TYPES)
    );
    let total = count(
        &f,
        "SELECT count(*) FROM trigger_runs WHERE workspace_id = $1",
        f.scope.workspace_id,
    )
    .await;
    channels
        .apply(
            f.scope,
            channels::Caller::Human(owlspace_server::authority::HumanCaller {
                account_id: f.owner,
            }),
            channel.channel_id,
            channels::Command::Append {
                expected_thread_epoch: 1,
                content: channels::Content {
                    body: "A Channel message".into(),
                    ..channels::Content::default()
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE workspace_id = $1",
            f.scope.workspace_id
        )
        .await,
        total
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE workspace_id = $1 AND purpose = 'automation'",
            f.scope.workspace_id
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &f,
            "SELECT COALESCE(sum(consecutive), 0)::bigint FROM guard_counters WHERE card_id = $1",
            card.id
        )
        .await,
        0
    );

    let fresh = core(&url, None).await.jobs.unwrap();
    fresh.run_due_jobs(None).await.unwrap();
    fresh.run_due_jobs(None).await.unwrap();
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE workspace_id = $1 AND state = 'pending'",
            f.scope.workspace_id
        )
        .await,
        total
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE workspace_id = $1 AND purpose = 'automation'",
            f.scope.workspace_id
        )
        .await,
        total
    );
}

#[tokio::test]
async fn blocked_card_reservations_survive_gates_and_share_the_loop_guard() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let jobs = core(&url, None).await.jobs.unwrap();
    let flow = target(&f).await;
    let actor = target(&f).await;
    open_carrier(&f, &flow).await;
    let owner = human(f.owner);
    let board = f.board("Loop Guard").await;
    sqlx::query("UPDATE boards SET loop_guard_warning_override = 1, loop_guard_hard_stop_override = 2 WHERE id = $1")
        .bind(board).execute(&f.pool).await.unwrap();
    let card = f.create(owner, board, "Needs input").await;
    let card = f.move_default(&card, Category::Ready).await;
    let gate = f
        .action(
            owner,
            &card,
            CardAction::OpenGate {
                reason: "Waiting for input".into(),
            },
        )
        .await
        .unwrap();
    let card = gate.card.unwrap();
    assert_eq!(card.category, Category::Blocked);
    let trigger = match_trigger(&f, "card.commented", [flow.agent_id]).await;
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            owner,
            &ScheduleFields {
                card_id: Some(card.id),
                ..once([flow.agent_id])
            },
            "blocked",
        )
        .await
        .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(latest_schedule_run(&f, schedule.id).await.1, "pending");

    let actor = Caller::Agent(&actor.credential);
    for key in ["first", "second", "third"] {
        comment(&f, actor, &card, None, key).await;
        jobs.run_due_jobs(None).await.unwrap();
    }
    let counts: (i64, i64) = sqlx::query_as("SELECT count(*) FILTER (WHERE state='pending'), count(*) FILTER (WHERE state='skipped_guard')
        FROM trigger_runs WHERE trigger_id = $1").bind(trigger.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(counts, (2, 1));
    assert_eq!(count(&f, "SELECT count(*) FROM notifications WHERE anchor_id = $1 AND reason IN ('loop_guard_warning','loop_guard_hard_stop')", card.id).await, 2);
    let card = f
        .action(
            owner,
            &card,
            CardAction::ResolveGate {
                expected_gate: gate.gate_id,
                destination: Category::Ready,
                note: None,
            },
        )
        .await
        .unwrap()
        .card
        .unwrap();
    comment(&f, actor, &card, None, "after human reset").await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1 AND state='pending'",
            trigger.id
        )
        .await,
        3
    );
    assert_eq!(latest_schedule_run(&f, schedule.id).await.1, "pending");
    assert_eq!(count(&f, "SELECT count(*) FROM deliveries WHERE card_id = $1 AND purpose='automation' AND state='offered'", card.id).await, 4);
}

#[tokio::test]
async fn external_scheduler_returns_the_earliest_deadline_without_a_future_timer() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    open_carrier(&f, &flow).await;
    let external = core(&url, None).await;
    assert!(external.scheduler.is_none());
    let first = OffsetDateTime::now_utc() + Duration::minutes(10);
    let schedules = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let soon = schedules
        .create(
            f.scope,
            caller,
            &ScheduleFields {
                timing: Timing::Once { once_at: first },
                ..once([flow.agent_id])
            },
            "soon",
        )
        .await
        .unwrap();
    schedules
        .create(
            f.scope,
            caller,
            &ScheduleFields {
                timing: Timing::Once {
                    once_at: first + Duration::minutes(1),
                },
                ..once([flow.agent_id])
            },
            "later",
        )
        .await
        .unwrap();
    let deadline = schedules
        .get(f.scope, caller, soon.id)
        .await
        .unwrap()
        .next_run_at
        .unwrap();
    let response = external
        .router
        .clone()
        .oneshot(
            axum::http::Request::post("/internal/jobs/tick")
                .header("authorization", "Bearer automation-integration-private")
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        OffsetDateTime::parse(
            response.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap(),
            &Rfc3339
        )
        .unwrap(),
        deadline
    );
    assert!(external.drain_worker.is_none());
    let due_at = due(&f, soon.id).await;
    assert!(due_at < OffsetDateTime::now_utc());
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id = $1",
            soon.id
        )
        .await,
        0
    );
    external.jobs.unwrap().run_due_jobs(None).await.unwrap();
    assert_eq!(latest_schedule_run(&f, soon.id).await.1, "pending");
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise due-job ordering and fallback before and after backoff"
)]
async fn availability_timeout_preserves_occurrences_and_does_not_fall_back() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let first = target(&f).await;
    let second = target(&f).await;
    let candidates = [first.agent_id, second.agent_id];
    let first_machine = machine(&f, &first).await;
    let second_machine = machine(&f, &second).await;
    let entered = Arc::new(Semaphore::new(0));
    let mut executor = Executor {
        handled: BTreeSet::from([first_machine, second_machine]),
        offline: first_machine,
        blocked: Some((entered.clone(), Arc::new(Notify::new()))),
    };
    let authorizer = human(f.owner);
    let schedule_fields = once(candidates);
    let schedules = Schedules::new(&f.auth);
    let schedule = schedules
        .create(f.scope, authorizer, &schedule_fields, "timeout schedule")
        .await
        .unwrap();
    let original = schedules
        .get(f.scope, authorizer, schedule.id)
        .await
        .unwrap()
        .next_run_at;
    let trigger = match_trigger(&f, "card.created", candidates).await;
    let board = f.board("Retry preflight").await;
    f.create(authorizer, board, "Retry selection").await;
    let ready_schedule = schedules
        .create(
            f.scope,
            authorizer,
            &once([second.agent_id]),
            "ready schedule",
        )
        .await
        .unwrap();
    let jobs = core(&url, Some(executor.clone())).await.jobs.unwrap();
    let (pass, ()) = tokio::join!(jobs.run_due_jobs(Some(1)), async {
        // Advance only after both remote calls are blocked; keep database setup on real time.
        use std::time::Duration;
        use tokio::time;
        time::timeout(Duration::from_secs(4), entered.acquire_many(2))
            .await
            .unwrap()
            .unwrap()
            .forget();
        time::pause();
        time::advance(Duration::from_secs(21)).await;
        time::resume();
    });
    pass.unwrap();
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id=$1",
            ready_schedule.id
        )
        .await,
        0,
    );
    let pass = jobs.run_due_jobs(Some(1)).await.unwrap();
    assert_eq!(
        latest_schedule_run(&f, ready_schedule.id).await.2,
        Some(second.agent_id)
    );
    assert!(
        pass.next_wake_at
            .is_some_and(|at| at > OffsetDateTime::now_utc())
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id = $1",
            schedule.id
        )
        .await,
        0
    );
    let config = schedules
        .get(f.scope, authorizer, schedule.id)
        .await
        .unwrap();
    assert_eq!(
        (config.next_run_at, config.consecutive_failures),
        (original, 0)
    );
    assert_eq!(count(&f, "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1 AND state = 'pending_selection'
        AND retry_at > clock_timestamp() AND live_event_id IS NOT NULL AND selected_agent_id IS NULL", trigger.id).await, 1);

    let parked: bool =
        sqlx::query_scalar("SELECT retry_at > clock_timestamp() FROM schedules WHERE id=$1")
            .bind(schedule.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(parked);
    sqlx::query("UPDATE schedules SET retry_at=clock_timestamp() WHERE id=$1")
        .bind(schedule.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE trigger_runs SET retry_at = clock_timestamp() WHERE trigger_id = $1")
        .bind(trigger.id)
        .execute(&f.pool)
        .await
        .unwrap();
    executor.blocked = None;
    core(&url, Some(executor))
        .await
        .jobs
        .unwrap()
        .run_due_jobs(None)
        .await
        .unwrap();
    assert_eq!(
        latest_schedule_run(&f, schedule.id).await.2,
        Some(second.agent_id)
    );
    let selected: Uuid = sqlx::query_scalar(
        "SELECT selected_agent_id FROM trigger_runs WHERE trigger_id=$1 AND state='pending'",
    )
    .bind(trigger.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(selected, second.agent_id);
}

#[tokio::test]
async fn write_suspension_defers_without_failing_or_reserving() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let flow = target(&f).await;
    open_carrier(&f, &flow).await;
    let owner = human(f.owner);
    let schedules = Schedules::new(&f.auth);
    let schedule = schedules
        .create(f.scope, owner, &definition([flow.agent_id]), "suspended")
        .await
        .unwrap();
    due(&f, schedule.id).await;
    let trigger = match_trigger(&f, "card.created", [flow.agent_id]).await;
    let board = f.board("Write suspended").await;
    f.create(owner, board, "Commit before suspension").await;
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let pass = f.jobs.run_due_jobs(None).await.unwrap();
    assert!(
        pass.next_wake_at
            .is_some_and(|at| at > OffsetDateTime::now_utc())
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM schedule_runs WHERE schedule_id = $1",
            schedule.id
        )
        .await,
        0
    );
    assert_eq!(count(&f, "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1 AND state = 'pending_selection' AND retry_at > clock_timestamp() + interval '120 seconds' AND write_suspension_retry_at=retry_at", trigger.id).await, 1);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM deliveries WHERE workspace_id = $1",
            f.scope.workspace_id
        )
        .await,
        0
    );
    let parked: bool = sqlx::query_scalar("SELECT retry_at > clock_timestamp() + interval '120 seconds' AND write_suspension_retry_at=retry_at FROM schedules WHERE id=$1")
        .bind(schedule.id).fetch_one(&f.pool).await.unwrap();
    assert!(parked);
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .fence_organization_write(&mut tx, f.scope.organization_id, &[])
        .await
        .unwrap();
    sqlx::query("UPDATE organizations SET name='Restored' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let now = OffsetDateTime::now_utc();
    assert!(
        !owlspace_server::automation::resume_write_suspended(&mut tx, Uuid::new_v4(), now)
            .await
            .unwrap()
    );
    assert!(
        owlspace_server::automation::resume_write_suspended(&mut tx, f.scope.organization_id, now)
            .await
            .unwrap()
    );
    assert!(
        !owlspace_server::automation::resume_write_suspended(&mut tx, f.scope.organization_id, now)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    owlspace_server::jobs::record_committed_wake(now);
    f.jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        latest_schedule_run(&f, schedule.id).await.2,
        Some(flow.agent_id)
    );
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1 AND state = 'pending'",
            trigger.id
        )
        .await,
        1
    );
}

#[tokio::test]
async fn blocking_gate_from_dispatch_arms_a_new_trigger_selection() {
    use owlspace_server::kanban::{Assignment, Selection};
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let flow = target(&f).await;
    let work = f.agent(DeliveryPurpose::Work).await;
    grant_machine(&f, work.agent_id).await;
    open_carrier(&f, &flow).await;
    let owner = human(f.owner);
    let board = f.board("Blocking gate deadline").await;
    let blocked = f.location(board, Category::Blocked).await.column.id;
    let filter = EventTriggerFields {
        event_type: "card.moved".into(),
        board_id: Some(board),
        to_column_id: Some(blocked),
        ..trigger([flow.agent_id])
    };
    let trigger = EventTriggers::new(&f.auth)
        .create(f.scope, owner, &filter, "gate trigger")
        .await
        .unwrap();
    let card = f.create(owner, board, "Expired Work offer").await;
    let card = f
        .action(
            owner,
            &card,
            CardAction::Assign(Assignment {
                add: vec![work.agent_id],
                remove: vec![],
                execution: Selection::Select(work.agent_id),
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let card = f.move_default(&card, Category::Ready).await;
    let changed = sqlx::query(
        "UPDATE deliveries SET pending_since=clock_timestamp() - interval '16 minutes'
        WHERE card_id=$1 AND purpose='work' AND state='pending'",
    )
    .bind(card.id)
    .execute(&f.pool)
    .await
    .unwrap();
    assert_eq!(changed.rows_affected(), 1);
    let first = f.jobs.run_due_jobs(None).await.unwrap();
    let retry: OffsetDateTime = sqlx::query_scalar(
        "SELECT retry_at FROM trigger_runs WHERE trigger_id=$1 AND state='pending_selection'",
    )
    .bind(trigger.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(first.next_wake_at, Some(retry));
    f.jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id = $1 AND state = 'pending'",
            trigger.id
        )
        .await,
        1
    );
}

#[tokio::test]
async fn archived_card_supersedes_reserved_runs_with_their_deliveries() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    open_carrier(&f, &flow).await;
    // The synthetic carrier has no socket in the in-process Gateway. Use a
    // split Core so an unreachable remote Gateway does not invalidate its epoch.
    let jobs = core(&url, None).await.jobs.unwrap();
    let owner = human(f.owner);
    let trigger = match_trigger(&f, "card.created", [flow.agent_id]).await;
    let board = f.board("Archived automation anchor").await;
    let card = f
        .create(owner, board, "Archive after both reservations")
        .await;
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            owner,
            &ScheduleFields {
                card_id: Some(card.id),
                ..definition([flow.agent_id])
            },
            "archived card",
        )
        .await
        .unwrap();
    due(&f, schedule.id).await;
    let offered = "SELECT count(*) FROM deliveries WHERE card_id=$1 AND purpose='automation' AND state='offered'";
    tick_until_count(&f, &jobs, offered, card.id, 2).await;
    f.action(owner, &card, CardAction::Archive).await.unwrap();
    assert_eq!(count(&f, "SELECT count(*) FROM deliveries WHERE card_id=$1 AND purpose='automation' AND state='superseded'", card.id).await, 2);
    assert_eq!(
        count(
            &f,
            "SELECT count(*) FROM trigger_runs WHERE trigger_id=$1 AND state='superseded'
        AND terminal_at IS NOT NULL AND live_event_id IS NULL AND selected_agent_id IS NOT NULL",
            trigger.id
        )
        .await,
        1
    );
    assert_eq!(latest_schedule_run(&f, schedule.id).await.1, "superseded");
    let paused: (String, bool, bool) = sqlx::query_as(
        "SELECT state,next_run_at IS NULL,retry_at IS NULL FROM schedules WHERE id=$1",
    )
    .bind(schedule.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(paused, ("paused".into(), true, true));
    // Simulate a stale active configuration left behind before archival settlement existed.
    sqlx::query("UPDATE schedules SET state='active',next_run_at=clock_timestamp() WHERE id=$1")
        .bind(schedule.id)
        .execute(&f.pool)
        .await
        .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let (_, state, selected, reason) = latest_schedule_run(&f, schedule.id).await;
    assert_eq!(
        (state.as_str(), selected, reason.as_deref()),
        ("superseded", None, Some("anchor_archived"))
    );
}

#[derive(Clone)]
struct IntervalPolicy(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl QuotaPolicy for IntervalPolicy {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }
    fn automation_limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(std::future::ready(Ok(AutomationLimits {
            min_schedule_interval_seconds: self.0.load(std::sync::atomic::Ordering::Relaxed),
            ..AutomationLimits::default()
        })))
    }
}

#[tokio::test]
async fn interval_keeps_its_origin_when_live_policy_floor_increases() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let floor = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(60));
    let (f, _) = server_fixture_with_quota(url, pool, None, IntervalPolicy(floor.clone())).await;
    let agent = target(&f).await;
    let caller = human(f.owner);
    let service = Schedules::new(&f.auth);
    let schedule = service
        .create(
            f.scope,
            caller,
            &ScheduleFields {
                timing: Timing::Interval {
                    interval_seconds: 60,
                },
                ..definition([agent.agent_id])
            },
            "interval with a policy change",
        )
        .await
        .unwrap();
    let origin: OffsetDateTime = sqlx::query_scalar("UPDATE schedules SET interval_origin=statement_timestamp()-interval '90 seconds',
        next_run_at=statement_timestamp()-interval '30 seconds' WHERE id=$1 RETURNING interval_origin")
        .bind(schedule.id).fetch_one(&f.pool).await.unwrap();
    floor.store(600, std::sync::atomic::Ordering::Relaxed);
    f.jobs.run_due_jobs(None).await.unwrap();
    let schedule = service.get(f.scope, caller, schedule.id).await.unwrap();
    assert_eq!(schedule.interval_origin, Some(origin));
    assert_eq!(schedule.next_run_at, Some(origin + Duration::seconds(660)));
}

#[tokio::test]
async fn automation_due_revisits_unlocked_workspace_despite_new_arrivals() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let mut tx = f.auth.begin().await.unwrap();
    let healthy = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            owlspace_server::authority::HumanCaller {
                account_id: f.owner,
            },
            f.scope.organization_id,
            "Healthy schedule queue",
            owlspace_server::authority::DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let enqueue = |scope: owlspace_server::authority::WorkspaceScope, id, age: i32| {
        sqlx::query(
            "INSERT INTO schedules (organization_id,workspace_id,id,name,state,kind,once_at,
             next_run_at,timezone,prompt,authorizer_account_id)
             VALUES ($1,$2,$3,'Due','active','once',statement_timestamp()-$5 * interval '1 minute',
             statement_timestamp()-$5 * interval '1 minute','UTC','Prompt',$4)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .bind(f.owner)
        .bind(age)
        .execute(&f.pool)
    };
    enqueue(f.scope, a, 2).await.unwrap();
    let mut locked = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .execute(&mut *locked)
        .await
        .unwrap();
    let jobs = core(&url, None).await.jobs.unwrap();
    let replica = core(&url, None).await.jobs.unwrap();
    let runs = "SELECT count(*) FROM schedule_runs WHERE schedule_id=$1";
    let before = OffsetDateTime::now_utc();
    let retry = replica
        .run_due_jobs(Some(1))
        .await
        .unwrap()
        .next_wake_at
        .unwrap();
    assert!(
        retry > before && retry <= before + time::Duration::seconds(2),
        "{retry}"
    );
    let deferred: bool =
        sqlx::query_scalar("SELECT retry_at IS NOT NULL FROM schedules WHERE id=$1")
            .bind(a)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(!deferred);
    // B was due within the fairness pass's cutoff, but A is still locked.
    enqueue(healthy, b, 1).await.unwrap();
    jobs.run_due_jobs(Some(1)).await.unwrap();
    assert_eq!(count(&f, runs, b).await, 1);
    assert_eq!(count(&f, runs, a).await, 0);
    locked.commit().await.unwrap();
    // Each arrival is newer than the cursor and was due before its tick began.
    // A moving cutoff would spend every batch on a new arrival and strand A.
    for _ in 0..4 {
        enqueue(healthy, Uuid::new_v4(), 0).await.unwrap();
        replica.run_due_jobs(Some(1)).await.unwrap();
    }
    assert_eq!(count(&f, runs, a).await, 1);
}
