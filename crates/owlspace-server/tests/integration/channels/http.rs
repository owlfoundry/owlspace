use axum::{http::StatusCode as S, response::Response};

use super::*;
use crate::common::auth::{ORIGIN, request};

pub(crate) const MACHINE: &str = "/api/machine";
const CURSOR: &str = "x-owlspace-replay-cursor";

#[derive(Clone, Copy)]
pub(crate) enum Credential<'a> {
    Browser(&'a Browser),
    Bearer(&'a str),
    None,
}

impl Fixture {
    pub(super) fn root(&self, plane: &str) -> String {
        format!(
            "{plane}/organizations/{}/workspaces/{}",
            self.scope.organization_id, self.scope.workspace_id
        )
    }

    pub(super) async fn owner_browser(&self) -> Browser {
        login(&self.app, "owner@example.test", PASSWORD).await.0
    }

    pub(super) async fn suspend(&self) {
        sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
            .bind(self.scope.organization_id)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn mint_pat(&self, browser: &Browser) -> String {
        expect(call(&self.app, Method::POST, &format!("{BROWSER}/pats"), json!({
            "organization_id": self.scope.organization_id, "workspaces":[{"workspace_id":self.scope.workspace_id,"scope":"write"}],
            "label":"Channel HTTP", "surface":"all",
        }), Some(browser)).await, S::CREATED).await["token"].as_str().unwrap().to_owned()
    }

    async fn enroll_machine(&self, browser: &Browser) -> String {
        let enrollment = expect(
            call(
                &self.app,
                Method::POST,
                &format!(
                    "{BROWSER}/organizations/{}/machine-enrollments",
                    self.scope.organization_id
                ),
                json!({
                    "kind":"local_daemon", "workspace_ids":[self.scope.workspace_id],
                }),
                Some(browser),
            )
            .await,
            S::CREATED,
        )
        .await;
        let machine = Uuid::new_v4();
        self.send(Credential::None, Method::POST, &format!("{MACHINE}/enrollments/redeem"), json!({
            "code":enrollment["code"], "organization_id":self.scope.organization_id, "machine_id":machine, "installation_id":Uuid::new_v4(), "name":"Channel transport test",
        }), S::CREATED).await["credential"].as_str().unwrap().to_owned()
    }

    pub(super) async fn send(
        &self,
        auth: Credential<'_>,
        method: Method,
        path: &str,
        body: Value,
        status: S,
    ) -> Value {
        expect(
            json_request(&self.app, auth, method, path, body, None).await,
            status,
        )
        .await
    }

    pub(super) async fn post_channel(&self, auth: Credential<'_>, kind: &str, name: &str) -> Uuid {
        uid(&self
            .send(
                auth,
                Method::POST,
                &format!("{}/channels", self.root(BROWSER)),
                json!({"name":name,"kind":kind}),
                S::CREATED,
            )
            .await["id"])
    }

    pub(super) async fn dm(&self, browser: &Browser, agent: Uuid) -> Value {
        self.send(
            Credential::Browser(browser),
            Method::PUT,
            &format!("{}/agent-dms/{agent}", self.root(BROWSER)),
            Value::Null,
            S::OK,
        )
        .await
    }
}

pub(crate) fn uid(value: &Value) -> Uuid {
    serde_json::from_value(value.clone()).unwrap()
}

pub(crate) async fn raw_request(
    app: &Router,
    auth: Credential<'_>,
    method: Method,
    path: &str,
    body: Body,
    content_type: Option<&str>,
    key: Option<&str>,
) -> Response {
    let mut req = Request::builder().method(method).uri(path);
    req = match auth {
        Credential::Browser(browser) => req
            .header(header::COOKIE, &browser.cookie)
            .header(header::ORIGIN, ORIGIN)
            .header("x-owlspace-csrf", &browser.csrf),
        Credential::Bearer(bearer) => req.header(header::AUTHORIZATION, format!("Bearer {bearer}")),
        Credential::None => req,
    };
    if let Some(content_type) = content_type {
        req = req.header(header::CONTENT_TYPE, content_type);
    }
    if let Some(key) = key {
        req = req.header("Idempotency-Key", key);
    }
    app.clone().oneshot(req.body(body).unwrap()).await.unwrap()
}

pub(crate) async fn json_request(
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
    raw_request(app, auth, method, path, body, ty, key).await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn credential_planes_creation_policy_and_live_channel_access() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let owner_auth = Credential::Browser(&owner);
    let (member_id, member) = f.person("member@example.test", "member").await;
    let (admin_id, admin) = f.person("admin@example.test", "admin").await;
    let (_, viewer) = f.person("viewer@example.test", "viewer").await;
    let (other_id, other) = f.person("other@example.test", "member").await;
    let member = Credential::Browser(&member);
    let admin = Credential::Browser(&admin);
    let viewer = Credential::Browser(&viewer);
    let other = Credential::Browser(&other);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let listing = format!("{b}/channels");
    let response = json_request(&f.app, viewer, Method::GET, &listing, Value::Null, None).await;
    assert!(response.headers().contains_key(CURSOR));
    let defaults = expect(response, S::OK).await;
    assert_eq!(defaults.as_array().unwrap().len(), 1);
    assert_eq!(defaults[0]["name"], "general");
    let general = uid(&defaults[0]["id"]);
    let policy = format!("{b}/channel-creation-policy");
    let policies = json!({"public":"members_and_admins","private":"admins_only"});
    f.send(
        member,
        Method::PATCH,
        &policy,
        policies.clone(),
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(
        f.send(admin, Method::PATCH, &policy, policies.clone(), S::OK)
            .await,
        policies
    );
    assert_eq!(
        f.send(viewer, Method::GET, &policy, Value::Null, S::OK)
            .await,
        policies
    );
    let new = json!({"kind":"public","name":"Denied"});
    let bad_csrf = Browser {
        cookie: owner.cookie.clone(),
        csrf: "wrong".into(),
    };
    expect(
        call(&f.app, Method::POST, &listing, new.clone(), Some(&bad_csrf)).await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        request(
            &f.app,
            Method::POST,
            &listing,
            new.clone(),
            Some(&owner),
            "https://elsewhere.test",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    f.send(viewer, Method::POST, &listing, new, S::FORBIDDEN)
        .await;
    f.send(
        member,
        Method::POST,
        &listing,
        json!({"kind":"private","name":"Denied"}),
        S::FORBIDDEN,
    )
    .await;
    let public = f.post_channel(member, "public", "Public").await;
    let private = f.post_channel(admin, "private", "Private").await;
    let private_path = format!("{b}/channels/{private}");
    let public_path = format!("{b}/channels/{public}");
    f.send(other, Method::GET, &private_path, Value::Null, S::NOT_FOUND)
        .await;
    let row: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM members WHERE account_id=$1 AND workspace_id=$2)",
    )
    .bind(admin_id)
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(!row);
    f.send(admin, Method::PATCH, &public_path, json!({"action":"update","expected_revision":1,"name":"Managers","posting_policy":"managers_only"}), S::OK).await;
    let post = json!({"expected_thread_epoch":1,"body":"Policy fence"});
    f.send(
        other,
        Method::POST,
        &format!("{public_path}/messages"),
        post.clone(),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        member,
        Method::POST,
        &format!("{public_path}/messages"),
        post.clone(),
        S::CREATED,
    )
    .await;
    f.send(viewer, Method::GET, &public_path, Value::Null, S::OK)
        .await;
    f.send(
        member,
        Method::PATCH,
        &public_path,
        json!({"action":"make_private","expected_revision":2}),
        S::OK,
    )
    .await;
    f.send(other, Method::GET, &public_path, Value::Null, S::NOT_FOUND)
        .await;
    f.send(owner_auth, Method::GET, &public_path, Value::Null, S::OK)
        .await;
    f.send(admin, Method::GET, &public_path, Value::Null, S::OK)
        .await;
    f.send(
        member,
        Method::PUT,
        &format!("{public_path}/members/human/{other_id}"),
        json!({"role":"member"}),
        S::NO_CONTENT,
    )
    .await;
    f.send(other, Method::GET, &public_path, Value::Null, S::OK)
        .await;
    f.send(
        other,
        Method::DELETE,
        &format!("{public_path}/members/human/{other_id}"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    f.send(other, Method::GET, &public_path, Value::Null, S::NOT_FOUND)
        .await;
    let pat = f.mint_pat(&owner).await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let machine_token = f.enroll_machine(&owner).await;
    let general_messages = format!("{m}/channels/{general}/messages");
    for bearer in [&pat, &agent.credential] {
        let response = json_request(
            &f.app,
            Credential::Bearer(bearer),
            Method::GET,
            &general_messages,
            Value::Null,
            None,
        )
        .await;
        assert!(!response.headers().contains_key(CURSOR));
        expect(response, S::OK).await;
        f.send(
            Credential::Bearer(bearer),
            Method::POST,
            &general_messages,
            post.clone(),
            S::CREATED,
        )
        .await;
    }
    f.send(
        Credential::Bearer(&machine_token),
        Method::GET,
        &general_messages,
        Value::Null,
        S::UNAUTHORIZED,
    )
    .await;
    let agent_member = format!("{private_path}/members/agent/{}", agent.agent_id);
    f.send(
        owner_auth,
        Method::PUT,
        &agent_member,
        json!({"role":"member"}),
        S::NO_CONTENT,
    )
    .await;
    let agent_auth = Credential::Bearer(&agent.credential);
    f.send(
        agent_auth,
        Method::GET,
        &format!("{m}/channels/{private}"),
        Value::Null,
        S::OK,
    )
    .await;
    f.send(
        owner_auth,
        Method::DELETE,
        &agent_member,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    f.send(
        agent_auth,
        Method::GET,
        &format!("{m}/channels/{private}"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    f.send(
        agent_auth,
        Method::PUT,
        &format!("{m}/channels/{private}/members/agent/{}", agent.agent_id),
        json!({"role":"member"}),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        viewer,
        Method::PUT,
        &format!("{b}/agent-dms/{}", agent.agent_id),
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    sqlx::query(
        "UPDATE organization_members SET active=false WHERE account_id=$1 AND organization_id=$2",
    )
    .bind(member_id)
    .bind(f.scope.organization_id)
    .execute(&f.pool)
    .await
    .unwrap();
    f.suspend().await;
    for (auth, code) in [
        (member, "forbidden"),
        (owner_auth, "organization_suspended"),
    ] {
        let denied = f
            .send(
                auth,
                Method::POST,
                &listing,
                json!({"kind":"public","name":"Denied"}),
                S::FORBIDDEN,
            )
            .await;
        assert_eq!(denied["code"], code);
    }
}

#[tokio::test]
async fn live_session_and_pat_revocation_win_the_channel_write_lock() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let pat = f.mint_pat(&owner).await;
    let general: Uuid =
        sqlx::query_scalar("SELECT id FROM channels WHERE workspace_id=$1 AND is_default")
            .bind(f.scope.workspace_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    for (surface, credential, is_browser) in [
        (MACHINE, Credential::Bearer(&pat), false),
        (BROWSER, Credential::Browser(&owner), true),
    ] {
        let path = format!("{}/channels/{general}/messages", f.root(surface));
        let req = json_request(
            &f.app,
            credential,
            Method::POST,
            &path,
            json!({"expected_thread_epoch":1,"body":"Revoked while pending"}),
            None,
        );
        let response = common::revoke_while_locked(&f.pool, f.owner, is_browser, req).await;
        expect(response, S::UNAUTHORIZED).await;
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM channel_messages WHERE channel_id=$1")
            .bind(general)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn canonical_dm_epoch_read_cursor_and_inbox_share_the_http_contract() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let owner_auth = Credential::Browser(&owner);
    let (_, admin) = f.person("admin@example.test", "admin").await;
    let (viewer_id, viewer) = f.person("viewer@example.test", "viewer").await;
    let viewer = Credential::Browser(&viewer);
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let (dm, same) = tokio::join!(f.dm(&owner, agent.agent_id), f.dm(&owner, agent.agent_id));
    assert_eq!(dm, same);
    assert_eq!(dm["kind"], "dm");
    let dm_id = uid(&dm["id"]);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let message = |epoch| json!({"expected_thread_epoch":epoch,"body":"Reply"});
    let agent_auth = Credential::Bearer(&agent.credential);
    let dm_agent = format!("{m}/channels/{dm_id}/messages");
    let dm_human = format!("{b}/channels/{dm_id}");
    let reply = f
        .send(agent_auth, Method::POST, &dm_agent, message(1), S::CREATED)
        .await;
    let dm_inbox = f
        .send(
            owner_auth,
            Method::GET,
            &format!("{b}/inbox/notices?anchor_kind=channel&anchor_id={dm_id}"),
            Value::Null,
            S::OK,
        )
        .await;
    let notice = &dm_inbox["notices"][0];
    assert_eq!(notice["message_id"], reply["id"]);
    assert_ne!(notice["source_id"], reply["id"]);
    assert!(notice["comment_id"].is_null());
    let admin_auth = Credential::Browser(&admin);
    f.send(
        admin_auth,
        Method::GET,
        &dm_human,
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let third_party = format!(
        "{dm_human}/messages/{}?expected_revision=1",
        uid(&reply["id"])
    );
    f.send(
        admin_auth,
        Method::DELETE,
        &third_party,
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let reset = f
        .send(
            owner_auth,
            Method::POST,
            &format!("{dm_human}/reset-thread"),
            json!({"expected_thread_epoch":1}),
            S::OK,
        )
        .await;
    assert_eq!(reset["message"]["entry_kind"], "context_divider");
    assert_eq!(reset["message"]["thread_epoch"], 2);
    let stale = f
        .send(agent_auth, Method::POST, &dm_agent, message(1), S::CONFLICT)
        .await;
    assert_eq!(
        stale,
        json!({"code":"stale_thread_epoch","current_thread_epoch":2})
    );
    f.send(agent_auth, Method::POST, &dm_agent, message(2), S::CREATED)
        .await;
    let public = f.post_channel(owner_auth, "public", "Cursor").await;
    let path = format!("{b}/channels/{public}");
    let messages = format!("{path}/messages");
    let read_cursor = format!("{path}/read-cursor");
    let first = f
        .send(owner_auth, Method::POST, &messages, message(1), S::CREATED)
        .await;
    let second = f.send(owner_auth, Method::POST, &messages, json!({"expected_thread_epoch":1,"body":"New mention","mentioned_account_ids":[viewer_id]}), S::CREATED).await;
    let list = format!("{b}/channels");
    let current = |value: Value| {
        let item = value
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(public))
            .unwrap();
        (
            item["has_unread"].as_bool().unwrap(),
            item["has_unread_mention"].as_bool().unwrap(),
        )
    };
    assert_eq!(
        current(f.send(viewer, Method::GET, &list, Value::Null, S::OK).await),
        (true, true)
    );
    let read = f
        .send(
            viewer,
            Method::PUT,
            &read_cursor,
            json!({"last_read_message_seq":second["message"]["seq"]}),
            S::OK,
        )
        .await;
    assert_eq!(read["last_read_message_seq"], 2);
    let edit = format!("{messages}/{}", uid(&first["id"]));
    f.send(
        viewer,
        Method::PATCH,
        &edit,
        json!({"expected_revision":1,"body":"Denied"}),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        owner_auth,
        Method::PATCH,
        &edit,
        json!({"expected_revision":1,"body":"Late mention","mentioned_account_ids":[viewer_id]}),
        S::OK,
    )
    .await;
    assert_eq!(
        current(f.send(viewer, Method::GET, &list, Value::Null, S::OK).await),
        (false, false)
    );
    let notices = f
        .send(
            viewer,
            Method::GET,
            &format!("{b}/inbox/notices?anchor_kind=channel&anchor_id={public}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(notices["notices"].as_array().unwrap().len(), 2);
    let history = json_request(
        &f.app,
        owner_auth,
        Method::GET,
        &format!("{messages}?after_seq=1&limit=1"),
        Value::Null,
        None,
    )
    .await;
    assert!(history.headers().contains_key(CURSOR));
    assert_eq!(expect(history, S::OK).await["messages"][0]["seq"], 2);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM workspace_events WHERE resource_kind IN ('channel','channel_message')")
       .fetch_one(&f.pool).await.unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn card_creation_and_snapshots_filter_discussion_provenance() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let owner_auth = Credential::Browser(&owner);
    let (_, outsider) = f.person("reader@example.test", "member").await;
    let outsider = Credential::Browser(&outsider);
    let (_, admin) = f.person("admin@example.test", "admin").await;
    let admin = Credential::Browser(&admin);
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let b = f.root(BROWSER);
    let private = f
        .post_channel(owner_auth, "private", "Secret planning")
        .await;
    let private_path = format!("{b}/channels/{private}/messages");
    let initial = f
        .send(
            owner_auth,
            Method::POST,
            &private_path,
            json!({"expected_thread_epoch":1,"body":"Secret snippet"}),
            S::CREATED,
        )
        .await;
    let message = uid(&initial["id"]);
    let board = uid(&f
        .send(
            owner_auth,
            Method::POST,
            &format!("{b}/boards"),
            json!({"name":"Links"}),
            S::CREATED,
        )
        .await["id"]);
    let columns = format!("{b}/boards/{board}/columns");
    let cards = format!("{b}/boards/{board}/cards");
    let payload = |value: &Value| {
        let backlog = value
            .as_array()
            .unwrap()
            .iter()
            .find(|col| col["category"] == "backlog")
            .unwrap();
        json!({"column_id":backlog["id"], "expected_board_revision":1, "expected_column_revision":backlog["revision"], "position":0, "title":"From message"})
    };
    let parent = f
        .send(
            owner_auth,
            Method::POST,
            &cards,
            payload(
                &f.send(owner_auth, Method::GET, &columns, Value::Null, S::OK)
                    .await,
            ),
            S::CREATED,
        )
        .await;
    let milestone = f
        .send(
            owner_auth,
            Method::POST,
            &format!("{b}/milestones"),
            json!({"name":"Goals"}),
            S::CREATED,
        )
        .await;
    let label = f
        .send(
            owner_auth,
            Method::POST,
            &format!("{b}/labels"),
            json!({"name":"Discussion", "color":"#0000ca"}),
            S::CREATED,
        )
        .await;
    let mut card_body = payload(
        &f.send(owner_auth, Method::GET, &columns, Value::Null, S::OK)
            .await,
    );
    card_body["source_channel_id"] = json!(private);
    card_body["parent_card_id"] = parent["id"].clone();
    card_body["milestone_id"] = milestone["id"].clone();
    card_body["label_ids"] = json!([label["id"]]);
    card_body["priority"] = json!("high");
    f.send(
        owner_auth,
        Method::POST,
        &cards,
        card_body.clone(),
        S::BAD_REQUEST,
    )
    .await;
    card_body["source_message_id"] = json!(message);
    f.send(
        outsider,
        Method::POST,
        &cards,
        card_body.clone(),
        S::NOT_FOUND,
    )
    .await;
    let created = f
        .send(owner_auth, Method::POST, &cards, card_body, S::CREATED)
        .await;
    let card = uid(&created["id"]);
    let snapshot = format!("{b}/cards/{card}");
    let present = f
        .send(owner_auth, Method::GET, &snapshot, Value::Null, S::OK)
        .await;
    assert_eq!(
        present["source_channel_message"],
        json!({"channel_id":private,"message_id":message})
    );
    assert_eq!(present["parent_card_id"], parent["id"]);
    assert_eq!(present["milestone_id"], milestone["id"]);
    assert_eq!(present["label_ids"], json!([label["id"]]));
    assert_eq!(present["priority"], "high");
    assert_eq!(
        present["linked_discussions"][0]["channel_name"],
        "Secret planning"
    );
    assert_eq!(
        present["linked_discussions"][0]["snippet"],
        "Secret snippet"
    );
    let hidden = f
        .send(outsider, Method::GET, &snapshot, Value::Null, S::OK)
        .await;
    assert!(hidden.get("source_channel_message").is_none());
    assert_eq!(hidden["linked_discussions"], json!([]));
    let updated = f.send(owner_auth, Method::PATCH, &format!("{private_path}/{message}"), json!({
        "expected_revision":1, "body":format!("Secret #{}",created["card_number"]), "card_ids":[card],
    }), S::OK).await;
    let linked = &updated["message"]["linked_cards"][0];
    assert_eq!(
        linked,
        &json!({"card_id":card, "card_number":created["card_number"], "title":"From message", "column_category":"backlog", "board_id":board,"archived":false})
    );
    let sources: std::collections::BTreeSet<_> = updated["message"]["link_locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        sources,
        ["explicit", "body_ref", "created_from_message"].into()
    );
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let dm_entry = f
        .send(
            owner_auth,
            Method::POST,
            &format!("{b}/channels/{dm}/messages"),
            json!({"expected_thread_epoch":1,"body":"DM secret", "card_ids":[card]}),
            S::CREATED,
        )
        .await;
    let mut dm_card_body = payload(
        &f.send(owner_auth, Method::GET, &columns, Value::Null, S::OK)
            .await,
    );
    dm_card_body["source_channel_id"] = json!(dm);
    dm_card_body["source_message_id"] = dm_entry["id"].clone();
    dm_card_body["title"] = json!("DM-origin card");
    let dm_card = f
        .send(owner_auth, Method::POST, &cards, dm_card_body, S::CREATED)
        .await;
    let dm_card_id = uid(&dm_card["id"]);
    let admin_view = f
        .send(admin, Method::GET, &snapshot, Value::Null, S::OK)
        .await;
    assert_eq!(
        admin_view["linked_discussions"].as_array().unwrap().len(),
        1
    );
    let admin_dm_card = f
        .send(
            admin,
            Method::GET,
            &format!("{b}/cards/{dm_card_id}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(admin_dm_card["linked_discussions"], json!([]));
    assert!(admin_dm_card.get("source_channel_message").is_none());
    let payloads: Vec<Value> =
        sqlx::query_scalar("SELECT payload FROM workspace_events WHERE resource_id=ANY($1)")
            .bind(vec![card, dm_card_id])
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(payloads.len(), 2);
    for payload in payloads {
        let payload = payload.to_string();
        for forbidden in [private, message, dm, uid(&dm_entry["id"])] {
            assert!(!payload.contains(&forbidden.to_string()));
        }
    }
}

#[tokio::test]
async fn message_idempotency_reuses_the_committed_post_edit_and_inbox_notice() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let (mentioned, reader) = f.person("mentioned@example.test", "member").await;
    let channel = f.post_channel(who, "public", "Idempotent messages").await;
    let root = f.root(BROWSER);
    let path = format!("{root}/channels/{channel}/messages");
    let body =
        json!({"expected_thread_epoch":1,"body":"Mention","mentioned_account_ids":[mentioned]});
    let post = |body| json_request(&f.app, who, Method::POST, &path, body, Some("post-key"));
    let first = expect(post(body.clone()).await, S::CREATED).await;
    assert_eq!(expect(post(body.clone()).await, S::CREATED).await, first);
    let mut mismatch = body;
    mismatch["body"] = json!("Other message");
    expect(post(mismatch).await, S::CONFLICT).await;
    let history = f.send(who, Method::GET, &path, Value::Null, S::OK).await;
    assert_eq!(history["messages"].as_array().unwrap().len(), 1);
    let seq = history["messages"][0]["seq"].as_i64().unwrap();
    let tail = f
        .send(
            who,
            Method::GET,
            &format!("{path}?after_seq={seq}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(tail["messages"], json!([]));
    assert_eq!(tail["has_earlier"], false);
    assert_eq!(tail["has_more"], false);
    let inbox = format!("{root}/inbox/notices?anchor_kind=channel&anchor_id={channel}");
    let inbox_reader = Credential::Browser(&reader);
    let notices = f
        .send(inbox_reader, Method::GET, &inbox, Value::Null, S::OK)
        .await;
    assert_eq!(notices["notices"].as_array().unwrap().len(), 1);
    let notice = &notices["notices"][0];
    assert_eq!(notice["category"], "mention");
    assert_eq!(notice["message_id"], first["id"]);
    assert_ne!(notice["source_id"], first["id"]);
    assert!(notice["comment_id"].is_null());

    let path = format!("{path}/{}", uid(&first["id"]));
    let body =
        json!({"expected_revision":1,"body":"Edited mention","mentioned_account_ids":[mentioned]});
    let edit = |body| json_request(&f.app, who, Method::PATCH, &path, body, Some("edit-key"));
    let edited = expect(edit(body.clone()).await, S::OK).await;
    assert_eq!(edited["revision"], 2);
    assert_eq!(expect(edit(body).await, S::OK).await, edited);
    expect(
        edit(json!({"expected_revision":2,"body":"New edit"})).await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        f.send(inbox_reader, Method::GET, &inbox, Value::Null, S::OK)
            .await,
        notices
    );
}

#[tokio::test]
async fn channel_json_and_query_rejections_keep_status_and_return_auth_failure() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let channel = f.post_channel(who, "public", "Extractor errors").await;
    let path = format!("{}/channels/{channel}/messages", f.root(BROWSER));
    for (response, status) in [
        (
            json_request(
                &f.app,
                who,
                Method::POST,
                &path,
                json!({"body":"missing epoch"}),
                None,
            )
            .await,
            S::UNPROCESSABLE_ENTITY,
        ),
        (
            raw_request(
                &f.app,
                who,
                Method::POST,
                &path,
                Body::from("{"),
                Some("application/json"),
                None,
            )
            .await,
            S::BAD_REQUEST,
        ),
        (
            json_request(
                &f.app,
                who,
                Method::GET,
                &format!("{path}?limit=invalid"),
                Value::Null,
                None,
            )
            .await,
            S::BAD_REQUEST,
        ),
    ] {
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let error: owlspace_types::auth::AuthFailure =
            serde_json::from_value(expect(response, status).await).unwrap();
        assert_eq!(error.code, "invalid_request");
        assert_ne!(error.message.unwrap(), "");
    }
}

#[tokio::test]
async fn configured_pwa_prefix_scopes_card_links_in_messages_and_comments() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = server_fixture(url, pool, None, None, FileLimits::default(), "/team/").await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let board = f.board().await;
    let prefix = f
        .card(f.owner, board, "Correct prefix", (None, None))
        .await
        .unwrap();
    let unprefixed = f
        .card(f.owner, board, "No prefix", (None, None))
        .await
        .unwrap();
    let wrong = f
        .card(f.owner, board, "Wrong prefix", (None, None))
        .await
        .unwrap();
    let workspace = f.scope.workspace_id;
    let body = format!(
        "[correct](/team/{workspace}/cards/{}) [unprefixed](/{workspace}/cards/{}) [wrong](/teams/{workspace}/cards/{})",
        prefix.id, unprefixed.id, wrong.id
    );
    let channel = f
        .post_channel(who, "public", "Links under a PWA prefix")
        .await;
    let root = f.root(BROWSER);
    let message = f
        .send(
            who,
            Method::POST,
            &format!("{root}/channels/{channel}/messages"),
            json!({"expected_thread_epoch":1,"body":body}),
            S::CREATED,
        )
        .await;
    assert_eq!(
        message["message"]["linked_cards"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        message["message"]["linked_cards"][0]["card_id"],
        json!(prefix.id)
    );
    assert_eq!(
        message["message"]["link_locations"],
        json!([{ "card_id": prefix.id, "source": "body_ref" }])
    );

    let comment = expect(
        json_request(
            &f.app,
            who,
            Method::POST,
            &format!("{root}/cards/{}/comments", unprefixed.id),
            json!({"expected_revision":unprefixed.revision,"body":body}),
            Some("prefixed-comment"),
        )
        .await,
        S::CREATED,
    )
    .await;
    let links: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT target_card_id, source FROM card_comment_card_links WHERE comment_id = $1",
    )
    .bind(uid(&comment["id"]))
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(links, vec![(prefix.id, "body_ref".into())]);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn machine_thread_reset_requires_human_write_and_live_dm_exchange() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let browser = Credential::Browser(&owner);
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let public = f.post_channel(browser, "public", "One context").await;
    let (peer, _) = f.person("peer@example.test", "member").await;
    f.local_role(
        peer,
        Some(owlspace_server::authority::WorkspaceRole::Member),
    )
    .await;
    let human_dm = uid(&f.human_dm(&owner, peer).await["id"]);
    let detail = format!("/channels/{dm}");
    let listed = f.get(&owner, "/channels").await;
    let listed = |id| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(id))
            .unwrap()
    };
    assert_eq!(listed(dm)["can_send"], true); // No Machine carrier is open.
    assert!(listed(public).get("can_send").is_none());
    assert_eq!(f.get(&owner, &detail).await["can_send"], true);

    let all = f.mint_pat(&owner).await;
    let mcp = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({
        "organization_id": f.scope.organization_id, "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}],
        "label":"MCP only", "surface":"mcp_only",
    }), Some(&owner)).await, S::CREATED).await;
    let root = f.root(MACHINE);
    let machine_detail = format!("{root}{detail}");
    let reset = |id| format!("{root}/channels/{id}/reset-thread");
    let epoch = json!({"expected_thread_epoch":1});
    for (token, id, status) in [
        (mcp["token"].as_str().unwrap(), dm, S::UNAUTHORIZED),
        (agent.credential.as_str(), dm, S::FORBIDDEN),
        (all.as_str(), human_dm, S::FORBIDDEN),
    ] {
        f.send(
            Credential::Bearer(token),
            Method::POST,
            &reset(id),
            epoch.clone(),
            status,
        )
        .await;
    }
    for id in [dm, public] {
        let divider = f
            .send(
                Credential::Bearer(&all),
                Method::POST,
                &reset(id),
                epoch.clone(),
                S::OK,
            )
            .await;
        assert_eq!(divider["message"]["thread_epoch"], 2);
        let conflict = f
            .send(
                Credential::Bearer(&all),
                Method::POST,
                &reset(id),
                epoch.clone(),
                S::CONFLICT,
            )
            .await;
        assert_eq!(
            conflict,
            json!({"code":"stale_thread_epoch","current_thread_epoch":2})
        );
    }

    let agent_view = || {
        f.send(
            Credential::Bearer(&agent.credential),
            Method::GET,
            &machine_detail,
            Value::Null,
            S::OK,
        )
    };
    assert_eq!(agent_view().await["can_send"], true);
    sqlx::query("UPDATE agents SET permissions = ARRAY['read'] WHERE id = $1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(agent_view().await["can_send"], false);

    sqlx::query("UPDATE agent_credentials SET revoked_at = clock_timestamp() WHERE agent_id = $1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(f.get(&owner, &detail).await["can_send"], false);
    f.send(
        Credential::Bearer(&all),
        Method::POST,
        &reset(dm),
        json!({"expected_thread_epoch":2}),
        S::FORBIDDEN,
    )
    .await;
}

async fn channel_list_with_query_count(f: &Fixture, browser: &Browser) -> (Value, usize) {
    common::query_count(f.get(browser, "/channels")).await
}

async fn assert_dm_posting(
    f: &Fixture,
    credential: Credential<'_>,
    plane: &str,
    listed: &Value,
    expected: &[(Uuid, bool)],
) {
    let mut actual: Vec<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| {
            row.get("can_send")
                .map(|flag| (uid(&row["id"]), flag.as_bool().unwrap()))
        })
        .collect();
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    for (id, flag) in expected {
        let detail = f
            .send(
                credential,
                Method::GET,
                &format!("{}/channels/{id}", f.root(plane)),
                Value::Null,
                S::OK,
            )
            .await;
        assert_eq!(detail["can_send"], flag, "Channel {id}");
    }
}

async fn agent_registration(f: &Fixture, caller: &Browser, machine: Uuid, agent: Uuid) -> Value {
    let binding = format!("/machines/{machine}");
    let detail = f.get(caller, &format!("{binding}/agents/{agent}")).await;
    let list = f.get(caller, &format!("{binding}/agents")).await;
    let bound = f.get(caller, &binding).await;
    let directory = f.get(caller, "/agents").await;
    let grouped = directory
        .as_array()
        .unwrap()
        .iter()
        .find(|row| uid(&row["machine"]["machine_id"]) == machine)
        .unwrap();
    assert_eq!(list, json!([detail]));
    assert_eq!(bound["agents"], list);
    assert_eq!(grouped["agents"], list);
    assert!(detail.get("permissions").is_none());
    detail
}

#[tokio::test]
async fn agent_dm_eligibility_matches_new_browser_dms() {
    use AgentPermission::{Read, Write};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (viewer, viewer_browser) = f.person("dm-viewer@example.test", "viewer").await;
    f.local_role(
        viewer,
        Some(owlspace_server::authority::WorkspaceRole::Viewer),
    )
    .await;
    let browser = Credential::Browser(&owner);
    let root = f.root(BROWSER);
    for (grants, attention, can_open, can_reply) in [
        (vec![], true, false, false),
        (vec![Write], true, false, false),
        (vec![Read], true, true, false),
        (vec![Read, Write], false, true, true),
        (vec![Read, Write], true, true, true),
    ] {
        let (machine, agent) = f.agent(grants).await;
        if !attention {
            sqlx::query("UPDATE agents SET delivery_purposes = ARRAY['work'] WHERE id = $1")
                .bind(agent.agent_id)
                .execute(&f.pool)
                .await
                .unwrap();
        }
        let target = format!("{root}/agent-dms/{}", agent.agent_id);
        let row = agent_registration(&f, &owner, machine, agent.agent_id).await;
        assert_eq!(row["dm_eligible"], can_open);
        assert_eq!(row["response_eligible"], can_reply && attention);
        assert_eq!(row["dispatch_eligible"], false);
        assert!(matches!(
            row["presence"].as_str(),
            Some("offline" | "unknown")
        ));
        if can_open {
            let viewer_row = agent_registration(&f, &viewer_browser, machine, agent.agent_id).await;
            assert_eq!(viewer_row["dm_eligible"], false);
            f.send(
                Credential::Browser(&viewer_browser),
                Method::PUT,
                &target,
                Value::Null,
                S::FORBIDDEN,
            )
            .await;
            let channel = uid(&f.dm(&owner, agent.agent_id).await["id"]);
            let dm = f.get(&owner, &format!("/channels/{channel}")).await;
            assert_eq!(dm["can_send"], true);
            f.send(
                Credential::Bearer(&agent.credential),
                Method::POST,
                &format!("{}/channels/{channel}/messages", f.root(MACHINE)),
                json!({"body":"Agent reply","expected_thread_epoch":1}),
                if can_reply { S::CREATED } else { S::FORBIDDEN },
            )
            .await;
        } else {
            f.send(browser, Method::PUT, &target, Value::Null, S::FORBIDDEN)
                .await;
        }
    }
}

#[tokio::test]
async fn agent_dm_eligibility_tracks_revocation_without_hiding_history() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let browser = Credential::Browser(&owner);
    let root = f.root(BROWSER);
    let (machine, known) = f.agent(vec![AgentPermission::Read]).await;
    let dm = f.dm(&owner, known.agent_id).await;
    let channel = uid(&dm["id"]);
    let detail = format!("{root}/channels/{channel}");
    f.send(
        browser,
        Method::POST,
        &format!("{detail}/messages"),
        json!({"body":"Keep this message","expected_thread_epoch":1}),
        S::CREATED,
    )
    .await;

    let (ungranted_machine, ungranted) = f.agent(vec![AgentPermission::Read]).await;
    for target in [machine, ungranted_machine] {
        sqlx::query("DELETE FROM group_machines WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(target).execute(&f.pool).await.unwrap();
    }
    let known_row = agent_registration(&f, &owner, machine, known.agent_id).await;
    assert_eq!(known_row["dm_eligible"], false);
    let existing = f.dm(&owner, known.agent_id).await;
    assert_eq!(existing["id"], dm["id"]);
    let snapshot = f.get(&owner, &format!("/channels/{channel}")).await;
    assert_eq!(snapshot["can_send"], false);
    let history = f
        .send(
            browser,
            Method::GET,
            &format!("{detail}/messages"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(history["messages"][0]["body"], "Keep this message");

    let (revoked_machine, revoked) = f.agent(vec![AgentPermission::Read]).await;
    sqlx::query("UPDATE agent_credentials SET revoked_at = clock_timestamp() WHERE agent_id = $1")
        .bind(revoked.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    for (machine, agent, active) in [
        (ungranted_machine, ungranted, true),
        (revoked_machine, revoked, false),
    ] {
        let row = agent_registration(&f, &owner, machine, agent.agent_id).await;
        assert_eq!(row["credential_active"], active);
        assert_eq!(row["dm_eligible"], false);
        f.send(
            browser,
            Method::PUT,
            &format!("{root}/agent-dms/{}", agent.agent_id),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    }

    let (machine, target) = f.agent(vec![AgentPermission::Read]).await;
    assert_eq!(
        agent_registration(&f, &owner, machine, target.agent_id).await["dm_eligible"],
        true
    );
    f.suspend().await;
    assert_eq!(
        agent_registration(&f, &owner, machine, target.agent_id).await["dm_eligible"],
        false
    );
    let denied = f
        .send(
            browser,
            Method::PUT,
            &format!("{root}/agent-dms/{}", target.agent_id),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    assert_eq!(denied["code"], "organization_suspended");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn dm_posting_matches_detail_with_constant_list_queries() {
    use owlspace_server::authority::WorkspaceRole;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    common::trace_core_queries(&pool).await;
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (peer, peer_browser) = f.person("peer@example.test", "member").await;
    f.local_role(peer, Some(WorkspaceRole::Member)).await;
    let human_dm = uid(&f.human_dm(&owner, peer).await["id"]);
    let (_, live) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let agent_dm = uid(&f.dm(&owner, live.agent_id).await["id"]);
    let (small, small_queries) = channel_list_with_query_count(&f, &owner).await;
    let browser = Credential::Browser(&owner);
    assert_dm_posting(
        &f,
        browser,
        BROWSER,
        &small,
        &[(human_dm, true), (agent_dm, true)],
    )
    .await;

    let (viewer, viewer_browser) = f.person("viewer@example.test", "viewer").await;
    let (departed, _) = f.person("departed@example.test", "member").await;
    f.local_role(viewer, Some(WorkspaceRole::Viewer)).await;
    f.local_role(departed, Some(WorkspaceRole::Member)).await;
    let viewer_dm = uid(&f.human_dm(&owner, viewer).await["id"]);
    let viewer_peer_dm = uid(&f.human_dm(&viewer_browser, peer).await["id"]);
    let departed_dm = uid(&f.human_dm(&owner, departed).await["id"]);
    let viewer_departed_dm = uid(&f.human_dm(&viewer_browser, departed).await["id"]);
    f.local_role(departed, None).await;

    let (_, revoked) = f.agent(vec![AgentPermission::Read]).await;
    let revoked_dm = uid(&f.dm(&owner, revoked.agent_id).await["id"]);
    sqlx::query("UPDATE agent_credentials SET revoked_at = clock_timestamp() WHERE agent_id = $1")
        .bind(revoked.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let (machine, ungranted) = f.agent(vec![AgentPermission::Read]).await;
    let ungranted_dm = uid(&f.dm(&owner, ungranted.agent_id).await["id"]);
    sqlx::query("DELETE FROM group_machines WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(machine).execute(&f.pool).await.unwrap();

    // Each request has one roster batch, one Agent target batch, and one dispatch grant batch.
    // Query count on the complete HTTP request stays fixed when both kinds of DM grow.
    let (large, large_queries) = channel_list_with_query_count(&f, &owner).await;
    assert!(
        small_queries > 0,
        "PostgreSQL statement tracing did not capture queries"
    );
    assert_eq!(small_queries, large_queries);
    eprintln!("Channel list SQL statements: {small_queries} for 2 DMs, {large_queries} for 6 DMs");
    let owner_expected = [
        (human_dm, true),
        (agent_dm, true),
        (viewer_dm, true),
        (departed_dm, false),
        (revoked_dm, false),
        (ungranted_dm, false),
    ];
    assert_dm_posting(&f, browser, BROWSER, &large, &owner_expected).await;
    let viewer_expected = [
        (viewer_dm, true),
        (viewer_peer_dm, true),
        (viewer_departed_dm, false),
    ];
    let viewer_list = f.get(&viewer_browser, "/channels").await;
    assert_dm_posting(
        &f,
        Credential::Browser(&viewer_browser),
        BROWSER,
        &viewer_list,
        &viewer_expected,
    )
    .await;

    // The same Agent sees both DMs, but only the human with a Group grant can exchange.
    let peer_dm = uid(&f.dm(&peer_browser, live.agent_id).await["id"]);
    sqlx::query("DELETE FROM group_principals gp USING principals p, members m
        WHERE (gp.organization_id, gp.workspace_id, gp.principal_id) = (p.organization_id, p.workspace_id, p.id)
          AND (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
          AND (m.organization_id, m.workspace_id, m.account_id) = ($1, $2, $3)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(peer).execute(&f.pool).await.unwrap();
    let agent = Credential::Bearer(&live.credential);
    let agent_list = f
        .send(
            agent,
            Method::GET,
            &format!("{}/channels", f.root(MACHINE)),
            Value::Null,
            S::OK,
        )
        .await;
    assert_dm_posting(
        &f,
        agent,
        MACHINE,
        &agent_list,
        &[(agent_dm, true), (peer_dm, false)],
    )
    .await;

    f.suspend().await;
    let suspended = f.get(&owner, "/channels").await;
    assert_dm_posting(
        &f,
        browser,
        BROWSER,
        &suspended,
        &owner_expected.map(|(id, _)| (id, false)),
    )
    .await;
    let suspended_viewer = f.get(&viewer_browser, "/channels").await;
    assert_dm_posting(
        &f,
        Credential::Browser(&viewer_browser),
        BROWSER,
        &suspended_viewer,
        &viewer_expected.map(|(id, _)| (id, false)),
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn delegated_human_dm_and_personal_inbox_keep_surface_and_credential_fences() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (peer, peer_browser) = f.person("delegated-peer@example.test", "member").await;
    f.local_role(
        peer,
        Some(owlspace_server::authority::WorkspaceRole::Member),
    )
    .await;
    let (viewer, viewer_browser) = f.person("delegated-viewer@example.test", "viewer").await;
    f.local_role(
        viewer,
        Some(owlspace_server::authority::WorkspaceRole::Viewer),
    )
    .await;
    let owner_id: Uuid =
        sqlx::query_scalar("SELECT id FROM accounts WHERE email='owner@example.test'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let enroll = async |browser: &Browser| {
        expect(
            call(
                &f.app,
                Method::POST,
                &format!("{BROWSER}/pats"),
                json!({
                    "organization_id": f.scope.organization_id,
                    "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"read"}],
                    "label":"Read only", "surface":"all",
                }),
                Some(browser),
            )
            .await,
            S::CREATED,
        )
        .await["token"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let all = f.mint_pat(&owner).await;
    let reader = enroll(&owner).await;
    let other_reader = enroll(&owner).await;
    let peer_token = f.mint_pat(&peer_browser).await;
    let viewer_token = enroll(&viewer_browser).await;
    let root = f.root(MACHINE);
    let browser_root = f.root(BROWSER);
    let dm_path = |account| format!("{root}/human-dms/{account}");
    let first = dm_path(peer);
    let second = dm_path(owner_id);
    let (a, b) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(
            f.send(
                Credential::Bearer(&all),
                Method::PUT,
                &first,
                Value::Null,
                S::OK
            ),
            f.send(
                Credential::Bearer(&peer_token),
                Method::PUT,
                &second,
                Value::Null,
                S::OK
            )
        )
    })
    .await
    .expect("both account orderings should finish");
    assert_eq!(a["id"], b["id"]);
    let channel = uid(&a["id"]);
    let detail = format!("{root}/channels/{channel}");
    let messages = format!("{detail}/messages");
    let agent = Credential::Bearer(&agent.credential);
    for (method, path) in [
        (Method::GET, &detail),
        (Method::GET, &messages),
        (Method::PUT, &first),
    ] {
        let response = json_request(&f.app, agent, method, path, Value::Null, None).await;
        assert!(matches!(
            response.status(),
            S::UNAUTHORIZED | S::FORBIDDEN | S::NOT_FOUND
        ));
    }
    for text in ["First note", "Second note"] {
        f.send(
            Credential::Bearer(&peer_token),
            Method::POST,
            &messages,
            json!({"body":text,"expected_thread_epoch":1}),
            S::CREATED,
        )
        .await;
    }
    f.send(
        Credential::Bearer(&reader),
        Method::GET,
        &messages,
        Value::Null,
        S::OK,
    )
    .await;
    f.send(
        Credential::Bearer(&reader),
        Method::PUT,
        &format!("{detail}/read-cursor"),
        json!({"last_read_message_seq":1}),
        S::OK,
    )
    .await;
    let viewer_dm_path = dm_path(viewer);
    let viewer_dm = f
        .send(
            Credential::Bearer(&all),
            Method::PUT,
            &viewer_dm_path,
            Value::Null,
            S::OK,
        )
        .await;
    let viewer_channel = uid(&viewer_dm["id"]);
    let viewer_post = json!({"body":"Viewer reply","expected_thread_epoch":1});
    f.send(
        Credential::Bearer(&viewer_token),
        Method::POST,
        &format!("{root}/channels/{viewer_channel}/messages"),
        viewer_post.clone(),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        Credential::Browser(&viewer_browser),
        Method::POST,
        &format!("{browser_root}/channels/{viewer_channel}/messages"),
        viewer_post,
        S::CREATED,
    )
    .await;
    let inbox = format!("{root}/inbox");
    let notices = format!("/inbox/notices?anchor_kind=channel&anchor_id={channel}&limit=1");
    let active = f
        .send(
            Credential::Bearer(&reader),
            Method::GET,
            &format!("{root}{notices}"),
            Value::Null,
            S::OK,
        )
        .await;
    let cursor = active["next_cursor"].as_str().expect("two peer notices");
    let continued = format!("{notices}&cursor={cursor}");
    f.send(
        Credential::Bearer(&reader),
        Method::GET,
        &format!("{root}{continued}"),
        Value::Null,
        S::OK,
    )
    .await;
    f.send(
        Credential::Bearer(&other_reader),
        Method::GET,
        &format!("{root}{continued}"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    f.send(
        Credential::Browser(&owner),
        Method::GET,
        &format!("{browser_root}{continued}"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    f.send(agent, Method::GET, &inbox, Value::Null, S::UNAUTHORIZED)
        .await;
    for action in ["read", "done", "reopen"] {
        f.send(
            Credential::Bearer(&reader),
            Method::POST,
            &format!("{inbox}/{action}"),
            json!({"notification_ids":[active["notices"][0]["id"]]}),
            S::NO_CONTENT,
        )
        .await;
    }
}

#[tokio::test]
async fn machine_channel_management_is_human_only_even_for_agent_managers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let pat = f.mint_pat(&owner).await;
    let human = Credential::Bearer(&pat);
    let (_, manager) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let (_, member) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let channel = f
        .post_channel(Credential::Browser(&owner), "private", "Manager boundary")
        .await;
    let path = format!("{}/channels/{channel}", f.root(MACHINE));
    let manager_path = format!("{path}/members/agent/{}", manager.agent_id);
    let member_path = format!("{path}/members/agent/{}", member.agent_id);
    f.send(
        human,
        Method::PUT,
        &manager_path,
        json!({"role":"manager"}),
        S::NO_CONTENT,
    )
    .await;
    f.send(
        human,
        Method::PUT,
        &member_path,
        json!({"role":"member"}),
        S::NO_CONTENT,
    )
    .await;
    let info = f.send(human, Method::GET, &path, Value::Null, S::OK).await;
    let settings =
        json!({"action":"update","expected_revision":info["revision"],"name":"Human managed"});
    let agent = Credential::Bearer(&manager.credential);
    f.send(agent, Method::PATCH, &path, settings.clone(), S::FORBIDDEN)
        .await;
    f.send(
        agent,
        Method::PUT,
        &member_path,
        json!({"role":"manager"}),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        agent,
        Method::DELETE,
        &member_path,
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    f.send(
        Credential::Bearer(&member.credential),
        Method::DELETE,
        &member_path,
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    f.send(
        agent,
        Method::POST,
        &format!("{path}/messages"),
        json!({"expected_thread_epoch":1,"body":"Still eligible for discussion"}),
        S::CREATED,
    )
    .await;
    assert_eq!(
        f.send(human, Method::PATCH, &path, settings, S::OK).await["name"],
        "Human managed"
    );
    f.send(
        human,
        Method::DELETE,
        &member_path,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn agent_first_contact_uses_the_same_dm_fences_and_inbox_as_a_reply() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let auth = Credential::Bearer(&agent.credential);
    let machine = f.root(MACHINE);
    let route = |account| format!("{machine}/agent-dms/by-account/{account}/messages");
    let body = json!({"body":"Release ready"});
    let path = route(f.owner);
    let send = || {
        json_request(
            &f.app,
            auth,
            Method::POST,
            &path,
            body.clone(),
            Some("first-contact"),
        )
    };
    let (one, two, opened) = tokio::join!(send(), send(), f.dm(&owner, agent.agent_id));
    let first = expect(one, S::CREATED).await;
    assert_eq!(first, expect(two, S::CREATED).await);
    assert_eq!(opened["id"], first["channel_id"]);
    let id = uid(&opened["id"]);
    let replay = json_request(
        &f.app,
        auth,
        Method::POST,
        &format!("{machine}/channels/{id}/messages"),
        json!({"expected_thread_epoch":1,"body":"Release ready"}),
        Some("first-contact"),
    )
    .await;
    assert_eq!(first, expect(replay, S::CREATED).await);
    let root = f.root(BROWSER);
    let history = f.get(&owner, &format!("/channels/{id}/messages")).await;
    assert_eq!(history["messages"].as_array().unwrap().len(), 1);
    assert_eq!(history["messages"][0]["id"], first["id"]);
    let notices = f
        .get(
            &owner,
            &format!("/inbox/notices?anchor_kind=channel&anchor_id={id}"),
        )
        .await;
    assert_eq!(notices["notices"].as_array().unwrap().len(), 1);
    assert_eq!(notices["notices"][0]["message_id"], first["id"]);
    let pat = f.mint_pat(&owner).await;
    expect(
        json_request(
            &f.app,
            Credential::Bearer(&pat),
            Method::POST,
            &path,
            body.clone(),
            Some("pat"),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let (viewer, _) = f.person("readonly@example.test", "viewer").await;
    expect(
        json_request(
            &f.app,
            auth,
            Method::POST,
            &route(viewer),
            body.clone(),
            Some("viewer"),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM channels WHERE dm_agent_id=$1")
            .bind(agent.agent_id)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        1
    );
    f.send(
        Credential::Browser(&owner),
        Method::POST,
        &format!("{root}/channels/{id}/reset-thread"),
        json!({"expected_thread_epoch":1}),
        S::OK,
    )
    .await;
    expect(
        json_request(
            &f.app,
            auth,
            Method::POST,
            &path,
            body.clone(),
            Some("new-after-reset"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(expect(send().await, S::CREATED).await, first);
}

#[tokio::test]
async fn channel_responder_legacy_settings_and_reply_replay_keep_their_intent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let root = format!("{}/channels", f.root(BROWSER));
    let created = f
        .send(
            owner,
            Method::POST,
            &root,
            json!({"kind":"public","name":"Updates","default_response_agent_id":agent.agent_id}),
            S::CREATED,
        )
        .await;
    let path = format!("{root}/{}", uid(&created["id"]));
    let kept = f
        .send(
            owner,
            Method::PATCH,
            &path,
            json!({"action":"update","expected_revision":created["revision"],"name":"News"}),
            S::OK,
        )
        .await;
    assert_eq!(kept["default_response_agent_id"], json!(agent.agent_id));
    let cleared=f.send(owner,Method::PATCH,&path,json!({"action":"update","expected_revision":kept["revision"],"name":"News","default_response_agent_id":null}),S::OK).await;
    assert!(cleared["default_response_agent_id"].is_null());
    let messages = format!("{path}/messages");
    let parent = f
        .send(
            owner,
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":"First"}),
            S::CREATED,
        )
        .await;
    let post = |id, key| {
        json_request(
            &f.app,
            owner,
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":"Reply","reply_to_message_id":id}),
            Some(key),
        )
    };
    let original = uid(&parent["id"]);
    let result = expect(post(original, "reply").await, S::CREATED).await;
    assert_eq!(result["message"]["reply_to_message_id"], json!(original));
    expect(post(uid(&result["id"]), "reply").await, S::CONFLICT).await;
    f.send(
        owner,
        Method::DELETE,
        &format!("{messages}/{original}?expected_revision=1"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    expect(post(original, "deleted").await, S::NOT_FOUND).await;
    assert_eq!(
        expect(post(original, "reply").await, S::CREATED).await,
        result
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn metadata_tags_and_positioned_history_preserve_channel_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (_, member) = f.person("tag-outsider@example.test", "member").await;
    let owner = Credential::Browser(&owner);
    let member = Credential::Browser(&member);
    let list = format!("{}/channels", f.root(BROWSER));
    let defaults = f.send(owner, Method::GET, &list, Value::Null, S::OK).await;
    assert_eq!(defaults[0]["tags"], json!([]));
    let general = format!("{list}/{}", uid(&defaults[0]["id"]));
    f.send(owner, Method::PATCH, &general, json!({
        "action":"set_metadata","expected_revision":defaults[0]["revision"],"name":"not-general",
    }), S::BAD_REQUEST).await;
    let general_tagged = f.send(owner, Method::PATCH, &general, json!({
        "action":"set_metadata","expected_revision":defaults[0]["revision"],"tags":["Welcome"],
    }), S::OK).await;
    assert_eq!(general_tagged["name"], "general");
    assert_eq!(general_tagged["tags"], json!(["Welcome"]));

    let private = f.send(owner, Method::POST, &list, json!({
        "kind":"private","name":"Private","topic":"Original topic","posting_policy":"managers_only",
        "tags":["  Re\u{301}sume\u{301} ","RÉSUMÉ","Straße","STRASSE","研发"],
    }), S::CREATED).await;
    assert_eq!(private["tags"], json!(["Résumé", "Straße", "研发"]));
    assert_eq!(private["tag_keys"], json!(["résumé", "strasse", "研发"]));
    let private_id = uid(&private["id"]);
    let path = format!("{list}/{private_id}");
    let metadata = |revision: &Value, tags: Value| {
        json!({
            "action":"set_metadata", "expected_revision":revision, "tags":tags,
        })
    };
    for tags in [
        json!(["a", "b", "c", "d", "e", "f"]),
        json!([" "]),
        json!(["\nsecret"]),
        json!(["🙂".repeat(33)]),
    ] {
        f.send(
            owner,
            Method::PATCH,
            &path,
            metadata(&private["revision"], tags),
            S::BAD_REQUEST,
        )
        .await;
    }
    f.send(
        member,
        Method::PATCH,
        &path,
        metadata(&private["revision"], json!([])),
        S::NOT_FOUND,
    )
    .await;
    let renamed = f
        .send(
            owner,
            Method::PATCH,
            &path,
            json!({
                "action":"set_metadata","expected_revision":private["revision"],"name":"Renamed",
            }),
            S::OK,
        )
        .await;
    assert_eq!(renamed["tags"], private["tags"]);
    assert_eq!(renamed["posting_policy"], "managers_only");
    assert_eq!(renamed["topic"], "Original topic");
    f.send(
        owner,
        Method::PATCH,
        &path,
        metadata(&private["revision"], json!([])),
        S::CONFLICT,
    )
    .await;
    let legacy = f.send(owner, Method::PATCH, &path, json!({
        "action":"update","expected_revision":renamed["revision"],"name":"Renamed","topic":"Updated",
    }), S::OK).await;
    assert_eq!(legacy["tags"], private["tags"]);
    let outsider = f.send(member, Method::GET, &list, Value::Null, S::OK).await;
    assert_eq!(outsider.as_array().unwrap().len(), 1);
    assert_eq!(outsider[0]["tags"], json!(["Welcome"]));

    let timeline = format!("{path}/messages");
    let first = f
        .send(
            owner,
            Method::POST,
            &timeline,
            json!({"body":"First","expected_thread_epoch":1}),
            S::CREATED,
        )
        .await;
    let first_id = uid(&first["id"]);
    // Use the same scoped, contiguous rows as ordinary appends without hundreds of HTTP writes.
    sqlx::query("INSERT INTO channel_messages (organization_id, workspace_id, channel_id, id, seq, entry_kind, thread_epoch, author_account_id, body)
        SELECT m.organization_id, m.workspace_id, m.channel_id, gen_random_uuid(), n, 'message', 1, m.author_account_id, 'Later'
        FROM channel_messages m CROSS JOIN generate_series(2, 525) n
        WHERE (m.organization_id, m.workspace_id, m.channel_id, m.id) = ($1, $2, $3, $4)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(private_id).bind(first_id)
        .execute(&f.pool).await.unwrap();
    let latest = f
        .send(owner, Method::GET, &timeline, Value::Null, S::OK)
        .await;
    assert_eq!(latest["messages"][0]["seq"], 476);
    assert_eq!(latest["first_unread_seq"], 1);
    let position = format!("{timeline}?around_message_id={first_id}&limit=2");
    let located = f
        .send(owner, Method::GET, &position, Value::Null, S::OK)
        .await;
    assert_eq!(located["messages"][0]["id"], first["id"]);
    assert_eq!(located["next_after_seq"], 2);
    f.send(member, Method::GET, &position, Value::Null, S::NOT_FOUND)
        .await;
    f.send(
        owner,
        Method::GET,
        &format!("{general}/messages?around_message_id={first_id}"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    f.send(
        owner,
        Method::GET,
        &format!("{position}&after_seq=0"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    f.send(
        owner,
        Method::DELETE,
        &format!("{timeline}/{first_id}?expected_revision=1"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let located = f
        .send(owner, Method::GET, &position, Value::Null, S::OK)
        .await;
    assert!(!located["messages"][0]["deleted_at"].is_null());
    let latest = f
        .send(owner, Method::GET, &timeline, Value::Null, S::OK)
        .await;
    assert_eq!(latest["first_unread_seq"], 2);

    let cleared = f
        .send(
            owner,
            Method::PATCH,
            &path,
            metadata(&legacy["revision"], json!([])),
            S::OK,
        )
        .await;
    assert_eq!(cleared["tags"], json!([]));
    let archived = f
        .send(
            owner,
            Method::PATCH,
            &path,
            json!({"action":"archive","expected_revision":cleared["revision"]}),
            S::OK,
        )
        .await;
    f.send(
        owner,
        Method::PATCH,
        &path,
        metadata(&archived["revision"], json!(["No"])),
        S::FORBIDDEN,
    )
    .await;
}

fn dm_row(rows: &Value, id: Uuid) -> Option<&Value> {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn dm_visibility_is_personal_and_new_messages_resurface_even_after_deletion() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let (peer, peer_browser) = f.person("dm-visibility-peer@example.test", "member").await;
    f.local_role(
        peer,
        Some(owlspace_server::authority::WorkspaceRole::Member),
    )
    .await;
    let (_, outsider) = f.person("dm-visibility-admin@example.test", "admin").await;
    let owner_auth = Credential::Browser(&owner);
    let peer_auth = Credential::Browser(&peer_browser);
    let b = f.root(BROWSER);
    let original = f
        .send(
            owner_auth,
            Method::PUT,
            &format!("{b}/human-dms/{peer}"),
            Value::Null,
            S::OK,
        )
        .await;
    let id = uid(&original["id"]);
    let path = format!("{b}/channels/{id}");
    let visibility = format!("{path}/dm-visibility");
    let messages = format!("{path}/messages");
    let hide = json!({"hidden":true});
    let post = json!({"body":"Hello from a peer", "expected_thread_epoch":1});
    for (auth, body, status) in [
        (Credential::Browser(&outsider), hide.clone(), S::NOT_FOUND),
        (
            owner_auth,
            json!({"hidden":true,"through_seq":1}),
            S::BAD_REQUEST,
        ),
        (
            owner_auth,
            json!({"hidden":true,"through_seq":-1}),
            S::BAD_REQUEST,
        ),
        (owner_auth, hide.clone(), S::NO_CONTENT),
    ] {
        f.send(auth, Method::PUT, &visibility, body, status).await;
    }
    let general = f.get(&owner, "/channels").await;
    let public = general
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "public")
        .unwrap();
    f.send(
        owner_auth,
        Method::PUT,
        &format!("{b}/channels/{}/dm-visibility", uid(&public["id"])),
        hide,
        S::BAD_REQUEST,
    )
    .await;
    let pat = f.mint_pat(&owner).await;
    f.send(
        Credential::Bearer(&pat),
        Method::PUT,
        &format!("{}/channels/{id}/dm-visibility", f.root(MACHINE)),
        json!({"hidden":true}),
        S::NOT_FOUND,
    )
    .await;

    let detail = f.get(&owner, &format!("/channels/{id}")).await;
    for field in ["revision", "thread_epoch", "archived_at"] {
        assert_eq!(detail[field], original[field]);
    }
    let owner_rows = f.get(&owner, "/channels").await;
    let peer_rows = f.get(&peer_browser, "/channels").await;
    assert_eq!(dm_row(&owner_rows, id).unwrap()["dm_hidden"], true);
    assert_eq!(dm_row(&peer_rows, id).unwrap()["dm_hidden"], false);
    assert_eq!(dm_row(&owner_rows, id).unwrap()["last_message_seq"], 0);

    let new = f
        .send(peer_auth, Method::POST, &messages, post, S::CREATED)
        .await;
    f.send(
        peer_auth,
        Method::DELETE,
        &format!("{messages}/{}?expected_revision=1", uid(&new["id"])),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    // A stale hide request cannot consume a newer message the caller had not seen.
    f.send(
        owner_auth,
        Method::PUT,
        &visibility,
        json!({"hidden":true,"through_seq":0}),
        S::NO_CONTENT,
    )
    .await;
    let rows = f.get(&owner, "/channels").await;
    assert_eq!(dm_row(&rows, id).unwrap()["dm_hidden"], false);
    assert_eq!(
        dm_row(&rows, id).unwrap()["last_message_seq"],
        new["message"]["seq"]
    );
}

#[tokio::test]
async fn dm_visibility_survives_edits_context_reset_and_mark_read_until_explicit_show() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let browser = Credential::Browser(&owner);
    let (_, agent) = f.agent(vec![AgentPermission::Read]).await;
    let dm = f.dm(&owner, agent.agent_id).await;
    let id = uid(&dm["id"]);
    let path = format!("{}/channels/{id}", f.root(BROWSER));
    let visibility = format!("{path}/dm-visibility");
    let message = f
        .send(
            browser,
            Method::POST,
            &format!("{path}/messages"),
            json!({"body":"Original","expected_thread_epoch":1}),
            S::CREATED,
        )
        .await;
    let seq = &message["message"]["seq"];
    f.send(
        browser,
        Method::PUT,
        &visibility,
        json!({"hidden":true,"through_seq":seq}),
        S::NO_CONTENT,
    )
    .await;
    f.send(
        browser,
        Method::PATCH,
        &format!("{path}/messages/{}", uid(&message["id"])),
        json!({"body":"Edited","expected_revision":1}),
        S::OK,
    )
    .await;
    f.send(
        browser,
        Method::POST,
        &format!("{path}/reset-thread"),
        json!({"expected_thread_epoch":1}),
        S::OK,
    )
    .await;
    let cursor = format!("{path}/read-cursor");
    f.send(
        browser,
        Method::PUT,
        &cursor,
        json!({"last_read_message_seq":seq}),
        S::OK,
    )
    .await;
    let rows = f.get(&owner, "/channels").await;
    let row = dm_row(&rows, id).unwrap();
    assert_eq!(row["dm_hidden"], true);
    assert_eq!(&row["last_message_seq"], seq);
    assert_eq!(row["has_unread"], false);
    assert_eq!(row["thread_epoch"], 2);

    f.send(
        browser,
        Method::PUT,
        &visibility,
        json!({"hidden":false}),
        S::NO_CONTENT,
    )
    .await;
    let rows = f.get(&owner, "/channels").await;
    let shown = dm_row(&rows, id).unwrap();
    assert_eq!(shown["dm_hidden"], false);
    for field in ["has_unread", "thread_epoch", "revision", "archived_at"] {
        assert_eq!(shown[field], row[field]);
    }
    let positions: (i64, Option<i64>) = sqlx::query_as("SELECT position_seq, dm_hidden_through_seq FROM channel_read_cursors WHERE (organization_id, workspace_id, channel_id, account_id) = ($1,$2,$3,$4)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(id).bind(f.owner)
        .fetch_one(&f.pool).await.unwrap();
    assert_eq!(positions, (seq.as_i64().unwrap(), None));
}

#[tokio::test]
async fn dm_visibility_projects_removed_agent_names_only_for_retained_conversations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let browser = Credential::Browser(&owner);
    let (_, outsider) = f.person("removed-dm-admin@example.test", "admin").await;
    let b = f.root(BROWSER);
    let (empty_machine, empty_agent) = f.agent(vec![AgentPermission::Read]).await;
    let empty = uid(&f.dm(&owner, empty_agent.agent_id).await["id"]);
    f.send(
        browser,
        Method::POST,
        &format!("{b}/channels/{empty}/reset-thread"),
        json!({"expected_thread_epoch":1}),
        S::OK,
    )
    .await;
    let (machine, agent) = f.agent(vec![AgentPermission::Read]).await;
    let kept = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let detail = format!("/channels/{kept}");
    let messages = format!("{b}{detail}/messages");
    let before = f.get(&owner, &detail).await;
    assert_ne!(before["dm_agent_name"].as_str().unwrap(), "");
    assert_eq!(before["dm_agent_removed"], false);
    let message = f
        .send(
            browser,
            Method::POST,
            &messages,
            json!({"body":"Keeps the conversation","expected_thread_epoch":1}),
            S::CREATED,
        )
        .await;
    f.send(
        browser,
        Method::DELETE,
        &format!("{messages}/{}?expected_revision=1", uid(&message["id"])),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    for (machine, agent) in [
        (empty_machine, empty_agent.agent_id),
        (machine, agent.agent_id),
    ] {
        f.send(
            browser,
            Method::DELETE,
            &format!("{b}/machines/{machine}/agents/{agent}"),
            Value::Null,
            S::NO_CONTENT,
        )
        .await;
    }
    let rows = f.get(&owner, "/channels").await;
    assert!(dm_row(&rows, empty).is_none());
    let record = dm_row(&rows, kept).unwrap();
    assert_eq!(record["dm_agent_name"], before["dm_agent_name"]);
    assert_eq!(record["dm_agent_removed"], true);
    assert_eq!(record["can_send"], false);
    assert_eq!(record["last_message_seq"], message["message"]["seq"]);
    let snapshot = f.get(&owner, &detail).await;
    assert_eq!(snapshot["dm_agent_name"], record["dm_agent_name"]);
    assert_eq!(snapshot["dm_agent_removed"], true);
    let history = f.get(&owner, &format!("{detail}/messages")).await;
    assert!(history["messages"][0]["deleted_at"].is_string());
    assert!(dm_row(&f.get(&outsider, "/channels").await, kept).is_none());
    f.send(
        Credential::Browser(&outsider),
        Method::GET,
        &format!("{b}{detail}"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    f.send(
        browser,
        Method::PUT,
        &format!("{b}{detail}/dm-visibility"),
        json!({"hidden":true}),
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        dm_row(&f.get(&owner, "/channels").await, kept).unwrap()["dm_hidden"],
        true
    );
}
