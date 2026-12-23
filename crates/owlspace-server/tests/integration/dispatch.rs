use std::time::Duration;

use owlspace_server::{
    authority::HumanCaller,
    channels::{
        self, Channel, ChannelFields, Channels, Content, Kind, Participant, PostingPolicy, Role,
    },
    dispatch::{
        DispatchObserver, DispatchPolicies, GuardOverrides, RateLimit, RatePolicy, ThresholdSource,
    },
    kanban::{
        AssignedAgentAttention, Assignment, BoardChange, BoardFields, Caller, Card, CardAction,
        Category, Command, CommentContent, CommentEdit, CommentTarget, Selection,
        links::CardLinkScope,
    },
};
use owlspace_types::fleet::{AgentCredentialIssued, DeliveryPurpose};
use uuid::Uuid;

use crate::{
    common,
    kanban::{Fixture, fixture, human, rev},
};

// The synthetic Machine starts empty and registers one Agent in Fixture::agent.
const FIXTURE_BINDING_VERSION: i64 = 1;

fn account(f: &Fixture) -> HumanCaller {
    HumanCaller {
        account_id: f.owner,
    }
}

async fn agent(f: &Fixture, purpose: DeliveryPurpose) -> AgentCredentialIssued {
    let agent = f.agent(purpose).await;
    sqlx::query("UPDATE agents SET permissions=array_append(permissions,'dispatch') WHERE id=$1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT a.organization_id,a.workspace_id,g.id,a.machine_id FROM agents a JOIN groups g USING (organization_id,workspace_id)
        WHERE a.id=$1 AND g.name='default'")
        .bind(agent.agent_id).execute(&f.pool).await.unwrap();
    agent
}

async fn channel(f: &Fixture, kind: Kind, name: &str) -> Channel {
    Channels::new(&f.auth)
        .create(
            f.scope,
            channels::Caller::Human(account(f)),
            kind,
            ChannelFields {
                default_response_agent_id: None,
                name: name.into(),
                topic: String::new(),
                instructions: String::new(),
                project_id: None,
                posting_policy: PostingPolicy::AllMembers,
                loop_guard_warning_override: None,
                loop_guard_hard_stop_override: None,
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap()
}

async fn assign(f: &Fixture, card: &Card, target: Uuid) -> Card {
    f.action(
        human(f.owner),
        card,
        CardAction::Assign(Assignment {
            add: vec![target],
            execution: Selection::Select(target),
            ..Assignment::default()
        }),
    )
    .await
    .unwrap()
    .card
    .unwrap()
}

fn message(body: &str, target: Option<Uuid>) -> Content {
    Content {
        body: body.into(),
        mentioned_agent_ids: target.into_iter().collect(),
        ..Content::default()
    }
}

async fn send(
    f: &Fixture,
    channels: &Channels<'_>,
    caller: channels::Caller<'_>,
    channel: &Channel,
    body: &str,
    target: Option<Uuid>,
) -> channels::Committed {
    channels
        .apply(
            f.scope,
            caller,
            channel.id,
            channels::Command::Append {
                expected_thread_epoch: channel.thread_epoch,
                content: message(body, target),
            },
        )
        .await
        .unwrap()
}

async fn comment(
    f: &Fixture,
    caller: Caller<'_>,
    target: CommentTarget,
    body: &str,
    mention: Option<Uuid>,
) -> owlspace_server::kanban::Committed {
    let origin = "https://owlspace.example".parse().unwrap();
    f.kanban()
        .write_comment(
            None,
            f.scope,
            caller,
            CommentEdit {
                target,
                idempotency_key: body,
                content: CommentContent {
                    body: body.into(),
                    mentioned_agent_ids: mention.into_iter().collect(),
                    ..CommentContent::default()
                },
                link_scope: CardLinkScope {
                    origin: &origin,
                    base_path: "",
                    organization: None,
                    workspace: "work",
                },
                attachments: vec![],
            },
        )
        .await
        .unwrap()
}

fn on(card: &Card) -> CommentTarget {
    CommentTarget::Create {
        card: rev(card.id, card.revision),
    }
}

async fn counter(f: &Fixture, anchor: Uuid) -> Option<(i64, bool, bool)> {
    sqlx::query_as("SELECT consecutive,paused,warning_emitted FROM guard_counters WHERE card_id=$1 OR channel_id=$1")
        .bind(anchor).fetch_optional(&f.pool).await.unwrap()
}

async fn count(f: &Fixture, anchor: Uuid) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM deliveries WHERE card_id=$1 OR channel_id=$1")
        .bind(anchor)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn set_board(
    f: &Fixture,
    board: Uuid,
    attention: AssignedAgentAttention,
    warning: Option<i32>,
    hard_stop: Option<i32>,
) {
    let location = f.location(board, Category::Backlog).await;
    f.apply(
        human(f.owner),
        Command::Board(BoardChange {
            board: location.board,
            fields: BoardFields {
                name: "Dispatch".into(),
                attention,
                loop_guard_warning: warning,
                loop_guard_hard_stop: hard_stop,
                ..BoardFields::default()
            },
        }),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn migration_scopes_deliveries_and_requires_an_explicit_system_opener() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Dispatch").await;
    let card = f.create(human(f.owner), board, "Gate").await;
    let sql = "INSERT INTO blocking_gates (organization_id,workspace_id,card_id,id,reason,system_opened,opener_account_id)
        VALUES ($1,$2,$3,$4,'test',$5,$6)";
    for (system, opener, succeeds) in [
        (false, None, false),
        (true, Some(f.owner), false),
        (true, None, true),
    ] {
        let result = sqlx::query(sql)
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .bind(card.id)
            .bind(Uuid::new_v4())
            .bind(system)
            .bind(opener)
            .execute(&f.pool)
            .await;
        assert_eq!(result.is_ok(), succeeds, "{result:?}");
    }
    for (operation, succeeds) in [("gate_opened", true), ("updated", false)] {
        let result = sqlx::query("INSERT INTO card_activity (organization_id,workspace_id,card_id,id,principal_kind,card_revision,operation,summary)
            VALUES ($1,$2,$3,$4,'system',1,$5,'{}')").bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card.id)
            .bind(Uuid::new_v4()).bind(operation).execute(&f.pool).await;
        assert_eq!(result.is_ok(), succeeds, "{result:?}");
    }
    let target = agent(&f, DeliveryPurpose::Work).await;
    let ready = f.move_default(&card, Category::Ready).await;
    assign(&f, &ready, target.agent_id).await;
    assert_eq!(count(&f, card.id).await, 1);
    let other_workspace = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Other')")
        .bind(f.scope.organization_id)
        .bind(other_workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    let err = sqlx::query("UPDATE deliveries SET workspace_id=$2 WHERE card_id=$1")
        .bind(card.id)
        .bind(other_workspace)
        .execute(&f.pool)
        .await
        .unwrap_err();
    assert!(err.as_database_error().unwrap().is_foreign_key_violation());
    let err = sqlx::query("UPDATE deliveries SET state='superseded' WHERE card_id=$1")
        .bind(card.id)
        .execute(&f.pool)
        .await
        .unwrap_err();
    assert!(err.as_database_error().unwrap().is_check_violation());
}

#[tokio::test]
async fn work_reserves_once_fences_ordinary_claims_and_reprojects_cross_board_moves() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let source = f.board("Source").await;
    let destination = f.board("Destination").await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    let another = agent(&f, DeliveryPurpose::Work).await;
    let card = f.create(human(f.owner), source, "Work").await;
    let ready = f.move_default(&card, Category::Ready).await;
    let expected = rev(ready.id, ready.revision);
    let kanban = f.kanban();
    let (first, replay) = tokio::join!(
        kanban.dispatch_card(f.scope, human(f.owner), expected, worker.agent_id, "run"),
        kanban.dispatch_card(f.scope, human(f.owner), expected, worker.agent_id, "run"),
    );
    let id = first.unwrap().delivery_id.unwrap();
    assert_eq!(replay.unwrap().delivery_id, Some(id));
    assert_eq!(count(&f, ready.id).await, 1);
    let current = rev(ready.id, f.state(ready.id).await.1);
    assert!(
        kanban
            .dispatch_card(f.scope, human(f.owner), current, worker.agent_id, "again")
            .await
            .unwrap()
            .next_wake_at
            .is_none()
    );
    assert!(
        kanban
            .apply(
                f.scope,
                Caller::Agent(&another.credential),
                Command::Card(owlspace_server::kanban::CardChange {
                    card: current,
                    run_fence: None,
                    action: CardAction::Claim { agent_id: None }
                })
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("reserved for another Agent")
    );
    let moved = kanban
        .apply(
            f.scope,
            human(f.owner),
            Command::Card(owlspace_server::kanban::CardChange {
                card: current,
                run_fence: None,
                action: CardAction::Move {
                    from: f.location(source, Category::Ready).await,
                    to: f.location(destination, Category::Ready).await,
                    position: 0,
                },
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(moved.board_id, destination);
    let rows: Vec<(Uuid,String,Uuid,i64)> = sqlx::query_as("SELECT id,state,board_id,eligibility_generation FROM deliveries WHERE card_id=$1 ORDER BY reserved_at")
        .bind(moved.id).fetch_all(&f.pool).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].0, rows[0].1.as_str(), rows[0].2),
        (id, "superseded", source)
    );
    assert_eq!(
        (rows[1].1.as_str(), rows[1].2, rows[1].3),
        ("pending", destination, moved.eligibility_generation)
    );
}

#[tokio::test]
async fn completing_a_prerequisite_reserves_work_for_the_downstream_card() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Dependencies").await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    let upstream = f.create(human(f.owner), board, "Prerequisite").await;
    let downstream = f.create(human(f.owner), board, "Downstream").await;
    let downstream = f
        .action(
            human(f.owner),
            &downstream,
            CardAction::AddPrerequisite(upstream.id),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let downstream = assign(&f, &downstream, worker.agent_id).await;
    let downstream = f.move_default(&downstream, Category::Ready).await;
    assert_eq!(count(&f, downstream.id).await, 0);
    let upstream = f.move_default(&upstream, Category::Cancelled).await;
    let row: (Uuid,Uuid,Uuid) = sqlx::query_as("SELECT d.target_agent_id,d.causation_id,e.resource_id FROM deliveries d
        JOIN workspace_events e ON (e.organization_id,e.workspace_id,e.event_id)=(d.organization_id,d.workspace_id,d.correlation_id)
        WHERE d.card_id=$1 AND d.state='pending'").bind(downstream.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!((row.0, row.2), (worker.agent_id, upstream.id));
}

#[tokio::test]
async fn card_attention_prioritizes_explicit_mentions_and_only_coalesces_unoffered_rows() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Feedback").await;
    set_board(&f, board, AssignedAgentAttention::All, None, None).await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    sqlx::query("UPDATE agents SET delivery_purposes=ARRAY['work','attention'] WHERE id=$1")
        .bind(worker.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let card = f.create(human(f.owner), board, "Active").await;
    let card = f.move_default(&card, Category::Ready).await;
    let (active, _) = f.claim(&card, &worker).await;
    let human = human(f.owner);
    let explicit = comment(&f, human, on(&active), "Explicit", Some(worker.agent_id)).await;
    let plain = comment(&f, human, on(&active), "Ambient", None).await;
    let latest = comment(&f, human, on(&active), "Latest feedback", None).await;
    let rows: Vec<(Uuid,String,Uuid,Uuid)> = sqlx::query_as("SELECT id,input_kind,source_id,latest_input_id FROM deliveries WHERE card_id=$1 ORDER BY reserved_at")
        .bind(active.id).fetch_all(&f.pool).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].1.as_str(), rows[0].2, rows[0].3),
        ("explicit_mention", explicit.id, explicit.id)
    );
    assert_eq!((rows[1].1.as_str(), rows[1].3), ("ambient", latest.id));
    sqlx::query("UPDATE deliveries SET attempt_generation=1 WHERE id=$1")
        .bind(rows[1].0)
        .execute(&f.pool)
        .await
        .unwrap();
    let next = comment(&f, human, on(&active), "Fresh delivery after offer", None).await;
    assert_eq!(count(&f, active.id).await, 3);
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT latest_input_id FROM deliveries WHERE id=$1")
            .bind(rows[1].0)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        latest.id
    );
    comment(
        &f,
        Caller::Agent(&worker.credential),
        on(&active),
        "Self mention",
        Some(worker.agent_id),
    )
    .await;
    f.kanban()
        .soft_delete_comment(f.scope, human, active.id, rev(next.id, next.revision))
        .await
        .unwrap();
    assert_eq!(count(&f, active.id).await, 3);
    // Adding a new mention on edit creates a distinct immutable delivery.
    comment(
        &f,
        human,
        CommentTarget::Edit {
            card_id: active.id,
            comment: rev(plain.id, plain.revision),
        },
        "Add a new mention",
        Some(worker.agent_id),
    )
    .await;
    assert_eq!(count(&f, active.id).await, 4);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_private_membership_and_dm_first_send_use_production_observers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let public = channel(&f, Kind::Public, "Public").await;
    let private = channel(&f, Kind::Private, "Private").await;
    let first = send(
        &f,
        &channels,
        human,
        &public,
        "Public mention",
        Some(target.agent_id),
    )
    .await;
    assert!(first.next_wake_at.is_some());
    send(
        &f,
        &channels,
        human,
        &private,
        "Private mention stays text",
        Some(target.agent_id),
    )
    .await;
    assert_eq!(count(&f, private.id).await, 0);
    channels
        .apply(
            f.scope,
            human,
            private.id,
            channels::Command::SetMember {
                participant: Participant::Agent(target.agent_id),
                role: Role::Member,
            },
        )
        .await
        .unwrap();
    send(
        &f,
        &channels,
        human,
        &private,
        "Private member mention",
        Some(target.agent_id),
    )
    .await;
    assert_eq!(count(&f, private.id).await, 1);
    channels
        .apply(
            f.scope,
            human,
            private.id,
            channels::Command::RemoveMember(Participant::Agent(target.agent_id)),
        )
        .await
        .unwrap();
    let private_state: String =
        sqlx::query_scalar("SELECT state FROM deliveries WHERE channel_id=$1")
            .bind(private.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(private_state, "superseded");

    let first = channels
        .send_dm(
            f.scope,
            human,
            target.agent_id,
            1,
            message("First DM", None),
        )
        .await
        .unwrap();
    let second = channels
        .send_dm(
            f.scope,
            human,
            target.agent_id,
            1,
            message("Second DM", None),
        )
        .await
        .unwrap();
    let dm = second.channel.unwrap();
    let projection: (Uuid,Uuid,i64) = sqlx::query_as("SELECT source_id,latest_input_id,latest_input_seq FROM deliveries WHERE channel_id=$1 AND input_kind='dm'")
        .bind(dm.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        projection,
        (first.message_id.unwrap(), second.message_id.unwrap(), 2)
    );
    channels
        .apply(
            f.scope,
            human,
            dm.id,
            channels::Command::Edit {
                message_id: second.message_id.unwrap(),
                expected_revision: second.revision,
                content: message("Edited DM", None),
            },
        )
        .await
        .unwrap();
    send(
        &f,
        &channels,
        channels::Caller::Agent(&target.credential),
        &dm,
        "Agent reply",
        None,
    )
    .await;
    assert_eq!(count(&f, dm.id).await, 1);
    assert_eq!(counter(&f, dm.id).await, None);
}

#[tokio::test]
async fn effective_thresholds_inherit_independently_across_all_four_tiers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Inheritance").await;
    let ch = channel(&f, Kind::Public, "Inheritance").await;
    let service = DispatchPolicies::new(&f.auth);
    let human = account(&f);
    let defaults = service.board(human, f.scope, board).await.unwrap();
    assert_eq!((defaults.warning.value, defaults.hard_stop.value), (15, 30));
    assert_eq!(defaults.warning.source, ThresholdSource::System);
    assert_eq!(defaults.hard_stop.source, ThresholdSource::System);
    let org = GuardOverrides {
        warning: Some(8),
        hard_stop: Some(18),
    };
    service
        .set_organization(
            human,
            f.scope.organization_id,
            GuardOverrides::default(),
            org,
        )
        .await
        .unwrap();
    assert_eq!(
        service
            .organization(human, f.scope.organization_id)
            .await
            .unwrap(),
        org
    );
    let effective = service.channel(human, f.scope, ch.id).await.unwrap();
    assert_eq!(
        (effective.warning.value, effective.warning.source),
        (8, ThresholdSource::Organization)
    );
    let ws = GuardOverrides {
        warning: None,
        hard_stop: Some(5),
    };
    service
        .set_workspace(human, f.scope, GuardOverrides::default(), ws)
        .await
        .unwrap();
    assert_eq!(service.workspace(human, f.scope).await.unwrap(), ws);
    assert!(
        service
            .set_workspace(human, f.scope, GuardOverrides::default(), org)
            .await
            .is_err()
    );
    set_board(
        &f,
        board,
        AssignedAgentAttention::OnlyMention,
        Some(10),
        None,
    )
    .await;
    let effective = service.board(human, f.scope, board).await.unwrap();
    assert_eq!(
        (effective.warning.value, effective.warning.source),
        (10, ThresholdSource::Anchor)
    );
    assert_eq!(
        (effective.hard_stop.value, effective.hard_stop.source),
        (5, ThresholdSource::Workspace)
    );
    Channels::new(&f.auth)
        .apply(
            f.scope,
            channels::Caller::Human(human),
            ch.id,
            channels::Command::Settings {
                expected_revision: ch.revision,
                fields: ChannelFields {
                    default_response_agent_id: None,
                    name: "Inheritance".into(),
                    topic: String::new(),
                    instructions: String::new(),
                    project_id: None,
                    posting_policy: PostingPolicy::AllMembers,
                    loop_guard_warning_override: None,
                    loop_guard_hard_stop_override: Some(0),
                },
            },
        )
        .await
        .unwrap();
    let effective = service.channel(human, f.scope, ch.id).await.unwrap();
    assert_eq!(
        (effective.warning.value, effective.warning.source),
        (8, ThresholdSource::Organization)
    );
    assert_eq!(
        (effective.hard_stop.value, effective.hard_stop.source),
        (0, ThresholdSource::Anchor)
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn agent_gate_resolution_counts_and_guard_denial_commits_the_comment() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Guard").await;
    set_board(
        &f,
        board,
        AssignedAgentAttention::OnlyMention,
        Some(1),
        Some(2),
    )
    .await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    let narrator = agent(&f, DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET delivery_purposes=ARRAY['work','attention'] WHERE id=$1")
        .bind(worker.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let human_caller = human(f.owner);
    let agent_caller = Caller::Agent(&narrator.credential);
    let card = f.create(human_caller, board, "Review requested").await;
    let card = f.move_default(&card, Category::Ready).await;
    let card = assign(&f, &card, worker.agent_id).await;
    let gate = f
        .action(
            human_caller,
            &card,
            CardAction::OpenGate {
                reason: "Decision needed".into(),
            },
        )
        .await
        .unwrap();
    let blocked = gate.card.unwrap();
    comment(
        &f,
        agent_caller,
        on(&blocked),
        "First wake",
        Some(worker.agent_id),
    )
    .await;
    assert_eq!(counter(&f, card.id).await, Some((1, false, true)));
    let ready = f
        .action(
            agent_caller,
            &blocked,
            CardAction::ResolveGate {
                expected_gate: gate.gate_id,
                destination: Category::Ready,
                note: Some("Resolved".into()),
            },
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(
        counter(&f, card.id).await,
        Some((2, true, true)),
        "the Agent must not reset the streak"
    );
    let owner = http::owner(&f).await;
    let path = format!(
        "{}/cards/{}",
        http::root(&f, common::auth::BROWSER),
        card.id
    );
    assert_eq!(browser_guard_pause(&f, &path, &owner).await, true);
    assert_eq!(count(&f, card.id).await, 3, "the Nth wakeup is accepted");
    let denied = comment(
        &f,
        agent_caller,
        on(&ready),
        "Suppressed wake, durable comment",
        Some(worker.agent_id),
    )
    .await;
    assert!(denied.next_wake_at.is_none());
    assert_eq!(count(&f, card.id).await, 3);
    let body: String = sqlx::query_scalar("SELECT body FROM card_comments WHERE id=$1")
        .bind(denied.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(body, "Suppressed wake, durable comment");
    assert_eq!(f.state(card.id).await.0, Category::Ready);
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM blocking_gates WHERE card_id=$1 AND resolved_at IS NULL",
    )
    .bind(card.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(open, 0);
    let notices: Vec<String> = sqlx::query_scalar(
        "SELECT reason FROM notifications WHERE anchor_id=$1 AND category='system' ORDER BY reason",
    )
    .bind(card.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(notices, ["loop_guard_hard_stop", "loop_guard_warning"]);

    let policies = DispatchPolicies::new(&f.auth);
    policies
        .resume_card_guard(account(&f), f.scope, card.id, "resume")
        .await
        .unwrap();
    assert_eq!(counter(&f, card.id).await, Some((0, false, false)));
    assert_eq!(browser_guard_pause(&f, &path, &owner).await, false);
    comment(
        &f,
        agent_caller,
        on(&ready),
        "After resume: one",
        Some(worker.agent_id),
    )
    .await;
    comment(
        &f,
        agent_caller,
        on(&ready),
        "After resume: two",
        Some(worker.agent_id),
    )
    .await;
    policies
        .resume_card_guard(account(&f), f.scope, card.id, "resume")
        .await
        .unwrap();
    assert_eq!(
        counter(&f, card.id).await,
        Some((2, true, true)),
        "replay must not reset a newer pause"
    );
    set_board(
        &f,
        board,
        AssignedAgentAttention::OnlyMention,
        Some(1),
        Some(0),
    )
    .await;
    comment(
        &f,
        agent_caller,
        on(&ready),
        "Effective hard stop off",
        Some(worker.agent_id),
    )
    .await;
    assert_eq!(counter(&f, card.id).await, Some((3, false, true)));
    comment(&f, human_caller, on(&ready), "Human clears streak", None).await;
    assert_eq!(counter(&f, card.id).await, Some((0, false, false)));
}

async fn browser_guard_pause(
    f: &Fixture,
    path: &str,
    owner: &common::auth::Browser,
) -> serde_json::Value {
    use axum::http::{Method, StatusCode};
    use common::auth::{call, expect};
    expect(
        call(
            &f.app,
            Method::GET,
            path,
            serde_json::Value::Null,
            Some(owner),
        )
        .await,
        StatusCode::OK,
    )
    .await["loop_guard_paused"]
        .clone()
}

#[tokio::test]
async fn channel_hard_stop_projects_pause_until_policy_turns_it_off() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = http::owner(&f).await;
    let source = agent(&f, DeliveryPurpose::Attention).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let room = channel(&f, Kind::Public, "Pause on mention").await;
    let path = format!(
        "{}/channels/{}",
        http::root(&f, common::auth::BROWSER),
        room.id
    );
    let configure = async |revision, hard_stop| {
        use axum::http::{Method, StatusCode};
        use common::auth::{call, expect};
        expect(
            call(
                &f.app,
                Method::PATCH,
                &path,
                serde_json::json!({
                    "action": "update", "expected_revision": revision, "name": room.name,
                    "loop_guard_hard_stop_override": hard_stop,
                }),
                Some(&owner),
            )
            .await,
            StatusCode::OK,
        )
        .await
    };
    let settings = configure(serde_json::json!(room.revision), 1).await;
    assert_eq!(browser_guard_pause(&f, &path, &owner).await, false);
    let committed = send(
        &f,
        &Channels::new(&f.auth),
        channels::Caller::Agent(&source.credential),
        &room,
        "First automatic wake",
        Some(target.agent_id),
    )
    .await;
    assert!(committed.next_wake_at.is_some());
    assert_eq!(browser_guard_pause(&f, &path, &owner).await, true);
    configure(settings["revision"].clone(), 0).await;
    assert_eq!(browser_guard_pause(&f, &path, &owner).await, false);
}

#[tokio::test]
async fn rate_limits_and_cooldowns_bound_fanout_across_anchors_without_double_notices() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let source = agent(&f, DeliveryPurpose::Attention).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let other = agent(&f, DeliveryPurpose::Attention).await;
    let a = channel(&f, Kind::Public, "First").await;
    let b = channel(&f, Kind::Public, "Second").await;
    let burst = RateLimit {
        window_seconds: 30,
        burst: 1,
        cooldown_seconds: 30,
    };
    let rich = RateLimit {
        burst: 100,
        ..burst
    };
    let policy = DispatchObserver::new(RatePolicy {
        workspace: rich,
        agent: burst,
    });
    let channels = Channels::new(&f.auth).with_observer(&policy);
    let caller = channels::Caller::Agent(&source.credential);
    send(
        &f,
        &channels,
        caller,
        &a,
        "First wake",
        Some(target.agent_id),
    )
    .await;
    // The rolling burst is over; its additional cooldown remains active.
    sqlx::query("UPDATE deliveries SET reserved_at = clock_timestamp()-interval '40 seconds' WHERE channel_id=$1")
        .bind(a.id).execute(&f.pool).await.unwrap();
    for body in ["Rate limited one", "Rate limited two"] {
        assert!(
            send(&f, &channels, caller, &b, body, Some(target.agent_id))
                .await
                .next_wake_at
                .is_none()
        );
    }
    assert_eq!(count(&f, b.id).await, 0);
    assert!(
        send(
            &f,
            &channels,
            caller,
            &b,
            "Another Agent",
            Some(other.agent_id)
        )
        .await
        .next_wake_at
        .is_some()
    );
    let policy = DispatchObserver::new(RatePolicy {
        workspace: burst,
        agent: rich,
    });
    let channels = Channels::new(&f.auth).with_observer(&policy);
    assert!(
        send(
            &f,
            &channels,
            caller,
            &a,
            "Workspace limited",
            Some(other.agent_id)
        )
        .await
        .next_wake_at
        .is_none()
    );
    let notices: Vec<String> = sqlx::query_scalar(
        "SELECT reason FROM notifications WHERE category='system' ORDER BY reason",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(notices, ["agent_wakeup_rate", "workspace_wakeup_rate"]);
    sqlx::query("UPDATE deliveries SET reserved_at = clock_timestamp()-interval '61 seconds'")
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(
        send(
            &f,
            &channels,
            caller,
            &a,
            "Cooldown ended",
            Some(target.agent_id)
        )
        .await
        .next_wake_at
        .is_some()
    );
}

#[tokio::test]
async fn work_and_attention_reservations_wait_for_the_organization_fence() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let work = agent(&f, DeliveryPurpose::Work).await;
    let narrator = agent(&f, DeliveryPurpose::Attention).await;
    let listener = agent(&f, DeliveryPurpose::Attention).await;
    let ch = channel(&f, Kind::Public, "Concurrency").await;
    let board = f.board("Concurrency").await;
    let card = f.create(human(f.owner), board, "Work").await;
    let card = assign(&f, &card, work.agent_id).await;
    let mut locked = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .execute(&mut *locked)
        .await
        .unwrap();
    let channels = Channels::new(&f.auth);
    let (moved, message, ()) = tokio::join!(
        f.move_default(&card, Category::Ready),
        send(
            &f,
            &channels,
            channels::Caller::Agent(&narrator.credential),
            &ch,
            "Wake under Organization lock",
            Some(listener.agent_id)
        ),
        async {
            crate::feeds::wait_for_lock(&f.pool, "SELECT id FROM organizations WHERE id = $1")
                .await;
            locked.rollback().await.unwrap();
        }
    );
    assert_eq!(count(&f, moved.id).await, 1);
    assert!(message.next_wake_at.is_some());
    assert_eq!(counter(&f, ch.id).await, Some((1, false, false)));
}

#[tokio::test]
async fn local_route_uses_the_unique_name_and_does_not_fall_back_to_a_lower_priority_project() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Routing").await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let machine: Uuid = sqlx::query_scalar("UPDATE machines SET kind='local_daemon' WHERE id=(SELECT machine_id FROM agents WHERE id=$1) RETURNING id")
        .bind(target.agent_id).fetch_one(&f.pool).await.unwrap();
    let (available, unavailable) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1,$2,$3,'Available', $3),($1,$2,$4,'Unavailable', $4) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(available).bind(unavailable).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO machine_project_directories (organization_id,machine_id,name,path,slot) VALUES ($1,$2,'Available','/workspace/available',1)")
        .bind(f.scope.organization_id).bind(machine).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE workspaces SET default_project_id=$2 WHERE id=$1")
        .bind(f.scope.workspace_id)
        .bind(available)
        .execute(&f.pool)
        .await
        .unwrap();
    let card = f.create(human(f.owner), board, "Project selection").await;
    let card = assign(&f, &card, target.agent_id).await;
    let ready = f.move_default(&card, Category::Ready).await;
    let first: (Uuid, String, Option<Uuid>) = sqlx::query_as(
        "SELECT id,route_mode,project_id FROM deliveries WHERE card_id=$1 AND state='pending'",
    )
    .bind(ready.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!((first.1.as_str(), first.2), ("project", Some(available)));
    let edited = f
        .action(
            human(f.owner),
            &ready,
            CardAction::Update(owlspace_server::kanban::CardUpdate {
                project_id: Some(Some(unavailable)),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let old_state: String = sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
        .bind(first.0)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(old_state, "superseded");
    let next = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(edited.id, edited.revision),
            target.agent_id,
            "reroute",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    let (mode, project): (String, Option<Uuid>) =
        sqlx::query_as("SELECT route_mode,project_id FROM deliveries WHERE id=$1")
            .bind(next)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!((mode.as_str(), project), ("greenfield", None));
}

#[tokio::test]
async fn revoking_the_authorizers_dispatch_grant_supersedes_live_work() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let board = f.board("Revocation").await;
    let card = f.create(human(f.owner), board, "Reserved").await;
    let card = assign(&f, &card, target.agent_id).await;
    let ready = f.move_default(&card, Category::Ready).await;
    let (group,principal): (Uuid,Uuid) = sqlx::query_as("SELECT gp.group_id,p.id FROM group_principals gp JOIN principals p
        ON (p.organization_id,p.workspace_id,p.id)=(gp.organization_id,gp.workspace_id,gp.principal_id)
        JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE m.account_id=$1 AND m.workspace_id=$2")
        .bind(f.owner).bind(f.scope.workspace_id).fetch_one(&f.pool).await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .change_group(
            &mut tx,
            account(&f),
            f.scope,
            owlspace_server::authority::GroupChange::Membership {
                group,
                principal,
                present: false,
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let disposition: (String, Option<String>) =
        sqlx::query_as("SELECT state,reason FROM deliveries WHERE card_id=$1")
            .bind(ready.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(
        disposition,
        ("superseded".into(), Some("dispatch_revoked".into()))
    );
    assert_eq!(f.state(card.id).await.0, Category::Ready);
}

#[tokio::test]
async fn ambient_requires_current_feedback_authority_and_survives_work_entering_review() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Feedback rights").await;
    set_board(&f, board, AssignedAgentAttention::All, None, None).await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let peer = f.agent(DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET delivery_purposes=ARRAY['work','attention'] WHERE id=$1")
        .bind(target.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let card = f.create(human(f.owner), board, "Review").await;
    let card = f.move_default(&card, Category::Ready).await;
    let (active, _) = f.claim(&card, &target).await;
    comment(
        &f,
        Caller::Agent(&peer.credential),
        on(&active),
        "Can write but cannot dispatch",
        None,
    )
    .await;
    assert_eq!(count(&f, active.id).await, 0);
    comment(
        &f,
        human(f.owner),
        on(&active),
        "Human reserves feedback",
        None,
    )
    .await;
    sqlx::query("UPDATE agents SET permissions=array_append(permissions,'dispatch') WHERE id=$1")
        .bind(peer.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let latest = comment(
        &f,
        Caller::Agent(&peer.credential),
        on(&active),
        "Authorized Agent updates feedback",
        None,
    )
    .await;
    let review = f.move_default(&active, Category::Review).await;
    let row: (String, Uuid, Uuid) = sqlx::query_as(
        "SELECT state,authorizer_principal_id,latest_input_id FROM deliveries WHERE card_id=$1",
    )
    .bind(review.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(row, ("pending".into(), peer.agent_id, latest.id));
    assert_eq!(
        counter(&f, review.id).await,
        Some((0, false, false)),
        "coalescing never charges the Agent streak"
    );
}

pub(crate) mod gateway_http;
pub(crate) mod http;
mod lifecycle;
#[path = "personal_context.rs"]
mod personal_context;
mod retry;
#[path = "skills.rs"]
mod skills;

#[tokio::test]
async fn maintenance_keeps_latest_terminal_and_live_references_while_pruning_cloud_history() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let target = f.agent(DeliveryPurpose::Attention).await.agent_id;
    let machine: Uuid = sqlx::query_scalar("SELECT machine_id FROM agents WHERE id=$1")
        .bind(target)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let anchor = channel(&f, Kind::Public, "retention").await;
    let (org, workspace) = (f.scope.organization_id, f.scope.workspace_id);
    let oldest = Uuid::new_v4();
    let latest = Uuid::new_v4();
    let retry_parent = Uuid::new_v4();
    let running_parent = Uuid::new_v4();
    for (id, age) in [
        (oldest, 40),
        (latest, 31),
        (retry_parent, 39),
        (running_parent, 38),
    ] {
        sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,
            authorizer_account_id,correlation_id,channel_id,thread_epoch,route_mode,state,reserved_at,updated_at)
            VALUES ($1,$2,$3,$4,$5,'attention','dm','system',$6,$3,$7,$8,'managed','succeeded',now()-$9*interval '24 hours',now()-$9*interval '24 hours')")
            .bind(org).bind(workspace).bind(id).bind(machine).bind(target).bind(f.owner).bind(anchor.id).bind(anchor.thread_epoch).bind(f64::from(age))
            .execute(&f.pool).await.unwrap();
    }
    sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,
        authorizer_account_id,correlation_id,channel_id,thread_epoch,route_mode,state,retry_of_delivery_id)
        VALUES ($1,$2,gen_random_uuid(),$3,$4,'attention','dm','system',$5,gen_random_uuid(),$6,$7,'managed','pending',$8)")
        .bind(org).bind(workspace).bind(machine).bind(target).bind(f.owner).bind(anchor.id).bind(anchor.thread_epoch).bind(retry_parent)
        .execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO cloud_service_connections (organization_id,machine_id,provider_kind,base_url,encrypted_api_key)
        VALUES ($1,$2,'a13n_service','https://example.test','abc')").bind(org).bind(machine).execute(&f.pool).await.unwrap();
    let isolated = Uuid::new_v4();
    let referenced = Uuid::new_v4();
    let active = Uuid::new_v4();
    for id in [isolated, referenced, active] {
        sqlx::query("INSERT INTO cloud_context_bindings (organization_id,workspace_id,id,scope_kind,scope_id,agent_id,thread_epoch,machine_id,binding_revision,isolated_at)
            VALUES ($1,$2,$3,'channel',$4,$5,$6,$7,1,CASE WHEN $8 THEN NULL ELSE now()-interval '40 days' END)")
            .bind(org).bind(workspace).bind(id).bind(anchor.id).bind(target).bind(anchor.thread_epoch).bind(machine).bind(id==active)
            .execute(&f.pool).await.unwrap();
    }
    for (id, generation, state, confirmed, binding, age) in [
        (oldest, 1_i64, "stopped", true, isolated, 40),
        (running_parent, 1, "running", false, referenced, 40),
        (latest, 1, "stopped", false, referenced, 40),
        (latest, 2, "succeeded", true, active, 1),
    ] {
        sqlx::query("INSERT INTO cloud_delivery_runs (organization_id,workspace_id,delivery_id,attempt_generation,machine_id,agent_id,binding_revision,
            submission_key,state,stop_confirmed_at,context_binding_id,updated_at)
            VALUES ($1,$2,$3,$4,$5,$6,1,gen_random_uuid()::text,$7,CASE WHEN $8 THEN now()-$10*interval '24 hours' END,$9,now()-$10*interval '24 hours')")
            .bind(org).bind(workspace).bind(id).bind(generation).bind(machine).bind(target).bind(state).bind(confirmed).bind(binding).bind(f64::from(age))
            .execute(&f.pool).await.unwrap();
    }
    f.jobs.run_maintenance(Some(20)).await.unwrap();
    let retained: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM deliveries WHERE (organization_id,workspace_id)=($1,$2) AND state='succeeded'")
        .bind(org).bind(workspace).fetch_all(&f.pool).await.unwrap();
    assert_eq!(retained.len(), 3);
    for id in [latest, retry_parent, running_parent] {
        assert!(retained.contains(&id));
    }
    let remaining: (i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM cloud_delivery_runs),(SELECT count(*) FROM cloud_context_bindings)")
        .fetch_one(&f.pool).await.unwrap();
    assert_eq!(remaining, (3, 2));
}

#[tokio::test]
async fn channel_responder_switch_restarts_the_ordered_owner_fence() {
    async fn wait(tx: &mut sqlx::PgConnection, pid: i32) {
        tokio::time::timeout(Duration::from_secs(5),async {
            loop {
                let waiting: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))")
                    .bind(pid).fetch_one(&mut *tx).await.unwrap();
                if waiting { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
    }
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let (owner, _) = f.person("admin", Some("admin")).await;
    let a = agent(&f, DeliveryPurpose::Attention).await.agent_id;
    let b = agent(&Fixture { owner, ..f.clone() }, DeliveryPurpose::Attention)
        .await
        .agent_id;
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let room = service
        .create(
            f.scope,
            caller,
            Kind::Public,
            ChannelFields {
                name: "Fence".into(),
                default_response_agent_id: Some(Some(a)),
                ..ChannelFields::default()
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let mut writer = f.pool.begin().await.unwrap();
    let mut other = f.pool.begin().await.unwrap();
    let sql = "SELECT pg_backend_pid() FROM accounts WHERE id=$1 FOR UPDATE";
    let first: i32 = sqlx::query_scalar(sql)
        .bind(f.owner)
        .fetch_one(&mut *writer)
        .await
        .unwrap();
    let second: i32 = sqlx::query_scalar(sql)
        .bind(owner)
        .fetch_one(&mut *other)
        .await
        .unwrap();
    let switch = async {
        wait(&mut writer, first).await;
        sqlx::query("UPDATE channels SET default_response_agent_id=$2,default_response_revision=revision+1,revision=revision+1 WHERE id=$1").bind(room.id).bind(b).execute(&mut *writer).await.unwrap();
        writer.commit().await.unwrap();
        wait(&mut other, second).await;
        other.commit().await.unwrap();
    };
    let (post, ()) = tokio::join!(send(&f, &service, caller, &room, "Race", None), switch);
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT target_agent_id FROM deliveries WHERE source_id=$1")
            .bind(post.message_id)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        b
    );
}
