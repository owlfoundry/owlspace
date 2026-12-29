use crate::common::{self, auth as browser};
use axum::{
    Router,
    http::{Method, StatusCode as S},
};
use browser::{BROWSER, Browser, PASSWORD, call, expect, login, registration, secret, session};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    authority::{Authority, AuthorityLimits, WorkspaceScope},
    events::{self, WorkspaceEventInput},
    inbox::{self, NotificationCategory as Category, NotificationInput},
    jobs::JobRunner,
};
use owlspace_types::TenancyMode;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

struct Person {
    browser: Browser,
    id: Uuid,
}

async fn fixture(url: String, pool: &PgPool) -> (Router, JobRunner, WorkspaceScope, Person) {
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        internal_shared_secret: Some(secret("test-feeds-key")),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
            .fetch_one(pool)
            .await
            .unwrap();
    let (browser, body) = login(&built.router, "owner@example.test", PASSWORD).await;
    (
        built.router,
        built.jobs.unwrap(),
        WorkspaceScope {
            organization_id,
            workspace_id,
        },
        person(browser, &body),
    )
}

fn person(browser: Browser, body: &Value) -> Person {
    Person {
        browser,
        id: serde_json::from_value(body["account_id"].clone()).unwrap(),
    }
}

async fn signup(app: &Router, email: &str) -> Person {
    let (browser, body) = session(
        call(
            app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration(email),
            None,
        )
        .await,
    )
    .await;
    person(browser, &body)
}

async fn workspace(pool: &PgPool, scope: WorkspaceScope) -> WorkspaceScope {
    let workspace_id = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id, id, name, default_access) VALUES ($1, $2, 'Private', 'none')")
        .bind(scope.organization_id).bind(workspace_id).execute(pool).await.unwrap();
    WorkspaceScope {
        workspace_id,
        ..scope
    }
}

fn base(scope: WorkspaceScope) -> String {
    format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        scope.organization_id, scope.workspace_id
    )
}

async fn get(app: &Router, path: &str, browser: &Browser) -> Value {
    expect(
        call(app, Method::GET, path, Value::Null, Some(browser)).await,
        S::OK,
    )
    .await
}

pub(super) async fn wait_for_lock(pool: &PgPool, query_prefix: &str) {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND pid <> pg_backend_pid()
                   AND wait_event_type = 'Lock' AND starts_with(query, $1))",
            )
            .bind(query_prefix)
            .fetch_one(pool)
            .await
            .unwrap();
            if blocked {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("HTTP transaction reached its PostgreSQL lock");
}

fn event(scope: WorkspaceScope, kind: &str) -> WorkspaceEventInput {
    WorkspaceEventInput {
        event_id: Uuid::new_v4(),
        event_type: "test.changed".into(),
        resource_kind: kind.into(),
        resource_id: scope.workspace_id,
        resource_revision: None,
        actor_kind: "system".into(),
        actor_id: None,
        audit_event_id: None,
        correlation_id: None,
        causation_id: None,
        payload: json!({"test": true}),
        occurred_at: OffsetDateTime::now_utc() - Duration::days(3),
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn replay_orders_concurrent_commits_and_scans_invisible_rows() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let authority = Authority::new(TenancyMode::SingleOrganization);
    let other = signup(&app, "other@example.test").await;
    let other_scope = workspace(&pool, scope).await;
    let uri = format!("{}/events", base(scope));

    let mut slow = pool.begin().await.unwrap();
    let replay_ttl = authority
        .workspace_replay_ttl(&mut slow, scope)
        .await
        .unwrap();
    assert_eq!(
        events::append(&mut slow, scope, event(scope, "unknown"), replay_ttl)
            .await
            .unwrap(),
        1
    );
    let competing = {
        let pool = pool.clone();
        tokio::spawn(async move {
            let mut tx = pool.begin().await.unwrap();
            let replay_ttl = authority
                .workspace_replay_ttl(&mut tx, scope)
                .await
                .unwrap();
            let seq = events::append(&mut tx, scope, event(scope, "workspace"), replay_ttl)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            seq
        })
    };
    let snapshot = get(&app, &uri, &owner.browser).await;
    assert_eq!(snapshot["last_seq"], 0);
    assert_eq!(snapshot["events"], json!([]));
    assert!(!competing.is_finished());
    slow.commit().await.unwrap();
    assert_eq!(competing.await.unwrap(), 2);

    let start = snapshot["snapshot_cursor"].as_str().unwrap();
    let first = get(
        &app,
        &format!("{uri}?cursor={start}&limit=1"),
        &owner.browser,
    )
    .await;
    assert_eq!(first["events"], json!([]));
    assert_eq!(first["last_seq"], 2);
    assert_ne!(first["next_cursor"], start);
    let next = first["next_cursor"].as_str().unwrap();
    let page = get(
        &app,
        &format!("{uri}?cursor={next}&limit=1"),
        &owner.browser,
    )
    .await;
    assert_eq!(page["events"][0]["seq"], 2);
    assert_eq!(page["next_cursor"], page["snapshot_cursor"]);

    let tampered = format!("{}{next}", if next.starts_with('A') { 'B' } else { 'A' });
    for (path, person) in [
        (format!("{uri}?cursor={tampered}"), &owner),
        (format!("{uri}?cursor={next}"), &other),
        (
            format!("{}/events?cursor={next}", base(other_scope)),
            &owner,
        ),
        (
            format!("{uri}?cursor={next}&resource_kind=workspace"),
            &owner,
        ),
        (
            format!("{uri}?cursor={next}&event_type=test.changed"),
            &owner,
        ),
    ] {
        assert_eq!(
            expect(
                call(&app, Method::GET, &path, Value::Null, Some(&person.browser)).await,
                S::BAD_REQUEST
            )
            .await["code"],
            "invalid_cursor"
        );
    }
    let page = get(
        &app,
        &format!("{uri}?resource_kind=%20workspace%20&event_type=test.changed"),
        &owner.browser,
    )
    .await;
    let normalized = page["next_cursor"].as_str().unwrap();
    assert_eq!(
        get(
            &app,
            &format!("{uri}?event_type=test.changed&resource_kind=workspace&cursor={normalized}"),
            &owner.browser
        )
        .await["events"],
        json!([])
    );
}

#[tokio::test]
async fn project_creation_replays_after_the_browser_snapshot() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let base = base(scope);
    let projects = format!("{base}/projects");
    let snapshot = call(
        &app,
        Method::GET,
        &projects,
        Value::Null,
        Some(&owner.browser),
    )
    .await;
    let cursor = snapshot.headers()["x-owlspace-replay-cursor"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        expect(snapshot, S::OK).await,
        json!({"projects":[],"default_project_id":null})
    );
    let created = expect(
        call(
            &app,
            Method::POST,
            &projects,
            json!({"name":"Replay project"}),
            Some(&owner.browser),
        )
        .await,
        S::CREATED,
    )
    .await;
    let page = get(
        &app,
        &format!("{base}/events?cursor={cursor}&resource_kind=project"),
        &owner.browser,
    )
    .await;
    let events = page["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event_type"], "project.created");
    assert_eq!(events[0]["resource_id"], created["project_id"]);
    assert_eq!(events[0]["payload"], created);
    let audit: Uuid = serde_json::from_value(events[0]["audit_event_id"].clone()).unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT operation FROM audit_events WHERE id = $1")
            .bind(audit)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "workspace.project.create"
    );
}

