use axum::{
    http::{Method, StatusCode},
    response::IntoResponse,
};
use owlspace_server::{
    CORE_MIGRATOR,
    auth::{AuthError, BearerSurface},
    authority::{
        Authority, AuthorityError, AuthorityFuture, AuthorityLimits, AutomationLimits, QuotaPolicy,
        WorkspaceAction, WorkspaceScope,
    },
    automation::{
        AutomationError, Caller, Revision, State, audit_circuit_pause,
        calendar::{Calendar, Timing},
        schedules::{ScheduleFields, Schedules},
        triggers::{EVENT_TYPES, EventTriggerFields, EventTriggers},
    },
    jobs::JobError,
    kanban::Category,
};
use owlspace_types::{
    TenancyMode,
    automation::RunHistoryQuery,
    fleet::{AgentCredentialIssued, DeliveryPurpose},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime, macros::datetime};
use uuid::Uuid;

use crate::{
    common::{
        self,
        auth::{BROWSER, PASSWORD, call, expect, login},
    },
    kanban::{Fixture, fixture, human, server_fixture_with_quota},
};

pub(crate) struct Limits;

impl QuotaPolicy for Limits {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits {
            manage_url: Some("https://example.test/automation".into()),
            ..AuthorityLimits::default()
        })))
    }

    fn automation_limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(std::future::ready(Ok(AutomationLimits {
            max_active_schedules: Some(1),
            min_schedule_interval_seconds: 120,
            max_active_event_triggers: Some(1),
            ..AutomationLimits::default()
        })))
    }

    fn check_write_access<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            if sqlx::query_scalar("SELECT name = 'Suspended' FROM organizations WHERE id = $1")
                .bind(org)
                .fetch_one(db)
                .await?
            {
                Err(AuthorityError::OrganizationSuspended)
            } else {
                Ok(())
            }
        })
    }
}

struct StoredAutomationPolicy;

impl QuotaPolicy for StoredAutomationPolicy {
    fn limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(async move {
            let replay_retention_days: i32 =
                sqlx::query_scalar("SELECT replay_retention_days FROM test_automation_policy")
                    .fetch_one(db)
                    .await?;
            Ok(AuthorityLimits {
                replay_retention_days: u32::try_from(replay_retention_days).unwrap(),
                ..AuthorityLimits::default()
            })
        })
    }

    fn automation_limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        _: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(async move {
            let max_active_schedules: i32 =
                sqlx::query_scalar("SELECT max_active_schedules FROM test_automation_policy")
                    .fetch_one(db)
                    .await?;
            Ok(AutomationLimits {
                max_active_schedules: Some(u32::try_from(max_active_schedules).unwrap()),
                ..AutomationLimits::default()
            })
        })
    }
}

fn definition(targets: impl Into<Vec<Uuid>>) -> ScheduleFields {
    ScheduleFields {
        name: "Periodic triage".into(),
        timing: Timing::Interval {
            interval_seconds: 120,
        },
        timezone: "UTC".into(),
        prompt: "private schedule prompt".into(),
        board_id: None,
        card_id: None,
        target_agent_ids: targets.into(),
        failure_limit: 5,
    }
}

fn trigger(targets: impl Into<Vec<Uuid>>) -> EventTriggerFields {
    EventTriggerFields {
        name: "Card triage".into(),
        board_id: None,
        event_type: "card.created".into(),
        to_column_id: None,
        instructions: "private trigger instructions".into(),
        target_agent_ids: targets.into(),
    }
}

async fn grant_machine(f: &Fixture, target: Uuid) {
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT a.organization_id,a.workspace_id,g.id,a.machine_id FROM agents a JOIN groups g USING (organization_id,workspace_id)
        WHERE a.id=$1 AND g.name='default' ON CONFLICT DO NOTHING")
        .bind(target).execute(&f.pool).await.unwrap();
}

async fn target(f: &Fixture) -> AgentCredentialIssued {
    let agent = f.agent(DeliveryPurpose::Automation).await;
    grant_machine(f, agent.agent_id).await;
    agent
}

async fn issue_pat(f: &Fixture, scope: &str) -> String {
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let result = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({"label": "Automation test", "surface":"all",
        "organization_id": f.scope.organization_id, "workspaces":[{"workspace_id": f.scope.workspace_id,"scope":scope}]}), Some(&browser)).await,
        StatusCode::CREATED).await;
    result["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn schedule_creation_uses_policy_committed_under_organization_lock() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    sqlx::raw_sql(
        "CREATE TABLE test_automation_policy (max_active_schedules int, replay_retention_days int);
         INSERT INTO test_automation_policy VALUES (0, 30)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let (f, _) = server_fixture_with_quota(url, pool, None, StoredAutomationPolicy).await;
    let fields = definition([target(&f).await.agent_id]);
    let mut policy = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .execute(&mut *policy)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE test_automation_policy SET max_active_schedules = 1, replay_retention_days = 7",
    )
    .execute(&mut *policy)
    .await
    .unwrap();

    let schedules = Schedules::new(&f.auth);
    let (created, ()) = tokio::join!(
        schedules.create(f.scope, human(f.owner), &fields, "policy-switch"),
        async {
            // Observe the server connection waiting on this transaction before publishing policy.
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_locks
                         WHERE NOT granted AND pg_backend_pid() = ANY(pg_blocking_pids(pid)))",
                    )
                    .fetch_one(&mut *policy)
                    .await
                    .unwrap();
                    if blocked {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("schedule creation must wait for the Organization lock");
            policy.commit().await.unwrap();
        },
    );
    let created = created.expect("the committed policy admits one active schedule");
    let ttl_seconds: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM expires_at - occurred_at)::bigint FROM workspace_events
         WHERE (organization_id, workspace_id, resource_id) = ($1, $2, $3)
           AND event_type = 'schedule.create'",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(created.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(ttl_seconds, Duration::days(7).whole_seconds());
}

