use axum::{
    Router,
    body::to_bytes,
    http::{Method, StatusCode as S},
    response::Response,
};
use serde_json::{Value, json};

use super::{
    lifecycle::{Gateway, core, from_offer, open_carrier, reserved},
    *,
};
use crate::{
    channels::http::{Credential, MACHINE, json_request, uid},
    common::auth::{BROWSER, Browser, PASSWORD, call, expect, login, registration, session},
};

pub(crate) fn root(f: &Fixture, surface: &str) -> String {
    format!(
        "{surface}/organizations/{}/workspaces/{}",
        f.scope.organization_id, f.scope.workspace_id
    )
}

pub(crate) async fn owner(f: &Fixture) -> Browser {
    login(&f.app, "owner@example.test", PASSWORD).await.0
}

pub(crate) async fn enroll(f: &Fixture, browser: &Browser) -> (Uuid, String) {
    let enrollment = expect(
        call(
            &f.app,
            Method::POST,
            &format!(
                "{BROWSER}/organizations/{}/machine-enrollments",
                f.scope.organization_id
            ),
            json!({"kind":"local_daemon","workspace_ids":[f.scope.workspace_id]}),
            Some(browser),
        )
        .await,
        S::CREATED,
    )
    .await;
    let machine = Uuid::new_v4();
    let issued = expect(json_request(&f.app, Credential::None, Method::POST, &format!("{MACHINE}/enrollments/redeem"), json!({"code":enrollment["code"],"organization_id":f.scope.organization_id,"machine_id":machine,"installation_id":Uuid::new_v4(),"name":"Dispatch fixture Machine"}), None).await, S::CREATED).await;
    (machine, issued["credential"].as_str().unwrap().to_owned())
}

