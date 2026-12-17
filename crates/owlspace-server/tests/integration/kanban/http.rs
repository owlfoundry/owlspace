use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode as S, header},
    response::Response,
};
use owlspace_types::fleet::{AgentCredentialIssued, DeliveryPurpose};
use serde_json::{Value, json};
use tower::ServiceExt as _;
use uuid::Uuid;

use super::{Category, Fixture, fixture};
use crate::common::{
    self,
    auth::{BROWSER, Browser, ORIGIN, PASSWORD, call, expect, login, registration, session},
};

pub(super) const MACHINE: &str = "/api/machine";

#[derive(Clone, Copy)]
pub(super) enum Credential<'a> {
    Browser(&'a Browser),
    Bearer(&'a str),
    Anonymous,
}

impl Fixture {
    pub(super) fn root(&self, surface: &str) -> String {
        format!(
            "{surface}/organizations/{}/workspaces/{}",
            self.scope.organization_id, self.scope.workspace_id
        )
    }

    pub(super) async fn owner_browser(&self) -> Browser {
        login(&self.app, "owner@example.test", PASSWORD).await.0
    }

    pub(super) async fn write_pat(&self, browser: &Browser) -> String {
        self.pat(browser, "write").await
    }

    pub(super) async fn pat(&self, browser: &Browser, scope: &str) -> String {
        let body = expect(
            call(
                &self.app,
                Method::POST,
                &format!("{BROWSER}/pats"),
                json!({
                    "organization_id": self.scope.organization_id,
                    "workspaces": [{"workspace_id": self.scope.workspace_id, "scope": scope}],
                    "label": "Kanban integration", "surface": "all",
                }),
                Some(browser),
            )
            .await,
            S::CREATED,
        )
        .await;
        body["token"].as_str().unwrap().to_owned()
    }

    pub(super) async fn viewer(&self) -> (Browser, Uuid, Uuid) {
        let (browser, info) = session(
            call(
                &self.app,
                Method::POST,
                &format!("{BROWSER}/auth/signup"),
                registration("viewer@example.test"),
                None,
            )
            .await,
        )
        .await;
        let account = uid(&info["account_id"]);
        let (member, principal) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query("INSERT INTO members (organization_id,workspace_id,id,account_id,role) VALUES ($1,$2,$3,$4,'viewer')
            ON CONFLICT (organization_id,workspace_id,account_id) DO UPDATE SET role='viewer'")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(member).bind(account).execute(&self.pool).await.unwrap();
        let member: Uuid = sqlx::query_scalar(
            "SELECT id FROM members WHERE (organization_id,workspace_id,account_id)=($1,$2,$3)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(account)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let principal: Uuid = sqlx::query_scalar("INSERT INTO principals (organization_id,workspace_id,id,kind,member_id) VALUES ($1,$2,$3,'member',$4)
            ON CONFLICT (organization_id,workspace_id,member_id) DO UPDATE SET member_id=excluded.member_id RETURNING id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(principal).bind(member).fetch_one(&self.pool).await.unwrap();
        (browser, account, principal)
    }
}

pub(super) async fn request(
    app: &Router,
    auth: Credential<'_>,
    method: Method,
    path: &str,
    body: Body,
    content_type: Option<&str>,
    key: Option<&str>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    builder = match auth {
        Credential::Browser(browser) => builder
            .header(header::ORIGIN, ORIGIN)
            .header(header::COOKIE, &browser.cookie)
            .header("x-owlspace-csrf", &browser.csrf),
        Credential::Bearer(token) => {
            builder.header(header::AUTHORIZATION, format!("Bearer {token}"))
        }
        Credential::Anonymous => builder,
    };
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    if let Some(key) = key {
        builder = builder.header("idempotency-key", key);
    }
    app.clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}

pub(super) async fn json_request(
    app: &Router,
    auth: Credential<'_>,
    method: Method,
    path: &str,
    body: Value,
    key: Option<&str>,
) -> Response {
    let (body, ty) = if body.is_null() {
        (Body::empty(), None)
    } else {
        (Body::from(body.to_string()), Some("application/json"))
    };
    request(app, auth, method, path, body, ty, key).await
}

pub(super) async fn send(
    app: &Router,
    auth: Credential<'_>,
    method: Method,
    path: &str,
    body: Value,
    status: S,
) -> Value {
    expect(
        json_request(app, auth, method, path, body, None).await,
        status,
    )
    .await
}

pub(super) fn uid(value: &Value) -> Uuid {
    serde_json::from_value(value.clone()).unwrap()
}

pub(super) async fn add_board(f: &Fixture, auth: Credential<'_>, root: &str, name: &str) -> Value {
    send(
        &f.app,
        auth,
        Method::POST,
        &format!("{root}/boards"),
        json!({"name":name}),
        S::CREATED,
    )
    .await
}

pub(super) async fn add_card(
    f: &Fixture,
    auth: Credential<'_>,
    root: &str,
    board: Uuid,
    title: &str,
) -> Value {
    let location = f.location(board, Category::Backlog).await;
    send(
        &f.app,
        auth,
        Method::POST,
        &format!("{root}/boards/{board}/cards"),
        json!({
            "column_id":location.column.id,"expected_board_revision":location.board.expected,
            "expected_column_revision":location.column.expected,"position":10,"title":title,
        }),
        S::CREATED,
    )
    .await
}

fn location_json(location: super::Location) -> Value {
    json!({"board_id":location.board.id,"column_id":location.column.id,
        "expected_board_revision":location.board.expected,"expected_column_revision":location.column.expected})
}

async fn moves(
    f: &Fixture,
    auth: Credential<'_>,
    root: &str,
    card: &Value,
    to: super::Location,
) -> Value {
    let from = f
        .column(uid(&card["board_id"]), uid(&card["column_id"]))
        .await;
    send(&f.app, auth, Method::POST, &format!("{root}/cards/{}/moves", card["card_number"]), json!({
        "expected_revision":card["revision"],"from":location_json(from),"to":location_json(to),"position":5,
    }), S::OK).await
}

pub(super) async fn snapshot(f: &Fixture, browser: &Browser, path: &str) -> (String, Value) {
    let response = json_request(
        &f.app,
        Credential::Browser(browser),
        Method::GET,
        path,
        Value::Null,
        None,
    )
    .await;
    let cursor = response
        .headers()
        .get("x-owlspace-replay-cursor")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    (cursor, expect(response, S::OK).await)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn board_card_and_replay_http_round_trip() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let pat = f.write_pat(&browser).await;
    let pat = Credential::Bearer(&pat);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let enrollment = send(
        &f.app,
        owner,
        Method::POST,
        &format!(
            "{BROWSER}/organizations/{}/machine-enrollments",
            f.scope.organization_id
        ),
        json!({"kind":"local_daemon","workspace_ids":[f.scope.workspace_id]}),
        S::CREATED,
    )
    .await;
    let machine = send(&f.app, Credential::Anonymous, Method::POST, &format!("{MACHINE}/enrollments/redeem"),
        json!({"code":enrollment["code"], "organization_id":f.scope.organization_id,"machine_id":Uuid::new_v4(),
            "installation_id":Uuid::new_v4(), "name":"Transport only"}), S::CREATED).await;
    let transport = Credential::Bearer(machine["credential"].as_str().unwrap());
    send(
        &f.app,
        transport,
        Method::GET,
        &format!("{m}/boards"),
        Value::Null,
        S::UNAUTHORIZED,
    )
    .await;
    send(
        &f.app,
        transport,
        Method::POST,
        &format!("{m}/boards"),
        json!({"name":"No"}),
        S::UNAUTHORIZED,
    )
    .await;
    for (method, path, body) in [
        (
            Method::GET,
            format!("{m}/cards?view_id=default"),
            Value::Null,
        ),
        (Method::GET, format!("{m}/saved-view-defaults"), Value::Null),
        (
            Method::POST,
            format!("{m}/saved-views"),
            json!({"name":"No", "definition":{"filters":{},"display":{}}}),
        ),
    ] {
        send(&f.app, transport, method, &path, body, S::UNAUTHORIZED).await;
    }
    let csrf_invalid = Browser {
        cookie: browser.cookie.clone(),
        csrf: "invalid".into(),
    };
    let forbidden = send(
        &f.app,
        Credential::Browser(&csrf_invalid),
        Method::POST,
        &format!("{b}/boards"),
        json!({"name":"No"}),
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(forbidden["code"], "invalid_browser_proof");
    expect(
        crate::common::auth::request(
            &f.app,
            Method::POST,
            &format!("{b}/boards"),
            json!({"name":"No"}),
            Some(&browser),
            "https://wrong.example.test",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let first = add_board(&f, owner, &b, "First").await;
    let board = uid(&first["id"]);
    let other = uid(&add_board(&f, pat, &m, "Second").await["id"]);
    let (_, listed) = snapshot(&f, &browser, &format!("{b}/boards")).await;
    assert_eq!(listed.as_array().unwrap().len(), 2);
    let update = send(
        &f.app,
        pat,
        Method::PATCH,
        &format!("{m}/boards/{board}"),
        json!({"name":"Updated","expected_revision":first["revision"]}),
        S::OK,
    )
    .await;
    let column = send(&f.app, owner, Method::POST, &format!("{b}/boards/{board}/columns"), json!({
        "name":"Alternate backlog", "category":"backlog", "position":-1,"expected_board_revision":update["revision"],
    }), S::CREATED).await;
    let column = uid(&column["column_id"]);
    let (_, columns) = snapshot(&f, &browser, &format!("{b}/boards/{board}/columns")).await;
    assert_eq!(columns[0]["id"], column.to_string());
    let l = f.column(board, column).await;
    send(&f.app, pat, Method::PATCH, &format!("{m}/boards/{board}/columns/{column}"), json!({
        "name":"Alternate","position":11,"expected_board_revision":l.board.expected,"expected_column_revision":l.column.expected,
    }), S::OK).await;
    let (at_cards, initial) = snapshot(&f, &browser, &format!("{b}/boards/{board}/cards")).await;
    assert_eq!(initial, json!([]));
    let card = add_card(&f, pat, &m, board, "Card one").await;
    let other_card = add_card(&f, owner, &b, board, "Card two").await;
    let id = uid(&card["id"]);
    let number = &card["card_number"];
    let card_root = format!("{b}/cards/{number}");
    let machine_card = format!("{m}/cards/{id}");
    let events = send(
        &f.app,
        owner,
        Method::GET,
        &format!("{b}/events?cursor={at_cards}"),
        Value::Null,
        S::OK,
    )
    .await;
    assert!(
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["resource_id"] == card["id"])
    );
    let (at_detail, detail) = snapshot(&f, &browser, &card_root).await;
    assert_eq!(detail["id"], card["id"]);
    let by_id = send(&f.app, pat, Method::GET, &machine_card, Value::Null, S::OK).await;
    assert_eq!(by_id, detail);
    for invalid in [
        "0",
        "-1",
        "+1",
        "9223372036854775808",
        "00000000000000000000000000000000",
    ] {
        send(
            &f.app,
            pat,
            Method::GET,
            &format!("{m}/cards/{invalid}"),
            Value::Null,
            S::BAD_REQUEST,
        )
        .await;
    }
    let card = send(
        &f.app,
        pat,
        Method::PATCH,
        &machine_card,
        json!({"action":"update","expected_revision":card["revision"],"title":"Renamed"}),
        S::OK,
    )
    .await;
    let stale = send(
        &f.app,
        pat,
        Method::PATCH,
        &machine_card,
        json!({"action":"update","expected_revision":detail["revision"],"title":"Stale"}),
        S::CONFLICT,
    )
    .await;
    assert_eq!(stale["current_revision"], card["revision"]);
    let card = send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{card_root}/dependencies/{}", other_card["card_number"]),
        json!({"expected_revision":card["revision"]}),
        S::OK,
    )
    .await;
    send(
        &f.app,
        pat,
        Method::PUT,
        &format!("{m}/cards/{}/dependencies/{id}", uid(&other_card["id"])),
        json!({"expected_revision":other_card["revision"]}),
        S::BAD_REQUEST,
    )
    .await;
    let card = send(
        &f.app,
        pat,
        Method::DELETE,
        &format!(
            "{machine_card}/dependencies/{}?expected_revision={}",
            other_card["card_number"], card["revision"]
        ),
        Value::Null,
        S::OK,
    )
    .await;
    let card = moves(
        &f,
        owner,
        &b,
        &card,
        f.location(other, Category::Backlog).await,
    )
    .await;
    assert_eq!(card["board_id"], other.to_string());
    let added = send(&f.app, pat, Method::POST, &format!("{machine_card}/artifacts"), json!({"title":"Output","expected_revision":card["revision"],"target":{"kind":"https","url":"https://example.test/output"}}), S::CREATED).await;
    let (_, artifacts) = snapshot(&f, &browser, &format!("{card_root}/artifacts")).await;
    assert_eq!(artifacts[0]["id"], added["artifact_id"]);
    let card = send(
        &f.app,
        owner,
        Method::DELETE,
        &format!(
            "{card_root}/artifacts/{}?expected_revision={}",
            uid(&added["artifact_id"]),
            added["card_revision"]
        ),
        Value::Null,
        S::OK,
    )
    .await;
    let comment = expect(json_request(&f.app, owner, Method::POST, &format!("{card_root}/comments"), json!({"expected_revision":card["card_revision"],"body":"Comment RFC","card_numbers":[other_card["card_number"]]}), Some("note")).await, S::CREATED).await;
    let (_, comments) = snapshot(&f, &browser, &format!("{card_root}/comments")).await;
    assert_eq!(comments["items"][0]["id"], comment["id"]);
    assert_eq!(
        comments["items"][0]["linked_cards"][0]["card_id"],
        other_card["id"]
    );
    assert_eq!(
        comments["items"][0]["linked_cards"][0]["sources"],
        json!(["explicit"])
    );
    let (_, linked) = snapshot(
        &f,
        &browser,
        &format!("{b}/cards/{}", other_card["card_number"]),
    )
    .await;
    assert_eq!(linked["linked_comments"][0]["comment_id"], comment["id"]);
    add_board(&f, pat, &m, "Another board event after the Card snapshot").await;
    let events = send(
        &f.app,
        owner,
        Method::GET,
        &format!("{b}/events?cursor={at_detail}"),
        Value::Null,
        S::OK,
    )
    .await;
    let replay = events["events"].as_array().unwrap();
    assert!(replay.iter().any(|event| event["resource_kind"] == "board"));
    assert!(replay.iter().any(|event| event["resource_kind"] == "card"));
    assert!(
        replay
            .iter()
            .any(|event| event["event_type"] == "card.commented"
                && event["payload"]["comment_id"] == comment["id"])
    );
    let (_, activity) = snapshot(&f, &browser, &format!("{card_root}/activity")).await;
    assert!(
        activity
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["operation"] == "commented")
    );
    let moved = moves(&f, pat, &m, &other_card, f.column(board, column).await).await;
    let source = f.column(board, column).await;
    let destination = f.location(board, Category::Backlog).await;
    let endpoint = format!("{b}/boards/{board}/columns/{column}");
    let revisions = json!({"expected_board_revision":source.board.expected,"expected_column_revision":source.column.expected});
    send(
        &f.app,
        owner,
        Method::DELETE,
        &endpoint,
        revisions.clone(),
        S::BAD_REQUEST,
    )
    .await;
    let mut migration = revisions;
    migration["migration"] = json!({"destination":{"id":destination.column.id,"revision":destination.column.expected},
        "cards":[{"id":moved["id"],"revision":moved["revision"]}]});
    send(&f.app, owner, Method::DELETE, &endpoint, migration, S::OK).await;
    let (_, migrated) =
        snapshot(&f, &browser, &format!("{b}/cards/{}", moved["card_number"])).await;
    assert_eq!(migrated["column_id"], destination.column.id.to_string());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn http_claim_gate_follow_and_agent_notify() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let (viewer, viewer_account, viewer_id) = f.viewer().await;
    let (admin, _) = f.person("admin", None).await;
    let owner = Credential::Browser(&browser);
    let viewer = Credential::Browser(&viewer);
    let pat = f.write_pat(&browser).await;
    let pat = Credential::Bearer(&pat);
    let AgentCredentialIssued {
        credential,
        agent_id,
        ..
    } = f.agent(DeliveryPurpose::Work).await;
    let agent = Credential::Bearer(&credential);
    let competitor = f.agent(DeliveryPurpose::Work).await;
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let board = uid(&add_board(&f, owner, &b, "Workflow").await["id"]);
    let card = add_card(&f, owner, &b, board, "Gate").await;
    let id = uid(&card["id"]);
    let number = &card["card_number"];
    let br = format!("{b}/cards/{number}");
    let ma = format!("{m}/cards/{id}");
    assert_eq!(
        send(
            &f.app,
            viewer,
            Method::GET,
            &format!("{br}/follow"),
            Value::Null,
            S::OK
        )
        .await["state"],
        "unfollowed"
    );
    send(
        &f.app,
        viewer,
        Method::PUT,
        &format!("{br}/follow"),
        json!({"state":"following"}),
        S::OK,
    )
    .await;
    send(
        &f.app,
        viewer,
        Method::PUT,
        &format!("{br}/follow"),
        json!({"state":"unfollowed"}),
        S::OK,
    )
    .await;
    send(
        &f.app,
        pat,
        Method::GET,
        &format!("{ma}/follow"),
        Value::Null,
        S::OK,
    )
    .await;
    let card = send(&f.app, pat, Method::PUT, &format!("{ma}/assignees"), json!({
        "expected_revision":card["revision"],"principal_ids":[viewer_id,agent_id],"execution":{"kind":"select","agent_id":agent_id},
    }), S::OK).await;
    assert_eq!(card["execution_agent_id"], agent_id.to_string());
    let card = send(&f.app, owner, Method::PUT, &format!("{br}/assignees"), json!({
        "expected_revision":card["revision"],"principal_ids":[viewer_id],"execution":{"kind":"clear"},
    }), S::OK).await;
    assert!(card["execution_agent_id"].is_null());
    let card = moves(
        &f,
        owner,
        &b,
        &card,
        f.location(board, Category::Ready).await,
    )
    .await;
    let open =
        |card: &Value| json!({"expected_revision":card["revision"],"reason":"Review needed"});
    send(
        &f.app,
        viewer,
        Method::POST,
        &format!("{br}/blocking-gates"),
        open(&card),
        S::FORBIDDEN,
    )
    .await;
    let gate = send(
        &f.app,
        agent,
        Method::POST,
        &format!("{ma}/blocking-gates"),
        open(&card),
        S::CREATED,
    )
    .await;
    let gate_id = uid(&gate["gate_id"]);
    let snapshot = send(&f.app, owner, Method::GET, &br, Value::Null, S::OK).await;
    let opened = &snapshot["blocking_gate"];
    assert_eq!(opened["id"], json!(gate_id));
    assert_eq!(opened["opened_by_principal_id"], json!(agent_id));
    assert!(opened["opened_by_account_id"].is_null());
    let notices: Vec<Uuid> =
        sqlx::query_scalar("SELECT recipient_account_id FROM notifications WHERE gate_id=$1")
            .bind(gate_id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert!(notices.contains(&admin) && notices.contains(&viewer_account));
    let resolve = |gate: &Value| json!({"expected_revision":gate["card"]["revision"],"destination":"ready","note":"Approved"});
    send(
        &f.app,
        viewer,
        Method::POST,
        &format!("{br}/blocking-gates/{gate_id}/resolve"),
        resolve(&gate),
        S::FORBIDDEN,
    )
    .await;
    let card = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{br}/blocking-gates/{gate_id}/resolve"),
        resolve(&gate),
        S::OK,
    )
    .await;
    let gate = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{br}/blocking-gates"),
        open(&card),
        S::CREATED,
    )
    .await;
    let card = send(
        &f.app,
        agent,
        Method::POST,
        &format!("{ma}/blocking-gates/{}/resolve", uid(&gate["gate_id"])),
        resolve(&gate),
        S::OK,
    )
    .await;
    let claim = json!({"expected_revision":card["revision"]});
    let uri = format!("{ma}/claims");
    let (first, second) = tokio::join!(
        json_request(&f.app, agent, Method::POST, &uri, claim.clone(), None),
        json_request(
            &f.app,
            Credential::Bearer(&competitor.credential),
            Method::POST,
            &uri,
            claim,
            None
        )
    );
    let (winner, loser) = if first.status() == S::OK {
        (first, second)
    } else {
        (second, first)
    };
    let won = expect(winner, S::OK).await;
    assert!(!won["run_fence"].is_null());
    assert_eq!(won["card"]["category"], "active");
    expect(loser, S::CONFLICT).await;
    let notify_body =
        json!({"card_id":number,"title":"Progress report","summary":"Work is underway"});
    let uri = format!("{m}/notify");
    expect(
        json_request(
            &f.app,
            pat,
            Method::POST,
            &uri,
            notify_body.clone(),
            Some("denied"),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        json_request(
            &f.app,
            owner,
            Method::POST,
            &format!("{b}/notify"),
            notify_body.clone(),
            Some("absent"),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    for invalid in [
        json!({"card_id":number,"schedule_run_id":Uuid::new_v4(),"summary":"Mixed anchors"}),
        json!({"card_id":number,"summary":"Unknown field","unknown":true}),
        json!({"card_id":number,"summary":"Long title","title":"é".repeat(201)}),
    ] {
        expect(
            json_request(&f.app, agent, Method::POST, &uri, invalid, Some("invalid")).await,
            S::BAD_REQUEST,
        )
        .await;
    }
    let first = expect(
        json_request(
            &f.app,
            agent,
            Method::POST,
            &uri,
            notify_body.clone(),
            Some("notify-0"),
        )
        .await,
        S::OK,
    )
    .await;
    let replay = expect(
        json_request(
            &f.app,
            agent,
            Method::POST,
            &uri,
            json!({"card_id":id,"title":"Progress report","summary":"Work is underway"}),
            Some("notify-0"),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(first, replay);
    let titles: Vec<String> =
        sqlx::query_scalar("SELECT title FROM notifications WHERE source_id=$1")
            .bind(uid(&first["id"]))
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert!(!titles.is_empty() && titles.iter().all(|title| title == "Progress report"));
    for n in 1..20 {
        expect(
            json_request(
                &f.app,
                agent,
                Method::POST,
                &uri,
                notify_body.clone(),
                Some(&format!("notify-{n}")),
            )
            .await,
            S::OK,
        )
        .await;
    }
    expect(
        json_request(
            &f.app,
            agent,
            Method::POST,
            &uri,
            notify_body.clone(),
            Some("notify-20"),
        )
        .await,
        S::TOO_MANY_REQUESTS,
    )
    .await;
    assert_eq!(
        expect(
            json_request(
                &f.app,
                agent,
                Method::POST,
                &uri,
                notify_body,
                Some("notify-0")
            )
            .await,
            S::OK
        )
        .await,
        first
    );
}

#[tokio::test]
async fn board_and_saved_view_writes_recheck_browser_session_and_pat_after_account_lock() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    for (route, body, count_query) in [
        (
            "boards",
            json!({"name":"Stale"}),
            "SELECT count(*) FROM boards",
        ),
        (
            "saved-views",
            json!({"name":"Stale","definition":{"filters":{},"display":{}}}),
            "SELECT count(*) FROM saved_views",
        ),
    ] {
        let browser = f.owner_browser().await;
        let pat = f.write_pat(&browser).await;
        for (plane, auth, is_browser) in [
            (BROWSER, Credential::Browser(&browser), true),
            (MACHINE, Credential::Bearer(&pat), false),
        ] {
            let uri = format!("{}/{route}", f.root(plane));
            let call = json_request(&f.app, auth, Method::POST, &uri, body.clone(), None);
            let response = common::revoke_while_locked(&f.pool, f.owner, is_browser, call).await;
            expect(response, S::UNAUTHORIZED).await;
        }
        let count: i64 = sqlx::query_scalar(count_query)
            .fetch_one(&f.pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "{route}");
    }
}

#[tokio::test]
async fn write_only_agent_gets_only_the_card_write_receipt() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let worker = f.agent(DeliveryPurpose::Work).await;
    sqlx::query("UPDATE agents SET permissions=ARRAY['write'] WHERE id=$1")
        .bind(worker.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let board = uid(&add_board(&f, owner, &b, "Private work").await["id"]);
    let column = f.location(board, Category::Backlog).await;
    let card = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/boards/{board}/cards"),
        json!({
            "column_id":column.column.id,"expected_board_revision":column.board.expected,
            "expected_column_revision":column.column.expected,"position":10,"title":"Private title",
            "description":"Private description",
        }),
        S::CREATED,
    )
    .await;
    assert_eq!(card["title"], "Private title");
    assert_eq!(card["description"], "Private description");
    let path = format!("{m}/cards/{}", card["card_number"]);
    let agent = Credential::Bearer(&worker.credential);
    send(&f.app, agent, Method::GET, &path, Value::Null, S::FORBIDDEN).await;
    let receipt = send(&f.app, agent, Method::PUT, &format!("{path}/assignees"), json!({
        "expected_revision":card["revision"],"principal_ids":[worker.agent_id],"execution":{"kind":"keep"},
    }), S::OK).await;
    assert_eq!(
        receipt,
        json!({"id":card["id"],"card_number":card["card_number"],
        "revision":card["revision"].as_i64().unwrap()+1})
    );
}

#[tokio::test]
async fn delegated_claim_requires_target_machine_grant_and_pat_write_scope() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let write_pat = f.write_pat(&browser).await;
    let read_pat = f.pat(&browser, "read").await;
    let human = Credential::Browser(&browser);
    let writer = Credential::Bearer(&write_pat);
    let reader = Credential::Bearer(&read_pat);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let granted = f.agent(DeliveryPurpose::Work).await;
    let ungranted = f.agent(DeliveryPurpose::Work).await;
    sqlx::query(
        "INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT a.organization_id,a.workspace_id,g.id,a.machine_id FROM agents a JOIN groups g
        ON (g.organization_id,g.workspace_id)=(a.organization_id,a.workspace_id)
        WHERE a.id=$1 AND g.name='default' ON CONFLICT DO NOTHING",
    )
    .bind(granted.agent_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let board = uid(&add_board(&f, human, &b, "Delegation").await["id"]);
    let card = add_card(&f, human, &b, board, "Delegated work").await;
    let card = moves(
        &f,
        human,
        &b,
        &card,
        f.location(board, Category::Ready).await,
    )
    .await;
    let claim = |agent_id| json!({"expected_revision":card["revision"],"agent_id":agent_id});
    let uri = |root: &str| format!("{root}/cards/{}/claims", card["card_number"]);
    for (credential, root, target) in [
        (human, &b, ungranted.agent_id),
        (writer, &m, ungranted.agent_id),
        (reader, &m, granted.agent_id),
    ] {
        let denied = send(
            &f.app,
            credential,
            Method::POST,
            &uri(root),
            claim(target),
            S::FORBIDDEN,
        )
        .await;
        assert_eq!(denied["code"], "forbidden");
    }
    let claimed = send(
        &f.app,
        writer,
        Method::POST,
        &uri(&m),
        claim(granted.agent_id),
        S::OK,
    )
    .await;
    assert!(!claimed["run_fence"].is_null());
    assert_eq!(
        claimed["card"]["execution_agent_id"],
        granted.agent_id.to_string()
    );
    let another = add_card(&f, human, &b, board, "Browser delegation").await;
    let another = moves(
        &f,
        human,
        &b,
        &another,
        f.location(board, Category::Ready).await,
    )
    .await;
    let browser_claim = send(
        &f.app,
        human,
        Method::POST,
        &format!("{b}/cards/{}/claims", another["card_number"]),
        json!({"expected_revision":another["revision"],"agent_id":granted.agent_id}),
        S::OK,
    )
    .await;
    assert_eq!(
        browser_claim["card"]["execution_agent_id"],
        granted.agent_id.to_string()
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn archived_prerequisites_resolve_only_through_the_downstream_edges() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let worker = f.agent(DeliveryPurpose::Work).await;
    let agent = Credential::Bearer(&worker.credential);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let board = uid(&add_board(&f, owner, &b, "Dependencies").await["id"]);
    let target = add_card(&f, owner, &b, board, "Downstream").await;
    let path = format!("{b}/cards/{}", target["card_number"]);
    let mut target = moves(
        &f,
        owner,
        &b,
        &target,
        f.location(board, Category::Ready).await,
    )
    .await;
    let first = add_card(&f, owner, &b, board, "First prerequisite").await;
    let second = add_card(&f, owner, &b, board, "Second prerequisite").await;
    let unrelated = add_card(&f, owner, &b, board, "Unrelated").await;
    for required in [&first, &second] {
        target = send(
            &f.app,
            owner,
            Method::PUT,
            &format!("{path}/dependencies/{}", required["card_number"]),
            json!({"expected_revision":target["revision"]}),
            S::OK,
        )
        .await;
    }
    target = moves(
        &f,
        owner,
        &b,
        &target,
        f.location(board, Category::Cancelled).await,
    )
    .await;
    for prerequisite in [&first, &second, &unrelated] {
        send(
            &f.app,
            owner,
            Method::PATCH,
            &format!("{b}/cards/{}", prerequisite["card_number"]),
            json!({"action":"archive","expected_revision":prerequisite["revision"]}),
            S::OK,
        )
        .await;
    }
    target = send(
        &f.app,
        owner,
        Method::PATCH,
        &path,
        json!({"action":"reopen","expected_revision":target["revision"]}),
        S::OK,
    )
    .await;
    target = moves(
        &f,
        owner,
        &b,
        &target,
        f.location(board, Category::Ready).await,
    )
    .await;
    let claim_path = format!("{m}/cards/{}/claims", target["card_number"]);
    send(
        &f.app,
        agent,
        Method::POST,
        &claim_path,
        json!({"expected_revision":target["revision"]}),
        S::BAD_REQUEST,
    )
    .await;
    let dependency = |reference: &str, target: &Value| {
        format!(
            "{path}/dependencies/{reference}?expected_revision={}",
            target["revision"]
        )
    };
    send(
        &f.app,
        owner,
        Method::DELETE,
        &dependency(&unrelated["card_number"].to_string(), &target),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    for reference in [
        uid(&first["id"]).to_string(),
        second["card_number"].to_string(),
    ] {
        target = send(
            &f.app,
            owner,
            Method::DELETE,
            &dependency(&reference, &target),
            Value::Null,
            S::OK,
        )
        .await;
    }
    let claimed = send(
        &f.app,
        agent,
        Method::POST,
        &claim_path,
        json!({"expected_revision":target["revision"]}),
        S::OK,
    )
    .await;
    assert_eq!(claimed["card"]["category"], "active");
}

#[tokio::test]
async fn browser_kanban_writes_hide_suspension_from_an_outsider() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let (outsider, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("outsider@example.test"),
            None,
        )
        .await,
    )
    .await;
    sqlx::query(
        "UPDATE organization_members SET active=false WHERE account_id=$1 AND organization_id=$2",
    )
    .bind(uid(&info["account_id"]))
    .bind(f.scope.organization_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let owner = f.owner_browser().await;
    f.suspend().await;
    let root = f.root(BROWSER);
    for (browser, code) in [(&outsider, "forbidden"), (&owner, "organization_suspended")] {
        for (path, body) in [
            ("boards", json!({"name":"Blocked"})),
            (
                "saved-views",
                json!({"name":"Blocked","definition":{"filters":{},"display":{}}}),
            ),
        ] {
            let error = send(
                &f.app,
                Credential::Browser(browser),
                Method::POST,
                &format!("{root}/{path}"),
                body,
                S::FORBIDDEN,
            )
            .await;
            assert_eq!(error["code"], code);
        }
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "comment lifecycle verifies both Inbox feeds after deletion"
)]
async fn browser_comments_preserve_member_identity_and_inbox_navigation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let (follower, follower_id, _) = f.viewer().await;
    let follower = Credential::Browser(&follower);
    let root = f.root(BROWSER);
    let board = uid(&add_board(&f, owner, &root, "Comment links").await["id"]);
    let card = add_card(&f, owner, &root, board, "Discuss").await;
    let card_id = uid(&card["id"]);
    let card_path = format!("{root}/cards/{card_id}");
    let comments = format!("{card_path}/comments");
    send(
        &f.app,
        follower,
        Method::PUT,
        &format!("{card_path}/follow"),
        json!({"state":"following"}),
        S::OK,
    )
    .await;

    let mut targets = Vec::new();
    for (reason, mentioned) in [
        ("card_commented", vec![]),
        ("card_comment_mention", vec![follower_id]),
    ] {
        let revision =
            send(&f.app, owner, Method::GET, &card_path, Value::Null, S::OK).await["revision"]
                .clone();
        let created = expect(json_request(&f.app, owner, Method::POST, &comments,
            json!({"expected_revision":revision,"body":reason,"mentioned_account_ids":mentioned}), Some(reason)).await, S::CREATED).await;
        targets.push((reason, uid(&created["id"])));
    }
    let listed = send(&f.app, owner, Method::GET, &comments, Value::Null, S::OK).await;
    for summary in listed["items"].as_array().unwrap() {
        assert_eq!(summary["author_account_id"], json!(f.owner));
        assert!(!summary["author_principal_id"].is_null());
    }
    let detail_path = format!("{comments}/{}", targets[0].1);
    let detail = send(&f.app, owner, Method::GET, &detail_path, Value::Null, S::OK).await;
    assert_eq!(detail["author_account_id"], json!(f.owner));
    let edited = expect(
        json_request(
            &f.app,
            owner,
            Method::PATCH,
            &detail_path,
            json!({"expected_revision":detail["revision"],"body":"Edited"}),
            Some("edit-comment"),
        )
        .await,
        S::OK,
    )
    .await;
    let detail = send(&f.app, owner, Method::GET, &detail_path, Value::Null, S::OK).await;
    assert_eq!(detail["edited_by_account_id"], json!(f.owner));
    assert_eq!(
        detail["edited_by_principal_id"],
        detail["author_principal_id"]
    );
    send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{detail_path}?expected_revision={}", edited["revision"]),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;

    let expanded = send(
        &f.app,
        follower,
        Method::GET,
        &format!("{root}/inbox/notices?anchor_kind=card&anchor_id={card_id}"),
        Value::Null,
        S::OK,
    )
    .await;
    let notices = expanded["notices"].as_array().unwrap();
    assert_eq!(notices.len(), targets.len());
    for (reason, comment_id) in targets {
        let notice = notices
            .iter()
            .find(|notice| notice["reason"] == reason)
            .unwrap();
        assert_eq!(notice["source_kind"], "card");
        assert_ne!(notice["source_id"], json!(comment_id));
        assert_eq!(notice["comment_id"], json!(comment_id));
        assert!(notice["message_id"].is_null());
    }
    let inbox = send(
        &f.app,
        follower,
        Method::GET,
        &format!("{root}/inbox"),
        Value::Null,
        S::OK,
    )
    .await;
    let group = inbox["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["anchor_id"] == json!(card_id))
        .unwrap();
    assert_eq!(group["notices"], expanded["notices"]);
    assert_eq!(group["category"], "mention");
}

#[tokio::test]
async fn discussion_pages_budget_escaped_bodies_and_details_fence_fragments() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let auth = Credential::Browser(&browser);
    let pat = f.write_pat(&browser).await;
    let board = uid(&add_board(&f, auth, &f.root(BROWSER), "Projection").await["id"]);
    let card = uid(&add_card(&f, auth, &f.root(BROWSER), board, "Discussion").await["id"]);
    let path = format!("{}/cards/{card}/comments", f.root(BROWSER));
    // Put a multibyte scalar across both cut points. Control bytes count six times on the wire.
    let mut body = "\u{1}".repeat(8191);
    body.push('界');
    body.push_str(&"\u{1}".repeat(128 * 1024 - 1 - body.len()));
    body.push('界');
    body.push_str(" continuation");
    let mut ids: Vec<Uuid> = sqlx::query_scalar("INSERT INTO card_comments (organization_id,workspace_id,card_id,id,author_account_id,body,created_at)
        SELECT $1,$2,$3,gen_random_uuid(),$4,$5,'2026-01-01'::timestamptz FROM generate_series(1,52) RETURNING id")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card).bind(f.owner)
        .bind(&body).fetch_all(&f.pool).await.unwrap();
    ids.sort_unstable();
    seed_comment_relationships(&f, card, ids[0]).await;
    let mut seen = Vec::<Uuid>::new();
    let mut page_path = format!("{path}?limit=100");
    loop {
        let response = json_request(&f.app, auth, Method::GET, &page_path, Value::Null, None).await;
        assert_eq!(response.status(), S::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .unwrap();
        let page: Value = serde_json::from_slice(&bytes).unwrap();
        let rows = page["items"].as_array().unwrap();
        assert_ne!(rows.as_slice(), &[] as &[Value]);
        for row in rows {
            assert_eq!(
                row["metadata_truncated"].as_bool(),
                seen.is_empty().then_some(true)
            );
            assert_eq!(row["linked_cards"], json!([]));
            assert_eq!(row["body"], &body[..8191]);
            assert_eq!(row["body_bytes"], body.len());
            assert_eq!(row["body_truncated"], true);
            seen.push(uid(&row["id"]));
        }
        let Some(cursor) = page["next_cursor"].as_str() else {
            break;
        };
        assert!(seen.len() < ids.len());
        page_path = format!("{path}?limit=100&cursor={cursor}");
    }
    assert_eq!(seen, ids);
    let comment = seen[0];
    let machine_path = format!("{}/cards/{card}/comments/{comment}", f.root(MACHINE));
    for (path, caller) in [
        (format!("{path}/{comment}"), auth),
        (machine_path, Credential::Bearer(&pat)),
    ] {
        assert_comment_detail(&f, caller, &path, &body).await;
    }
    let fragment = |offset: usize, revision: Option<i64>| {
        crate::connectors::rpc_request(
            &f.app,
            &pat,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":crate::common::mcp::call_params(("call_read_tool","kanban.get_card_comment"), json!({
                "workspace_id": f.scope.workspace_id, "card_id":card.to_string(), "comment_id":comment, "byte_offset":offset, "revision":revision,
            }))}),
        )
    };
    let (status, first) = fragment(0, None).await;
    assert_eq!(status, S::OK);
    let first = &first["result"]["structuredContent"];
    assert_eq!(first["next_byte_offset"], 128 * 1024 - 1);
    assert_eq!(first["body"], &body[..128 * 1024 - 1]);
    let offset = 128 * 1024 - 1;
    assert_eq!(fragment(offset, None).await.1["error"]["code"], -32602);
    let next = fragment(offset, Some(1)).await.1;
    assert_eq!(next["result"]["structuredContent"]["body"], &body[offset..]);
    sqlx::query("UPDATE card_comments SET revision=2 WHERE id=$1")
        .bind(comment)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        fragment(offset, Some(1)).await.1["error"]["data"]["code"],
        "revision_conflict"
    );
}

async fn seed_comment_relationships(f: &Fixture, card: Uuid, comment: Uuid) {
    sqlx::query("WITH related AS (
        INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,card_number,title,position)
        SELECT organization_id,workspace_id,gen_random_uuid(),board_id,column_id,n,repeat(chr(1),512),n
        FROM cards CROSS JOIN generate_series(2,769) AS n WHERE id=$1
        RETURNING organization_id,workspace_id,id
    ) INSERT INTO card_comment_card_links (organization_id,workspace_id,card_id,comment_id,target_card_id,source)
        SELECT organization_id,workspace_id,$1,$2,id,'explicit' FROM related")
        .bind(card).bind(comment).execute(&f.pool).await.unwrap();
}

async fn assert_comment_detail(f: &Fixture, caller: Credential<'_>, path: &str, body: &str) {
    let response = json_request(
        &f.app,
        caller,
        Method::GET,
        &format!("{path}?expected_revision=1"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let detail: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(detail["body"], body);
    assert_eq!(detail["linked_cards"].as_array().unwrap().len(), 768);
    assert!(detail.get("body_truncated").is_none());
    for (revision, status) in [(0, S::BAD_REQUEST), (2, S::CONFLICT)] {
        let result = send(
            &f.app,
            caller,
            Method::GET,
            &format!("{path}?expected_revision={revision}"),
            Value::Null,
            status,
        )
        .await;
        if status == S::CONFLICT {
            assert_eq!(result["code"], "revision_conflict");
        }
    }
}