#[tokio::test]
async fn workspace_schedule_change_holds_extra_account_fences_and_commits_pause_atomically() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let extra = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Extra owner')")
        .bind(extra)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE test_workspace_setting (enabled bool NOT NULL); ")
        .execute(&f.pool)
        .await
        .unwrap();
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let session = common::auth::verified(&f.auth, &browser).await;
    let s = Schedules::new(&f.auth);
    let target = target(&f).await.agent_id;
    let schedule = s
        .create(
            f.scope,
            human(f.owner),
            &definition([target]),
            "extension-schedule",
        )
        .await
        .unwrap();
    sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,
                 scheduled_for,state,prompt,authorizer_account_id,correlation_id)
                 VALUES ($1,$2,gen_random_uuid(),$3,$4,clock_timestamp(),'pending','Fixture',$5,gen_random_uuid())")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(schedule.id).bind(schedule.revision)
        .bind(f.owner).execute(&f.pool).await.unwrap();
    for commit in [false, true] {
        let mut tx = f.auth.begin().await.unwrap();
        let mut locked = s
            .lock_workspace_change(&mut tx, f.scope, &session, Some(schedule.id), &[extra])
            .await
            .unwrap();
        let binding = locked.schedule().unwrap();
        assert_eq!(binding.revision, schedule);
        assert_eq!(binding.state, State::Active);
        assert_eq!(binding.target_agent_ids, [target]);
        for (sql, id) in [
            (
                "SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE NOWAIT",
                extra,
            ),
            (
                "SELECT id FROM organizations WHERE id=$1 FOR UPDATE NOWAIT",
                f.scope.organization_id,
            ),
            (
                "SELECT id FROM workspaces WHERE id=$1 FOR UPDATE NOWAIT",
                f.scope.workspace_id,
            ),
        ] {
            let error = sqlx::query(sql)
                .bind(id)
                .execute(&f.pool)
                .await
                .unwrap_err();
            assert_eq!(
                error.as_database_error().unwrap().code().as_deref(),
                Some("55P03")
            );
        }
        sqlx::query("INSERT INTO test_workspace_setting VALUES (false)")
            .execute(&mut **locked.transaction())
            .await
            .unwrap();
        let effect = locked.pause(schedule, "extension-pause").await.unwrap();
        assert_eq!(effect.revision().revision, schedule.revision + 1);
        if commit {
            tx.commit().await.unwrap();
            effect.publish(&f.auth);
        } else {
            tx.rollback().await.unwrap();
        }
        let (run, writes, events): (String, i64, i64) = sqlx::query_as(
            "SELECT state, (SELECT count(*) FROM test_workspace_setting),
                (SELECT count(*) FROM workspace_events WHERE resource_id=$1 AND event_type='schedule.pause')
             FROM schedule_runs WHERE schedule_id=$1",
        ).bind(schedule.id).fetch_one(&f.pool).await.unwrap();
        assert_eq!(
            (run.as_str(), writes, events),
            if commit {
                ("superseded", 1, 1)
            } else {
                ("pending", 0, 0)
            }
        );
    }
}

#[tokio::test]
async fn schedule_list_in_reads_its_uncommitted_pause_and_requires_read_access() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let outsider = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Outsider')")
        .bind(outsider)
        .execute(&f.pool)
        .await
        .unwrap();
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let session = common::auth::verified(&f.auth, &browser).await;
    let owner = Caller::Session(&session);
    let schedules = Schedules::new(&f.auth);
    let target = target(&f).await.agent_id;
    let schedule = schedules
        .create(f.scope, owner, &definition([target]), "list-in-schedule")
        .await
        .unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    let effect = schedules
        .lock_workspace_change(&mut tx, f.scope, &session, Some(schedule.id), &[])
        .await
        .unwrap()
        .pause(schedule, "list-in-pause")
        .await
        .unwrap();
    let local = schedules.list_in(&mut tx, f.scope, owner).await.unwrap();
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].id, schedule.id);
    assert_eq!(local[0].state, State::Paused);
    assert_eq!(local[0].revision, effect.revision().revision);
    assert_eq!(local[0].target_agent_ids, [target]);
    assert!(matches!(
        schedules.list_in(&mut tx, f.scope, human(outsider)).await,
        Err(AutomationError::Authority(AuthorityError::Denied))
    ));

    let outside = schedules.list(f.scope, owner).await.unwrap();
    assert_eq!(outside.len(), 1);
    assert_eq!(outside[0].id, schedule.id);
    assert_eq!(outside[0].state, State::Active);
    assert_eq!(outside[0].revision, schedule.revision);
    tx.commit().await.unwrap();
    effect.publish(&f.auth);
    assert_eq!(
        schedules.list(f.scope, owner).await.unwrap()[0].state,
        State::Paused
    );
}

