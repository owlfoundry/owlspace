use axum::{http::StatusCode as S, response::Response};

use super::*;
use crate::common::auth::{ORIGIN, request};

pub(crate) const MACHINE: &str = "/api/machine/v1";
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

    async fn confirm(&self, browser: &Browser) {
        expect(
            call(
                &self.app,
                Method::POST,
                &format!("{BROWSER}/auth/confirm-password"),
                json!({"password": PASSWORD}),
                Some(browser),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }

    async fn mint_pat(&self, browser: &Browser) -> String {
        self.confirm(browser).await;
        expect(call(&self.app, Method::POST, &format!("{BROWSER}/pats"), json!({
            "organization_id": self.scope.organization_id, "workspaces":[{"workspace_id":self.scope.workspace_id,"scope":"write"}],
            "label":"Channel HTTP", "surface":"all",
        }), Some(browser)).await, S::CREATED).await["token"].as_str().unwrap().to_owned()
    }

    async fn enroll_machine(&self, browser: &Browser) -> String {
        self.confirm(browser).await;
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
        S::NOT_FOUND,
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
    for (surface, credential, table) in [
        (MACHINE, Credential::Bearer(&pat), "personal_access_tokens"),
        (BROWSER, Credential::Browser(&owner), "bff_sessions"),
    ] {
        let mut tx = f.pool.begin().await.unwrap();
        let blocker: i32 = sqlx::query_scalar(
            "SELECT pg_backend_pid() FROM accounts WHERE id = $1 FOR NO KEY UPDATE",
        )
        .bind(f.owner)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let path = format!("{}/channels/{general}/messages", f.root(surface));
        let req = json_request(
            &f.app,
            credential,
            Method::POST,
            &path,
            json!({"expected_thread_epoch":1,"body":"Revoked while pending"}),
            None,
        );
        let revoke = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))")
                        .bind(blocker).fetch_one(&f.pool).await.unwrap();
                    if waiting { break; }
                    tokio::task::yield_now().await;
                }
            }).await.unwrap();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET revoked_at=clock_timestamp() WHERE account_id=$1"
            )))
            .bind(f.owner)
            .execute(&mut *tx)
            .await
            .unwrap();
            tx.commit().await.unwrap();
        };
        let (response, ()) = tokio::join!(req, revoke);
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
async fn rolling_upgrade_workspace_accepts_policy_changes_and_maintenance_backfills_general() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mut f = fixture(url, pool, None).await;
    f.scope.workspace_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO workspaces (organization_id, id, name) VALUES ($1, $2, 'Old Core workspace')",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let deleted = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id, id, name, status) VALUES ($1, $2, 'Deleted workspace', 'deleted')")
        .bind(f.scope.organization_id)
        .bind(deleted)
        .execute(&f.pool)
        .await
        .unwrap();
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let root = f.root(BROWSER);
    let channels = format!("{root}/channels");
    let policy = format!("{root}/channel-creation-policy");
    let policies = json!({"public":"admins_only","private":"members_and_admins"});
    assert_eq!(
        f.send(who, Method::PATCH, &policy, policies.clone(), S::OK)
            .await,
        policies
    );
    assert_eq!(
        f.send(who, Method::GET, &policy, Value::Null, S::OK).await,
        policies
    );
    assert_eq!(
        f.send(who, Method::GET, &channels, Value::Null, S::OK)
            .await,
        json!([])
    );
    f.jobs.run_maintenance(None).await.unwrap();
    let listing = f
        .send(who, Method::GET, &channels, Value::Null, S::OK)
        .await;
    assert_eq!(listing.as_array().unwrap().len(), 1);
    assert_eq!(listing[0]["name"], "general");
    assert_eq!(listing[0]["kind"], "public");
    assert_eq!(listing[0]["is_default"], true);
    let deleted_channels: i64 =
        sqlx::query_scalar("SELECT count(*) FROM channels WHERE workspace_id = $1")
            .bind(deleted)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(deleted_channels, 0);

    f.jobs.run_maintenance(None).await.unwrap();
    assert_eq!(
        f.send(who, Method::GET, &channels, Value::Null, S::OK)
            .await,
        listing
    );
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
    let inbox = format!("{root}/inbox/notices?anchor_kind=channel&anchor_id={channel}");
    let inbox_reader = Credential::Browser(&reader);
    let notices = f
        .send(inbox_reader, Method::GET, &inbox, Value::Null, S::OK)
        .await;
    assert_eq!(notices["notices"].as_array().unwrap().len(), 1);
    assert_eq!(notices["notices"][0]["category"], "mention");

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
