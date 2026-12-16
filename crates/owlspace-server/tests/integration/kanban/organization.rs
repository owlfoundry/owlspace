use std::time::Duration;

use owlspace_server::{
    CORE_MIGRATOR,
    authority::Authority,
    channels::{self, Channels},
    kanban::{
        CardOrganization, CardUpdate, DefinitionChange, DefinitionMutation, Label, LabelFields,
        Milestone, MilestoneFields, MilestoneStatus, Priority, links::CardReference,
    },
};
use owlspace_types::TenancyMode;
use serde_json::json;
use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;

use super::{
    BoardChange, BoardFields, Card, CardAction, CardFields, Category, ColumnChange, Command,
    DefaultAccess, DeliveryPurpose, Fixture, KanbanError, NewCard, PgPool, Retirement, Uuid, Value,
    WorkspaceScope, column_fields, common, fixture, human, human_caller, rev,
};

async fn read(f: &Fixture, card: Uuid) -> Card {
    f.kanban()
        .get_card(f.scope, human(f.owner), CardReference::Id(card))
        .await
        .unwrap()
        .card
}

fn set_parent(parent: Option<Uuid>) -> CardAction {
    CardAction::Update(CardUpdate {
        parent_card_id: Some(parent),
        ..Default::default()
    })
}

fn definition<T>(mutation: DefinitionMutation<T>) -> T {
    match mutation {
        DefinitionMutation::Definition(row) => row,
        DefinitionMutation::Receipt(_) => panic!("expected a readable definition"),
    }
}

fn label_fields(name: &str) -> LabelFields {
    LabelFields {
        name: name.into(),
        color: "#1492eA".into(),
        description: "Internal notes".into(),
    }
}

fn milestone_fields(status: MilestoneStatus) -> MilestoneFields {
    MilestoneFields {
        name: "Release".into(),
        status,
        ..Default::default()
    }
}

async fn create_label(f: &Fixture, name: &str) -> Label {
    definition(
        f.kanban()
            .change_label(
                f.scope,
                human(f.owner),
                DefinitionChange::Create(label_fields(name)),
            )
            .await
            .unwrap(),
    )
}

async fn create_milestone(f: &Fixture) -> Milestone {
    definition(
        f.kanban()
            .change_milestone(
                f.scope,
                human(f.owner),
                DefinitionChange::Create(milestone_fields(MilestoneStatus::Planned)),
            )
            .await
            .unwrap(),
    )
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn hierarchy_counts_live_direct_children_and_detects_archived_ancestor_cycles() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let first = f.board("Parent Board").await;
    let second = f.board("Child Board").await;
    let root = f.create(owner, first, "Root").await;
    let middle = f.create(owner, second, "Middle").await;
    let leaf = f.create(owner, second, "Leaf").await;
    let terminal = f.create(owner, second, "Terminal child").await;
    let middle = f
        .action(owner, &middle, set_parent(Some(root.id)))
        .await
        .unwrap()
        .card
        .unwrap();
    let leaf = f
        .action(owner, &leaf, set_parent(Some(middle.id)))
        .await
        .unwrap()
        .card
        .unwrap();
    let terminal = f
        .action(owner, &terminal, set_parent(Some(root.id)))
        .await
        .unwrap()
        .card
        .unwrap();
    let terminal = f.move_default(&terminal, Category::Cancelled).await;
    let projection = read(&f, root.id).await;
    assert_eq!(
        (
            projection.sub_cards_total,
            projection.sub_cards_done,
            projection.revision
        ),
        (2, 1, root.revision)
    );
    assert_eq!(read(&f, middle.id).await.sub_cards_total, 1);

    let archived = f.action(owner, &middle, CardAction::Archive).await.unwrap();
    assert_eq!(archived.revision, middle.revision + 1);
    let unaffected = read(&f, leaf.id).await;
    assert_eq!(
        (
            unaffected.parent_card_id,
            unaffected.revision,
            unaffected.category
        ),
        (Some(middle.id), leaf.revision, Category::Backlog)
    );
    assert!(matches!(
        f.action(owner, &root, set_parent(Some(leaf.id))).await,
        Err(KanbanError::Invalid("Card parent would create a cycle"))
    ));
    assert!(matches!(
        f.action(owner, &root, set_parent(Some(root.id))).await,
        Err(KanbanError::Invalid(_))
    ));
    assert!(matches!(
        f.action(owner, &root, set_parent(Some(middle.id))).await,
        Err(KanbanError::NotFound)
    ));
    let projection = read(&f, root.id).await;
    assert_eq!(
        (
            projection.sub_cards_total,
            projection.sub_cards_done,
            projection.revision
        ),
        (1, 1, root.revision)
    );

    let moved = f
        .action(owner, &leaf, set_parent(Some(root.id)))
        .await
        .unwrap()
        .card
        .unwrap();
    let replay: Value = sqlx::query_scalar(
        "SELECT payload->'parent_card_id' FROM workspace_events
        WHERE resource_id=$1 AND resource_revision=$2 AND event_type='card.updated'",
    )
    .bind(leaf.id)
    .bind(moved.revision)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(replay, json!({"from": middle.id, "to": root.id}));
    let cleared = f
        .action(owner, &moved, set_parent(None))
        .await
        .unwrap()
        .card
        .unwrap();
    assert!(cleared.parent_card_id.is_none());
    f.action(owner, &terminal, CardAction::Archive)
        .await
        .unwrap();
    let projection = read(&f, root.id).await;
    assert_eq!(
        (
            projection.sub_cards_total,
            projection.sub_cards_done,
            projection.revision
        ),
        (0, 0, root.revision)
    );
}