#[tokio::test]
async fn automation_admission_checks_pat_scope_viewer_and_live_agent_ceiling() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let s = Schedules::new(&f.auth);
    let flow = target(&f).await;
    let fields = definition([flow.agent_id]);
    let read = issue_pat(&f, "read").await;
    let mut tx = f.auth.begin().await.unwrap();
    let error = f
        .auth
        .authorize_bearer(
            &mut tx,
            &read,
            BearerSurface::Machine,
            f.scope,
            WorkspaceAction::AutomationWrite,
        )
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        AuthError::Authority(AuthorityError::Denied)
    ));
    assert_eq!(error.into_response().status(), StatusCode::FORBIDDEN);
    tx.rollback().await.unwrap();
    assert!(matches!(
        s.create(
            f.scope,
            Caller::Delegated(&read, BearerSurface::Machine),
            &fields,
            "read"
        )
        .await,
        Err(AutomationError::Authority(AuthorityError::Denied))
    ));
    let write = issue_pat(&f, "write").await;
    s.create(
        f.scope,
        Caller::Delegated(&write, BearerSurface::Machine),
        &fields,
        "write",
    )
    .await
    .unwrap();
    let (viewer, _) = f.person("viewer", Some("viewer")).await;
    assert!(matches!(
        s.create(f.scope, human(viewer), &fields, "viewer").await,
        Err(AutomationError::Authority(AuthorityError::Denied))
    ));

    let acting = f.agent(DeliveryPurpose::Automation).await;
    sqlx::query("UPDATE agents SET permissions = ARRAY['read','automation_write'] WHERE id = $1")
        .bind(acting.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let caller = Caller::Agent(&acting.credential);
    let revision = s.create(f.scope, caller, &fields, "agent").await.unwrap();
    let (principal, details): (Uuid, Value) =
        sqlx::query_as("SELECT actor_principal_id,details FROM audit_events WHERE target_id = $1")
            .bind(revision.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(principal, acting.agent_id);
    assert_eq!(details["principal_kind"], "agent");

    let board = f.board("Agent-readable Board").await;
    let anchored = ScheduleFields {
        board_id: Some(board),
        ..fields.clone()
    };
    s.create(f.scope, caller, &anchored, "agent-anchored")
        .await
        .unwrap();
    sqlx::query("UPDATE agents SET permissions = ARRAY['automation_write'] WHERE id = $1")
        .bind(acting.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(matches!(
        s.create(f.scope, caller, &anchored, "agent-no-read").await,
        Err(AutomationError::NotFound)
    ));

    sqlx::query("DELETE FROM group_machines gm USING agents a WHERE a.id = $1 AND gm.machine_id = a.machine_id")
        .bind(flow.agent_id).execute(&f.pool).await.unwrap();
    assert!(matches!(
        s.create(f.scope, caller, &fields, "dispatch").await,
        Err(AutomationError::Authority(AuthorityError::Denied))
    ));
    grant_machine(&f, flow.agent_id).await;
    sqlx::query("UPDATE organization_members SET role = 'viewer' WHERE account_id = $1")
        .bind(f.owner)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(matches!(
        s.create(f.scope, caller, &fields, "ceiling").await,
        Err(AutomationError::Authority(AuthorityError::Denied))
    ));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture exercises the complete revision, quota and suspension lifecycle"
)]
async fn schedule_revisions_replay_original_result_and_mask_hidden_anchors() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let s = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let first = target(&f).await.agent_id;
    let second = target(&f).await.agent_id;
    let fields = definition([second, first]);
    let short = ScheduleFields {
        timing: Timing::Interval {
            interval_seconds: 119,
        },
        ..fields.clone()
    };
    assert!(matches!(
        s.create(f.scope, caller, &short, "minimum").await,
        Err(AutomationError::QuotaExceeded {
            metric: "min_schedule_interval_seconds",
            ..
        })
    ));
    let (a, b) = tokio::join!(
        s.create(f.scope, caller, &fields, "create"),
        s.create(f.scope, caller, &fields, "create")
    );
    let created = a.unwrap();
    assert_eq!(created, b.unwrap());
    assert_eq!(created.revision, 1);
    assert_eq!(s.list(f.scope, caller).await.unwrap().len(), 1);
    let row = s.get(f.scope, caller, created.id).await.unwrap();
    assert_eq!(row.target_agent_ids, vec![second, first]);
    assert_eq!(
        row.next_run_at.unwrap() - row.interval_origin.unwrap(),
        Duration::seconds(120)
    );
    assert!(matches!(
        s.create(f.scope, caller, &fields, "at-cap").await,
        Err(AutomationError::QuotaExceeded { .. })
    ));
    let changed = ScheduleFields {
        name: "Renamed".into(),
        ..fields.clone()
    };
    let updated = s
        .update(f.scope, caller, created, &changed, "update")
        .await
        .unwrap();
    assert_eq!(
        s.create(f.scope, caller, &fields, "create").await.unwrap(),
        created
    );
    assert!(matches!(
        s.update(f.scope, caller, created, &changed, "stale").await,
        Err(AutomationError::Revision { current: 2 })
    ));
    assert!(matches!(
        s.create(f.scope, caller, &changed, "create").await,
        Err(AutomationError::Authority(
            AuthorityError::IdempotencyConflict
        ))
    ));
    let paused = s.pause(f.scope, caller, updated, "pause").await.unwrap();
    assert!(
        s.get(f.scope, caller, paused.id)
            .await
            .unwrap()
            .next_run_at
            .is_none()
    );
    let other = s.create(f.scope, caller, &fields, "other").await.unwrap();
    assert!(matches!(
        s.resume(f.scope, caller, paused, "resume-at-cap").await,
        Err(AutomationError::QuotaExceeded { .. })
    ));
    s.delete(f.scope, caller, other, "delete-other")
        .await
        .unwrap();
    let resumed = s.resume(f.scope, caller, paused, "resume").await.unwrap();
    let row = s.get(f.scope, caller, paused.id).await.unwrap();
    assert_eq!(row.interval_origin, Some(row.updated_at));

    let archived = f.board("Archived").await;
    sqlx::query("UPDATE boards SET archived_at = clock_timestamp() WHERE id = $1")
        .bind(archived)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE organizations SET name = 'Suspended' WHERE id = $1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    for board in [archived, Uuid::new_v4()] {
        let hidden = ScheduleFields {
            board_id: Some(board),
            ..fields.clone()
        };
        assert!(matches!(
            s.create(f.scope, caller, &hidden, "hidden").await,
            Err(AutomationError::NotFound)
        ));
        assert!(matches!(
            s.update(f.scope, caller, created, &hidden, "hidden").await,
            Err(AutomationError::NotFound)
        ));
    }
    assert!(matches!(
        s.create(f.scope, caller, &fields, "suspended").await,
        Err(AutomationError::Authority(
            AuthorityError::OrganizationSuspended
        ))
    ));
    assert!(matches!(
        s.update(f.scope, caller, resumed, &fields, "suspended")
            .await,
        Err(AutomationError::Authority(
            AuthorityError::OrganizationSuspended
        ))
    ));
    assert!(matches!(
        s.pause(f.scope, caller, resumed, "suspended").await,
        Err(AutomationError::Authority(
            AuthorityError::OrganizationSuspended
        ))
    ));
    assert!(matches!(
        s.resume(f.scope, caller, resumed, "suspended").await,
        Err(AutomationError::Authority(
            AuthorityError::OrganizationSuspended
        ))
    ));
    let deleted = s.delete(f.scope, caller, resumed, "delete").await.unwrap();
    assert_eq!(
        s.delete(f.scope, caller, resumed, "delete").await.unwrap(),
        deleted
    );
    assert!(matches!(
        s.get(f.scope, caller, deleted.id).await,
        Err(AutomationError::NotFound)
    ));

    let audits: Vec<(String, Value)> = sqlx::query_as("SELECT operation,details FROM audit_events WHERE target_id=$1 ORDER BY (details->>'revision')::bigint")
        .bind(created.id).fetch_all(&f.pool).await.unwrap();
    assert_eq!(
        audits.iter().map(|(op, _)| op.as_str()).collect::<Vec<_>>(),
        [
            "schedule.create",
            "schedule.update",
            "schedule.pause",
            "schedule.resume",
            "schedule.delete"
        ]
    );
    for (i, (_, details)) in audits.iter().enumerate() {
        assert_eq!(details["principal_kind"], "member");
        assert_eq!(details["revision"], i + 1);
        assert!(details["changed_fields"].is_array());
        assert!(!details.to_string().contains(&fields.prompt));
    }
    let replay: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM workspace_events WHERE resource_id = $1 ORDER BY seq",
    )
    .bind(created.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        replay,
        audits
            .into_iter()
            .map(|(_, details)| details)
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn trigger_filters_caps_and_lifecycle_are_scoped() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let t = EventTriggers::new(&f.auth);
    let caller = human(f.owner);
    let agent = target(&f).await.agent_id;
    let board = f.board("Source").await;
    let other = f.board("Other").await;
    let column = f.location(board, Category::Ready).await.column.id;
    let base = EventTriggerFields {
        board_id: Some(board),
        event_type: "card.moved".into(),
        to_column_id: Some(column),
        ..trigger([agent])
    };
    for invalid in ["card.assigned", "agent.created"] {
        let fields = EventTriggerFields {
            event_type: invalid.into(),
            ..trigger([agent])
        };
        assert!(matches!(
            t.create(f.scope, caller, &fields, "invalid").await,
            Err(AutomationError::Invalid(_))
        ));
    }
    let mismatched = EventTriggerFields {
        board_id: Some(other),
        ..base.clone()
    };
    assert!(matches!(
        t.create(f.scope, caller, &mismatched, "other-column").await,
        Err(AutomationError::NotFound)
    ));
    let first = t.create(f.scope, caller, &base, "first").await.unwrap();
    assert_eq!(
        t.get(f.scope, caller, first.id).await.unwrap().to_column_id,
        Some(column)
    );
    assert!(matches!(
        t.create(f.scope, caller, &base, "at-cap").await,
        Err(AutomationError::QuotaExceeded { .. })
    ));
    let mut last = first;
    for event in EVENT_TYPES {
        let fields = EventTriggerFields {
            event_type: event.into(),
            ..trigger([agent])
        };
        last = t
            .update(f.scope, caller, last, &fields, event)
            .await
            .unwrap();
    }
    let paused = t.pause(f.scope, caller, last, "pause").await.unwrap();
    assert_eq!(
        t.list(f.scope, caller).await.unwrap()[0].state,
        State::Paused
    );
    let resumed = t.resume(f.scope, caller, paused, "resume").await.unwrap();
    t.delete(f.scope, caller, resumed, "delete").await.unwrap();
    assert!(t.list(f.scope, caller).await.unwrap().is_empty());
    let checks: (i64, bool) = sqlx::query_as("SELECT count(*),bool_and(details ?& ARRAY['principal_kind','revision','changed_fields']
        AND details::text NOT LIKE '%private trigger instructions%') FROM audit_events WHERE target_id=$1")
        .bind(first.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(checks, (11, true));
}

#[tokio::test]
async fn once_and_cron_deadlines_use_the_calendar_at_the_storage_boundary() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let service = Schedules::new(&f.auth);
    let caller = human(f.owner);
    let agent = target(&f).await.agent_id;
    let when = datetime!(2000-01-01 12:30:00.123456999 UTC);
    let fields = ScheduleFields {
        timing: Timing::Once { once_at: when },
        ..definition([agent])
    };
    let created = service
        .create(f.scope, caller, &fields, "once")
        .await
        .unwrap();
    let stored = service.get(f.scope, caller, created.id).await.unwrap();
    assert_eq!(
        stored.next_run_at,
        Some(datetime!(2000-01-01 12:30:00.123456 UTC))
    );
    let paused = service
        .pause(f.scope, caller, created, "paused")
        .await
        .unwrap();
    let resumed = service
        .resume(f.scope, caller, paused, "resumed")
        .await
        .unwrap();
    let stored = service.get(f.scope, caller, resumed.id).await.unwrap();
    assert_eq!(stored.next_run_at, Some(stored.updated_at));
    sqlx::query("UPDATE schedules SET state = 'completed',next_run_at = NULL WHERE id = $1")
        .bind(resumed.id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(matches!(
        service.resume(f.scope, caller, resumed, "completed").await,
        Err(AutomationError::Invalid(_))
    ));

    let fields = ScheduleFields {
        timing: Timing::Cron {
            cron_expr: "* * * * *".into(),
        },
        timezone: "America/New_York".into(),
        ..fields
    };
    let created = service
        .create(f.scope, caller, &fields, "cron")
        .await
        .unwrap();
    let stored = service.get(f.scope, caller, created.id).await.unwrap();
    assert_eq!(stored.timezone, "America/New_York");
    let limits = f
        .auth
        .authority()
        .automation_limits(&mut f.pool.acquire().await.unwrap(), f.scope)
        .await
        .unwrap();
    let calendar = Calendar::new(
        &fields.timing,
        &stored.timezone,
        limits.min_schedule_interval_seconds,
    )
    .unwrap();
    assert_eq!(
        stored.next_run_at.unwrap(),
        calendar.next_on_enable(stored.created_at).unwrap()
    );
}

struct Legacy {
    scope: WorkspaceScope,
    owner: Uuid,
    machine: Uuid,
    agent: Uuid,
    board: Uuid,
    card: Uuid,
}

async fn seed_dispatch_fixture(pool: &PgPool) -> Legacy {
    let [owner, machine, agent, board, column, card] = [(); 6].map(|()| Uuid::new_v4());
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Owner')")
        .bind(owner)
        .execute(&mut *tx)
        .await
        .unwrap();
    let org = Authority::new(TenancyMode::SingleOrganization)
        .bootstrap_single(&mut tx, owner, "Dispatch fixture")
        .await
        .unwrap();
    let scope = WorkspaceScope {
        organization_id: org.organization_id,
        workspace_id: org.default_workspace_id,
    };
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'managed_service','Worker')")
        .bind(scope.organization_id).bind(machine).bind(owner).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO agents (organization_id,workspace_id,id,machine_id,owner_account_id,name,delivery_purposes,permissions)
        VALUES ($1,$2,$3,$4,$5,'Worker',ARRAY['work','attention','automation'],ARRAY['read','write'])")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).bind(machine).bind(owner).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO principals (organization_id,workspace_id,id,kind,agent_id) VALUES ($1,$2,$3,'agent',$3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO boards (organization_id,workspace_id,id,name) VALUES ($1,$2,$3,'Work')",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO columns (organization_id,workspace_id,board_id,id,name,category,position) VALUES ($1,$2,$3,$4,'Ready','ready',0)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(column).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,card_number,title,position) VALUES ($1,$2,$3,$4,$5,1,'Work',0)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(board).bind(column).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,
        actor_account_id,authorizer_account_id,correlation_id,card_id,board_id,eligibility_generation,route_mode,state)
        SELECT $1,$2,gen_random_uuid(),$3,$4,d.purpose,d.input_kind,'member',$5,$6,$7,$8,$9,d.generation,'managed','pending'
        FROM (VALUES ('work','work',1),('attention','explicit_mention',NULL)) d(purpose,input_kind,generation)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(agent).bind(owner).bind(owner)
        .bind(Uuid::new_v4()).bind(card).bind(board).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    Legacy {
        scope,
        owner,
        machine,
        agent,
        board,
        card,
    }
}

