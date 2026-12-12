use axum::http::{Method, StatusCode as S};

use super::*;
use crate::{
    channels::http::{Credential, MACHINE, json_request, uid},
    common::auth::{Browser, registration, session},
    dispatch::{gateway_http::GatewayPair, http::root},
};

pub(super) fn schedule_body(agent: Uuid) -> Value {
    json!({"name":"Scheduled triage","timing":{"kind":"interval","interval_seconds":120},
        "timezone":"UTC","prompt":"Review the queue","target_agent_ids":[agent]})
}

async fn get(f: &Fixture, caller: Credential<'_>, path: &str, status: S) -> Value {
    expect(
        json_request(&f.app, caller, Method::GET, path, Value::Null, None).await,
        status,
    )
    .await
}

async fn edit(
    f: &Fixture,
    caller: Credential<'_>,
    method: Method,
    path: &str,
    body: Value,
    key: &str,
    status: S,
) -> Value {
    expect(
        json_request(&f.app, caller, method, path, body, Some(key)).await,
        status,
    )
    .await
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise the two credential surfaces through all mutations"
)]
async fn schedule_routes_enforce_browser_proof_and_machine_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let core = GatewayPair::start(url).await;
    let agent = target(&f).await;
    let browser = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let b = Credential::Browser(&browser);
    let bad_csrf = Browser {
        cookie: browser.cookie.clone(),
        csrf: "wrong".into(),
    };
    let browse = format!("{}/schedules", root(&f, BROWSER));
    let machine = format!("{}/schedules", root(&f, MACHINE));
    let body = schedule_body(agent.agent_id);
    edit(
        &f,
        Credential::Browser(&bad_csrf),
        Method::POST,
        &browse,
        body.clone(),
        "bad",
        S::FORBIDDEN,
    )
    .await;
    expect(
        json_request(&f.app, b, Method::POST, &browse, body.clone(), None).await,
        S::BAD_REQUEST,
    )
    .await;
    let read = issue_pat(&f, "read").await;
    edit(
        &f,
        Credential::Bearer(&read),
        Method::POST,
        &machine,
        body.clone(),
        "read",
        S::FORBIDDEN,
    )
    .await;
    let (viewer, profile) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("automation-viewer@example.test"),
            None,
        )
        .await,
    )
    .await;
    let viewer_id = uid(&profile["account_id"]);
    sqlx::query(
        "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,'viewer')
        ON CONFLICT (organization_id,account_id) DO UPDATE SET role='viewer'",
    )
    .bind(f.scope.organization_id)
    .bind(viewer_id)
    .execute(&f.pool)
    .await
    .unwrap();
    edit(
        &f,
        Credential::Browser(&viewer),
        Method::POST,
        &browse,
        body.clone(),
        "viewer",
        S::FORBIDDEN,
    )
    .await;
    edit(
        &f,
        Credential::Bearer(&agent.credential),
        Method::POST,
        &machine,
        body.clone(),
        "agent denied",
        S::FORBIDDEN,
    )
    .await;
    let first = json_request(
        &core.app,
        b,
        Method::POST,
        &browse,
        body.clone(),
        Some("create"),
    )
    .await;
    assert!(
        first
            .headers()
            .contains_key(owlspace_server::jobs::NEXT_WAKE_AT_HEADER)
    );
    let created = expect(first, S::CREATED).await;
    let id = uid(&created["id"]);
    let write = issue_pat(&f, "write").await;
    let writer = Credential::Bearer(&write);
    let item = format!("{machine}/{id}");
    let mut update = body.clone();
    update["expected_revision"] = json!(1);
    update["prompt"] = json!("New prompt");
    let patched = edit(&f, writer, Method::PATCH, &item, update, "patch", S::OK).await;
    assert_eq!(patched, json!({"id":id,"revision":2}));
    assert_eq!(
        edit(&f, b, Method::POST, &browse, body, "create", S::CREATED).await,
        created
    );
    let get = expect(
        json_request(
            &f.app,
            Credential::Bearer(&read),
            Method::GET,
            &item,
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(get["prompt"], "New prompt");
    assert_eq!(
        expect(
            json_request(&f.app, b, Method::GET, &browse, Value::Null, None).await,
            S::OK
        )
        .await
        .as_array()
        .unwrap()
        .len(),
        1
    );
    assert_eq!(
        edit(
            &f,
            b,
            Method::POST,
            &format!("{browse}/{id}/pause"),
            json!({"expected_revision":2}),
            "pause",
            S::OK
        )
        .await["revision"],
        3
    );
    sqlx::query(
        "UPDATE agents SET permissions=array_append(permissions,'automation_write') WHERE id=$1",
    )
    .bind(agent.agent_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let resumed = json_request(
        &core.app,
        Credential::Bearer(&agent.credential),
        Method::POST,
        &format!("{item}/resume"),
        json!({"expected_revision":3}),
        Some("resume"),
    )
    .await;
    assert!(
        resumed
            .headers()
            .contains_key(owlspace_server::jobs::NEXT_WAKE_AT_HEADER)
    );
    assert_eq!(expect(resumed, S::OK).await["revision"], 4);
    assert_eq!(
        edit(
            &f,
            writer,
            Method::DELETE,
            &item,
            json!({"expected_revision":4}),
            "delete",
            S::OK
        )
        .await["revision"],
        5
    );
    expect(
        json_request(
            &f.app,
            b,
            Method::GET,
            &format!("{browse}/{id}"),
            Value::Null,
            None,
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    assert_eq!(
        expect(
            json_request(
                &f.app,
                writer,
                Method::GET,
                &format!("{item}/runs"),
                Value::Null,
                None
            )
            .await,
            S::OK
        )
        .await,
        json!({"runs":[]})
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise the full Browser and Machine CRUD lifecycle"
)]
async fn event_trigger_routes_round_trip_revision_and_history() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let flow = target(&f).await;
    let browser = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let b = Credential::Browser(&browser);
    let write = issue_pat(&f, "write").await;
    let m = Credential::Bearer(&write);
    let browse = format!("{}/event-triggers", root(&f, BROWSER));
    let machine = format!("{}/event-triggers", root(&f, MACHINE));
    let mut body = json!({"name":"Triage", "event_type":"card.created", "instructions":"Check work", "target_agent_ids":[flow.agent_id]});
    let created = edit(
        &f,
        m,
        Method::POST,
        &machine,
        body.clone(),
        "create",
        S::CREATED,
    )
    .await;
    let id = uid(&created["id"]);
    let item = format!("{browse}/{id}");
    body["expected_revision"] = json!(1);
    body["name"] = json!("Updated triage");
    assert_eq!(
        edit(&f, b, Method::PATCH, &item, body, "patch", S::OK).await["revision"],
        2
    );
    assert_eq!(
        expect(
            json_request(&f.app, b, Method::GET, &item, Value::Null, None).await,
            S::OK
        )
        .await["name"],
        "Updated triage"
    );
    let paused = edit(
        &f,
        m,
        Method::POST,
        &format!("{machine}/{id}/pause"),
        json!({"expected_revision":2}),
        "pause",
        S::OK,
    )
    .await;
    assert_eq!(paused["revision"], 3);
    assert_eq!(
        edit(
            &f,
            b,
            Method::POST,
            &format!("{item}/resume"),
            json!({"expected_revision":3}),
            "resume",
            S::OK
        )
        .await["revision"],
        4
    );
    let board = f.board("HTTP trigger history").await;
    f.create(human(f.owner), board, "Trigger source").await;
    let history = expect(
        json_request(
            &f.app,
            b,
            Method::GET,
            &format!("{item}/runs"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    let run = uid(&history["runs"][0]["id"]);
    let details = expect(
        json_request(
            &f.app,
            m,
            Method::GET,
            &format!("{}/trigger-runs/{run}", root(&f, MACHINE)),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(details["trigger_id"], id.to_string());
    assert_eq!(details["state"], "pending_selection");
    assert_eq!(
        edit(
            &f,
            m,
            Method::DELETE,
            &format!("{machine}/{id}"),
            json!({"expected_revision":4}),
            "delete",
            S::OK
        )
        .await["revision"],
        5
    );
    let listing = expect(
        json_request(&f.app, m, Method::GET, &machine, Value::Null, None).await,
        S::OK,
    )
    .await;
    assert_eq!(listing, json!([]));
}

#[tokio::test]
async fn standard_builder_enforces_trigger_cap_with_canonical_conflict() {
    use owlspace_server::{ServerBuilder, ServerConfig};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    let app = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(crate::common::auth::secret(url)),
        max_active_event_triggers: Some(1),
        ..Default::default()
    })
    .build_server()
    .await
    .unwrap()
    .router;
    let browser = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let reader = Credential::Browser(&browser);
    let route = format!("{}/event-triggers", root(&f, BROWSER));
    let body = json!({"name":"Trigger", "event_type":"card.created", "instructions":"Review", "target_agent_ids":[flow.agent_id]});
    expect(
        json_request(
            &app,
            reader,
            Method::POST,
            &route,
            body.clone(),
            Some("first"),
        )
        .await,
        S::CREATED,
    )
    .await;
    let error = expect(
        json_request(&app, reader, Method::POST, &route, body, Some("quota")).await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        error,
        json!({"code":"quota_exceeded", "scope":"workspace", "metric":"max_active_event_triggers", "limit":1, "current":1})
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise retiring and archiving against one replay cursor and active trigger cap"
)]
async fn retired_column_and_archived_board_hide_trigger_replay_and_free_column_quota() {
    use owlspace_server::kanban::{ColumnChange, ColumnFields, Command};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let flow = target(&f).await;
    let owner = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let browser = Credential::Browser(&owner);
    let caller = human(f.owner);
    let board = f.board("Trigger visibility").await;
    let cfg = EventTriggers::new(&f.auth);
    let default = f.location(board, Category::Backlog).await;
    let column = f
        .apply(
            caller,
            Command::Column(ColumnChange::Add {
                board: default.board,
                category: Category::Backlog,
                fields: ColumnFields {
                    name: "Custom".into(),
                    instructions: String::new(),
                    position: 4,
                    make_default: false,
                },
            }),
        )
        .await
        .unwrap()
        .id;
    let path = format!("{}/events?resource_kind=event_trigger", root(&f, BROWSER));
    let start = get(&f, browser, &path, S::OK).await;
    let replay = format!(
        "{path}&cursor={}",
        start["snapshot_cursor"].as_str().unwrap()
    );
    let board_trigger = EventTriggerFields {
        board_id: Some(board),
        ..trigger([flow.agent_id])
    };
    let first = cfg
        .create(
            f.scope,
            caller,
            &EventTriggerFields {
                event_type: "card.moved".into(),
                to_column_id: Some(column),
                ..board_trigger.clone()
            },
            "column",
        )
        .await
        .unwrap();
    let card = f.create(caller, board, "Enter custom column").await;
    let card = f.move_to(&card, f.column(board, column).await).await;
    assert_eq!(
        get(&f, browser, &replay, S::OK).await["events"][0]["resource_id"],
        json!(first.id)
    );
    f.move_to(&card, f.location(board, Category::Backlog).await)
        .await;
    f.apply(
        caller,
        Command::Column(ColumnChange::Retire {
            location: f.column(board, column).await,
            migration: None,
        }),
    )
    .await
    .unwrap();
    assert!(matches!(
        cfg.get(f.scope, caller, first.id).await,
        Err(AutomationError::NotFound)
    ));
    let settled: (String, String, bool) = sqlx::query_as("SELECT t.state,r.state,r.live_event_id IS NULL FROM event_triggers t JOIN trigger_runs r ON r.trigger_id=t.id WHERE t.id=$1")
        .bind(first.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(settled, ("paused".into(), "superseded".into(), true));
    assert_eq!(get(&f, browser, &replay, S::OK).await["events"], json!([]));
    let second = cfg
        .create(f.scope, caller, &board_trigger, "replacement")
        .await
        .unwrap();
    assert_eq!(
        get(&f, browser, &replay, S::OK).await["events"][0]["resource_id"],
        json!(second.id)
    );
    f.create(caller, board, "Board trigger pending selection")
        .await;
    sqlx::query("UPDATE boards SET archived_at=clock_timestamp() WHERE id=$1")
        .bind(board)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(matches!(
        cfg.get(f.scope, caller, second.id).await,
        Err(AutomationError::NotFound)
    ));
    f.jobs.run_due_jobs(None).await.unwrap();
    let state: String = sqlx::query_scalar("SELECT state FROM event_triggers WHERE id=$1")
        .bind(second.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(state, "paused");
    assert_eq!(get(&f, browser, &replay, S::OK).await["events"], json!([]));
}

#[tokio::test]
async fn trigger_history_pages_only_visible_runs_with_a_stable_tie_breaker() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let flow = target(&f).await;
    let owner = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let browser = Credential::Browser(&owner);
    let caller = human(f.owner);
    let cfg = EventTriggers::new(&f.auth)
        .create(f.scope, caller, &trigger([flow.agent_id]), "history")
        .await
        .unwrap();
    let board = f.board("History").await;
    for i in 0..3 {
        f.create(caller, board, &format!("Visible {i}")).await;
    }
    let hidden_card = f.create(caller, board, "Archived").await;
    f.action(
        caller,
        &hidden_card,
        owlspace_server::kanban::CardAction::Archive,
    )
    .await
    .unwrap();
    let visible: Vec<Uuid> = sqlx::query_scalar("UPDATE trigger_runs SET created_at=timestamp '2026-12-01' WHERE trigger_id=$1 AND card_id<>$2 RETURNING id")
        .bind(cfg.id).bind(hidden_card.id).fetch_all(&f.pool).await.unwrap();
    let mut visible = visible;
    visible.sort_unstable_by(|a, b| b.cmp(a));
    let path = format!("{}/event-triggers/{}/runs", root(&f, BROWSER), cfg.id);
    let get = async |path: String, code| {
        expect(
            json_request(&f.app, browser, Method::GET, &path, Value::Null, None).await,
            code,
        )
        .await
    };
    let page = get(format!("{path}?limit=2"), S::OK).await;
    assert_eq!(
        page["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| uid(&row["id"]))
            .collect::<Vec<_>>(),
        visible[..2]
    );
    let cursor = page["next_cursor"].as_str().unwrap();
    let page = get(format!("{path}?limit=2&cursor={cursor}"), S::OK).await;
    assert_eq!(page["runs"].as_array().unwrap().len(), 1);
    assert_eq!(uid(&page["runs"][0]["id"]), visible[2]);
    assert!(page.get("next_cursor").is_none());
    get(format!("{path}?limit=101"), S::BAD_REQUEST).await;
    get(format!("{path}?cursor=garbage"), S::BAD_REQUEST).await;
}

#[tokio::test]
async fn schedule_cap_returns_canonical_conflict() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = server_fixture_with_quota(url, pool, None, Limits).await;
    let flow = target(&f).await;
    let owner = login(&f.app, "owner@example.test", PASSWORD).await.0;
    let browser = Credential::Browser(&owner);
    let path = format!("{}/schedules", root(&f, BROWSER));
    edit(
        &f,
        browser,
        Method::POST,
        &path,
        schedule_body(flow.agent_id),
        "first",
        S::CREATED,
    )
    .await;
    let error = edit(
        &f,
        browser,
        Method::POST,
        &path,
        schedule_body(flow.agent_id),
        "quota",
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        error,
        json!({"code":"quota_exceeded", "scope":"workspace", "metric":"max_active_schedules", "limit":1, "current":1, "manage_url":"https://example.test/automation"})
    );
}