#[tokio::test]
async fn concurrent_mutual_parent_assignment_serializes_across_boards_and_accounts() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let (colleague, _) = f.person("member", Some("member")).await;
    let a = f.create(owner, f.board("A").await, "A").await;
    let b = f.create(owner, f.board("B").await, "B").await;
    let (first, second) = tokio::join!(
        f.action(owner, &a, set_parent(Some(b.id))),
        f.action(human(colleague), &b, set_parent(Some(a.id))),
    );
    match (first, second) {
        (Ok(_), Err(KanbanError::Invalid("Card parent would create a cycle"))) => {
            assert_eq!(read(&f, a.id).await.parent_card_id, Some(b.id));
            assert_eq!(read(&f, b.id).await.parent_card_id, None);
        }
        (Err(KanbanError::Invalid("Card parent would create a cycle")), Ok(_)) => {
            assert_eq!(read(&f, a.id).await.parent_card_id, None);
            assert_eq!(read(&f, b.id).await.parent_card_id, Some(a.id));
        }
        outcome => panic!("one mutation must commit and the other detect the cycle: {outcome:?}"),
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn organization_definitions_preserve_archived_links_and_guard_mutations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let k = f.kanban();
    let board = f.board("Organization").await;
    let parent = f.create(owner, board, "Parent").await;
    let other = f.create(owner, board, "Other Card").await;
    let label = create_label(&f, " Frontend ").await;
    assert_eq!(label.name, "Frontend");
    let second_label = create_label(&f, "Backend").await;
    assert!(matches!(
        k.change_label(
            f.scope,
            owner,
            DefinitionChange::Create(label_fields("FRONTEND"))
        )
        .await,
        Err(KanbanError::LabelNameTaken)
    ));
    let label = definition(
        k.change_label(
            f.scope,
            owner,
            DefinitionChange::Update(rev(label.id, 1), label_fields("Interface")),
        )
        .await
        .unwrap(),
    );
    assert_eq!((label.name.as_str(), label.revision), ("Interface", 2));
    assert!(matches!(
        k.change_label(f.scope, owner, DefinitionChange::Archive(rev(label.id, 1)))
            .await,
        Err(KanbanError::Revision { current: 2 })
    ));
    let label_id = label.id;

    let milestone = create_milestone(&f).await;
    let transition = |revision, status| {
        DefinitionChange::Update(rev(milestone.id, revision), milestone_fields(status))
    };
    let completed = definition(
        k.change_milestone(f.scope, owner, transition(1, MilestoneStatus::Completed))
            .await
            .unwrap(),
    );
    assert!(completed.completed_at.is_some());
    let kept = definition(
        k.change_milestone(f.scope, owner, transition(2, MilestoneStatus::Completed))
            .await
            .unwrap(),
    );
    assert_eq!(completed.completed_at, kept.completed_at);
    let cancelled = definition(
        k.change_milestone(f.scope, owner, transition(3, MilestoneStatus::Cancelled))
            .await
            .unwrap(),
    );
    assert!(cancelled.completed_at.is_none());
    assert!(matches!(
        k.change_milestone(f.scope, owner, transition(3, MilestoneStatus::Active))
            .await,
        Err(KanbanError::Revision { current: 4 })
    ));
    let completed = definition(
        k.change_milestone(f.scope, owner, transition(4, MilestoneStatus::Completed))
            .await
            .unwrap(),
    );
    let milestone_id = milestone.id;

    let channel =
        sqlx::query_scalar("SELECT id FROM channels WHERE workspace_id=$1 AND is_default")
            .bind(f.scope.workspace_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let source = Channels::new(&f.auth)
        .apply(
            f.scope,
            channels::Caller::Human(human_caller(f.owner)),
            channel,
            channels::Command::Append {
                expected_thread_epoch: 1,
                content: channels::Content {
                    body: "Capture this work".into(),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap()
        .message
        .unwrap();
    let card = f
        .apply(
            owner,
            Command::CreateCard(NewCard {
                location: f.location(board, Category::Backlog).await,
                position: 0,
                fields: CardFields {
                    title: "From discussion".into(),
                    description: String::new(),
                    project_id: None,
                },
                organization: CardOrganization {
                    priority: Priority::High,
                    parent_card_id: Some(parent.id),
                    milestone_id: Some(milestone_id),
                    label_ids: vec![label_id, label_id],
                },
                source_channel_id: Some(channel),
                source_message_id: Some(source.id),
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let detail = k
        .get_card(f.scope, owner, CardReference::Id(card.id))
        .await
        .unwrap();
    assert_eq!(detail.source_channel_message, Some((channel, source.id)));
    assert_eq!(
        (
            card.priority,
            card.parent_card_id,
            card.milestone_id,
            card.label_ids.as_slice()
        ),
        (
            Priority::High,
            Some(parent.id),
            Some(milestone_id),
            &[label_id][..]
        )
    );

    let archived_milestone = definition(
        k.change_milestone(
            f.scope,
            owner,
            DefinitionChange::Archive(rev(milestone_id, completed.revision)),
        )
        .await
        .unwrap(),
    );
    assert!(archived_milestone.archived_at.is_some());
    assert_eq!(
        (archived_milestone.status, archived_milestone.completed_at),
        (MilestoneStatus::Completed, completed.completed_at)
    );
    let archived_label = definition(
        k.change_label(
            f.scope,
            owner,
            DefinitionChange::Archive(rev(label_id, label.revision)),
        )
        .await
        .unwrap(),
    );
    assert!(archived_label.archived_at.is_some());
    assert!(matches!(
        k.change_label(
            f.scope,
            owner,
            DefinitionChange::Create(label_fields("INTERFACE"))
        )
        .await,
        Err(KanbanError::LabelNameTaken)
    ));
    assert!(
        k.list_milestones(f.scope, owner)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == milestone_id && row.archived_at.is_some())
    );
    assert!(
        k.list_labels(f.scope, owner)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == label_id && row.archived_at.is_some())
    );
    for patch in [
        CardUpdate {
            milestone_id: Some(Some(milestone_id)),
            ..Default::default()
        },
        CardUpdate {
            label_ids: Some(vec![label_id]),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            f.action(owner, &other, CardAction::Update(patch)).await,
            Err(KanbanError::NotFound)
        ));
    }

    let update = || {
        CardAction::Update(CardUpdate {
            priority: Some(Priority::Urgent),
            parent_card_id: Some(None),
            milestone_id: Some(Some(milestone_id)),
            label_ids: Some(vec![second_label.id, label_id, second_label.id]),
            ..Default::default()
        })
    };
    let retained = f
        .action(owner, &card, update())
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(retained.revision, card.revision + 1);
    assert_eq!(retained.eligibility_generation, card.eligibility_generation);
    assert_eq!(retained.milestone_id, Some(milestone_id));
    assert_eq!(retained.label_ids.len(), 2);
    assert!(retained.label_ids.is_sorted());
    let no_op = f.action(owner, &retained, update()).await.unwrap();
    assert_eq!(no_op.revision, retained.revision);
    let activity: Vec<Value> = sqlx::query_scalar(
        "SELECT summary FROM card_activity WHERE card_id=$1 AND operation='updated'",
    )
    .bind(card.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        activity,
        vec![
            json!({"priority": {"from":"high","to":"urgent"}, "parent_card_id": {"from":parent.id,"to":null},
        "label_ids":{"added":[second_label.id],"removed":[]}})
        ]
    );
    let updates: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM workspace_events WHERE resource_id=$1 AND event_type='card.updated'",
    )
    .bind(card.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["content_changed"], false);
    let removed = f
        .action(
            owner,
            &retained,
            CardAction::Update(CardUpdate {
                milestone_id: Some(None),
                label_ids: Some(vec![]),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert!(removed.milestone_id.is_none() && removed.label_ids.is_empty());
    let event: (String, Uuid, Value) = sqlx::query_as("SELECT resource_kind,resource_id,payload FROM workspace_events WHERE event_type='milestone.archived'")
        .fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        event,
        (
            "workspace".into(),
            f.scope.workspace_id,
            json!({"kind":"milestone","id":milestone_id,"revision":archived_milestone.revision})
        )
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn definitions_return_receipts_without_read_and_kanban_writes_fence_suspension() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let board = f.board("Hot paths").await;
    let card = f.create(human(f.owner), board, "Card").await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET permissions=ARRAY['write'] WHERE id=$1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let caller = super::Caller::Agent(&agent.credential);
    let k = f.kanban();
    let mut org = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .fetch_one(&mut *org)
        .await
        .unwrap();
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&mut *org)
        .await
        .unwrap();
    let (attempt, ()) = tokio::join!(
        k.change_label(
            f.scope,
            caller,
            DefinitionChange::Create(label_fields("Fenced"))
        ),
        async {
            crate::feeds::wait_for_lock(&f.pool, "SELECT id FROM organizations WHERE id = $1")
                .await;
            org.commit().await.unwrap();
        },
    );
    assert!(matches!(
        attempt,
        Err(KanbanError::Authority(
            owlspace_server::authority::AuthorityError::OrganizationSuspended
        ))
    ));
    sqlx::query("UPDATE organizations SET name='Restored' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        let label = k
            .change_label(
                f.scope,
                caller,
                DefinitionChange::Create(label_fields("Worker label")),
            )
            .await
            .unwrap();
        let milestone = k
            .change_milestone(
                f.scope,
                caller,
                DefinitionChange::Create(milestone_fields(MilestoneStatus::Planned)),
            )
            .await
            .unwrap();
        let DefinitionMutation::Receipt(label_receipt) = &label else {
            panic!("label leaked to write-only Agent")
        };
        let DefinitionMutation::Receipt(milestone_receipt) = &milestone else {
            panic!("milestone leaked to write-only Agent")
        };
        assert_eq!(
            serde_json::to_value(&label).unwrap(),
            json!({"id":label_receipt.id,"revision":1})
        );
        assert_eq!(
            serde_json::to_value(&milestone).unwrap(),
            json!({"id":milestone_receipt.id,"revision":1})
        );
        assert!(
            k.get_label(f.scope, caller, label_receipt.id)
                .await
                .is_err()
        );
        assert!(
            k.get_milestone(f.scope, caller, milestone_receipt.id)
                .await
                .is_err()
        );
        let receipt = f
            .action(
                caller,
                &card,
                CardAction::Update(CardUpdate {
                    milestone_id: Some(Some(milestone_receipt.id)),
                    label_ids: Some(vec![label_receipt.id]),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
        assert!(receipt.card.is_none());
        assert_eq!(receipt.revision, card.revision + 1);
        assert!(matches!(
            k.change_label(
                f.scope,
                caller,
                DefinitionChange::Archive(rev(label_receipt.id, 1))
            )
            .await
            .unwrap(),
            DefinitionMutation::Receipt(_)
        ));
        assert!(matches!(
            k.change_milestone(
                f.scope,
                caller,
                DefinitionChange::Update(
                    rev(milestone_receipt.id, 1),
                    milestone_fields(MilestoneStatus::Active)
                )
            )
            .await
            .unwrap(),
            DefinitionMutation::Receipt(_)
        ));
        assert_eq!(
            k.set_auto_archive_policy(f.scope, human(f.owner), None, Some(2))
                .await
                .unwrap(),
            Some(2)
        );
    })
    .await
    .expect("Workspace writes should succeed after resuming the Organization");
}

#[tokio::test]
async fn card_completion_tracks_work_and_gate_transitions_but_not_column_migrations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let board = f.board("Completion").await;
    let card = f.create(owner, board, "Work").await;
    let agent = f.agent(DeliveryPurpose::Work).await;
    assert!(card.completed_at.is_none());
    let ready = f.move_default(&card, Category::Ready).await;
    let (active, _) = f.claim(&ready, &agent).await;
    let done = f.move_default(&active, Category::Done).await;
    assert!(done.completed_at.is_some());
    let done_location = f.location(board, Category::Done).await;
    let destination = f
        .apply(
            owner,
            Command::Column(ColumnChange::Add {
                board: done_location.board,
                category: Category::Done,
                fields: column_fields("Released", 12, false),
            }),
        )
        .await
        .unwrap()
        .id;
    f.apply(
        owner,
        Command::Column(ColumnChange::Retire {
            location: f.location(board, Category::Done).await,
            migration: Some(Retirement {
                destination: f.column(board, destination).await.column,
                cards: vec![rev(done.id, done.revision)],
            }),
        }),
    )
    .await
    .unwrap();
    let migrated = read(&f, card.id).await;
    assert_eq!(
        (migrated.completed_at, migrated.column_id),
        (done.completed_at, destination)
    );
    let reopened = f
        .action(owner, &migrated, CardAction::Reopen)
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(
        (reopened.category, reopened.completed_at),
        (Category::Backlog, None)
    );
    let ready = f.move_default(&reopened, Category::Ready).await;
    let gate = f
        .action(
            owner,
            &ready,
            CardAction::OpenGate {
                reason: "Wait".into(),
            },
        )
        .await
        .unwrap();
    let blocked = gate.card.unwrap();
    assert!(blocked.completed_at.is_none());
    let cancelled = f
        .action(
            owner,
            &blocked,
            CardAction::ResolveGate {
                expected_gate: gate.gate_id,
                destination: Category::Cancelled,
                note: None,
            },
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert!(cancelled.completed_at.unwrap() > done.completed_at.unwrap());
    assert_eq!(cancelled.category, Category::Cancelled);
    let edited = f
        .action(
            owner,
            &cancelled,
            CardAction::Update(CardUpdate {
                priority: Some(Priority::Low),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(edited.completed_at, cancelled.completed_at);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn fresh_card_organization_schema_fences_workspace_references_and_view_defaults() {
    let Some((_db, url, pool)) = common::postgres_empty().await else {
        return;
    };
    CORE_MIGRATOR.run(&pool).await.unwrap();
    let f = fixture(url, pool).await;
    let mut tx = f.auth.begin().await.unwrap();
    let foreign = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human_caller(f.owner),
            f.scope.organization_id,
            "Other",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let other = Fixture {
        scope: foreign,
        ..f.clone()
    };
    let board = f.board("Local").await;
    let card = f.create(human(f.owner), board, "Local").await;
    let other_board = other.board("Other").await;
    let other_card = other.create(human(f.owner), other_board, "Other").await;
    let other_milestone = create_milestone(&other).await;
    let other_label = create_label(&other, "Foreign").await;
    let other_agent = other.agent(DeliveryPurpose::Attention).await;
    let view = insert_view(&f, board).await;
    let other_view = insert_view(&other, other_board).await;
    for (statement, local, foreign_id) in [
        (
            "UPDATE cards SET parent_card_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            card.id,
            other_card.id,
        ),
        (
            "UPDATE cards SET milestone_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            card.id,
            other_milestone.id,
        ),
        (
            "INSERT INTO card_labels (organization_id,workspace_id,card_id,label_id) VALUES ($1,$2,$3,$4)",
            card.id,
            other_label.id,
        ),
        (
            "UPDATE saved_views SET board_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            view,
            other_board,
        ),
        (
            "UPDATE saved_views SET created_by_account_id=NULL,created_by_agent_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            view,
            other_agent.agent_id,
        ),
        (
            "INSERT INTO saved_view_defaults (organization_id,workspace_id,id,view_id) VALUES ($1,$2,$3,$4)",
            Uuid::new_v4(),
            other_view,
        ),
        (
            "INSERT INTO saved_view_defaults (organization_id,workspace_id,id,view_id,board_id) VALUES ($1,$2,gen_random_uuid(),$3,$4)",
            view,
            other_board,
        ),
    ] {
        let error = sqlx::query(AssertSqlSafe(statement))
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .bind(local)
            .bind(foreign_id)
            .execute(&f.pool)
            .await
            .unwrap_err();
        assert_sqlstate(&error, "23503");
    }
    let shape = sqlx::query("UPDATE saved_views SET definition='{}' WHERE id=$1")
        .bind(view)
        .execute(&f.pool)
        .await
        .unwrap_err();
    assert_sqlstate(&shape, "23514");
    let default = || {
        sqlx::query(
            "INSERT INTO saved_view_defaults (organization_id,workspace_id,id,view_id,board_id)
        VALUES ($1,$2,gen_random_uuid(),$3,$4)",
        )
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .bind(view)
        .bind(board)
    };
    default().execute(&f.pool).await.unwrap();
    assert_sqlstate(&default().execute(&f.pool).await.unwrap_err(), "23505");
    sqlx::query("DELETE FROM saved_views WHERE id=$1")
        .bind(view)
        .execute(&f.pool)
        .await
        .unwrap();
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM saved_view_defaults WHERE view_id=$1")
            .bind(view)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(remaining, 0);
}

async fn insert_view(f: &Fixture, board: Uuid) -> Uuid {
    sqlx::query_scalar("INSERT INTO saved_views (organization_id,workspace_id,id,board_id,name,created_by_account_id,definition)
        VALUES ($1,$2,gen_random_uuid(),$3,'Board View',$4,'{\"filters\":{},\"display\":{}}') RETURNING id")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(board).bind(f.owner).fetch_one(&f.pool).await.unwrap()
}

fn assert_sqlstate(error: &sqlx::Error, expected: &str) {
    assert_eq!(
        error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref(),
        Some(expected),
        "{error}"
    );
}

async fn another_organization(pool: &PgPool, owner: Uuid) -> WorkspaceScope {
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await
        .unwrap();
    let org = Authority::new(TenancyMode::MultiOrganization)
        .create_organization(&mut tx, human_caller(owner), "Another Organization")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    WorkspaceScope {
        organization_id: org.organization_id,
        workspace_id: org.default_workspace_id,
    }
}

async fn bare_board(db: &mut PgConnection, scope: WorkspaceScope) -> Uuid {
    sqlx::query_scalar("INSERT INTO boards (organization_id,workspace_id,id,name) VALUES ($1,$2,gen_random_uuid(),'Imported Board') RETURNING id")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(db).await.unwrap()
}

async fn bare_card(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Uuid,
    number: i64,
    category: Category,
) -> Uuid {
    sqlx::query_scalar("WITH k AS (
        INSERT INTO columns (organization_id,workspace_id,board_id,id,name,category,position)
        VALUES ($1,$2,$3,gen_random_uuid(),'Imported Column',$5,0) RETURNING id
    ) INSERT INTO cards (organization_id,workspace_id,board_id,column_id,id,title,card_number,position,updated_at)
      SELECT $1,$2,$3,k.id,gen_random_uuid(),'Imported Card',$4,0,'2026-02-01 00:00:00+00' FROM k RETURNING id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(number).bind(category).fetch_one(db).await.unwrap()
}

async fn archive_age(pool: &PgPool, card: Uuid, days: i32) -> OffsetDateTime {
    sqlx::query_scalar("UPDATE cards SET completed_at=clock_timestamp()-make_interval(days=>$2) WHERE id=$1 RETURNING completed_at")
        .bind(card).bind(days).fetch_one(pool).await.unwrap()
}

async fn is_archived(pool: &PgPool, card: Uuid) -> bool {
    sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM cards WHERE id=$1")
        .bind(card)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn board_override(f: &Fixture, days: i32) -> Uuid {
    f.apply(
        human(f.owner),
        Command::CreateBoard(BoardFields {
            name: "Policy Board".into(),
            auto_archive_completed_days_override: Some(Some(days)),
            ..Default::default()
        }),
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
async fn policy_permissions_preserve_omitted_board_override_and_compare_workspace_days() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let (writer, _) = f.person("member", Some("member")).await;
    let writer = human(writer);
    let k = f.kanban();
    assert_eq!(
        k.get_auto_archive_policy(f.scope, owner).await.unwrap(),
        None
    );
    assert_eq!(
        k.get_auto_archive_policy(f.scope, writer).await.unwrap(),
        None
    );
    assert!(
        k.set_auto_archive_policy(f.scope, writer, None, Some(1))
            .await
            .is_err()
    );
    assert!(
        k.set_auto_archive_policy(f.scope, owner, None, Some(0))
            .await
            .is_err()
    );
    assert_eq!(
        k.set_auto_archive_policy(f.scope, owner, None, Some(5))
            .await
            .unwrap(),
        Some(5)
    );
    assert!(matches!(
        k.set_auto_archive_policy(f.scope, owner, None, Some(4))
            .await,
        Err(KanbanError::PolicyConflict { current: Some(5) })
    ));
    assert_eq!(
        k.set_auto_archive_policy(f.scope, owner, Some(5), None)
            .await
            .unwrap(),
        None
    );

    let fields = |override_days| BoardFields {
        name: "Settings".into(),
        auto_archive_completed_days_override: override_days,
        ..Default::default()
    };
    assert!(
        f.apply(writer, Command::CreateBoard(fields(Some(Some(5)))))
            .await
            .is_err()
    );
    let board = board_override(&f, 0).await;
    let settings = |revision, days| {
        Command::Board(BoardChange {
            board: rev(board, revision),
            fields: fields(days),
        })
    };
    assert!(f.apply(writer, settings(1, Some(None))).await.is_err());
    let renamed = f.apply(writer, settings(1, None)).await.unwrap();
    let days: Option<i32> =
        sqlx::query_scalar("SELECT auto_archive_completed_days_override FROM boards WHERE id=$1")
            .bind(board)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(days, Some(0));
    f.apply(owner, settings(renamed.revision, Some(None)))
        .await
        .unwrap();
    let days: Option<i32> =
        sqlx::query_scalar("SELECT auto_archive_completed_days_override FROM boards WHERE id=$1")
            .bind(board)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(days, None);
}

#[tokio::test]
async fn maintenance_archives_oldest_eligible_terminal_cards_and_records_system_activity() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    f.kanban()
        .set_auto_archive_policy(f.scope, owner, None, Some(3))
        .await
        .unwrap();
    let inherited_board = f.board("Inherit").await;
    let off_board = board_override(&f, 0).await;
    let custom_board = board_override(&f, 10).await;
    let protected = f
        .create(owner, inherited_board, "Protected prerequisite")
        .await;
    let backlog = f.create(owner, inherited_board, "Backlog dependent").await;
    f.action(owner, &backlog, CardAction::AddPrerequisite(protected.id))
        .await
        .unwrap();
    let protected = f.move_default(&protected, Category::Cancelled).await;
    let inherited = f.create(owner, inherited_board, "Eligible inherited").await;
    let inherited = f.move_default(&inherited, Category::Cancelled).await;
    let off = f.create(owner, off_board, "Disabled Board").await;
    let off = f.move_default(&off, Category::Cancelled).await;
    let eligible = f.create(owner, custom_board, "Eligible override").await;
    let eligible = f.move_default(&eligible, Category::Cancelled).await;
    let young = f.create(owner, custom_board, "Age below override").await;
    let young = f.move_default(&young, Category::Cancelled).await;
    for (id, days) in [
        (protected.id, 60),
        (backlog.id, 50),
        (off.id, 40),
        (inherited.id, 8),
        (young.id, 6),
    ] {
        archive_age(&f.pool, id, days).await;
    }
    // A complete raw candidate page is ineligible owing to Board policy.
    sqlx::query("INSERT INTO cards (organization_id,workspace_id,id,card_number,board_id,column_id,title,position,completed_at)
        SELECT $1,$2,gen_random_uuid(),1000+i,$3,$4,'Ineligible prefix',1000+i, now()-interval '90 days'
        FROM generate_series(1,64) i")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(off.board_id).bind(off.column_id).execute(&f.pool).await.unwrap();
    let completed_at = archive_age(&f.pool, eligible.id, 12).await;
    let before = f.column(eligible.board_id, eligible.column_id).await;
    assert_eq!(f.jobs.run_maintenance(Some(1)).await.unwrap().processed, 2);
    assert!(is_archived(&f.pool, eligible.id).await);
    assert!(is_archived(&f.pool, inherited.id).await);
    assert_eq!(f.jobs.run_maintenance(Some(1)).await.unwrap().processed, 0);
    for card in [protected.id, backlog.id, off.id, young.id] {
        assert!(!is_archived(&f.pool, card).await);
    }
    let after = f.column(eligible.board_id, eligible.column_id).await;
    assert_eq!(after.column.expected, before.column.expected + 1);
    let event: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('actor_kind',e.actor_kind,'actor_id',e.actor_id,'revision',e.resource_revision,
            'principal_kind',a.principal_kind,'account_id',a.actor_account_id,'principal_id',a.actor_principal_id,'summary',a.summary)
        FROM workspace_events e JOIN card_activity a ON a.event_id=e.event_id WHERE e.resource_id=$1 AND e.event_type='card.archived'")
        .bind(eligible.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        event,
        json!({
            "actor_kind": "system", "actor_id": null, "revision": eligible.revision + 1,
            "principal_kind": "system", "account_id": null, "principal_id": null,
            "summary": {"archived":true, "reason":"auto_archive", "threshold_days":10,
                "completed_at":completed_at.format(&time::format_description::well_known::Rfc3339).unwrap()}
        })
    );
    let archived: (i64, Option<OffsetDateTime>) =
        sqlx::query_as("SELECT revision,completed_at FROM cards WHERE id=$1")
            .bind(eligible.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(archived, (eligible.revision + 1, Some(completed_at)));
    let invalid = sqlx::query("INSERT INTO card_activity (organization_id,workspace_id,card_id,id,principal_kind,card_revision,operation,summary)
        VALUES ($1,$2,$3,gen_random_uuid(),'system',100,'updated','{}')")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(eligible.id).execute(&f.pool).await.unwrap_err();
    assert_sqlstate(&invalid, "23514");
}

#[tokio::test]
async fn extreme_auto_archive_dates_and_policy_bounds_are_isolated_across_organizations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    for out_of_range in [0, 3651, i32::MAX] {
        assert!(matches!(
            f.kanban()
                .set_auto_archive_policy(f.scope, owner, None, Some(out_of_range))
                .await,
            Err(KanbanError::Invalid(_))
        ));
    }
    f.kanban()
        .set_auto_archive_policy(f.scope, owner, None, Some(3650))
        .await
        .unwrap();
    assert!(matches!(
        f.apply(
            owner,
            Command::CreateBoard(BoardFields {
                name: "Rejected".into(),
                auto_archive_completed_days_override: Some(Some(3651)),
                ..Default::default()
            })
        )
        .await,
        Err(KanbanError::Invalid(_))
    ));
    let max_board = board_override(&f, 3650).await;
    for (statement, id) in [
        (
            "UPDATE workspaces SET auto_archive_completed_days=3651 WHERE id=$1",
            f.scope.workspace_id,
        ),
        (
            "UPDATE boards SET auto_archive_completed_days_override=-1 WHERE id=$1",
            max_board,
        ),
    ] {
        let error = sqlx::query(statement)
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap_err();
        assert_sqlstate(&error, "23514");
    }
    let other = another_organization(&f.pool, f.owner).await;
    let mut db = f.pool.acquire().await.unwrap();
    let other_board = bare_board(&mut db, other).await;
    let stale = bare_card(&mut db, other, other_board, 1, Category::Done).await;
    sqlx::query("UPDATE workspaces SET auto_archive_completed_days=1 WHERE id=$1")
        .bind(other.workspace_id)
        .execute(&mut *db)
        .await
        .unwrap();
    let far_future = f.create(owner, max_board, "Far future").await;
    let far_future = f.move_default(&far_future, Category::Cancelled).await;
    sqlx::query("UPDATE cards SET completed_at='294276-12-31 00:00:00+00' WHERE id=$1")
        .bind(far_future.id)
        .execute(&mut *db)
        .await
        .unwrap();
    sqlx::query("UPDATE cards SET completed_at='0001-01-01 00:00:00+00' WHERE id=$1")
        .bind(stale)
        .execute(&mut *db)
        .await
        .unwrap();
    drop(db);
    f.jobs.run_maintenance(None).await.unwrap();
    assert!(is_archived(&f.pool, stale).await);
    assert!(!is_archived(&f.pool, far_future.id).await);
}

#[tokio::test]
async fn maintenance_skips_organization_row_locked_for_suspension() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let active = another_organization(&f.pool, f.owner).await;
    let mut db = f.pool.acquire().await.unwrap();
    let mut cards = Vec::new();
    for (scope, age) in [(f.scope, 10), (active, 5)] {
        let board = bare_board(&mut db, scope).await;
        let card = bare_card(&mut db, scope, board, 1, Category::Done).await;
        sqlx::query("UPDATE workspaces SET auto_archive_completed_days=1 WHERE (organization_id,id)=($1,$2)")
            .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut *db).await.unwrap();
        archive_age(&f.pool, card, age).await;
        cards.push(card);
    }
    drop(db);

    let mut suspension = f.pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .fetch_one(&mut *suspension)
        .await
        .unwrap();
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&mut *suspension)
        .await
        .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), f.jobs.run_maintenance(Some(1)))
        .await
        .expect("pending suspension must not block maintenance")
        .unwrap();
    assert_eq!(first.processed, 1);
    assert!(!is_archived(&f.pool, cards[0]).await);
    assert!(is_archived(&f.pool, cards[1]).await);

    suspension.commit().await.unwrap();
    assert_eq!(f.jobs.run_maintenance(Some(1)).await.unwrap().processed, 0);
    assert!(!is_archived(&f.pool, cards[0]).await);
}

#[tokio::test]
async fn maintenance_skips_suspended_organizations_and_busy_workspaces_without_starvation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let healthy = another_organization(&f.pool, f.owner).await;
    let authority = Authority::new(TenancyMode::MultiOrganization);
    let mut tx = f.auth.begin().await.unwrap();
    let busy = authority
        .create_workspace(
            &mut tx,
            human_caller(f.owner),
            healthy.organization_id,
            "Busy",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut db = f.pool.acquire().await.unwrap();
    let mut cards = vec![];
    for (scope, age) in [(f.scope, 100), (busy, 20), (healthy, 6)] {
        let board = bare_board(&mut db, scope).await;
        let card = bare_card(&mut db, scope, board, 1, Category::Done).await;
        sqlx::query("UPDATE workspaces SET auto_archive_completed_days=1 WHERE (organization_id,id)=($1,$2)")
            .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut *db).await.unwrap();
        sqlx::query(
            "UPDATE cards SET completed_at=clock_timestamp()-make_interval(days=>$2) WHERE id=$1",
        )
        .bind(card)
        .bind(age)
        .execute(&mut *db)
        .await
        .unwrap();
        cards.push(card);
    }
    drop(db);
    f.suspend().await;
    let mut workspace_lock = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id IN ($1,$2) FOR UPDATE")
        .bind(f.scope.workspace_id)
        .bind(busy.workspace_id)
        .fetch_all(&mut *workspace_lock)
        .await
        .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), f.jobs.run_maintenance(Some(1)))
        .await
        .expect("busy Workspace must not block maintenance")
        .unwrap();
    assert_eq!(first.processed, 1);
    assert!(is_archived(&f.pool, cards[2]).await);
    assert!(!is_archived(&f.pool, cards[0]).await);
    assert!(!is_archived(&f.pool, cards[1]).await);
    workspace_lock.rollback().await.unwrap();
    crate::scheduler::ready_maintenance_retry(&f.pool).await;
    assert_eq!(f.jobs.run_maintenance(Some(1)).await.unwrap().processed, 1);
    assert!(is_archived(&f.pool, cards[1]).await);
    assert!(!is_archived(&f.pool, cards[0]).await);
    assert_eq!(f.jobs.run_maintenance(Some(1)).await.unwrap().processed, 0);
}