fn constraint(error: &sqlx::Error, name: &str) {
    let database = error.as_database_error().unwrap();
    assert_eq!(database.code().as_deref(), Some("23514"));
    assert_eq!(database.constraint(), Some(name), "{error}");
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "work, attention, and automation rows must exercise the same baseline delivery constraints"
)]
async fn pg17_baseline_preserves_delivery_kinds_and_fences_automation_shape() {
    let Some((_db, _, pool)) = common::postgres_empty().await else {
        return;
    };
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(version.starts_with("17"), "{version}");
    CORE_MIGRATOR.run(&pool).await.unwrap();
    let old = seed_dispatch_fixture(&pool).await;
    let kinds: Vec<(String, String)> =
        sqlx::query_as("SELECT purpose,input_kind FROM deliveries ORDER BY purpose")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        kinds,
        vec![
            ("attention".into(), "explicit_mention".into()),
            ("work".into(), "work".into())
        ]
    );
    let scheduled = Uuid::new_v4();
    let run = Uuid::new_v4();
    sqlx::query("INSERT INTO schedules (organization_id,workspace_id,id,name,state,kind,once_at,timezone,prompt,authorizer_account_id)
        VALUES ($1,$2,$3,'Test','paused','once',clock_timestamp(),'UTC','test',$4)")
        .bind(old.scope.organization_id).bind(old.scope.workspace_id).bind(scheduled).bind(old.owner).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,scheduled_for,state,prompt,authorizer_account_id,correlation_id)
        VALUES ($1,$2,$3,$4,1,clock_timestamp(),'pending','test',$5,$3)")
        .bind(old.scope.organization_id).bind(old.scope.workspace_id).bind(run).bind(scheduled).bind(old.owner).execute(&pool).await.unwrap();
    let delivery = sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,
        authorizer_account_id,correlation_id,route_mode,state,schedule_run_id,board_id,card_id)
        VALUES ($1,$2,$3,$4,$5,'automation','automation','system',$6,$3,'managed','pending',$7,$8,$9)")
        .bind(old.scope.organization_id).bind(old.scope.workspace_id).bind(Uuid::new_v4()).bind(old.machine).bind(old.agent).bind(old.owner)
        .bind(run).bind(old.board).bind(old.card).execute(&pool).await.unwrap();
    assert_eq!(delivery.rows_affected(), 1);
    for (statement, expected) in [
        (
            "UPDATE deliveries SET schedule_run_id = NULL WHERE purpose = 'automation'",
            "deliveries_anchor_check",
        ),
        (
            "UPDATE deliveries SET input_kind = 'ambient' WHERE purpose = 'automation'",
            "deliveries_automation_input_check",
        ),
        (
            "UPDATE deliveries SET eligibility_generation = 1 WHERE purpose = 'automation'",
            "deliveries_anchor_check",
        ),
        (
            "UPDATE deliveries SET board_id = NULL WHERE purpose = 'automation'",
            "deliveries_anchor_check",
        ),
        (
            "UPDATE deliveries SET input_kind = 'automation' WHERE purpose = 'attention'",
            "deliveries_automation_input_check",
        ),
    ] {
        constraint(
            &sqlx::query(sqlx::AssertSqlSafe(statement))
                .execute(&pool)
                .await
                .unwrap_err(),
            expected,
        );
    }
    constraint(
        &sqlx::query("UPDATE deliveries SET schedule_run_id = $1 WHERE purpose = 'work'")
            .bind(run)
            .execute(&pool)
            .await
            .unwrap_err(),
        "deliveries_anchor_check",
    );
    let id = audit_circuit_pause(
        &mut pool.acquire().await.unwrap(),
        old.scope,
        Revision {
            id: scheduled,
            revision: 2,
        },
        run,
    )
    .await
    .unwrap();
    let details: Value = sqlx::query_scalar("SELECT details FROM audit_events WHERE id = $1 AND actor_account_id IS NULL AND actor_principal_id IS NULL")
        .bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(details["principal_kind"], "system");
    assert_eq!(details["cause_run_id"], run.to_string());
    for statement in [
        "UPDATE audit_events SET operation = 'schedule.pause' WHERE id = $1",
        "UPDATE audit_events a SET actor_account_id = (SELECT om.account_id FROM organization_members om WHERE om.organization_id = a.organization_id LIMIT 1) WHERE id = $1",
    ] {
        constraint(
            &sqlx::query(sqlx::AssertSqlSafe(statement))
                .bind(id)
                .execute(&pool)
                .await
                .unwrap_err(),
            "audit_events_actor_check",
        );
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario compares claimed, receipted, and selection-pending rows across mutations"
)]
async fn configuration_mutation_supersedes_only_unclaimed_runs_and_releases_event_pin() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let schedules = Schedules::new(&f.auth);
    let triggers = EventTriggers::new(&f.auth);
    let caller = human(f.owner);
    let agent = target(&f).await.agent_id;
    let schedule = schedules
        .create(f.scope, caller, &definition([agent]), "schedule")
        .await
        .unwrap();
    let trigger = triggers
        .create(f.scope, caller, &trigger([agent]), "trigger")
        .await
        .unwrap();
    let mut run_ids = Vec::new();
    for (i, (run_state, delivery_state)) in [("pending", "receipted"), ("running", "claimed")]
        .into_iter()
        .enumerate()
    {
        let run = Uuid::new_v4();
        let scheduled_for =
            OffsetDateTime::UNIX_EPOCH + Duration::seconds(i64::try_from(i).unwrap());
        run_ids.push(run);
        sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,scheduled_for,state,
            selected_agent_id,prompt,authorizer_account_id,correlation_id,retry_at) VALUES ($1,$2,$3,$4,1,$5,$6,$7,'snapshot',$8,$3,$5)")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(run).bind(schedule.id).bind(scheduled_for).bind(run_state)
            .bind(agent).bind(f.owner).execute(&f.pool).await.unwrap();
        sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,
            actor_kind,authorizer_account_id,correlation_id,route_mode,state,schedule_run_id,claim_by,lease_until)
            SELECT $1,$2,$3,machine_id,id,'automation','automation','system',$4,$3,'managed',$5,$6,clock_timestamp(),clock_timestamp()
            FROM agents WHERE id = $7")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(Uuid::new_v4()).bind(f.owner).bind(delivery_state).bind(run).bind(agent)
            .execute(&f.pool).await.unwrap();
    }
    let event: Uuid =
        sqlx::query_scalar("SELECT event_id FROM workspace_events WHERE resource_id=$1")
            .bind(trigger.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let run = Uuid::new_v4();
    sqlx::query("INSERT INTO trigger_runs (organization_id,workspace_id,id,trigger_id,trigger_revision,source_event_id,live_event_id,
        source_event_type,source_event_payload,source_actor_kind,source_actor_account_id,state,instructions,authorizer_account_id,correlation_id,retry_at)
        VALUES ($1,$2,$3,$4,1,$5,$5,'card.created','{}','member',$6,'pending_selection','snapshot',$6,$3,clock_timestamp())")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(run).bind(trigger.id).bind(event).bind(f.owner).execute(&f.pool).await.unwrap();
    let error = sqlx::query("DELETE FROM workspace_events WHERE event_id=$1")
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    triggers
        .pause(f.scope, caller, trigger, "pause")
        .await
        .unwrap();
    let row = triggers
        .get_run(f.scope, caller, trigger.id, run)
        .await
        .unwrap();
    assert_eq!(row.state, "superseded");
    assert!(row.retry_at.is_none() && row.terminal_at.is_some());
    sqlx::query("DELETE FROM workspace_events WHERE event_id=$1")
        .bind(event)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        triggers
            .list_runs(f.scope, caller, trigger.id, &RunHistoryQuery::default())
            .await
            .unwrap()
            .runs
            .len(),
        1
    );

    schedules
        .delete(f.scope, caller, schedule, "delete")
        .await
        .unwrap();
    let rows = schedules
        .list_runs(f.scope, caller, schedule.id, &RunHistoryQuery::default())
        .await
        .unwrap();
    assert_eq!(
        rows.runs
            .iter()
            .map(|row| row.state.as_str())
            .collect::<Vec<_>>(),
        ["running", "superseded"]
    );
    let superseded = schedules
        .get_run(f.scope, caller, schedule.id, run_ids[0])
        .await
        .unwrap();
    assert!(superseded.retry_at.is_none() && superseded.terminal_at.is_some());
    let delivery: (String, bool) = sqlx::query_as(
        "SELECT state,num_nonnulls(retry_at,claim_by,attempt_lease_until,lease_until)=0
        FROM deliveries WHERE schedule_run_id=$1",
    )
    .bind(run_ids[0])
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(delivery, ("superseded".into(), true));
}