#[tokio::test]
async fn resources_resume_replay_from_their_own_snapshot() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let project = Uuid::new_v4();
    let base = base(scope);
    let mut producer = pool.begin().await.unwrap();
    let replay_ttl = Authority::new(TenancyMode::SingleOrganization)
        .workspace_replay_ttl(&mut producer, scope)
        .await
        .unwrap();
    sqlx::query("LOCK TABLE workspace_projects IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *producer)
        .await
        .unwrap();
    let audit = Uuid::new_v4();
    sqlx::query("INSERT INTO audit_events (id, organization_id, workspace_id, actor_account_id, operation, target_id) VALUES ($1, $2, $3, $4, 'test.create', $5)")
        .bind(audit).bind(scope.organization_id).bind(scope.workspace_id).bind(owner.id).bind(project)
        .execute(&mut *producer).await.unwrap();
    events::append(
        &mut producer,
        scope,
        WorkspaceEventInput {
            resource_id: project,
            event_type: "workspace.project.create".into(),
            audit_event_id: Some(audit),
            ..event(scope, "project")
        },
        replay_ttl,
    )
    .await
    .unwrap();
    sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1, $2, $3, 'Project', $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(project).execute(&mut *producer).await.unwrap();
    let projects_path = format!("{base}/projects");
    let read = call(
        &app,
        Method::GET,
        &projects_path,
        Value::Null,
        Some(&owner.browser),
    );
    let commit = async {
        wait_for_lock(&pool, "SELECT p.id, p.name, p.revision").await;
        producer.commit().await.unwrap();
    };
    let (before, ()) = tokio::join!(read, commit);
    let cursor = before.headers()["x-owlspace-replay-cursor"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        expect(before, S::OK).await,
        json!({"projects":[],"default_project_id":null})
    );
    sqlx::query("DELETE FROM audit_events WHERE id = $1")
        .bind(audit)
        .execute(&pool)
        .await
        .unwrap();
    let replay = get(
        &app,
        &format!("{base}/events?resource_kind=project&cursor={cursor}"),
        &owner.browser,
    )
    .await;
    assert_eq!(replay["events"][0]["resource_id"], json!(project));
    assert_eq!(replay["events"][0]["audit_event_id"], json!(audit));
    let current = call(
        &app,
        Method::GET,
        &format!("{base}/projects"),
        Value::Null,
        Some(&owner.browser),
    )
    .await;
    assert_eq!(
        current.headers()["x-owlspace-replay-cursor"],
        replay["next_cursor"].as_str().unwrap()
    );
    assert_eq!(
        expect(current, S::OK).await["projects"][0]["project_id"],
        json!(project)
    );
}