pub(super) async fn pat(f: &Fixture, browser: &Browser) -> String {
    expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({"organization_id":f.scope.organization_id,"workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}],"label":"Dispatch HTTP","surface":"all"}), Some(browser)).await, S::CREATED).await["token"].as_str().unwrap().to_owned()
}

pub(crate) struct DeliveryHttp<'a> {
    pub app: &'a Router,
    pub path: String,
    pub token: &'a str,
    pub attempt: i64,
    pub epoch: i64,
}

impl<'a> DeliveryHttp<'a> {
    pub fn new(
        f: &Fixture,
        app: &'a Router,
        token: &'a str,
        delivery: Uuid,
        attempt: i64,
        epoch: i64,
    ) -> Self {
        Self {
            app,
            path: format!("{}/deliveries/{delivery}", root(f, MACHINE)),
            token,
            attempt,
            epoch,
        }
    }

    pub async fn post(&self, action: &str, body: Value, status: S) -> Value {
        expect_delivery(
            json_request(
                self.app,
                Credential::Bearer(self.token),
                Method::POST,
                &format!("{}/{action}", self.path),
                body,
                None,
            )
            .await,
            status,
        )
        .await
    }

    pub async fn claim(&self, binding_version: i64, status: S) -> Value {
        self.post("claim", json!({"attempt_generation":self.attempt,"carrier_epoch":self.epoch,"applied_binding_version":binding_version}), status).await
    }

    pub async fn reconcile(&self, status: S) -> Value {
        self.post(
            "reconcile",
            json!({"attempt_generation": self.attempt}),
            status,
        )
        .await
    }

    pub fn fence(&self, claim: &Value) -> Value {
        json!({"attempt_generation":self.attempt,"carrier_epoch":self.epoch,"claim_generation":claim["claim_generation"]})
    }

    pub async fn input(&self, claim: &Value, cursor: Option<i64>, status: S) -> Value {
        let cursor = cursor.map_or(String::new(), |cursor| format!("&cursor={cursor}"));
        expect_delivery(
            json_request(
                self.app,
                Credential::Bearer(self.token),
                Method::GET,
                &format!(
                    "{}/input?attempt_generation={}&carrier_epoch={}&claim_generation={}{cursor}",
                    self.path,
                    self.attempt,
                    self.epoch,
                    uid(&claim["claim_generation"])
                ),
                Value::Null,
                None,
            )
            .await,
            status,
        )
        .await
    }
}

async fn expect_delivery(response: Response, status: S) -> Value {
    let actual = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(actual, status, "delivery response code: {}", body["code"]);
    body
}

async fn assert_input_reads_under_workspace_lock(
    f: &Fixture,
    api: &DeliveryHttp<'_>,
    claim: &Value,
) {
    let mut lock = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .execute(&mut *lock)
        .await
        .unwrap();
    let held = tokio::time::timeout(Duration::from_secs(2), api.input(claim, None, S::OK))
        .await
        .expect("held input must not wait for the Workspace write lock");
    assert_eq!(held, claim["input"]);
    lock.rollback().await.unwrap();
}

#[tokio::test]
async fn delivery_routes_reject_other_credentials_and_recheck_agent_revocation_under_lock() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let pat = pat(&f, &owner).await;
    let (_, transport) = enroll(&f, &owner).await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let gateway = Gateway::start().await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let (_, id) = reserved(&f, target.agent_id).await;
    built.jobs.unwrap().run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        id,
        offer.attempt.attempt_generation,
        offer.carrier_epoch,
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let fence = api.fence(&claim);
    let mut complete = fence.clone();
    complete["terminal_operation_id"] = json!(Uuid::new_v4());
    complete["outcome"] = json!("succeeded");
    for (method, suffix, body) in [
        (
            Method::POST,
            "claim".into(),
            json!({"attempt_generation":api.attempt,"carrier_epoch":api.epoch,"applied_binding_version":FIXTURE_BINDING_VERSION}),
        ),
        (
            Method::GET,
            format!(
                "input?attempt_generation={}&carrier_epoch={}&claim_generation={}",
                api.attempt,
                api.epoch,
                uid(&claim["claim_generation"])
            ),
            Value::Null,
        ),
        (
            Method::POST,
            "reconcile".into(),
            json!({"attempt_generation":api.attempt}),
        ),
        (Method::POST, "renew".into(), fence.clone()),
        (Method::POST, "report".into(), fence.clone()),
        (Method::POST, "complete".into(), complete),
    ] {
        for caller in [
            Credential::Browser(&owner),
            Credential::Bearer(&pat),
            Credential::Bearer(&transport),
        ] {
            let response = json_request(
                &built.router,
                caller,
                method.clone(),
                &format!("{}/{suffix}", api.path),
                body.clone(),
                None,
            )
            .await;
            assert!(
                matches!(response.status(), S::UNAUTHORIZED | S::FORBIDDEN),
                "{suffix}: {}",
                response.status()
            );
        }
    }
    let mut tx = f.pool.begin().await.unwrap();
    let blocker: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(f.scope.workspace_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))")
                    .bind(blocker).fetch_one(&f.pool).await.unwrap();
                if waiting { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        sqlx::query("UPDATE agent_credentials SET revoked_at=clock_timestamp() WHERE agent_id=$1")
            .bind(target.agent_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    let (denied, ()) = tokio::join!(api.post("report", fence.clone(), S::NOT_FOUND), revoke);
    assert_eq!(denied["code"], "not_found");
    api.post("renew", fence, S::NOT_FOUND).await;
    api.input(&claim, None, S::NOT_FOUND).await;
}

async fn pause(f: &Fixture, id: Uuid, is_card: bool) {
    let (card, channel) = if is_card {
        (Some(id), None)
    } else {
        (None, Some(id))
    };
    sqlx::query("INSERT INTO guard_counters (organization_id,workspace_id,id,card_id,channel_id,consecutive,paused,warning_emitted) VALUES ($1,$2,gen_random_uuid(),$3,$4,10,true,true)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card).bind(channel).execute(&f.pool).await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn loop_guard_http_authorizes_cas_projection_and_idempotent_resume() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let root = root(&f, BROWSER);
    let request = |method, path, body, csrf| call(&f.app, method, path, body, Some(csrf));
    let board = f.board("Policy Board").await;
    let card = f.create(human(f.owner), board, "Policy Card").await;
    let channel = channel(&f, Kind::Public, "Policy Channel").await;
    let agent = agent(&f, DeliveryPurpose::Attention).await;
    let board_path = format!("{root}/boards/{board}");
    let channel_path = format!("{root}/channels/{}", channel.id);
    let card_path = format!("{root}/cards/{}", card.id);
    let card_resume = format!("{card_path}/loop-guard/resume");
    let channel_resume = format!("{channel_path}/loop-guard/resume");
    let org_policy = format!(
        "{BROWSER}/organizations/{}/loop-guard-policy",
        f.scope.organization_id
    );
    let workspace_policy = format!("{root}/loop-guard-policy");
    let (member, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("policy-member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let no_csrf = Browser {
        csrf: String::new(),
        ..owner.clone()
    };
    let paused = async |path: &str| browser_guard_pause(&f, path, &owner).await;
    assert_eq!(paused(&card_path).await, false);
    assert_eq!(paused(&channel_path).await, false);
    let inherit = json!({"warning":null,"hard_stop":null});
    let guard = |warning, ws, hard_stop, hs| json!({"warning":{"value":warning,"source":ws},"hard_stop":{"value":hard_stop,"source":hs}});
    for path in [&board_path, &channel_path] {
        let value = expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await;
        assert_eq!(
            value["effective_loop_guard"],
            guard(15, "system", 30, "system")
        );
    }
    for (path, policy) in [
        (&org_policy, json!({"warning":4,"hard_stop":8})),
        (&workspace_policy, json!({"warning":null,"hard_stop":7})),
    ] {
        assert_eq!(
            expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await,
            inherit
        );
        let replace = json!({"expected":inherit,"policy":policy});
        expect(
            request(Method::GET, path, Value::Null, &member).await,
            S::FORBIDDEN,
        )
        .await;
        expect(
            request(Method::PUT, path, replace.clone(), &member).await,
            S::FORBIDDEN,
        )
        .await;
        expect(
            request(Method::PUT, path, replace.clone(), &no_csrf).await,
            S::FORBIDDEN,
        )
        .await;
        assert_eq!(
            expect(
                request(Method::PUT, path, replace.clone(), &owner).await,
                S::OK
            )
            .await,
            policy
        );
        assert_eq!(
            expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await,
            policy
        );
        assert_eq!(
            expect(
                request(Method::PUT, path, replace, &owner).await,
                S::CONFLICT
            )
            .await,
            json!({"code":"stale_loop_guard_policy","current":policy})
        );
        let expected = if path == &org_policy {
            guard(4, "organization", 8, "organization")
        } else {
            guard(4, "organization", 7, "workspace")
        };
        for anchor in [&board_path, &channel_path] {
            assert_eq!(
                expect(
                    request(Method::GET, anchor, Value::Null, &owner).await,
                    S::OK
                )
                .await["effective_loop_guard"],
                expected
            );
        }
    }
    let org_enabled = json!({"warning":4,"hard_stop":8});
    let org_disabled = json!({"warning":4,"hard_stop":0});
    let workspace_override = json!({"warning":null,"hard_stop":7});
    pause(&f, card.id, true).await;
    assert_eq!(paused(&card_path).await, true);
    for (path, expected, policy) in [
        (&org_policy, &org_enabled, &org_disabled),
        (&workspace_policy, &workspace_override, &inherit),
    ] {
        expect(
            request(
                Method::PUT,
                path,
                json!({"expected":expected,"policy":policy}),
                &owner,
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(
            counter(&f, card.id).await.is_some_and(|row| row.1),
            path == &org_policy
        );
        assert_eq!(paused(&card_path).await, path == &org_policy);
    }
    for (path, expected, policy) in [
        (&org_policy, &org_disabled, &org_enabled),
        (&workspace_policy, &inherit, &workspace_override),
    ] {
        expect(
            request(
                Method::PUT,
                path,
                json!({"expected":expected,"policy":policy}),
                &owner,
            )
            .await,
            S::OK,
        )
        .await;
    }
    sqlx::query("DELETE FROM guard_counters WHERE card_id=$1")
        .bind(card.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let dm_path = format!("{root}/agent-dms/{}", agent.agent_id);
    let dm = expect(
        request(Method::PUT, &dm_path, Value::Null, &owner).await,
        S::OK,
    )
    .await;
    assert!(dm.get("effective_loop_guard").is_none());
    let dm_detail = format!("{root}/channels/{}", uid(&dm["id"]));
    assert!(
        expect(
            request(Method::GET, &dm_detail, Value::Null, &owner).await,
            S::OK
        )
        .await
        .get("loop_guard_paused")
        .is_none()
    );
    let dm_resume = format!("{root}/channels/{}/loop-guard/resume", uid(&dm["id"]));
    expect(
        request(Method::POST, &dm_resume, Value::Null, &owner).await,
        S::NOT_FOUND,
    )
    .await;
    for (id, is_card, path) in [
        (card.id, true, &card_resume),
        (channel.id, false, &channel_resume),
    ] {
        pause(&f, id, is_card).await;
        let detail = if is_card { &card_path } else { &channel_path };
        assert_eq!(paused(detail).await, true);
        let machine_path = path.replacen(BROWSER, MACHINE, 1);
        expect(
            json_request(
                &f.app,
                Credential::Bearer(&agent.credential),
                Method::POST,
                &machine_path,
                Value::Null,
                Some("resume"),
            )
            .await,
            S::FORBIDDEN,
        )
        .await;
        let resume = || {
            json_request(
                &f.app,
                Credential::Browser(&owner),
                Method::POST,
                path,
                Value::Null,
                Some("resume"),
            )
        };
        expect(resume().await, S::NO_CONTENT).await;
        assert!(!counter(&f, id).await.is_some_and(|row| row.1));
        assert_eq!(paused(detail).await, false);
        sqlx::query("DELETE FROM guard_counters WHERE card_id=$1 OR channel_id=$1")
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        pause(&f, id, is_card).await;
        expect(resume().await, S::NO_CONTENT).await;
        assert_eq!(counter(&f, id).await, Some((10, true, true)));
    }
    for (id, path, source, name) in [
        (card.id, &board_path, "board", "Policy Board"),
        (channel.id, &channel_path, "channel", "Policy Channel"),
    ] {
        let before = expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await;
        let after = expect(request(Method::PATCH,path,json!({"action":"update","expected_revision":before["revision"],"name":name,"loop_guard_hard_stop_override":0}),&owner).await,S::OK).await;
        let effective = guard(4, "organization", 0, source);
        assert_eq!(after["effective_loop_guard"], effective);
        assert_eq!(
            expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await["effective_loop_guard"],
            effective
        );
        assert!(!counter(&f, id).await.is_some_and(|row| row.1));
        assert_eq!(
            paused(if source == "board" {
                &card_path
            } else {
                &channel_path
            })
            .await,
            false
        );
    }
    // The two thresholds inherit independently even with an explicit anchor warning.
    let before = expect(
        request(Method::GET, &board_path, Value::Null, &owner).await,
        S::OK,
    )
    .await;
    let board_update = json!({"action":"update","expected_revision":before["revision"],"name":"Policy Board","loop_guard_warning_override":6,"loop_guard_hard_stop_override":null});
    let expected = guard(6, "board", 7, "workspace");
    assert_eq!(
        expect(
            request(Method::PATCH, &board_path, board_update, &owner).await,
            S::OK
        )
        .await["effective_loop_guard"],
        expected
    );
    assert_eq!(
        expect(
            request(Method::GET, &board_path, Value::Null, &owner).await,
            S::OK
        )
        .await["effective_loop_guard"],
        expected
    );
    sqlx::query(
        "UPDATE organization_members SET active=false WHERE account_id=$1 AND organization_id=$2",
    )
    .bind(uid(&info["account_id"]))
    .bind(f.scope.organization_id)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let put_org =
        json!({"expected":{"warning":4,"hard_stop":8},"policy":{"warning":5,"hard_stop":8}});
    let put_ws =
        json!({"expected":{"warning":null,"hard_stop":7},"policy":{"warning":null,"hard_stop":6}});
    for (method, path, body) in [
        (Method::GET, org_policy.clone(), Value::Null),
        (Method::GET, workspace_policy.clone(), Value::Null),
        (Method::PUT, org_policy.clone(), put_org.clone()),
        (Method::PUT, workspace_policy.clone(), put_ws.clone()),
        (Method::POST, card_resume.clone(), Value::Null),
        (Method::POST, channel_resume.clone(), Value::Null),
        (
            Method::POST,
            format!("{root}/cards/{}/dispatch", card.id),
            json!({"expected_revision":card.revision,"target_agent_id":agent.agent_id}),
        ),
    ] {
        let response = json_request(
            &f.app,
            Credential::Browser(&member),
            method,
            &path,
            body,
            Some("outside"),
        )
        .await;
        assert_eq!(response.status(), S::FORBIDDEN, "{path}");
        let error = expect(response, S::FORBIDDEN).await;
        assert_eq!(error["code"], "forbidden", "{path}");
    }
    for path in [&org_policy, &workspace_policy] {
        expect(request(Method::GET, path, Value::Null, &owner).await, S::OK).await;
    }
    for (method, path, body) in [
        (Method::PUT, org_policy, put_org),
        (Method::PUT, workspace_policy, put_ws),
        (Method::POST, card_resume, Value::Null),
        (Method::POST, channel_resume, Value::Null),
        (
            Method::POST,
            format!("{root}/cards/{}/dispatch", card.id),
            json!({"expected_revision":card.revision,"target_agent_id":agent.agent_id}),
        ),
    ] {
        let response = json_request(
            &f.app,
            Credential::Browser(&owner),
            method,
            &path,
            body,
            Some("suspended-owner"),
        )
        .await;
        assert_eq!(response.status(), S::FORBIDDEN, "{path}");
        let error = expect(response, S::FORBIDDEN).await;
        assert_eq!(error["code"], "organization_suspended", "{path}");
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn work_claim_recovers_card_context_and_settles_once_over_http() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let pat = pat(&f, &owner).await;
    let browser = Credential::Browser(&owner);
    let gateway = Gateway::start().await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    let (machine, epoch) = open_carrier(&f, worker.agent_id, &gateway, true).await;
    let built = core(url, |builder| {
        builder.with_delivery_instructions_provider(FixtureDeliveryInstructions)
    })
    .await;
    let jobs = built.jobs.unwrap();
    let board = f.board("Private Work Board").await;
    let parent = f.create(human(f.owner), board, "Parent Card").await;
    let card = f
        .create(human(f.owner), board, "Authorized Work Title")
        .await;
    let prerequisite = f
        .create(human(f.owner), board, "Cancelled prerequisite")
        .await;
    let prerequisite = f.move_default(&prerequisite, Category::Cancelled).await;
    let add_comment = |body| {
        comment(
            &f,
            human(f.owner),
            CommentTarget::Create {
                card: rev(prerequisite.id, prerequisite.revision),
            },
            body,
            None,
        )
    };
    add_comment("Earlier explanation").await;
    let cancellation = add_comment("Cancelled because replacement shipped")
        .await
        .id;
    let removed = add_comment("Superseded explanation").await.id;
    f.kanban()
        .soft_delete_comment(f.scope, human(f.owner), prerequisite.id, rev(removed, 1))
        .await
        .unwrap();
    let card = f
        .action(
            human(f.owner),
            &card,
            CardAction::AddPrerequisite(prerequisite.id),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let card = f.move_default(&card, Category::Ready).await;
    let (milestone, label, project) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for (sql, id) in [
        (
            "INSERT INTO milestones(organization_id,workspace_id,id,name) VALUES($1,$2,$3,'Milestone')",
            milestone,
        ),
        (
            "INSERT INTO labels(organization_id,workspace_id,id,name,color) VALUES($1,$2,$3,'Label','#333333')",
            label,
        ),
        (
            "WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1,$2,$3,'new-project', $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p",
            project,
        ),
    ] {
        sqlx::query(sql)
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE cards SET parent_card_id=$2,milestone_id=$3,priority='high',description='Authorized description' WHERE id=$1")
        .bind(card.id).bind(parent.id).bind(milestone).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO card_labels(organization_id,workspace_id,card_id,label_id) VALUES($1,$2,$3,$4)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card.id).bind(label).execute(&f.pool).await.unwrap();
    let browser_root = root(&f, BROWSER);
    let card_path = format!("{browser_root}/cards/{}", card.id);
    let board_cards = format!("{browser_root}/boards/{board}/cards");
    let get = |path| call(&f.app, Method::GET, path, Value::Null, Some(&owner));
    assert!(
        expect(get(&card_path).await, S::OK)
            .await
            .get("task_status")
            .is_none()
    );
    let dispatch_path = format!("{card_path}/dispatch");
    let request = json!({"expected_revision":card.revision,"target_agent_id":worker.agent_id});
    let dispatch =
        |body, key| json_request(&f.app, browser, Method::POST, &dispatch_path, body, key);
    expect(dispatch(request.clone(), None).await, S::BAD_REQUEST).await;
    let mut stale = request.clone();
    stale["expected_revision"] = json!(card.revision - 1);
    expect(dispatch(stale, Some("stale-revision")).await, S::CONFLICT).await;
    let accepted = expect(dispatch(request.clone(), Some("browser-work")).await, S::OK).await;
    assert_eq!(
        expect(dispatch(request, Some("browser-work")).await, S::OK).await,
        accepted
    );
    let id = uid(&accepted["delivery_id"]);
    let queued = expect(get(&card_path).await, S::OK).await;
    assert_eq!(queued["task_status"]["status"], "queued");
    assert_eq!(queued["task_status"]["delivery_id"], json!(id));
    let ordinary = f.create(human(f.owner), board, "Normal Card claim").await;
    let ordinary = f.move_default(&ordinary, Category::Ready).await;
    let claimed = expect(
        json_request(
            &f.app,
            Credential::Bearer(&worker.credential),
            Method::POST,
            &format!("{}/cards/{}/claims", root(&f, MACHINE), ordinary.id),
            json!({"expected_revision":ordinary.revision}),
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(claimed["card"]["id"], json!(ordinary.id));
    assert!(claimed.get("delivery_id").is_none());
    assert_eq!(count(&f, ordinary.id).await, 0);

    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let claim_window: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM (claim_by-first_offered_at))::bigint FROM deliveries WHERE id=$1",
    ).bind(id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(claim_window, 300);
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        id,
        offer.attempt.attempt_generation,
        epoch,
    );
    assert_eq!(
        api.claim(FIXTURE_BINDING_VERSION - 1, S::CONFLICT).await,
        json!({"code":"binding_stale","current_binding_version":FIXTURE_BINDING_VERSION})
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    assert_eq!(claim["status"], "held");
    let run_window = || {
        sqlx::query_scalar::<_, i64>(
        "SELECT extract(epoch FROM (lease_until-updated_at))::bigint FROM deliveries WHERE id=$1",
    ).bind(id).fetch_one(&f.pool)
    };
    assert_eq!(run_window().await.unwrap(), 300);
    let _ = uid(&claim["run_fence"]);
    let input = &claim["input"];
    assert_delivery_instruction_reads(
        &built.router,
        &pat,
        &worker.credential,
        f.scope.workspace_id,
        id,
        input,
    )
    .await;
    for (key, value) in [
        ("card_id", json!(card.id)),
        ("board_id", json!(board)),
        ("kind", json!("card")),
        ("title", json!("Authorized Work Title")),
        ("description_preview", json!("Authorized description")),
        ("priority", json!("high")),
    ] {
        assert_eq!(input[key], value, "{key}");
    }
    assert_eq!(input["parent_card"]["id"], json!(parent.id));
    assert_eq!(input["milestone"]["id"], json!(milestone));
    assert_eq!(input["labels"][0]["id"], json!(label));
    let recovery = api
        .post(
            "reconcile",
            json!({"attempt_generation":api.attempt}),
            S::OK,
        )
        .await;
    assert_eq!(
        recovery,
        json!({"status":"held_by_caller","claim_generation":claim["claim_generation"],"lease_until":claim["lease_until"],"run_fence":claim["run_fence"],"runtime_account":{"slot_id":null,"generation":0}})
    );
    assert_eq!(api.input(&recovery, None, S::OK).await, *input);
    assert_eq!(input["source"]["kind"], "card_dispatch");
    let source = uid(&input["source"]["id"]);
    assert!(!source.is_nil());

    let fence = api.fence(&recovery);
    let revision = expect(get(&card_path).await, S::OK).await["revision"].clone();
    // A claimed delivery outlives its pre-claim deadlines as long as it renews.
    sqlx::query(
        "UPDATE deliveries SET reserved_at=reserved_at-interval '1 day',
        first_offered_at=first_offered_at-interval '1 day' WHERE id=$1",
    )
    .bind(id)
    .execute(&f.pool)
    .await
    .unwrap();
    let renewed = api.post("renew", fence.clone(), S::OK).await;
    assert_eq!(run_window().await.unwrap(), 300);
    assert_eq!(renewed["run_fence"], claim["run_fence"]);
    assert_eq!(renewed["claim_generation"], claim["claim_generation"]);
    let deadline = |value: &Value| {
        time::OffsetDateTime::parse(
            value["lease_until"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    };
    assert!(deadline(&renewed) > deadline(&claim));
    api.post("report", fence.clone(), S::NO_CONTENT).await;
    let mut report = fence.clone();
    report["route_resolution"] = json!("/not-a-resolution");
    api.post("report", report.clone(), S::UNPROCESSABLE_ENTITY)
        .await;
    report["route_resolution"] = json!("greenfield_fallback");
    let mut path = report.clone();
    path["path"] = json!("/private/path");
    api.post("report", path, S::UNPROCESSABLE_ENTITY).await;
    let mut stale = report.clone();
    stale["claim_generation"] = json!(Uuid::new_v4());
    assert_eq!(
        api.post("report", stale, S::CONFLICT).await["code"],
        "stale_delivery"
    );
    let observation_row = || {
        sqlx::query_as::<_, (i64, Option<String>)>(
            "SELECT status_dirty_generation, route_resolution FROM deliveries WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&f.pool)
    };
    let previous = observation_row().await.unwrap();
    assert_eq!(previous.1, None);
    api.post("report", report, S::NO_CONTENT).await;
    assert_eq!(
        observation_row().await.unwrap(),
        (previous.0 + 1, Some("greenfield_fallback".into()))
    );
    api.post("report", fence.clone(), S::NO_CONTENT).await;
    let renewed = api.post("renew", fence.clone(), S::OK).await;
    assert_eq!(
        observation_row().await.unwrap(),
        (previous.0 + 1, Some("greenfield_fallback".into()))
    );
    let running = expect(get(&card_path).await, S::OK).await;
    assert_eq!(running["revision"], revision);
    assert_eq!(running["task_status"]["status"], "running");
    assert_eq!(
        running["task_status"]["route_resolution"],
        "greenfield_fallback"
    );
    let listing = expect(get(&board_cards).await, S::OK).await;
    assert_eq!(
        listing
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == json!(card.id))
            .unwrap()["task_status"],
        running["task_status"]
    );
    let observed = api
        .post(
            "reconcile",
            json!({"attempt_generation":api.attempt}),
            S::OK,
        )
        .await;
    assert_eq!(observed["lease_until"], renewed["lease_until"]);
    for (minutes, expected) in [(4, "running"), (6, "unknown")] {
        sqlx::query("UPDATE deliveries SET task_observed_at=clock_timestamp()-$2::int*interval '1 minute' WHERE id=$1")
            .bind(id).bind(minutes).execute(&f.pool).await.unwrap();
        let projected = expect(get(&card_path).await, S::OK).await;
        assert_eq!(projected["task_status"]["status"], expected);
        assert_eq!(projected["revision"], revision);
        api.post("report", fence.clone(), S::NO_CONTENT).await;
        let (generation, _) = observation_row().await.unwrap();
        assert_eq!(generation, previous.0 + if minutes == 4 { 1 } else { 2 });
    }
    let dependency = &input["prerequisites"][0];
    assert_eq!(dependency["id"], json!(prerequisite.id));
    assert_eq!(
        dependency["latest_cancellation_comment"],
        json!({"id":cancellation,"revision":1,"body_preview":"Cancelled because replacement shipped"})
    );
    let mut completion = fence;
    completion["terminal_operation_id"] = json!(Uuid::new_v4());
    completion["outcome"] = json!("succeeded");
    let mut wrong = completion.clone();
    wrong["claim_generation"] = json!(Uuid::new_v4());
    assert_eq!(
        api.post("complete", wrong, S::CONFLICT).await["code"],
        "stale_delivery"
    );
    let result = api.post("complete", completion.clone(), S::OK).await;
    assert_eq!(result, json!({"outcome":"succeeded"}));
    assert_eq!(
        api.post("complete", completion.clone(), S::OK).await,
        result
    );
    completion["outcome"] = json!("failed");
    assert_eq!(
        api.post("complete", completion, S::CONFLICT).await["code"],
        "terminal_operation_conflict"
    );
    let succeeded = expect(get(&card_path).await, S::OK).await;
    assert_eq!(succeeded["task_status"]["status"], "succeeded");
    assert_eq!(succeeded["revision"], revision);
    let location = |location: owlspace_server::kanban::Location| json!({"board_id":location.board.id,"column_id":location.column.id,"expected_board_revision":location.board.expected,"expected_column_revision":location.column.expected});
    expect(call(&f.app,Method::POST,&format!("{card_path}/moves"),json!({"expected_revision":revision,"from":location(f.location(board,Category::Active).await),"to":location(f.location(board,Category::Review).await),"position":0}),Some(&owner)).await,S::OK).await;

    let next = f
        .create(human(f.owner), board, "Machine PAT dispatch")
        .await;
    let next = f.move_default(&next, Category::Ready).await;
    let request = json!({"expected_revision":next.revision,"target_agent_id":worker.agent_id});
    let next_path = format!("{}/cards/{}/dispatch", root(&f, MACHINE), next.id);
    let explicit = || {
        json_request(
            &f.app,
            Credential::Bearer(&pat),
            Method::POST,
            &next_path,
            request.clone(),
            Some("machine-pat-work"),
        )
    };
    let receipt = expect(explicit().await, S::OK).await;
    assert_eq!(expect(explicit().await, S::OK).await, receipt);
    let id = uid(&receipt["delivery_id"]);
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    sqlx::query("INSERT INTO machine_project_directories(organization_id,machine_id,name,path,slot) VALUES($1,$2,'new-project','/route/new-project',1)")
        .bind(f.scope.organization_id).bind(machine).execute(&f.pool).await.unwrap();
    let next_card_path = format!("{browser_root}/cards/{}", next.id);
    let before = expect(get(&next_card_path).await, S::OK).await;
    expect(
        call(
            &f.app,
            Method::PATCH,
            &next_card_path,
            json!({"action":"update","expected_revision":before["revision"],"project_id":project}),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        id,
        offer.attempt.attempt_generation,
        epoch,
    );
    assert_eq!(
        api.claim(FIXTURE_BINDING_VERSION, S::CONFLICT).await["code"],
        "routing_stale"
    );
    jobs.run_due_jobs(None).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let replacement: Uuid =
        sqlx::query_scalar("SELECT id FROM deliveries WHERE card_id=$1 AND state='offered'")
            .bind(next.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_ne!(replacement, id);
    let offer = from_offer(&f, replacement).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        replacement,
        offer.attempt.attempt_generation,
        epoch,
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let mut failure = api.fence(&claim);
    failure["terminal_operation_id"] = json!(Uuid::new_v4());
    failure["outcome"] = json!("failed");
    let settled = api.post("complete", failure.clone(), S::OK).await;
    let gate = uid(&settled["gate_id"]);
    assert_eq!(api.post("complete", failure, S::OK).await, settled);
    let card = expect(get(&next_card_path).await, S::OK).await;
    assert_eq!(card["blocking_gate"]["id"], json!(gate));
    assert_eq!(card["task_status"]["status"], "failed");

    let (card, id) = reserved(&f, worker.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        id,
        offer.attempt.attempt_generation,
        epoch,
    );
    let running = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    api.post("report", api.fence(&running), S::NO_CONTENT).await;
    let card_path = format!("{browser_root}/cards/{}", card.id);
    let before = expect(get(&card_path).await, S::OK).await;
    assert_eq!(before["task_status"]["status"], "running");
    expect(call(&f.app,Method::POST,&format!("{card_path}/moves"),json!({"expected_revision":before["revision"],"from":location(f.location(card.board_id,Category::Active).await),"to":location(f.location(card.board_id,Category::Review).await),"position":0}),Some(&owner)).await,S::OK).await;
    let after = expect(get(&card_path).await, S::OK).await;
    assert_eq!(after["task_status"]["status"], "superseded");
    assert_eq!(after["task_status"]["delivery_id"], json!(id));

    let (card, id) = reserved(&f, worker.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        id,
        offer.attempt.attempt_generation,
        epoch,
    );
    let running = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    api.post("report", api.fence(&running), S::NO_CONTENT).await;
    let card_path = format!("{browser_root}/cards/{}", card.id);
    let before = expect(get(&card_path).await, S::OK).await;
    assert_eq!(before["task_status"]["status"], "running");
    expect(
        json_request(
            &f.app,
            Credential::Bearer(&worker.credential),
            Method::POST,
            &format!("{}/cards/{}/moves", root(&f, MACHINE), card.id),
            json!({
                "expected_revision": before["revision"],
                "run_fence": running["run_fence"],
                "from": location(f.location(card.board_id, Category::Active).await),
                "to": location(f.location(card.board_id, Category::Review).await),
                "position": 0,
            }),
            None,
        )
        .await,
        S::OK,
    )
    .await;
    let after = expect(get(&card_path).await, S::OK).await;
    assert_eq!(after["task_status"]["status"], "succeeded");
    assert_eq!(after["task_status"]["delivery_id"], json!(id));
    let mut late = api.fence(&running);
    late["terminal_operation_id"] = json!(Uuid::new_v4());
    late["outcome"] = json!("succeeded");
    assert_eq!(
        api.post("complete", late, S::CONFLICT).await["code"],
        "stale_delivery"
    );
    assert_eq!(
        expect(get(&card_path).await, S::OK).await["task_status"]["status"],
        "succeeded"
    );
}

async fn chat_upload(app: &Router, owner: &Browser, messages: &str, operation: &str) -> Uuid {
    use owlspace_types::files::{SpaceFileUploadIntent, SpaceFileUploadTarget};
    use sha2::{Digest as _, Sha256};
    let bytes = b"private file payload";
    let browser = Credential::Browser(owner);
    let response = expect(json_request(app,browser,Method::POST,&format!("{messages}/upload-intents"),json!({
        "target":"append","expected_thread_epoch":1,"operation_id":operation,"content_type":"text/plain",
        "declared_size_bytes":bytes.len(),"sha256":hex::encode(Sha256::digest(bytes)),
    }),Some(operation)).await,S::CREATED).await;
    let intent: SpaceFileUploadIntent = serde_json::from_value(response).unwrap();
    let SpaceFileUploadTarget::Local { url } = intent.upload else {
        panic!("local upload fixture");
    };
    expect(
        crate::channels::http::raw_request(
            app,
            browser,
            Method::PUT,
            &url,
            axum::body::Body::from(bytes.as_slice()),
            Some("application/octet-stream"),
            None,
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    intent.intent_id
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_and_dm_claims_recover_fixed_paginated_input_with_live_visibility() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let (f, _) = crate::kanban::server_fixture(
        url.clone(),
        pool,
        Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
    )
    .await;
    let owner = owner(&f).await;
    let browser = Credential::Browser(&owner);
    let browser_root = root(&f, BROWSER);
    let fake = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &fake, false).await;
    let built = core(url, std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    let board = f.board("Delivery input links").await;
    let card = f
        .create(human(f.owner), board, "Hydrated linked Card")
        .await;
    let channel = channel(&f, Kind::Private, "Private input Channel").await.id;
    let dm = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{browser_root}/agent-dms/{}", target.agent_id),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    for (anchor, is_dm) in [(channel, false), (uid(&dm["id"]), true)] {
        let path = format!("{browser_root}/channels/{anchor}");
        let member = format!("{path}/members/agent/{}", target.agent_id);
        if !is_dm {
            expect(
                call(
                    &f.app,
                    Method::PUT,
                    &member,
                    json!({"role":"member"}),
                    Some(&owner),
                )
                .await,
                S::NO_CONTENT,
            )
            .await;
        }
        let messages = format!("{path}/messages");
        let post = |body, key| json_request(&f.app, browser, Method::POST, &messages, body, key);
        let seed = expect(
            post(
                json!({"expected_thread_epoch":1,"body":"already seen"}),
                None,
            )
            .await,
            S::CREATED,
        )
        .await;
        let from = seed["message"]["seq"].as_i64().unwrap();
        sqlx::query("INSERT INTO channel_read_cursors(organization_id,workspace_id,channel_id,agent_id,thread_epoch,position_seq) VALUES($1,$2,$3,$4,1,$5)")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(anchor).bind(target.agent_id).bind(from).execute(&f.pool).await.unwrap();
        let operation = format!("attention-file-{anchor}");
        let upload = chat_upload(&f.app, &owner, &messages, &operation).await;
        let with_metadata = || json!({"expected_thread_epoch":1,"body":"Input with link and attachment","card_ids":[card.id],"upload_intent_ids":[upload],"filenames":{upload.to_string():"trigger.txt"}});
        let mut page_ids = Vec::new();
        for i in 0..25 {
            let posted = if i == 0 && is_dm {
                post(with_metadata(), Some(&operation)).await
            } else {
                post(
                    json!({"expected_thread_epoch":1,"body":format!("Entry {i}")}),
                    None,
                )
                .await
            };
            page_ids.push(expect(posted, S::CREATED).await);
        }
        let trigger = if is_dm {
            post(
                json!({"expected_thread_epoch":1,"body":"Newest DM input"}),
                None,
            )
            .await
        } else {
            let mut payload = with_metadata();
            payload["mentioned_agent_ids"] = json!([target.agent_id]);
            post(payload, Some(&operation)).await
        };
        let trigger = expect(trigger, S::CREATED).await;
        let to = trigger["message"]["seq"].as_i64().unwrap();
        let id: Uuid = sqlx::query_scalar("SELECT id FROM deliveries WHERE channel_id=$1 AND latest_input_id=$2 AND state='pending'")
            .bind(anchor).bind(uid(&trigger["id"])).fetch_one(&f.pool).await.unwrap();
        jobs.run_due_jobs(None).await.unwrap();
        let offer = from_offer(&f, id).await;
        let api = DeliveryHttp::new(
            &f,
            &built.router,
            &target.credential,
            id,
            offer.attempt.attempt_generation,
            epoch,
        );
        let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
        assert_eq!(claim["status"], "held");
        assert!(claim.get("run_fence").is_none());
        personal_file_claim(&f, &target.credential, id, is_dm).await;
        let input = &claim["input"];
        assert_eq!(input["kind"], "channel");
        assert_eq!(input["from_seq"], from);
        assert_eq!(input["to_seq"], to);
        let pos: i64 = sqlx::query_scalar("SELECT position_seq FROM channel_read_cursors WHERE channel_id=$1 AND agent_id=$2 AND thread_epoch=1")
            .bind(anchor).bind(target.agent_id).fetch_one(&f.pool).await.unwrap();
        assert_eq!(pos, to);
        if is_dm {
            assert!(input["trigger_ref"].is_null());
        } else {
            assert_eq!(
                input["trigger_ref"],
                json!({"id":trigger["id"], "seq":to, "revision":trigger["revision"]})
            );
            assert!(
                input["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|row| row["id"] != trigger["id"])
            );
        }
        let cursor = input["omitted_after_seq"].as_i64().unwrap();
        let next = api.input(&claim, Some(cursor), S::OK).await;
        assert!(next["trigger_ref"].is_null());
        let entry = if is_dm {
            &input["messages"][0]
        } else {
            &next["messages"][1]
        };
        assert_eq!(entry["linked_cards"][0]["card_id"], json!(card.id));
        assert_eq!(entry["linked_cards"][0]["title"], "Hydrated linked Card");
        let file = &entry["attachments"][0];
        assert_eq!(file["filename"], "trigger.txt");
        assert_eq!(file["size_bytes"], 20);
        assert_eq!(file["content_type"], "text/plain");
        assert_eq!(
            file.as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>(),
            ["id", "filename", "size_bytes", "content_type", "created_at"]
                .into_iter()
                .collect()
        );
        assert_eq!(api.input(&claim, None, S::OK).await, *input);
        assert_eq!(cursor, page_ids[23]["message"]["seq"].as_i64().unwrap());
        let after = expect(
            post(
                json!({"expected_thread_epoch":1,"body":"outside the lease"}),
                None,
            )
            .await,
            S::CREATED,
        )
        .await;
        assert!(after["message"]["seq"].as_i64().unwrap() > to);
        let next = api.input(&claim, Some(cursor), S::OK).await;
        let returned: Vec<_> = next["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(
            returned,
            [page_ids[24]["id"].clone(), trigger["id"].clone()]
        );
        assert!(next.get("omitted_after_seq").is_none());
        assert_eq!(
            api.input(&claim, Some(to + 1), S::BAD_REQUEST).await["code"],
            "invalid_cursor"
        );

        // A still-live, oversized first row stays addressable without duplicating its body.
        let message_id = uid(&page_ids[0]["id"]);
        sqlx::query("UPDATE channel_messages SET body=repeat('x',200000) WHERE id=$1")
            .bind(message_id)
            .execute(&f.pool)
            .await
            .unwrap();
        let bounded = api.input(&claim, None, S::OK).await;
        assert!(serde_json::to_vec(&bounded["messages"]).unwrap().len() <= 192 * 1024);
        assert_eq!(
            bounded["messages"][0],
            json!({"id":message_id,"seq":from + 1,"revision":1})
        );
        assert_eq!(bounded["omitted_after_seq"], cursor);

        let delete = format!(
            "{messages}/{}?expected_revision={}",
            uid(&page_ids[0]["id"]),
            page_ids[0]["revision"]
        );
        expect(
            call(&f.app, Method::DELETE, &delete, Value::Null, Some(&owner)).await,
            S::NO_CONTENT,
        )
        .await;
        let reread = api.input(&claim, None, S::OK).await;
        assert_ne!(reread["messages"][0]["id"], page_ids[0]["id"]);
        assert_eq!(reread["to_seq"], to);
        if is_dm {
            expect(
                call(
                    &f.app,
                    Method::POST,
                    &format!("{path}/reset-thread"),
                    json!({"expected_thread_epoch":1}),
                    Some(&owner),
                )
                .await,
                S::OK,
            )
            .await;
        } else {
            let mut complete = api.fence(&claim);
            complete["terminal_operation_id"] = json!(Uuid::new_v4());
            complete["outcome"] = json!("succeeded");
            let receipt = api.post("complete", complete.clone(), S::OK).await;
            assert_eq!(api.post("complete", complete.clone(), S::OK).await, receipt);
            expect(
                call(&f.app, Method::DELETE, &member, Value::Null, Some(&owner)).await,
                S::NO_CONTENT,
            )
            .await;
            assert_eq!(
                api.post(
                    "reconcile",
                    json!({"attempt_generation":api.attempt}),
                    S::NOT_FOUND
                )
                .await["code"],
                "not_found"
            );
            assert_eq!(
                api.post("complete", complete, S::NOT_FOUND).await["code"],
                "not_found"
            );
        }
        if is_dm {
            personal_file_claim(&f, &target.credential, id, false).await;
            assert_eq!(
                api.input(&claim, Some(cursor), S::CONFLICT).await["code"],
                "stale_delivery"
            );
        } else {
            assert_eq!(
                api.input(&claim, Some(cursor), S::NOT_FOUND).await["code"],
                "not_found"
            );
        }
    }

    let mention = comment(
        &f,
        human(f.owner),
        CommentTarget::Create {
            card: rev(card.id, card.revision),
        },
        "@target original text",
        Some(target.agent_id),
    )
    .await
    .id;
    let mention_delivery: Uuid = sqlx::query_scalar("SELECT id FROM deliveries WHERE source_id=$1")
        .bind(mention)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, mention_delivery).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        mention_delivery,
        offer.attempt.attempt_generation,
        epoch,
    );
    let edit = |body, revision| {
        comment(
            &f,
            human(f.owner),
            CommentTarget::Edit {
                card_id: card.id,
                comment: rev(mention, revision),
            },
            body,
            Some(target.agent_id),
        )
    };
    edit("@target edited before claim", 1).await;
    let claimed = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    assert_eq!(claimed["input"]["source"]["revision"], 1);
    assert_eq!(
        claimed["input"]["triggering_comment"],
        json!({"id":mention,"revision":2,"body_preview":"@target edited before claim"})
    );
    edit("@target edited after claim", 2).await;
    let recovered = api.input(&claimed, None, S::OK).await;
    assert_eq!(recovered["source"], claimed["input"]["source"]);
    assert_eq!(
        recovered["triggering_comment"],
        json!({"id":mention,"revision":3,"body_preview":"@target edited after claim"})
    );

    let comment = expect(
        json_request(
            &f.app,
            browser,
            Method::POST,
            &format!("{browser_root}/cards/{}/comments", card.id),
            json!({"expected_revision":card.revision,"body":"@target check","mentioned_agent_ids":[target.agent_id]}),
            Some("comment-mention-deleted"),
        )
        .await,
        S::CREATED,
    )
    .await;
    let delivery_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM deliveries WHERE card_id=$1 AND target_agent_id=$2 ORDER BY reserved_at DESC LIMIT 1",
    )
    .bind(card.id)
    .bind(target.agent_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, delivery_id).await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!(
                "{browser_root}/cards/{}/comments/{}?expected_revision={}",
                card.id,
                uid(&comment["id"]),
                comment["revision"]
            ),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        delivery_id,
        offer.attempt.attempt_generation,
        epoch,
    );
    assert_eq!(
        api.post(
            "reconcile",
            json!({"attempt_generation": api.attempt}),
            S::OK,
        )
        .await,
        json!({"status": "terminal_or_superseded"})
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one authority fence and error precedence scenario"
)]
async fn suspended_organization_masks_unauthorized_delivery_writes_and_allows_reads() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let other = agent(&f, DeliveryPurpose::Work).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, |builder| {
        builder.with_quota_policy(crate::files::TestLimits(
            owlspace_server::files::FileLimits::default(),
        ))
    })
    .await;
    let jobs = built.jobs.unwrap();
    let (_, settled) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (held_card, held) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (pending_card, pending) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let mut offers = Vec::new();
    for id in [settled, held, pending] {
        let offer = from_offer(&f, id).await;
        offers.push(DeliveryHttp::new(
            &f,
            &built.router,
            &target.credential,
            id,
            offer.attempt.attempt_generation,
            epoch,
        ));
    }
    let [settled, held, pending] = offers.try_into().ok().unwrap();
    let first_claim = settled.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let running = held.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let operation = Uuid::new_v4();
    let mut first_complete = settled.fence(&first_claim);
    first_complete["terminal_operation_id"] = json!(operation);
    first_complete["outcome"] = json!("succeeded");
    let receipt = settled
        .post("complete", first_complete.clone(), S::OK)
        .await;
    let mut complete = held.fence(&running);
    complete["terminal_operation_id"] = json!(operation);
    complete["outcome"] = json!("failed");
    assert_eq!(
        held.post("complete", complete.clone(), S::CONFLICT).await["code"],
        "terminal_operation_conflict"
    );

    let mut pause = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .execute(&mut *pause)
        .await
        .unwrap();
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&mut *pause)
        .await
        .unwrap();
    let (claim, ()) = tokio::join!(
        pending.claim(FIXTURE_BINDING_VERSION, S::FORBIDDEN),
        async {
            crate::feeds::wait_for_lock(&f.pool, "SELECT id FROM organizations WHERE id = $1")
                .await;
            pause.commit().await.unwrap();
        }
    );
    assert_eq!(claim["code"], "organization_suspended");
    complete["terminal_operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        held.post("complete", complete.clone(), S::FORBIDDEN).await["code"],
        "organization_suspended"
    );
    assert_eq!(
        held.post("renew", held.fence(&running), S::FORBIDDEN).await["code"],
        "organization_suspended"
    );
    assert_eq!(
        settled.post("complete", first_complete, S::OK).await,
        receipt
    );
    assert_eq!(pending.reconcile(S::OK).await["status"], "claimable");
    assert_eq!(held.reconcile(S::OK).await["status"], "held_by_caller");
    assert_eq!(
        held.input(&running, None, S::OK).await["card_id"],
        json!(held_card.id)
    );
    assert_eq!(f.state(pending_card.id).await.0, Category::Ready);
    assert_eq!(f.state(held_card.id).await.0, Category::Active);

    let wrong = DeliveryHttp {
        token: &other.credential,
        ..pending
    };
    assert_eq!(
        wrong.claim(FIXTURE_BINDING_VERSION, S::NOT_FOUND).await["code"],
        "not_found"
    );
    sqlx::query("UPDATE agent_credentials SET revoked_at=clock_timestamp() WHERE agent_id=$1")
        .bind(target.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        held.post("complete", complete, S::NOT_FOUND).await["code"],
        "not_found"
    );
}

#[tokio::test]
async fn claim_waits_for_and_rechecks_the_human_authorizing_another_owners_agent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let (member, principal) = f.person("member", Some("member")).await;
    sqlx::query("INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
        SELECT organization_id,workspace_id,id,$3 FROM groups WHERE (organization_id,workspace_id)=($1,$2) AND name='default'")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(principal).execute(&f.pool).await.unwrap();
    let board = f.board("Account fence").await;
    let card = f
        .create(human(f.owner), board, "Another owner's Agent")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let gateway = Gateway::start().await;
    let worker = agent(&f, DeliveryPurpose::Work).await;
    let (_, epoch) = open_carrier(&f, worker.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let id = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(member),
            rev(card.id, card.revision),
            worker.agent_id,
            "member-authorized",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    let recorded: Option<Uuid> =
        sqlx::query_scalar("SELECT authorizer_principal_id FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(recorded, principal);
    built.jobs.unwrap().run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &worker.credential,
        id,
        offer.attempt.attempt_generation,
        epoch,
    );
    let mut tx = f.pool.begin().await.unwrap();
    let blocker: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(member)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))")
                    .bind(blocker).fetch_one(&f.pool).await.unwrap();
                if waiting { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        sqlx::query("UPDATE accounts SET status='disabled' WHERE id=$1")
            .bind(member)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    };
    let (denied, ()) = tokio::join!(api.claim(FIXTURE_BINDING_VERSION, S::NOT_FOUND), revoke);
    assert_eq!(denied["code"], "not_found");
    assert_eq!(f.state(card.id).await.0, Category::Ready);
}

#[tokio::test]
async fn dispatch_routes_accept_large_card_comments_at_the_http_boundary() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let board = f.board("Large comments").await;
    let card = f.create(human(f.owner), board, "Comment body budget").await;
    let body = "\u{1}".repeat(256 * 1024);
    let response = json_request(
        &f.app,
        Credential::Browser(&owner),
        Method::POST,
        &format!("{}/cards/{}/comments", root(&f, BROWSER), card.id),
        json!({"expected_revision":card.revision,"body":body}),
        Some("large-comment"),
    )
    .await;
    let created = expect(response, S::CREATED).await;
    let stored: i32 =
        sqlx::query_scalar("SELECT octet_length(body) FROM card_comments WHERE id=$1")
            .bind(uid(&created["id"]))
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(stored, 256 * 1024);
}

#[tokio::test]
async fn channel_input_defers_large_messages_and_keeps_the_trigger_once() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let gateway = Gateway::start().await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let channel = channel(&f, Kind::Public, "Byte-budgeted input").await;
    let channels = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let first = send(
        &f,
        &channels,
        caller,
        &channel,
        &"x".repeat(110 * 1024),
        Some(target.agent_id),
    )
    .await;
    let next = send(
        &f,
        &channels,
        caller,
        &channel,
        &"y".repeat(110 * 1024),
        None,
    )
    .await;
    let first = first.message.unwrap();
    let next = next.message.unwrap();
    let id: Uuid = sqlx::query_scalar(
        "SELECT id FROM deliveries WHERE channel_id=$1 AND source_id=$2 AND state='pending'",
    )
    .bind(channel.id)
    .bind(first.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    built.jobs.unwrap().run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, id).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        id,
        offer.attempt.attempt_generation,
        offer.carrier_epoch,
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    assert_input_reads_under_workspace_lock(&f, &api, &claim).await;
    let input = &claim["input"];
    assert_eq!(input["messages"].as_array().unwrap().len(), 1);
    assert_eq!(input["messages"][0]["id"], json!(first.id));
    assert_eq!(
        input["trigger_ref"],
        json!({"id":first.id,"seq":first.seq,"revision":first.revision})
    );
    assert_eq!(input["messages"][0]["body"], first.body);
    assert_eq!(input["omitted_after_seq"], first.seq);
    let tail = api.input(&claim, Some(first.seq), S::OK).await;
    assert_eq!(tail["messages"][0]["id"], json!(next.id));
    assert!(tail.get("omitted_after_seq").is_none());
}

struct FixtureDeliveryInstructions;

impl owlspace_server::DeliveryInstructionsProvider for FixtureDeliveryInstructions {
    fn instructions<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        scope: owlspace_server::authority::WorkspaceScope,
        id: Uuid,
        agent: Uuid,
        purpose: DeliveryPurpose,
    ) -> owlspace_server::authority::AuthorityFuture<'a, Option<String>> {
        Box::pin(async move {
            assert_eq!(purpose, DeliveryPurpose::Work);
            let target: Uuid = sqlx::query_scalar("SELECT target_agent_id FROM deliveries WHERE (organization_id, workspace_id, id)=($1,$2,$3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(db).await?;
            assert_eq!(target, agent);
            Ok(Some(format!(
                "<provider>{id}&{}hidden-tail",
                "界".repeat(8_000)
            )))
        })
    }
}

async fn assert_delivery_instruction_reads(
    app: &Router,
    pat: &str,
    token: &str,
    workspace: Uuid,
    id: Uuid,
    input: &Value,
) {
    let xml = input["context"]["instructions"].as_str().unwrap();
    let layer = xml
        .split_once("<instruction scope=\"delivery\">")
        .unwrap()
        .1
        .split_once("</instruction>")
        .unwrap()
        .0;
    assert!(layer.starts_with(&format!("\n&lt;provider&gt;{id}&amp;")));
    assert!(!layer.contains("hidden-tail"));
    let block_bytes = layer.len() + "<instruction scope=\"delivery\"></instruction>\n".len();
    assert!(
        (16 * 1024 - 2..=16 * 1024).contains(&block_bytes),
        "{block_bytes}"
    );
    let read = |token, delivery| {
        crate::connectors::rpc_request(
            app,
            token,
            json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call","params":crate::common::mcp::call_params(
                    ("call_read_tool", "context.get_instructions"), json!({"workspace_id":workspace,"delivery_id":delivery}))
            }),
        )
    };
    let (_, output) = read(token, Some(id)).await;
    assert_eq!(
        output["result"]["structuredContent"]["instructions"], xml,
        "{output}"
    );
    for principal in [pat, token] {
        let (_, output) = read(principal, None).await;
        let proactive = output["result"]["structuredContent"]["instructions"]
            .as_str()
            .expect("proactive instructions");
        assert!(!proactive.contains("&lt;provider&gt;"));
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the upload generation fence and download on one live delivery"
)]
async fn owner_schedule_claim_reads_writes_and_fences_older_personal_uploads() {
    use owlspace_types::files::{SpaceFileUploadIntent, SpaceFileUploadTarget};
    use sha2::{Digest as _, Sha256};
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let (f, _) = crate::kanban::server_fixture(
        url.clone(),
        pool,
        Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
    )
    .await;
    let target = agent(&f, DeliveryPurpose::Automation).await;
    let gateway = Gateway::start().await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, false).await;
    let delivery = claim_owner_schedule(&f, url, &target, epoch).await;
    let machine = root(&f, MACHINE);
    let query = format!("?scope=personal&delivery_id={delivery}");
    let intents = format!("{machine}/space-files/upload-intents");
    let bearer = Credential::Bearer(&target.credential);
    let bytes = b"schedule payload";
    let create = async |name: &str| {
        let response = expect(json_request(&f.app, bearer, Method::POST, &format!("{intents}{query}"),
            json!({"path":name,"expected_revision":0,"operation_id":name,"declared_size_bytes":bytes.len(),
                "sha256":hex::encode(Sha256::digest(bytes)),"content_type":"text/plain"}), None).await, S::CREATED).await;
        serde_json::from_value::<SpaceFileUploadIntent>(response).unwrap()
    };
    let put = async |i: &SpaceFileUploadIntent| {
        let SpaceFileUploadTarget::Local { url } = &i.upload else {
            panic!("local upload fixture");
        };
        crate::channels::http::raw_request(
            &f.app,
            bearer,
            Method::PUT,
            url,
            axum::body::Body::from(bytes.as_slice()),
            None,
            None,
        )
        .await
    };
    let publish = async |id: Uuid| {
        json_request(
            &f.app,
            bearer,
            Method::POST,
            &format!("{intents}/{id}/publish{query}"),
            Value::Null,
            None,
        )
        .await
    };
    let old_uploaded = create("old-uploaded.txt").await;
    let old_unstaged = create("old-unstaged.txt").await;
    expect(put(&old_uploaded).await, S::NO_CONTENT).await;
    // Recreate a different live claim for the same delivery without changing any other authority.
    sqlx::query("UPDATE deliveries SET claim_generation=gen_random_uuid() WHERE id=$1")
        .bind(delivery)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        expect(put(&old_unstaged).await, S::CONFLICT).await["code"],
        "intent_unavailable"
    );
    assert_eq!(
        expect(publish(old_uploaded.intent_id).await, S::CONFLICT).await["code"],
        "intent_unavailable"
    );
    let live = create("live.txt").await;
    expect(put(&live).await, S::NO_CONTENT).await;
    let version = expect(publish(live.intent_id).await, S::OK).await;
    let path_id = uid(&version["path_id"]);
    let version_id = uid(&version["version_id"]);
    let download = expect(
        json_request(
            &f.app,
            bearer,
            Method::POST,
            &format!("{machine}/space-files/{path_id}/versions/{version_id}/download{query}"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    let response = json_request(
        &f.app,
        Credential::None,
        Method::GET,
        download["url"].as_str().unwrap(),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    assert_eq!(
        to_bytes(response.into_body(), bytes.len()).await.unwrap(),
        &bytes[..]
    );
}

async fn claim_owner_schedule(
    f: &Fixture,
    url: String,
    target: &AgentCredentialIssued,
    epoch: i64,
) -> Uuid {
    use owlspace_server::automation::{
        Caller as AutomationCaller,
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
    };
    Schedules::new(&f.auth)
        .create(
            f.scope,
            AutomationCaller::Human(account(f)),
            &ScheduleFields {
                name: "Personal files".into(),
                timing: Timing::Once {
                    once_at: time::OffsetDateTime::now_utc() - time::Duration::seconds(1),
                },
                timezone: "UTC".into(),
                prompt: "Use personal files".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![target.agent_id],
                failure_limit: 5,
            },
            "personal-files-schedule",
        )
        .await
        .unwrap();
    let built = core(url, std::convert::identity).await;
    built.jobs.unwrap().run_due_jobs(None).await.unwrap();
    let delivery: Uuid = sqlx::query_scalar(
        "SELECT id FROM deliveries WHERE schedule_run_id IS NOT NULL AND target_agent_id=$1",
    )
    .bind(target.agent_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    let offer = from_offer(f, delivery).await;
    let api = DeliveryHttp::new(
        f,
        &built.router,
        &target.credential,
        delivery,
        offer.attempt.attempt_generation,
        epoch,
    );
    assert_eq!(
        api.claim(FIXTURE_BINDING_VERSION, S::OK).await["status"],
        "held"
    );
    delivery
}

async fn personal_file_claim(f: &Fixture, credential: &str, delivery: Uuid, allowed: bool) {
    let machine = root(f, MACHINE);
    let path =
        format!("{machine}/space-files/upload-intents?scope=personal&delivery_id={delivery}");
    let response = json_request(&f.app, Credential::Bearer(credential), Method::POST, &path,
        json!({"path":"claim.txt","expected_revision":0,"operation_id":"claim-test","declared_size_bytes":0,
          "sha256":"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855","content_type":"text/plain"}),
        None).await;
    if allowed {
        let intent = uid(&expect(response, S::CREATED).await["intent_id"]);
        let attributed: bool = sqlx::query_scalar(
            "SELECT owner_account_id=$2 AND workspace_id IS NULL
            AND auth_workspace_id=$3 AND actor_principal_id IS NOT NULL AND auth_delivery_id=$4
            FROM upload_intents WHERE intent_id=$1",
        )
        .bind(intent)
        .bind(f.owner)
        .bind(f.scope.workspace_id)
        .bind(delivery)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert!(attributed);
    } else {
        assert!(
            matches!(response.status(), S::NOT_FOUND | S::FORBIDDEN),
            "{}",
            response.status()
        );
    }
}