mod firing;

mod http;
mod lifecycle;

async fn seed_expired_history(
    f: &Fixture,
    scope: WorkspaceScope,
    schedule_age: i64,
    trigger_age: i64,
) -> (Uuid, Uuid) {
    let (schedule, trigger, scheduled, triggered) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = f.auth.begin().await.unwrap();
    sqlx::query("INSERT INTO schedules (organization_id,workspace_id,id,name,state,kind,once_at,timezone,prompt,authorizer_account_id)
        VALUES ($1,$2,$3,'Completed','completed','once',statement_timestamp(),'UTC','Prompt',$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(schedule).bind(f.owner).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO event_triggers (organization_id,workspace_id,id,name,state,event_type,instructions,authorizer_account_id)
        VALUES ($1,$2,$3,'Paused','paused','card.created','Prompt',$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(trigger).bind(f.owner).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,scheduled_for,state,prompt,authorizer_account_id,correlation_id,terminal_at)
        VALUES ($1,$2,$3,$4,1,statement_timestamp(),'succeeded','Prompt',$5,$3,statement_timestamp()-$6 * interval '1 day')")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(scheduled).bind(schedule).bind(f.owner).bind(schedule_age).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO trigger_runs (organization_id,workspace_id,id,trigger_id,trigger_revision,source_event_id,source_event_type,source_event_payload,
        source_actor_kind,state,instructions,authorizer_account_id,correlation_id,terminal_at)
        VALUES ($1,$2,$3,$4,1,gen_random_uuid(),'card.created','{}','system','succeeded','Prompt',$5,$3,statement_timestamp()-$6 * interval '1 day')")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(triggered).bind(trigger).bind(f.owner).bind(trigger_age).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    (scheduled, triggered)
}

#[tokio::test]
async fn maintenance_prunes_oldest_terminal_runs_across_workspaces_and_types() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let Caller::Human(owner) = human(f.owner) else {
        unreachable!()
    };
    let mut tx = f.auth.begin().await.unwrap();
    let other = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            owner,
            f.scope.organization_id,
            "Other automation history",
            owlspace_server::authority::DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (schedule_a, trigger_a) = seed_expired_history(&f, f.scope, 33, 31).await;
    let (schedule_b, trigger_b) = seed_expired_history(&f, other, 32, 34).await;
    sqlx::raw_sql(
        "CREATE TABLE retention_delete_order (seq bigint GENERATED ALWAYS AS IDENTITY, id uuid);
         CREATE FUNCTION record_retention_delete() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN INSERT INTO retention_delete_order (id) VALUES (OLD.id); RETURN OLD; END $$;
         CREATE TRIGGER record_retention_delete AFTER DELETE ON schedule_runs FOR EACH ROW
             EXECUTE FUNCTION record_retention_delete();
         CREATE TRIGGER record_retention_delete AFTER DELETE ON trigger_runs FOR EACH ROW
             EXECUTE FUNCTION record_retention_delete();",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let first = f.jobs.run_maintenance(Some(1)).await.unwrap();
    let order: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM retention_delete_order ORDER BY seq")
        .fetch_all(&f.pool)
        .await
        .unwrap();
    assert_eq!(order, [trigger_b, schedule_a, schedule_b, trigger_a]);
    assert_eq!(first.processed, order.len() as u64);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM schedule_runs)+(SELECT count(*) FROM trigger_runs)",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
}