#[tokio::test]
async fn replay_maintenance_only_prunes_expired_prefix_and_fences_stale_cursors() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let uri = format!("{}/events", base(scope));
    let now = OffsetDateTime::now_utc();
    let old = get(&app, &uri, &owner.browser).await;
    let mut tx = pool.begin().await.unwrap();
    let authority = Authority::new(TenancyMode::SingleOrganization);
    let replay_ttl = authority
        .workspace_replay_ttl(&mut tx, scope)
        .await
        .unwrap();
    for age in [31, 29, 31] {
        let event = WorkspaceEventInput {
            occurred_at: now - Duration::days(age),
            ..event(scope, "workspace")
        };
        events::append(&mut tx, scope, event, replay_ttl)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let mut locked = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id = $1 FOR UPDATE")
        .bind(scope.workspace_id)
        .execute(&mut *locked)
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), events::prune(&pool, 10))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    locked.commit().await.unwrap();
    assert_eq!(events::prune(&pool, 10).await.unwrap(), 1);
    for position in [
        "since_seq=0".into(),
        format!("cursor={}", old["snapshot_cursor"].as_str().unwrap()),
    ] {
        assert_eq!(
            expect(
                call(
                    &app,
                    Method::GET,
                    &format!("{uri}?{position}"),
                    Value::Null,
                    Some(&owner.browser)
                )
                .await,
                S::GONE
            )
            .await["code"],
            "cursor_expired"
        );
    }
    let page = get(&app, &format!("{uri}?since_seq=1"), &owner.browser).await;
    assert_eq!(page["pruned_before_seq"], 1);
    assert_eq!(page["events"][0]["seq"], 2);
    assert_eq!(page["events"][1]["seq"], 3);

    sqlx::query("UPDATE workspace_events SET expires_at = $2 WHERE workspace_id = $1 AND seq = 2")
        .bind(scope.workspace_id)
        .bind(now - Duration::days(1))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(events::prune(&pool, 1).await.unwrap(), 1);
    assert_eq!(
        get(&app, &uri, &owner.browser).await["pruned_before_seq"],
        2
    );
    assert_eq!(events::prune(&pool, 10).await.unwrap(), 1);
    let empty = get(&app, &uri, &owner.browser).await;
    assert_eq!(empty["last_seq"], 3);
    assert_eq!(empty["pruned_before_seq"], 3);
    assert_eq!(empty["events"], json!([]));
    let mut tx = pool.begin().await.unwrap();
    let replay_ttl = authority
        .workspace_replay_ttl(&mut tx, scope)
        .await
        .unwrap();
    assert_eq!(
        events::append(&mut tx, scope, event(scope, "workspace"), replay_ttl)
            .await
            .unwrap(),
        4
    );
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn direct_replay_append_uses_policy_and_does_not_pin_expired_prefix() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let authority =
        Authority::new(TenancyMode::SingleOrganization).with_quota_policy(AuthorityLimits {
            replay_retention_days: 7,
            ..AuthorityLimits::default()
        });
    let mut tx = pool.begin().await.unwrap();
    let replay_ttl = authority
        .workspace_replay_ttl(&mut tx, scope)
        .await
        .unwrap();
    let now = OffsetDateTime::now_utc();
    for age in [8, 9, 6] {
        let event = WorkspaceEventInput {
            occurred_at: now - Duration::days(age),
            ..event(scope, "workspace")
        };
        events::append(&mut tx, scope, event, replay_ttl)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let deadlines: Vec<bool> = sqlx::query_scalar(
        "SELECT expires_at = occurred_at + interval '7 days' FROM workspace_events
         WHERE (organization_id, workspace_id) = ($1, $2) ORDER BY seq",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(deadlines, [true, true, true]);
    assert_eq!(events::prune(&pool, 10).await.unwrap(), 2);
    let page = get(
        &app,
        &format!("{}/events?since_seq=2", base(scope)),
        &owner.browser,
    )
    .await;
    assert_eq!(page["pruned_before_seq"], 2);
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert_eq!(page["events"][0]["seq"], 3);
}

fn notice(scope: WorkspaceScope, recipient: Uuid, category: Category) -> NotificationInput {
    NotificationInput {
        id: Uuid::new_v4(),
        scope,
        recipient_account_id: recipient,
        category,
        reason: "test".into(),
        anchor_kind: "workspace".into(),
        anchor_id: scope.workspace_id,
        source_kind: "test".into(),
        source_id: Uuid::new_v4(),
        gate_id: None,
        message_id: None,
        comment_id: None,
        title: None,
        body: None,
        created_at: None,
    }
}

#[tokio::test]
async fn inbox_batch_keeps_recipient_and_urgency_isolated_at_constant_query_count() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let viewer = signup(&app, "bulk-inbox-viewer@example.test").await;
    let accounts = [owner.id, viewer.id];
    // Two tabs/devices on the owner session; one for the viewer.
    sqlx::query("INSERT INTO push_subscriptions (id,account_id,session_id,endpoint,p256dh,auth_secret)
        SELECT gen_random_uuid(),account_id,id,'https://push.test/'||id::text||tab,
               decode('04'||repeat('00',64),'hex'),decode(repeat('00',16),'hex')
        FROM bff_sessions CROSS JOIN LATERAL generate_series(1,CASE WHEN account_id=$1 THEN 2 ELSE 1 END) tab
        WHERE account_id=ANY($2)")
        .bind(owner.id).bind(&accounts[..]).execute(&pool).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    let small = accounts.map(|id| notice(scope, id, Category::Mention));
    let (recorded, small_queries) =
        common::query_count(inbox::record_batch(&mut tx, scope, small)).await;
    assert_eq!(recorded.unwrap().ids.len(), 2);
    tx.commit().await.unwrap();
    sqlx::query("UPDATE notification_preferences SET push_needs_action=false WHERE account_id=$1")
        .bind(viewer.id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO notification_preferences(account_id,push_needs_action) VALUES ($1,false) ON CONFLICT DO NOTHING")
        .bind(viewer.id).execute(&pool).await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    let many: Vec<_> = (0..12)
        .flat_map(|_| accounts.map(|id| notice(scope, id, Category::NeedsAction)))
        .collect();
    let ids: Vec<_> = many.iter().map(|row| row.id).collect();
    let (recorded, many_queries) =
        common::query_count(inbox::record_batch(&mut tx, scope, many.clone())).await;
    assert_eq!(recorded.unwrap().ids, ids);
    assert!(small_queries > 0);
    assert_eq!(many_queries, small_queries);
    let retry = many.into_iter().map(|row| NotificationInput {
        id: Uuid::new_v4(),
        ..row
    });
    assert_eq!(
        inbox::record_batch(&mut tx, scope, retry)
            .await
            .unwrap()
            .ids,
        ids
    );
    tx.commit().await.unwrap();
    let jobs: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT account_id,wanted_generation FROM notification_deliveries WHERE kind='push'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(jobs.len(), 3);
    assert_eq!(jobs.iter().filter(|row| **row == (owner.id, 2)).count(), 2);
    assert!(
        jobs.contains(&(viewer.id, 1)),
        "preference blocks only the higher urgency for the viewer"
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn inbox_groups_visible_current_rows_and_fences_concrete_personal_changes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let viewer = signup(&app, "viewer@example.test").await;
    let admin = signup(&app, "admin@example.test").await;
    let private = workspace(&pool, scope).await;
    let path = format!("{}/inbox", base(scope));
    let private_path = format!("{}/inbox", base(private));
    let project = Uuid::new_v4();
    sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1, $2, $3, 'Project', $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(project).execute(&pool).await.unwrap();
    let member = Uuid::new_v4();
    sqlx::query("INSERT INTO members (organization_id, workspace_id, id, account_id, role) VALUES ($1, $2, $3, $4, 'viewer')")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(member).bind(viewer.id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO principals (organization_id, workspace_id, id, kind, member_id) VALUES ($1, $2, $3, 'member', $4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(member).execute(&pool).await.unwrap();
    sqlx::query("UPDATE organization_members SET role = CASE WHEN account_id = $1 THEN 'viewer' ELSE 'admin' END WHERE account_id IN ($1, $2)")
        .bind(viewer.id).bind(admin.id).execute(&pool).await.unwrap();
    assert!(
        !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM members WHERE workspace_id = $1 AND account_id = $2)"
        )
        .bind(private.workspace_id)
        .bind(admin.id)
        .fetch_one(&pool)
        .await
        .unwrap()
    );

    let mut tx = pool.begin().await.unwrap();
    let seed = notice(scope, viewer.id, Category::Update);
    let system = NotificationInput {
        id: Uuid::new_v4(),
        category: Category::System,
        reason: "system".into(),
        ..seed.clone()
    };
    let mention = NotificationInput {
        id: Uuid::new_v4(),
        category: Category::Mention,
        reason: "mention".into(),
        ..seed.clone()
    };
    let first = mention.id;
    assert_eq!(
        inbox::record_batch(&mut tx, scope, [seed, system, mention])
            .await
            .unwrap()
            .ids,
        vec![first]
    );
    let update_seed = NotificationInput {
        reason: "original".into(),
        title: Some("Original title".into()),
        body: Some("Original body".into()),
        ..notice(scope, viewer.id, Category::Update)
    };
    let update = inbox::record(&mut tx, update_seed.clone()).await.unwrap();
    let project_notice = inbox::record(
        &mut tx,
        NotificationInput {
            anchor_kind: "project".into(),
            anchor_id: project,
            ..notice(scope, viewer.id, Category::Update)
        },
    )
    .await
    .unwrap();
    let hidden = inbox::record(
        &mut tx,
        NotificationInput {
            anchor_kind: "card".into(),
            ..notice(scope, viewer.id, Category::Mention)
        },
    )
    .await
    .unwrap();
    let foreign = inbox::record(&mut tx, notice(scope, owner.id, Category::Mention))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let active = get(&app, &format!("{path}?limit=1"), &viewer.browser).await;
    assert_eq!(active["unread_group_count"], 2);
    assert_eq!(
        active["groups"][0]["notices"][0]["id"],
        json!(project_notice)
    );
    let key = active["next_cursor"].as_str().unwrap();
    let second = get(
        &app,
        &format!("{path}?cursor={key}&limit=1"),
        &viewer.browser,
    )
    .await;
    assert_eq!(second["groups"][0]["notices"].as_array().unwrap().len(), 2);
    assert_eq!(second["groups"][0]["notices"][1]["reason"], "mention");
    assert!(second["next_cursor"].is_null());
    for filter in ["category=mention", "done=true"] {
        assert_eq!(
            expect(
                call(
                    &app,
                    Method::GET,
                    &format!("{path}?cursor={key}&{filter}"),
                    Value::Null,
                    Some(&viewer.browser)
                )
                .await,
                S::BAD_REQUEST
            )
            .await["code"],
            "invalid_cursor"
        );
    }
    let mention = get(&app, &format!("{path}?category=mention"), &viewer.browser).await;
    assert_eq!(mention["groups"][0]["notices"][0]["id"], json!(first));
    assert_eq!(mention["unread_group_count"], 2);
    sqlx::query("DELETE FROM workspace_projects WHERE id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    let tightened = get(&app, &path, &viewer.browser).await;
    assert_eq!(tightened["unread_group_count"], 1);
    assert_eq!(tightened["groups"].as_array().unwrap().len(), 1);

    let mut producer = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id = $1 FOR UPDATE")
        .bind(scope.workspace_id)
        .execute(&mut *producer)
        .await
        .unwrap();
    let read_path = format!("{path}/read");
    let read = call(
        &app,
        Method::POST,
        &read_path,
        json!({"notification_ids":[first, hidden, foreign, project_notice]}),
        Some(&viewer.browser),
    );
    let finish = async {
        // The read action holds the account fence and is waiting on the Workspace fence.
        // The producer must still be able to validate its recipient foreign key.
        wait_for_lock(
            &pool,
            "SELECT id FROM workspaces WHERE (organization_id, id)",
        )
        .await;
        let newer = inbox::record(&mut producer, notice(scope, viewer.id, Category::Mention))
            .await
            .unwrap();
        producer.commit().await.unwrap();
        newer
    };
    let (read_response, newer) = tokio::join!(read, finish);
    expect(read_response, S::NO_CONTENT).await;
    for (suffix, ids) in [
        ("done", vec![first, update]),
        ("reopen", vec![first]),
        ("done", vec![first]),
    ] {
        expect(
            call(
                &app,
                Method::POST,
                &format!("{path}/{suffix}"),
                json!({"notification_ids":ids}),
                Some(&viewer.browser),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }
    let live = get(&app, &path, &viewer.browser).await;
    assert_eq!(live["groups"][0]["notices"].as_array().unwrap().len(), 1);
    assert_eq!(live["groups"][0]["notices"][0]["id"], json!(newer));
    assert!(live["groups"][0]["notices"][0]["read_at"].is_null());
    let done_url = format!("{path}?done=true");
    let done = get(&app, &done_url, &viewer.browser).await;
    assert_eq!(done["groups"][0]["notices"].as_array().unwrap().len(), 2);
    let mut retry = pool.begin().await.unwrap();
    assert_eq!(
        inbox::record(
            &mut retry,
            NotificationInput {
                id: Uuid::new_v4(),
                category: Category::NeedsAction,
                reason: "retry".into(),
                title: Some("Changed title".into()),
                body: Some("Changed body".into()),
                ..update_seed
            }
        )
        .await
        .unwrap(),
        update
    );
    retry.commit().await.unwrap();
    assert_eq!(get(&app, &done_url, &viewer.browser).await, done);
    let read_ids =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM notifications WHERE read_at IS NOT NULL")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(read_ids, vec![first]);

    let mut tx = pool.begin().await.unwrap();
    let admin_notice = inbox::record(&mut tx, notice(private, admin.id, Category::System))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        get(&app, &private_path, &admin.browser).await["unread_group_count"],
        1
    );
    for suffix in ["read", "done"] {
        expect(
            call(
                &app,
                Method::POST,
                &format!("{private_path}/{suffix}"),
                json!({"notification_ids":[admin_notice]}),
                Some(&admin.browser),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }
    for (space, person) in [(scope, viewer), (private, admin)] {
        let prefs = format!("{BROWSER}/notification-preferences");
        assert_eq!(
            get(&app, &prefs, &person.browser).await,
            json!({"push_needs_action":true,"push_mention":true,"push_system":false,"push_update":false,"appear_offline":false})
        );
        let updated = expect(
            call(
                &app,
                Method::PATCH,
                &prefs,
                json!({"push_mention":false,"push_system":true}),
                Some(&person.browser),
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(
            updated,
            json!({"push_needs_action":true,"push_mention":false,"push_system":true,"push_update":false,"appear_offline":false})
        );
        assert_eq!(get(&app, &prefs, &person.browser).await, updated);
        if space == scope {
            for suffix in ["inbox", "events"] {
                expect(
                    call(
                        &app,
                        Method::GET,
                        &format!("{}/{suffix}", base(private)),
                        Value::Null,
                        Some(&person.browser),
                    )
                    .await,
                    S::FORBIDDEN,
                )
                .await;
            }
        }
    }
}

#[tokio::test]
async fn account_without_workspace_access_can_manage_own_preferences() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let account = signup(&app, "no-workspace@example.test").await;
    sqlx::query("UPDATE workspaces SET default_access = 'none' WHERE id = $1")
        .bind(scope.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM members WHERE account_id = $1")
            .bind(account.id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    expect(
        call(
            &app,
            Method::GET,
            &format!("{}/inbox", base(scope)),
            Value::Null,
            Some(&account.browser),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let prefs = format!("{BROWSER}/notification-preferences");
    let defaults = get(&app, &prefs, &account.browser).await;
    assert_eq!(
        defaults,
        json!({"push_needs_action":true,"push_mention":true,"push_system":false,"push_update":false,"appear_offline":false})
    );
    let changes = json!({"push_needs_action":false,"push_mention":false});
    let mut wrong_csrf = account.browser.clone();
    wrong_csrf.csrf = "wrong".into();
    expect(
        call(
            &app,
            Method::PATCH,
            &prefs,
            changes.clone(),
            Some(&wrong_csrf),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(&app, Method::PATCH, &prefs, changes, Some(&account.browser)).await,
        S::OK,
    )
    .await;
    assert_eq!(
        get(&app, &prefs, &account.browser).await,
        json!({"push_needs_action":false,"push_mention":false,"push_system":false,"push_update":false,"appear_offline":false})
    );
    assert_eq!(get(&app, &prefs, &owner.browser).await, defaults);
}

#[tokio::test]
async fn busy_anchor_preview_and_expansion_are_bounded_and_recheck_visibility() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let project = Uuid::new_v4();
    let sibling = Uuid::new_v4();
    for (project, name) in [(project, "Inbox anchor"), (sibling, "Sibling")] {
        sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1, $2, $3, $4, $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(project).bind(name).execute(&pool).await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for index in 0..8 {
        let category = if index == 0 {
            Category::NeedsAction
        } else {
            Category::Update
        };
        ids.push(
            inbox::record(
                &mut tx,
                NotificationInput {
                    anchor_kind: "project".into(),
                    anchor_id: project,
                    created_at: Some(now + Duration::seconds(index)),
                    ..notice(scope, owner.id, category)
                },
            )
            .await
            .unwrap(),
        );
    }
    tx.commit().await.unwrap();
    let inbox = format!("{}/inbox", base(scope));
    let view = get(&app, &inbox, &owner.browser).await;
    let group = &view["groups"][0];
    assert_eq!(group["category"], "needs_action");
    assert_eq!(group["has_more_notices"], true);
    assert_eq!(group["notices"].as_array().unwrap().len(), 5);
    assert!(
        group["notices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|notice| notice["category"] == "update")
    );
    let filter = format!("{inbox}/notices?anchor_kind=project&anchor_id={project}");
    let first = get(&app, &format!("{filter}&limit=3"), &owner.browser).await;
    assert_eq!(first["notices"][0]["id"], json!(ids[7]));
    assert_eq!(first["notices"].as_array().unwrap().len(), 3);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second_url = format!("{filter}&cursor={cursor}&limit=5");
    let second = get(&app, &second_url, &owner.browser).await;
    assert_eq!(second["notices"][0]["id"], json!(ids[4]));
    assert_eq!(second["notices"][4]["id"], json!(ids[0]));
    assert!(second["next_cursor"].is_null());
    for path in [
        format!("{inbox}?cursor={cursor}"),
        format!("{inbox}/notices?anchor_kind=project&anchor_id={sibling}&cursor={cursor}"),
        format!("{filter}&cursor={cursor}&category=update"),
    ] {
        assert_eq!(
            expect(
                call(&app, Method::GET, &path, Value::Null, Some(&owner.browser)).await,
                S::BAD_REQUEST
            )
            .await["code"],
            "invalid_cursor"
        );
    }
    sqlx::query("DELETE FROM workspace_projects WHERE id = $1")
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        get(&app, &second_url, &owner.browser).await,
        json!({"notices":[],"next_cursor":null})
    );
}

#[tokio::test]
async fn gate_resolution_and_retention_preserve_unresolved_gates_without_marking_read() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, jobs, scope, owner) = fixture(url, &pool).await;
    let path = format!("{}/inbox", base(scope));
    let mut tx = pool.begin().await.unwrap();
    let (gate1, gate2) = (Uuid::new_v4(), Uuid::new_v4());
    let (board, column) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO boards (organization_id,workspace_id,id,name) VALUES ($1,$2,$3,'Gates')",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO columns (organization_id,workspace_id,board_id,id,name,category,position)
        VALUES ($1,$2,$3,$4,'Blocked','blocked',0)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .bind(column)
    .execute(&mut *tx)
    .await
    .unwrap();
    for (number, gate) in (1_i64..).zip([gate1, gate2]) {
        sqlx::query("WITH new_card AS (INSERT INTO cards
            (organization_id,workspace_id,id,board_id,column_id,card_number,title,position)
            VALUES ($1,$2,$3,$4,$5,$6,'Fixture',0) RETURNING id)
            INSERT INTO blocking_gates (organization_id,workspace_id,card_id,id,opener_account_id,reason)
            SELECT $1,$2,id,$7,$8,'Needs action' FROM new_card")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(board)
            .bind(column).bind(number).bind(gate).bind(owner.id).execute(&mut *tx).await.unwrap();
    }
    let first = NotificationInput {
        gate_id: Some(gate1),
        ..notice(scope, owner.id, Category::NeedsAction)
    };
    let previous = inbox::record(&mut tx, first.clone()).await.unwrap();
    assert_eq!(
        inbox::record(
            &mut tx,
            NotificationInput {
                id: Uuid::new_v4(),
                source_id: Uuid::new_v4(),
                ..first
            }
        )
        .await
        .unwrap(),
        previous
    );
    let second = inbox::record(
        &mut tx,
        NotificationInput {
            gate_id: Some(gate2),
            ..notice(scope, owner.id, Category::NeedsAction)
        },
    )
    .await
    .unwrap();
    let standalone = inbox::record(&mut tx, notice(scope, owner.id, Category::NeedsAction))
        .await
        .unwrap();
    assert_eq!(inbox::resolve_gate(&mut tx, scope, gate1).await.unwrap(), 1);
    tx.commit().await.unwrap();
    let active = get(
        &app,
        &format!("{path}?category=needs_action"),
        &owner.browser,
    )
    .await;
    assert_eq!(active["groups"][0]["notices"].as_array().unwrap().len(), 2);
    assert_eq!(active["unread_group_count"], 1);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM notifications WHERE resolved_at IS NOT NULL AND read_at IS NULL"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    sqlx::query("UPDATE notifications SET archived_at = clock_timestamp() - interval '31 days'")
        .execute(&pool)
        .await
        .unwrap();
    jobs.run_maintenance(None).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM notifications")
            .fetch_all(&pool)
            .await
            .unwrap(),
        vec![second]
    );
    assert_ne!(standalone, second);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn inbox_sections_keep_priority_pages_and_unread_counts_independent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let path = format!("{}/inbox", base(scope));
    let sections = format!("{path}/sections");
    let empty = get(&app, &sections, &owner.browser).await;
    assert_eq!(empty["unread_group_count"], 0);
    assert_eq!(empty["sections"].as_array().unwrap().len(), 4);

    let (board, column) = (Uuid::new_v4(), Uuid::new_v4());
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "WITH b AS (INSERT INTO boards (organization_id,workspace_id,id,name)
        VALUES ($1,$2,$3,'Delivery') RETURNING id)
        INSERT INTO columns (organization_id,workspace_id,board_id,id,name,category,position)
        SELECT $1,$2,id,$4,'Blocked','blocked',0 FROM b",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .bind(column)
    .execute(&mut *tx)
    .await
    .unwrap();
    let cards: Vec<Uuid> = sqlx::query_scalar("WITH records AS (
        INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,card_number,title,position)
        SELECT $1,$2,gen_random_uuid(),$3,$4,i,'Delivery ' || i,i FROM generate_series(1,60) i
        RETURNING id, card_number) SELECT id FROM records ORDER BY card_number")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(column)
        .fetch_all(&mut *tx).await.unwrap();
    let now = OffsetDateTime::now_utc();
    let seed = |category, anchor_id, age| NotificationInput {
        anchor_kind: "card".into(),
        anchor_id,
        created_at: Some(now + Duration::seconds(age)),
        ..notice(scope, owner.id, category)
    };
    let mut inputs: Vec<_> = (1..)
        .zip(&cards)
        .map(|(age, &card)| seed(Category::Update, card, age))
        .collect();
    let gates = [Uuid::new_v4(), Uuid::new_v4()];
    for (gate, &card) in gates.into_iter().zip(&cards) {
        sqlx::query("INSERT INTO blocking_gates (organization_id,workspace_id,card_id,id,opener_account_id,reason)
            VALUES ($1,$2,$3,$4,$5,'Review the rollout')")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(gate).bind(owner.id)
            .execute(&mut *tx).await.unwrap();
        inputs.push(NotificationInput {
            gate_id: Some(gate),
            ..seed(Category::NeedsAction, card, -200)
        });
    }
    let gate_notice = inputs[60].id;
    let mentions: Vec<_> = (0..7)
        .map(|i| seed(Category::Mention, cards[0], i))
        .collect();
    inputs.extend(mentions.iter().cloned());
    let archived = seed(Category::System, cards[0], 100);
    inputs.push(archived.clone());
    inputs.push(seed(Category::System, Uuid::new_v4(), 101)); // no readable Card
    inbox::record_batch(&mut tx, scope, inputs).await.unwrap();
    inbox::resolve_gate(&mut tx, scope, gates[1]).await.unwrap();
    tx.commit().await.unwrap();
    let read_ids: Vec<_> = mentions[2..].iter().map(|notice| notice.id).collect();
    for (action, ids) in [("read", read_ids), ("done", vec![archived.id])] {
        expect(
            call(
                &app,
                Method::POST,
                &format!("{path}/{action}"),
                json!({"notification_ids":ids}),
                Some(&owner.browser),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }

    let all = get(&app, &sections, &owner.browser).await;
    let legacy = get(&app, &format!("{path}?limit=1"), &owner.browser).await;
    assert_eq!(all["unread_group_count"], 60);
    assert_eq!(all["unread_group_count"], legacy["unread_group_count"]);
    let [action, mention, system, update]: &[Value; 4] = all["sections"]
        .as_array()
        .unwrap()
        .as_slice()
        .try_into()
        .unwrap();
    let gate = &action["groups"][0];
    assert_eq!(action["category"], "needs_action");
    assert_eq!(action["total_groups"], 1);
    assert_eq!(gate["latest_notice"]["id"], json!(gate_notice));
    assert_eq!(gate["card_number"], 1);
    assert_eq!(gate["card_title"], "Delivery 1");
    let mention_group = &mention["groups"][0];
    assert_eq!(mention["category"], "mention");
    assert_eq!(mention["unread_groups"], 1);
    assert_eq!(mention_group["anchor_id"], gate["anchor_id"]);
    assert_eq!(mention_group["total_notices"], 7);
    assert_eq!(mention_group["unread_notices"], 2);
    assert_eq!(mention_group["latest_notice"]["id"], json!(mentions[6].id));
    assert!(!mention_group["latest_notice"]["read_at"].is_null());
    assert_eq!(system["total_groups"], 0);
    let archive = get(&app, &format!("{path}?done=true"), &owner.browser).await;
    assert_eq!(archive["groups"][0]["notices"][0]["id"], json!(archived.id));
    assert_eq!(archive["groups"][0]["card_title"], "Delivery 1");
    assert_eq!(update["total_groups"], 60);
    assert_eq!(update["groups"].as_array().unwrap().len(), 3);
    let cursor = update["next_cursor"].as_str().unwrap();
    let page = get(
        &app,
        &format!("{sections}?category=update&cursor={cursor}&limit=2"),
        &owner.browser,
    )
    .await;
    assert_eq!(page["unread_group_count"], 60);
    assert_eq!(page["sections"][0]["total_groups"], 60);
    assert_eq!(page["sections"][0]["groups"][0]["card_number"], 57);
    let reference = get(
        &app,
        &format!("{sections}?category=update&limit=6"),
        &owner.browser,
    )
    .await;
    assert_eq!(
        page["sections"][0]["groups"][0],
        reference["sections"][0]["groups"][3]
    );
    for mismatch in ["category=mention", "category=update&unread_only=true"] {
        assert_eq!(
            expect(
                call(
                    &app,
                    Method::GET,
                    &format!("{sections}?cursor={cursor}&{mismatch}"),
                    Value::Null,
                    Some(&owner.browser)
                )
                .await,
                S::BAD_REQUEST
            )
            .await["code"],
            "invalid_cursor"
        );
    }

    let filtered = get(
        &app,
        &format!("{sections}?unread_only=true"),
        &owner.browser,
    )
    .await;
    let filtered_group = &filtered["sections"][1]["groups"][0];
    assert_eq!(filtered_group["total_notices"], 2);
    assert_eq!(filtered_group["latest_notice"]["id"], json!(mentions[1].id));
    let notices = format!(
        "{path}/notices?anchor_kind=card&anchor_id={}&category=mention&limit=1",
        cards[0]
    );
    let expanded = get(&app, &format!("{notices}&unread_only=true"), &owner.browser).await;
    assert_eq!(expanded["notices"][0], filtered_group["latest_notice"]);
    let cursor = expanded["next_cursor"].as_str().unwrap();
    let older = get(
        &app,
        &format!("{notices}&unread_only=true&cursor={cursor}"),
        &owner.browser,
    )
    .await;
    assert_eq!(older["notices"][0]["id"], json!(mentions[0].id));
    assert!(older["next_cursor"].is_null());
    assert_eq!(
        expect(
            call(
                &app,
                Method::GET,
                &format!("{notices}&cursor={cursor}"),
                Value::Null,
                Some(&owner.browser)
            )
            .await,
            S::BAD_REQUEST
        )
        .await["code"],
        "invalid_cursor"
    );

    // Revoking the anchor's visibility removes its metadata, notice, and contribution to counts.
    sqlx::query("DELETE FROM cards WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(cards[59])
        .execute(&pool)
        .await
        .unwrap();
    let changed = get(&app, &sections, &owner.browser).await;
    assert_eq!(changed["unread_group_count"], 59);
    assert_eq!(changed["sections"][3]["total_groups"], 59);
    assert_eq!(changed["sections"][3]["groups"][0]["card_number"], 59);
}

#[tokio::test]
async fn inbox_section_pages_recheck_private_channel_membership() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _jobs, scope, owner) = fixture(url, &pool).await;
    let participant = signup(&app, "private-inbox@example.test").await;
    let channel = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("WITH ch AS (INSERT INTO channels (organization_id,workspace_id,id,kind,name,posting_policy)
        VALUES ($1,$2,$3,'private','Planning','all_members') RETURNING id)
        INSERT INTO channel_members (organization_id,workspace_id,channel_id,account_id,role)
        SELECT $1,$2,id,$4,'member' FROM ch")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(participant.id)
        .execute(&mut *tx).await.unwrap();
    let inputs = [
        NotificationInput {
            anchor_kind: "channel".into(),
            anchor_id: channel,
            title: Some("Only members see this".into()),
            ..notice(scope, participant.id, Category::Mention)
        },
        NotificationInput {
            anchor_kind: "channel".into(),
            anchor_id: channel,
            ..notice(scope, participant.id, Category::Mention)
        },
        notice(scope, owner.id, Category::Update),
    ];
    inbox::record_batch(&mut tx, scope, inputs).await.unwrap();
    tx.commit().await.unwrap();
    let path = format!("{}/inbox", base(scope));
    let endpoint = format!("{path}/sections?category=mention&unread_only=true");
    let page = get(&app, &endpoint, &participant.browser).await;
    assert_eq!(page["unread_group_count"], 1);
    assert_eq!(page["sections"][0]["groups"][0]["total_notices"], 2);
    let notices = format!(
        "{path}/notices?anchor_kind=channel&anchor_id={channel}&category=mention&unread_only=true&limit=1"
    );
    let first = get(&app, &notices, &participant.browser).await;
    let cursor = first["next_cursor"].as_str().unwrap();
    sqlx::query("DELETE FROM channel_members WHERE (organization_id, workspace_id, channel_id, account_id) = ($1,$2,$3,$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(participant.id)
        .execute(&pool).await.unwrap();
    let revoked = get(&app, &endpoint, &participant.browser).await;
    assert_eq!(revoked["unread_group_count"], 0);
    assert_eq!(revoked["sections"][0]["groups"], json!([]));
    assert_eq!(
        get(
            &app,
            &format!("{notices}&cursor={cursor}"),
            &participant.browser
        )
        .await,
        json!({"notices": [], "next_cursor": null})
    );
}