async fn duplicate_schedule_runs(pool: &sqlx::PgPool, run: Uuid, count: i32) {
    sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,
        scheduled_for,state,prompt,authorizer_account_id,correlation_id,terminal_at)
        SELECT organization_id,workspace_id,gen_random_uuid(),schedule_id,schedule_revision,
               scheduled_for+n*interval '1 second',state,prompt,authorizer_account_id,
               gen_random_uuid(),terminal_at FROM schedule_runs CROSS JOIN generate_series(1,$2) AS s(n) WHERE id=$1")
        .bind(run).bind(count).execute(pool).await.unwrap();
}

#[tokio::test]
async fn automation_retention_rotates_past_busy_prefix_into_another_workspace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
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
            "Healthy retention tail",
            owlspace_server::authority::DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (busy, _) = seed_expired_history(&f, f.scope, 45, 45).await;
    let (tail, _) = seed_expired_history(&f, healthy, 35, 35).await;
    duplicate_schedule_runs(&f.pool, busy, 64).await;
    let mut locked = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .execute(&mut *locked)
        .await
        .unwrap();
    let present = |id| {
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1)")
            .bind(id)
            .fetch_one(&f.pool)
    };
    for _ in 0..12 {
        crate::scheduler::ready_maintenance_retry(&f.pool).await;
        f.jobs.run_maintenance(Some(1)).await.unwrap();
        if !present(tail).await.unwrap() {
            break;
        }
    }
    assert!(
        !present(tail).await.unwrap(),
        "busy prefix starved the healthy tail"
    );
    assert!(present(busy).await.unwrap(), "locked Workspace was pruned");
    locked.commit().await.unwrap();
    for _ in 0..12 {
        crate::scheduler::ready_maintenance_retry(&f.pool).await;
        f.jobs.run_maintenance(Some(10)).await.unwrap();
        if !present(busy).await.unwrap() {
            break;
        }
    }
    assert!(
        !present(busy).await.unwrap(),
        "scan never revisited the skipped prefix"
    );
}

struct RetentionByOrganization(Uuid);

impl QuotaPolicy for RetentionByOrganization {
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
        scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        let retention = if scope.organization_id == self.0 {
            1
        } else {
            30
        };
        Box::pin(std::future::ready(Ok(AutomationLimits {
            automation_run_retention_days: retention,
            ..AutomationLimits::default()
        })))
    }
}

async fn seed_retention_tail(pool: &PgPool, tail: WorkspaceScope) {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO organizations (id,kind,name,default_workspace_id) VALUES ($1,'team','Retention tail',$2)")
        .bind(tail.organization_id).bind(tail.workspace_id).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Retention tail')")
        .bind(tail.organization_id)
        .bind(tail.workspace_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn automation_retention_advances_over_ineligible_pages_to_a_shorter_policy() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let tail = WorkspaceScope {
        organization_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
    };
    let (f, _) = server_fixture_with_quota(
        url,
        pool,
        None,
        RetentionByOrganization(tail.organization_id),
    )
    .await;
    seed_retention_tail(&f.pool, tail).await;
    let (head, _) = seed_expired_history(&f, f.scope, 20, 20).await;
    let (tail_schedule, tail_trigger) = seed_expired_history(&f, tail, 7, 7).await;
    duplicate_schedule_runs(&f.pool, head, 320).await;

    // No time is advanced: traversing an ineligible page must not enter stall backoff.
    for _ in 0..4 {
        if f.jobs
            .run_maintenance(Some(50))
            .await
            .unwrap()
            .next_wake_at
            .is_none()
        {
            break;
        }
    }
    let (preserved, tail_left): (i64, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM schedule_runs WHERE organization_id=$1),
         EXISTS(SELECT 1 FROM schedule_runs WHERE id=$2) OR EXISTS(SELECT 1 FROM trigger_runs WHERE id=$3)",
    ).bind(f.scope.organization_id).bind(tail_schedule).bind(tail_trigger).fetch_one(&f.pool).await.unwrap();
    assert_eq!(preserved, 321);
    assert!(
        !tail_left,
        "ineligible pages must not starve the shorter-retention Organization"
    );
}

struct SlowRetentionPolicy(f64);

impl QuotaPolicy for SlowRetentionPolicy {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(async { Ok(AuthorityLimits::default()) })
    }

    fn automation_limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        _: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(async move {
            sqlx::query("SELECT pg_sleep($1)")
                .bind(self.0)
                .execute(db)
                .await?;
            Ok(AutomationLimits::default())
        })
    }
}

#[tokio::test]
async fn retention_finishes_with_slow_postgres_policy_reads() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, SlowRetentionPolicy(0.3)).await;
    seed_expired_history(&f, f.scope, 45, 46).await;
    let result = f.jobs.run_maintenance(Some(10)).await.unwrap();
    assert_eq!(result.processed, 2);
    assert_eq!(result.next_wake_at, None, "the fixed-cutoff pass closed");
}

#[tokio::test]
async fn automation_retention_checkpoints_and_backs_off_on_a_policy_timeout() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, SlowRetentionPolicy(6.0)).await;
    let (head, _) = seed_expired_history(&f, f.scope, 45, 0).await;
    duplicate_schedule_runs(&f.pool, head, 32).await;
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=clock_timestamp(), ready_at=clock_timestamp(),
        next_start_at=clock_timestamp()+interval '6 hours', remaining_kinds=1<<17",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let sweep = f.jobs.run_maintenance(Some(32)).await.unwrap();
    let (stalls, cursor, ready_at): (i32, Value, OffsetDateTime) = sqlx::query_as(
        "SELECT (kind_stalls->'17'->>'consecutive_stalls')::integer, automation_cursor, ready_at FROM maintenance_pass",
    ).fetch_one(&f.pool).await.unwrap();
    assert_eq!(sweep.processed, 0);
    assert_eq!(stalls, 1);
    assert!(
        cursor["after"].is_array(),
        "the attempted key was committed despite the timeout"
    );
    assert_eq!(cursor["revisit"], true);
    assert_eq!(sweep.next_wake_at, Some(ready_at));
    assert!(ready_at > OffsetDateTime::now_utc() + time::Duration::seconds(3));
}

enum RetentionFault {
    Timeout,
    QueryError,
}

struct FaultyRetentionPolicy {
    healthy_org: Uuid,
    fault: RetentionFault,
}

impl QuotaPolicy for FaultyRetentionPolicy {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }

    fn automation_limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(async move {
            if scope.organization_id != self.healthy_org {
                match self.fault {
                    RetentionFault::Timeout => {
                        sqlx::query("SELECT pg_sleep(6)").execute(db).await?
                    }
                    RetentionFault::QueryError => sqlx::query("SELECT 1 / 0").execute(db).await?,
                };
            }
            Ok(AutomationLimits::default())
        })
    }
}

async fn retention_fault_fixture(
    url: String,
    pool: PgPool,
    fault: RetentionFault,
) -> (Fixture, WorkspaceScope) {
    let tail = WorkspaceScope {
        organization_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
    };
    let (f, _) = server_fixture_with_quota(
        url,
        pool,
        None,
        FaultyRetentionPolicy {
            healthy_org: tail.organization_id,
            fault,
        },
    )
    .await;
    seed_retention_tail(&f.pool, tail).await;
    (f, tail)
}

#[tokio::test]
async fn automation_retention_resumes_after_the_sixth_stall_in_the_next_window() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, tail) = retention_fault_fixture(url, pool, RetentionFault::Timeout).await;
    let (head, trigger) = seed_expired_history(&f, f.scope, 45, 0).await;
    // Keep all runs from the slow Organization in the prefix.
    sqlx::query("DELETE FROM trigger_runs WHERE id=$1")
        .bind(trigger)
        .execute(&f.pool)
        .await
        .unwrap();
    duplicate_schedule_runs(&f.pool, head, 5).await;
    let (tail_run, _) = seed_expired_history(&f, tail, 40, 0).await;
    let prefix: Vec<(OffsetDateTime, Uuid, Uuid, Uuid, i16)> = sqlx::query_as(
        "SELECT terminal_at,organization_id,workspace_id,id,0::smallint FROM schedule_runs
         WHERE organization_id=$1 ORDER BY terminal_at,organization_id,workspace_id,id",
    )
    .bind(f.scope.organization_id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    let sixth = prefix[5].3;
    let cutoff: OffsetDateTime = sqlx::query_scalar(
        "UPDATE maintenance_pass SET cutoff_at=statement_timestamp()-interval '6 hours',
         ready_at=statement_timestamp(), next_start_at=statement_timestamp()+interval '1 hour',
         remaining_kinds=1<<17, automation_cursor=$1, kind_stalls=$2 RETURNING cutoff_at",
    )
    .bind(json!({"after": prefix[4], "revisit": true}))
    .bind(json!({"17": {
        "consecutive_stalls": 5, "retry_at": OffsetDateTime::now_utc() - Duration::seconds(1),
    }}))
    .fetch_one(&f.pool)
    .await
    .unwrap();

    let last = f.jobs.run_maintenance(Some(10)).await.unwrap();
    let (stalls, cursor, next_start): (i32, Value, OffsetDateTime) = sqlx::query_as(
        "SELECT (kind_stalls->'17'->>'consecutive_stalls')::int,automation_cursor,next_start_at
         FROM maintenance_pass",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(last.processed, 0);
    assert_eq!(last.next_wake_at, Some(next_start));
    assert_eq!(stalls, 6);
    assert_eq!(cursor["after"][3], json!(sixth));
    assert_eq!(cursor["revisit"], true);

    sqlx::query("UPDATE maintenance_pass SET next_start_at=statement_timestamp()")
        .execute(&f.pool)
        .await
        .unwrap();
    f.jobs.run_maintenance(Some(10)).await.unwrap();
    let (new_cutoff, retry, cursor, tail_left, prefix_left): (OffsetDateTime, bool, Value, bool, i64) = sqlx::query_as(
        "SELECT cutoff_at,(remaining_kinds & (1<<17))<>0 AND (kind_stalls->'17'->>'consecutive_stalls')::int=1,
         automation_cursor, EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1),
         (SELECT count(*) FROM schedule_runs WHERE organization_id=$2) FROM maintenance_pass",
    ).bind(tail_run).bind(f.scope.organization_id).fetch_one(&f.pool).await.unwrap();
    assert!(
        new_cutoff > cutoff,
        "the new window must refresh the cutoff"
    );
    assert!(!tail_left, "rollover restarted at the failing prefix");
    assert_eq!(prefix_left, 6);
    assert!(cursor["after"].is_null(), "the tail was exhausted");
    assert!(
        retry,
        "the skipped prefix must remain pending after wrap with fresh backoff"
    );
}

#[tokio::test]
async fn automation_retention_reports_policy_query_error_without_losing_progress() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, tail) = retention_fault_fixture(url, pool, RetentionFault::QueryError).await;
    let (head, _) = seed_expired_history(&f, f.scope, 45, 0).await;
    let (tail_run, _) = seed_expired_history(&f, tail, 40, 0).await;
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=statement_timestamp(),ready_at=statement_timestamp(),
         next_start_at=statement_timestamp()+interval '6 hours',remaining_kinds=1<<17",
    ).execute(&f.pool).await.unwrap();

    let error = f.jobs.run_maintenance(Some(1)).await.unwrap_err();
    let JobError::MaintenanceSlice { next_wake_at, .. } = &error else {
        panic!("expected a reported job error with a retry deadline: {error:?}");
    };
    let database = std::iter::successors(Some(&error as &dyn std::error::Error), |error| {
        error.source()
    })
    .find_map(|error| error.downcast_ref::<sqlx::Error>())
    .and_then(sqlx::Error::as_database_error)
    .expect("expected the PostgreSQL policy error");
    assert_eq!(database.code().as_deref(), Some("22012"));
    let (cursor, ready_at, head_left, tail_left): (Value, OffsetDateTime, bool, bool) =
        sqlx::query_as(
            "SELECT automation_cursor,ready_at,EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1),
         EXISTS(SELECT 1 FROM schedule_runs WHERE id=$2) FROM maintenance_pass",
        )
        .bind(head)
        .bind(tail_run)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(cursor["after"][3], json!(tail_run));
    assert_eq!(cursor["revisit"], true);
    assert_eq!(*next_wake_at, ready_at);
    assert!(head_left, "the failed row is retained for a later retry");
    assert!(
        !tail_left,
        "one policy error must not starve a healthy Organization"
    );
}

#[tokio::test]
async fn scheduled_maintenance_rolls_the_window_past_an_unavailable_run() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let (blocked, _) = seed_expired_history(&f, f.scope, 45, 0).await;
    let mut lock = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM schedule_runs WHERE id=$1 FOR UPDATE")
        .bind(blocked)
        .execute(&mut *lock)
        .await
        .unwrap();
    let first = f.jobs.run_maintenance(Some(10)).await.unwrap();
    assert!(first.next_wake_at.is_some());
    let cutoff: OffsetDateTime = sqlx::query_scalar("SELECT cutoff_at FROM maintenance_pass")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO idempotency_records (organization_id,actor_account_id,operation,key,request_hash,result_id,expires_at)
         VALUES ($1,$2,'rollover','later',sha256('fixture'),gen_random_uuid(),$3+interval '1 microsecond')",
    )
    .bind(f.scope.organization_id)
    .bind(f.owner)
    .bind(cutoff)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE maintenance_pass SET next_start_at=statement_timestamp(),
         ready_at=statement_timestamp()+interval '10 seconds',
         lease_token=gen_random_uuid(),lease_until=statement_timestamp()+interval '20 seconds'",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let missed = f.jobs.run_maintenance(Some(10)).await.unwrap();
    assert_eq!(
        missed.processed, 0,
        "the scheduled trigger must respect the old lease"
    );
    sqlx::query("UPDATE maintenance_pass SET lease_until=statement_timestamp()")
        .execute(&f.pool)
        .await
        .unwrap();
    f.jobs.run_due_jobs(Some(10)).await.unwrap();
    let (new_cutoff, live, expired): (OffsetDateTime, bool, bool) = sqlx::query_as(
        "SELECT cutoff_at, EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1),
                EXISTS(SELECT 1 FROM idempotency_records WHERE operation='rollover')
         FROM maintenance_pass",
    )
    .bind(blocked)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(new_cutoff > cutoff);
    assert!(live, "the preceding run is still locked");
    assert!(!expired, "the next window pruned an independent kind");
    lock.rollback().await.unwrap();
}
