use axum::http::{Method, StatusCode as S};
use owlspace_types::{fleet::DeliveryPurpose, kanban::SavedViewDefinition};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    Category, Fixture, fixture,
    http::{Credential, MACHINE, add_board, add_card, json_request, send, snapshot, uid},
};
use crate::common::{
    self,
    auth::{BROWSER, expect},
};

fn definition(filters: Value, display: Value) -> Value {
    Value::Object(
        [("filters".into(), filters), ("display".into(), display)]
            .into_iter()
            .collect(),
    )
}

fn view(visibility: &str, board: Option<Uuid>, definition: Value) -> Value {
    let mut body = json!({"name":"View","visibility":visibility,"board_id":board});
    body["definition"] = definition;
    body
}

fn card_ids(body: &Value) -> Vec<Uuid> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|row| uid(&row["id"]))
        .collect()
}

async fn get(f: &Fixture, caller: Credential<'_>, path: &str) -> Value {
    send(&f.app, caller, Method::GET, path, Value::Null, S::OK).await
}

async fn create_view(f: &Fixture, caller: Credential<'_>, root: &str, body: Value) -> Value {
    send(
        &f.app,
        caller,
        Method::POST,
        &format!("{root}/saved-views"),
        body,
        S::CREATED,
    )
    .await
}

async fn create_organized_card(
    f: &Fixture,
    caller: Credential<'_>,
    root: &str,
    board: Uuid,
    mut body: Value,
) -> Value {
    let location = f.location(board, Category::Backlog).await;
    body["column_id"] = json!(location.column.id);
    body["expected_board_revision"] = json!(location.board.expected);
    body["expected_column_revision"] = json!(location.column.expected);
    body["position"] = json!(10);
    send(
        &f.app,
        caller,
        Method::POST,
        &format!("{root}/boards/{board}/cards"),
        body,
        S::CREATED,
    )
    .await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn saved_view_defaults_null_anchor_concurrency_cas_and_delete_cascade() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let b = f.root(BROWSER);
    let defaults = format!("{b}/saved-view-defaults");
    let personal = format!("{defaults}/personal");
    let workspace = format!("{defaults}/workspace");
    let empty = definition(json!({}), json!({}));
    let first = create_view(&f, owner, &b, view("shared", None, empty.clone())).await;
    let second = create_view(&f, owner, &b, view("shared", None, empty)).await;
    let init = get(&f, owner, &defaults).await;
    assert_eq!(init["source"], "builtin");
    assert_eq!(init["definition"]["filters"]["completed_within_days"], 14);
    assert_eq!(
        init["definition"]["display"]["sub_cards_mode"],
        "collapse_under_parent"
    );
    let (a, b_reply) = tokio::join!(
        json_request(
            &f.app,
            owner,
            Method::PUT,
            &workspace,
            json!({"view_id":first["id"],"expected_view_id":null}),
            None
        ),
        json_request(
            &f.app,
            owner,
            Method::PUT,
            &workspace,
            json!({"view_id":second["id"],"expected_view_id":null}),
            None
        ),
    );
    let (winner, loser, current_id) = if a.status() == S::NO_CONTENT {
        (a, b_reply, &first["id"])
    } else {
        (b_reply, a, &second["id"])
    };
    expect(winner, S::NO_CONTENT).await;
    assert_eq!(
        expect(loser, S::CONFLICT).await["current_view_id"],
        *current_id
    );
    tokio::join!(
        send(
            &f.app,
            owner,
            Method::PUT,
            &personal,
            json!({"view_id":first["id"]}),
            S::NO_CONTENT
        ),
        send(
            &f.app,
            owner,
            Method::PUT,
            &personal,
            json!({"view_id":second["id"]}),
            S::NO_CONTENT
        ),
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM saved_view_defaults WHERE board_id IS NULL")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(count, 2);
    send(
        &f.app,
        owner,
        Method::PUT,
        &workspace,
        json!({"view_id":second["id"],"expected_view_id":current_id}),
        S::NO_CONTENT,
    )
    .await;
    send(
        &f.app,
        owner,
        Method::PUT,
        &personal,
        json!({"view_id":first["id"]}),
        S::NO_CONTENT,
    )
    .await;
    let chosen = get(&f, owner, &defaults).await;
    assert_eq!(chosen["source"], "personal");
    assert_eq!(chosen["view_id"], first["id"]);
    let stale = send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{personal}?expected_view_id={}", uid(&second["id"])),
        Value::Null,
        S::CONFLICT,
    )
    .await;
    assert_eq!(stale["current_view_id"], first["id"]);
    send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{b}/saved-views/{}?expected_revision=1", uid(&first["id"])),
        Value::Null,
        S::OK,
    )
    .await;
    let chosen = get(&f, owner, &defaults).await;
    assert_eq!(chosen["source"], "workspace");
    assert_eq!(chosen["view_id"], second["id"]);
    send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{workspace}?expected_view_id={}", uid(&second["id"])),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(get(&f, owner, &defaults).await["source"], "builtin");
}

#[tokio::test]
async fn suspended_organizations_allow_saved_view_deletions_but_not_other_writes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let b = f.root(BROWSER);
    let views = format!("{b}/saved-views");
    let default = format!("{b}/saved-view-defaults/workspace");
    let fields = definition(json!({}), json!({}));
    let body = view("shared", None, fields.clone());
    let id = uid(&create_view(&f, owner, &b, body.clone()).await["id"]);
    let path = format!("{views}/{id}");
    let set_default = json!({"view_id":id});
    send(
        &f.app,
        owner,
        Method::PUT,
        &default,
        set_default.clone(),
        S::NO_CONTENT,
    )
    .await;
    f.suspend().await;

    for (method, path, body) in [
        (Method::POST, &views, body),
        (
            Method::PATCH,
            &path,
            json!({"name":"Rename", "expected_revision":1, "definition":fields}),
        ),
        (Method::PUT, &default, set_default),
    ] {
        let error = send(&f.app, owner, method, path, body, S::FORBIDDEN).await;
        assert_eq!(error["code"], "organization_suspended");
    }
    for (path, status) in [
        (
            format!("{default}?expected_view_id={}", Uuid::nil()),
            S::CONFLICT,
        ),
        (format!("{default}?expected_view_id={id}"), S::NO_CONTENT),
        (format!("{path}?expected_revision=2"), S::CONFLICT),
        (format!("{path}?expected_revision=1"), S::OK),
    ] {
        send(&f.app, owner, Method::DELETE, &path, Value::Null, status).await;
    }
    assert_eq!(
        get(&f, owner, &format!("{b}/saved-view-defaults")).await["source"],
        "builtin"
    );
    assert_eq!(get(&f, owner, &views).await, json!([]));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn viewer_private_defaults_and_me_use_the_live_actor_not_the_owner() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let (viewer, account, principal) = f.viewer().await;
    let viewer_auth = Credential::Browser(&viewer);
    let worker = f.agent(DeliveryPurpose::Work).await;
    let agent = Credential::Bearer(&worker.credential);
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let board = uid(&add_board(&f, owner, &b, "Assignments").await["id"]);
    let personal_definition = definition(
        json!({"assignee_mode":"me"}),
        json!({"sort_by":"card_number"}),
    );
    let own = create_view(
        &f,
        viewer_auth,
        &b,
        view("personal", None, personal_definition.clone()),
    )
    .await;
    let own_id = uid(&own["id"]);
    let private_path = format!("{b}/saved-views/{own_id}");
    assert_eq!(own["owner_account_id"], json!(account));
    assert_eq!(own["created_by_account_id"], json!(account));
    let updated = send(
        &f.app,
        viewer_auth,
        Method::PATCH,
        &private_path,
        json!({"name":"Mine", "expected_revision":1, "definition":personal_definition}),
        S::OK,
    )
    .await;
    assert_eq!(updated["revision"], 2);
    send(
        &f.app,
        viewer_auth,
        Method::PUT,
        &format!("{b}/saved-view-defaults/personal"),
        json!({"view_id":own_id}),
        S::NO_CONTENT,
    )
    .await;
    let shared = create_view(
        &f,
        owner,
        &b,
        view("shared", None, personal_definition.clone()),
    )
    .await;
    let shared_id = uid(&shared["id"]);
    send(
        &f.app,
        viewer_auth,
        Method::POST,
        &format!("{b}/saved-views"),
        view("shared", None, personal_definition.clone()),
        S::FORBIDDEN,
    )
    .await;
    send(
        &f.app,
        viewer_auth,
        Method::PUT,
        &format!("{b}/saved-view-defaults/workspace"),
        json!({"view_id":shared_id}),
        S::FORBIDDEN,
    )
    .await;
    send(
        &f.app,
        viewer_auth,
        Method::PATCH,
        &format!("{b}/saved-views/{shared_id}"),
        json!({"name":"Shared?", "expected_revision":1, "definition":personal_definition}),
        S::FORBIDDEN,
    )
    .await;
    let personal_for_owner = create_view(
        &f,
        owner,
        &b,
        view("personal", None, personal_definition.clone()),
    )
    .await;
    let owner_view_id = uid(&personal_for_owner["id"]);
    let owner_pat = f.write_pat(&browser).await;
    let owner_pat = Credential::Bearer(&owner_pat);
    assert_eq!(
        get(&f, owner_pat, &format!("{m}/saved-views/{owner_view_id}")).await["id"],
        json!(owner_view_id)
    );
    for path in [
        format!("{m}/saved-views/{owner_view_id}"),
        format!("{m}/cards?view_id={owner_view_id}"),
    ] {
        send(&f.app, agent, Method::GET, &path, Value::Null, S::NOT_FOUND).await;
    }
    assert_eq!(
        card_ids(&get(&f, agent, &format!("{m}/saved-views")).await),
        [shared_id]
    );
    send(
        &f.app,
        owner_pat,
        Method::PATCH,
        &format!("{m}/saved-views/{owner_view_id}"),
        json!({"name":"PAT", "expected_revision":1, "definition":personal_definition}),
        S::FORBIDDEN,
    )
    .await;
    let assigned_human = add_card(&f, owner, &b, board, "Viewer's work").await;
    let assigned_agent = add_card(&f, owner, &b, board, "Agent work").await;
    for (card, assignee) in [
        (&assigned_human, principal),
        (&assigned_agent, worker.agent_id),
    ] {
        send(&f.app, owner, Method::PUT, &format!("{b}/cards/{}/assignees",uid(&card["id"])), json!({"expected_revision":card["revision"],"principal_ids":[assignee],"execution":{"kind":"keep"}}), S::OK).await;
    }
    let view_path = format!("{m}/cards?view_id={shared_id}");
    let viewer_pat = f.pat(&viewer, "read").await;
    let pat = Credential::Bearer(&viewer_pat);
    let agent_reply = json_request(&f.app, agent, Method::GET, &view_path, Value::Null, None).await;
    assert!(
        !agent_reply
            .headers()
            .contains_key("x-owlspace-replay-cursor")
    );
    assert_eq!(
        card_ids(&expect(agent_reply, S::OK).await),
        [uid(&assigned_agent["id"])]
    );
    assert_eq!(
        card_ids(&get(&f, pat, &view_path).await),
        [uid(&assigned_human["id"])]
    );
    assert_eq!(
        card_ids(&get(&f, viewer_auth, &format!("{b}/cards?view_id=default")).await),
        [uid(&assigned_human["id"])]
    );
    // Remove the actual local membership (and its prior assignment) while keeping baseline read.
    for statement in [
        "DELETE FROM card_assignees WHERE principal_id=$1",
        "DELETE FROM principals WHERE id=$1",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .bind(principal)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM members WHERE workspace_id=$1 AND account_id=$2")
        .bind(f.scope.workspace_id)
        .bind(account)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE organization_members SET role='viewer' WHERE account_id=$1")
        .bind(account)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE workspaces SET default_access='read' WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(get(&f, pat, &view_path).await, json!([]));
    let no_local = create_view(
        &f,
        viewer_auth,
        &b,
        view("personal", None, personal_definition.clone()),
    )
    .await;
    let no_local_id = uid(&no_local["id"]);
    send(
        &f.app,
        viewer_auth,
        Method::PATCH,
        &format!("{b}/saved-views/{no_local_id}"),
        json!({"name":"Still mine", "expected_revision":1, "definition":personal_definition}),
        S::OK,
    )
    .await;
    send(
        &f.app,
        viewer_auth,
        Method::PUT,
        &format!("{b}/saved-view-defaults/personal"),
        json!({"view_id":no_local_id,"expected_view_id":own_id}),
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        get(&f, pat, &format!("{m}/saved-view-defaults")).await["view_id"],
        json!(no_local_id)
    );
    assert_eq!(
        get(&f, agent, &format!("{m}/saved-view-defaults")).await["source"],
        "builtin"
    );
}

#[tokio::test]
async fn browser_card_summaries_count_live_comments_and_keep_scope_and_surface_boundaries() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let (viewer, _, principal) = f.viewer().await;
    let viewer = Credential::Browser(&viewer);
    let root = f.root(BROWSER);
    let other = send(
        &f.app,
        owner,
        Method::POST,
        &format!(
            "{BROWSER}/organizations/{}/workspaces",
            f.scope.organization_id
        ),
        json!({"name":"Private cards","default_access":"none"}),
        S::CREATED,
    )
    .await;
    let mut private = f.clone();
    private.scope.workspace_id = uid(&other["workspace_id"]);
    let private_root = private.root(BROWSER);
    let board = uid(&add_board(&private, owner, &private_root, "Private board").await["id"]);
    let secret = uid(&add_card(&private, owner, &private_root, board, "Private card").await["id"]);
    send(
        &f.app,
        viewer,
        Method::GET,
        &format!("{private_root}/cards"),
        Value::Null,
        S::FORBIDDEN,
    )
    .await;

    let board = uid(&add_board(&f, owner, &root, "Visible board").await["id"]);
    let first = add_card(&f, owner, &root, board, "Has metadata").await;
    let first_id = uid(&first["id"]);
    let second_id = uid(&add_card(&f, owner, &root, board, "No metadata").await["id"]);
    send(&f.app, owner, Method::PUT, &format!("{root}/cards/{first_id}/assignees"),
        json!({"expected_revision":first["revision"],"principal_ids":[principal],"execution":{"kind":"clear"}}), S::OK).await;
    for (scope, id, count) in [(f.scope, first_id, 3_i32), (private.scope, secret, 5)] {
        sqlx::query("INSERT INTO card_comments (organization_id,workspace_id,card_id,id,author_account_id,body,deleted_at)
          SELECT $1,$2,$3,gen_random_uuid(),$4,'Comment',CASE WHEN i=1 THEN now() END FROM generate_series(1,$5) AS i")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(f.owner).bind(count).execute(&f.pool).await.unwrap();
    }
    sqlx::query("INSERT INTO blocking_gates (organization_id,workspace_id,card_id,id,opener_account_id,reason,resolver_account_id,resolved_at)
      VALUES ($1,$2,$3,gen_random_uuid(),$5,'Open',NULL,NULL),($1,$2,$4,gen_random_uuid(),$5,'Resolved',$5,now())")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(first_id).bind(second_id).bind(f.owner).execute(&f.pool).await.unwrap();
    let rows = get(&f, viewer, &format!("{root}/cards?sort_by=card_number")).await;
    assert_eq!(card_ids(&rows), [first_id, second_id]);
    assert_eq!(
        rows[0]["summary"],
        json!({"assignee_principal_ids":[principal],"has_open_gate":true,"dependency_blocked":false,"comment_count":2})
    );
    assert_eq!(
        rows[1]["summary"],
        json!({"assignee_principal_ids":[],"has_open_gate":false,"dependency_blocked":false,"comment_count":0})
    );
    let private_rows = get(&f, owner, &format!("{private_root}/cards")).await;
    assert_eq!(card_ids(&private_rows), [secret]);
    assert_eq!(private_rows[0]["summary"]["comment_count"], 4);
    let pat = f.write_pat(&browser).await;
    let machine = get(
        &f,
        Credential::Bearer(&pat),
        &format!("{}/cards", f.root(MACHINE)),
    )
    .await;
    assert_eq!(machine.as_array().unwrap().len(), 2);
    assert!(
        machine
            .as_array()
            .unwrap()
            .iter()
            .all(|card| card.get("summary").is_none())
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn card_lists_apply_typed_filters_and_exact_anchors_without_changing_bare_reads() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let b = f.root(BROWSER);
    let board = uid(&add_board(&f, owner, &b, "Project").await["id"]);
    let other = uid(&add_board(&f, owner, &b, "Unrelated board").await["id"]);
    let cards = format!("{b}/boards/{board}/cards");
    let milestone = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/milestones"),
        json!({"name":"Ship", "status":"active","target_date":"2026-12-15"}),
        S::CREATED,
    )
    .await;
    assert_eq!(milestone["target_date"], "2026-12-15");
    let milestone_id = uid(&milestone["id"]);
    let label = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/labels"),
        json!({"name":"Hard","color":"#3700aa"}),
        S::CREATED,
    )
    .await;
    let label_id = uid(&label["id"]);
    let parent = add_card(&f, owner, &b, board, "Old parent").await;
    let parent_id = uid(&parent["id"]);
    let child = create_organized_card(&f, owner, &b, board, json!({"title":"Child","priority":"urgent","parent_card_id":parent_id,"milestone_id":milestone_id,"label_ids":[label_id]})).await;
    let child_id = uid(&child["id"]);
    let prerequisite = add_card(&f, owner, &b, board, "Open prerequisite").await;
    let pre_id = uid(&prerequisite["id"]);
    let other_card = add_card(&f, owner, &b, other, "Other board card").await;
    let other_id = uid(&other_card["id"]);
    assert_eq!(child["label_ids"], json!([label_id]));
    assert_eq!(
        get(&f, owner, &format!("{b}/cards/{parent_id}")).await["sub_cards_total"],
        1
    );
    let terminal = f.location(board, Category::Done).await;
    // A durable timestamp fixture exercises age filtering without waiting for wall time.
    sqlx::query("UPDATE cards SET column_id=$2,completed_at=transaction_timestamp()-interval '15 days' WHERE id=$1")
        .bind(parent_id).bind(terminal.column.id).execute(&f.pool).await.unwrap();
    let listed = get(&f, owner, &cards).await;
    let bare = card_ids(&listed);
    assert_eq!(bare.len(), 3);
    assert_eq!(listed[2]["sub_cards_total"], 1);
    assert_eq!(listed[2]["sub_cards_done"], 0);
    let listed_child = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["id"] == json!(child_id))
        .unwrap();
    assert_eq!(listed_child["label_ids"], json!([label_id]));
    assert_eq!(listed_child["summary"]["dependency_blocked"], false);
    assert_eq!(bare[2], parent_id);
    let workspace_bare = card_ids(&get(&f, owner, &format!("{b}/cards")).await);
    assert_eq!(
        workspace_bare,
        if board < other {
            [bare[0], bare[1], parent_id, other_id]
        } else {
            [other_id, bare[0], bare[1], parent_id]
        }
    );
    let builtin = card_ids(&get(&f, owner, &format!("{cards}?view_id=default")).await);
    assert_eq!(builtin.len(), 2);
    assert!(!builtin.contains(&parent_id));
    let workspace_view = create_view(
        &f,
        owner,
        &b,
        view(
            "shared",
            None,
            definition(json!({}), json!({"sort_by":"card_number"})),
        ),
    )
    .await;
    let workspace_view_id = uid(&workspace_view["id"]);
    assert_eq!(
        card_ids(&get(&f, owner, &format!("{cards}?view_id={workspace_view_id}")).await),
        [parent_id, child_id, pre_id]
    );
    let board_view = create_view(
        &f,
        owner,
        &b,
        view(
            "shared",
            Some(board),
            definition(
                json!({"priorities":["urgent"]}),
                json!({"sub_cards_mode":"collapse_under_parent"}),
            ),
        ),
    )
    .await;
    let board_view_id = uid(&board_view["id"]);
    let orphan = get(&f, owner, &format!("{b}/cards?view_id={board_view_id}")).await;
    assert_eq!(card_ids(&orphan), [child_id]);
    assert_eq!(orphan[0]["parent_card_id"], json!(parent_id));
    send(
        &f.app,
        owner,
        Method::GET,
        &format!("{b}/boards/{other}/cards?view_id={board_view_id}"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{b}/saved-view-defaults/workspace"),
        json!({"view_id":board_view_id}),
        S::NOT_FOUND,
    )
    .await;
    let error = send(
        &f.app,
        owner,
        Method::GET,
        &format!("{cards}?view_id=default&include_archived=false"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    assert_eq!(error["code"], "invalid_request");
    assert_eq!(
        card_ids(
            &get(
                &f,
                owner,
                &format!("{cards}?sub_cards_mode=hide_sub_cards&sort_by=card_number")
            )
            .await
        ),
        [parent_id, pre_id]
    );
    assert_eq!(card_ids(&get(&f, owner, &format!("{cards}?categories=done,backlog&priorities=high,urgent&label_ids={label_id}&milestone_mode=active")).await), [child_id]);
    assert_eq!(
        card_ids(
            &get(
                &f,
                owner,
                &format!("{cards}?milestone_mode=ids&milestone_ids={milestone_id}")
            )
            .await
        ),
        [child_id]
    );
    let changed = send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{b}/cards/{child_id}/dependencies/{pre_id}"),
        json!({"expected_revision":child["revision"]}),
        S::OK,
    )
    .await;
    let blocked = get(&f, owner, &format!("{cards}?dependency_state=blocked")).await;
    assert_eq!(card_ids(&blocked), [child_id]);
    assert_eq!(blocked[0]["summary"]["dependency_blocked"], true);
    assert_eq!(
        card_ids(
            &get(
                &f,
                owner,
                &format!("{cards}?dependency_state=clear&sort_by=card_number")
            )
            .await
        ),
        [parent_id, pre_id]
    );
    let mut invalid = definition(json!({}), json!({}));
    invalid["filters"]["raw_sql"] = json!("invalid");
    assert!(serde_json::from_value::<SavedViewDefinition>(invalid.clone()).is_err());
    let malformed = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/saved-views"),
        view("shared", None, invalid),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(malformed["code"], "invalid_request");
    for invalid in [
        "milestone_mode=ids",
        "assignee_mode=ids",
        "completed_within_days=0",
        "categories=bad",
        "categories=done&categories=ready",
    ] {
        let error = send(
            &f.app,
            owner,
            Method::GET,
            &format!("{cards}?{invalid}"),
            Value::Null,
            S::BAD_REQUEST,
        )
        .await;
        assert_eq!(error["code"], "invalid_request");
    }
    let gone_milestone = send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{b}/milestones/{milestone_id}?expected_revision=1"),
        Value::Null,
        S::OK,
    )
    .await;
    let gone_label = send(
        &f.app,
        owner,
        Method::DELETE,
        &format!("{b}/labels/{label_id}?expected_revision=1"),
        Value::Null,
        S::OK,
    )
    .await;
    assert!(gone_milestone["archived_at"].is_string() && gone_label["archived_at"].is_string());
    let parent_path = format!("{b}/cards/{parent_id}");
    let archived = send(
        &f.app,
        owner,
        Method::PATCH,
        &parent_path,
        json!({"action":"archive","expected_revision":parent["revision"]}),
        S::OK,
    )
    .await;
    assert!(archived["archived_at"].is_string());
    send(
        &f.app,
        owner,
        Method::GET,
        &parent_path,
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    assert_eq!(
        get(&f, owner, &format!("{parent_path}?include_archived=true")).await["archived_at"],
        archived["archived_at"]
    );
    send(
        &f.app,
        owner,
        Method::PATCH,
        &parent_path,
        json!({"action":"update","expected_revision":archived["revision"],"priority":"low"}),
        S::NOT_FOUND,
    )
    .await;
    assert!(!card_ids(&get(&f, owner, &cards).await).contains(&parent_id));
    assert!(
        card_ids(&get(&f, owner, &format!("{cards}?include_archived=true")).await)
            .contains(&parent_id)
    );
    assert_eq!(
        get(&f, owner, &format!("{cards}?milestone_mode=active")).await,
        json!([])
    );
    let child_path = format!("{b}/cards/{child_id}");
    let historical = get(&f, owner, &child_path).await;
    assert_eq!(historical["parent_card_id"], json!(parent_id));
    assert_eq!(historical["milestone_id"], json!(milestone_id));
    assert_eq!(historical["label_ids"], json!([label_id]));
    let unbound = send(&f.app, owner, Method::PATCH, &child_path, json!({"action":"update","expected_revision":changed["revision"],"parent_card_id":null,"milestone_id":null,"label_ids":[]}), S::OK).await;
    assert!(unbound["parent_card_id"].is_null() && unbound["milestone_id"].is_null());
    assert_eq!(unbound["label_ids"], json!([]));
    assert_eq!(unbound["priority"], "urgent");

    let card = f
        .create(super::human(f.owner), board, "Terminal card")
        .await;
    let card = f.move_default(&card, Category::Cancelled).await;
    sqlx::query("UPDATE cards SET completed_at=clock_timestamp()-interval '30 days' WHERE id=$1")
        .bind(card.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let days = i32::MAX;
    assert!(
        !card_ids(&get(&f, owner, &format!("{cards}?view_id=default")).await).contains(&card.id)
    );
    assert_eq!(
        card_ids(
            &get(
                &f,
                owner,
                &format!("{cards}?completed_within_days={days}&categories=cancelled")
            )
            .await
        ),
        [card.id]
    );

    let saved = create_view(
        &f,
        owner,
        &b,
        view(
            "shared",
            Some(board),
            definition(
                json!({"completed_within_days":days,"categories":["cancelled"]}),
                json!({}),
            ),
        ),
    )
    .await;
    send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{b}/saved-view-defaults/workspace?board_id={board}"),
        json!({"view_id":saved["id"]}),
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        card_ids(&get(&f, owner, &format!("{cards}?view_id=default")).await),
        [card.id]
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn write_only_agent_receipts_and_shared_view_creator_are_exact() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let worker = f.agent(DeliveryPurpose::Work).await;
    let agent = Credential::Bearer(&worker.credential);
    let colleague = f.agent(DeliveryPurpose::Work).await;
    let other_agent = Credential::Bearer(&colleague.credential);
    sqlx::query("UPDATE agents SET permissions=ARRAY['write'] WHERE id=$1")
        .bind(worker.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let b = f.root(BROWSER);
    let m = f.root(MACHINE);
    let board = uid(&add_board(&f, owner, &b, "Private details").await["id"]);
    let parent = add_card(&f, owner, &b, board, "Parent").await;
    let label_body = json!({"name":"Private label","color":"#442200"});
    let label = send(
        &f.app,
        agent,
        Method::POST,
        &format!("{m}/labels"),
        label_body.clone(),
        S::CREATED,
    )
    .await;
    let label_id = uid(&label["id"]);
    assert_eq!(label, json!({"id":label_id,"revision":1}));
    let mile_body = json!({"name":"Private milestone","status":"planned"});
    let mile = send(
        &f.app,
        agent,
        Method::POST,
        &format!("{m}/milestones"),
        mile_body.clone(),
        S::CREATED,
    )
    .await;
    let mile_id = uid(&mile["id"]);
    assert_eq!(mile, json!({"id":mile_id,"revision":1}));
    let card = create_organized_card(&f, agent, &m, board, json!({"title":"Secret", "priority":"high","parent_card_id":parent["id"],"milestone_id":mile_id,"label_ids":[label_id]})).await;
    let card_id = uid(&card["id"]);
    let card_number = card["card_number"].as_i64().unwrap();
    assert_eq!(
        card,
        json!({"id":card_id,"card_number":card_number,"revision":1})
    );
    let card_path = format!("{m}/cards/{card_id}");
    let card_edit = send(
        &f.app,
        agent,
        Method::PATCH,
        &card_path,
        json!({"action":"update","expected_revision":1,"priority":"low","label_ids":[]}),
        S::OK,
    )
    .await;
    assert_eq!(
        card_edit,
        json!({"id":card_id,"card_number":card_number,"revision":2})
    );
    let archived = send(
        &f.app,
        agent,
        Method::PATCH,
        &card_path,
        json!({"action":"archive","expected_revision":2}),
        S::OK,
    )
    .await;
    assert_eq!(
        archived,
        json!({"id":card_id,"card_number":card_number,"revision":3})
    );
    for (path, id, mut fields) in [
        ("labels", label_id, label_body),
        ("milestones", mile_id, mile_body),
    ] {
        fields["description"] = json!("Updated private details");
        let updated = send(
            &f.app,
            agent,
            Method::PATCH,
            &format!("{m}/{path}/{id}?expected_revision=1"),
            fields,
            S::OK,
        )
        .await;
        assert_eq!(updated, json!({"id":id,"revision":2}));
        let gone = send(
            &f.app,
            agent,
            Method::DELETE,
            &format!("{m}/{path}/{id}?expected_revision=2"),
            Value::Null,
            S::OK,
        )
        .await;
        assert_eq!(gone, json!({"id":id,"revision":3}));
        send(
            &f.app,
            agent,
            Method::GET,
            &format!("{m}/{path}/{id}"),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    }
    let empty = definition(json!({}), json!({}));
    let created = create_view(&f, agent, &m, view("shared", None, empty.clone())).await;
    let id = uid(&created["id"]);
    assert_eq!(created, json!({"id":id,"revision":1}));
    let pat = f.write_pat(&browser).await;
    let owner_pat = Credential::Bearer(&pat);
    let path = format!("{m}/saved-views/{id}");
    let updated = send(
        &f.app,
        agent,
        Method::PATCH,
        &path,
        json!({"name":"Changed","expected_revision":1,"definition":empty}),
        S::OK,
    )
    .await;
    assert_eq!(updated, json!({"id":id,"revision":2}));
    let update_as_owner = send(
        &f.app,
        owner,
        Method::PATCH,
        &format!("{b}/saved-views/{id}"),
        json!({"name":"Maintained by admin","expected_revision":2,"definition":empty}),
        S::OK,
    )
    .await;
    assert_eq!(
        update_as_owner["created_by_agent_id"],
        json!(worker.agent_id)
    );
    assert!(update_as_owner["created_by_account_id"].is_null());
    for credential in [other_agent, owner_pat] {
        send(
            &f.app,
            credential,
            Method::DELETE,
            &format!("{path}?expected_revision=3"),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    }
    let deleted = send(
        &f.app,
        agent,
        Method::DELETE,
        &format!("{path}?expected_revision=3"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(deleted, json!({"id":id,"revision":4}));
    let admin_target = create_view(&f, agent, &m, view("shared", None, empty)).await;
    send(
        &f.app,
        owner,
        Method::DELETE,
        &format!(
            "{b}/saved-views/{}?expected_revision=1",
            uid(&admin_target["id"])
        ),
        Value::Null,
        S::OK,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn policy_cas_and_board_archive_override_distinguish_omission_null_and_zero() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let pat = f.write_pat(&browser).await;
    let (member_browser, account, _) = f.viewer().await;
    sqlx::query("UPDATE members SET role='member' WHERE (organization_id,workspace_id,account_id)=($1,$2,$3)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(account).execute(&f.pool).await.unwrap();
    let member = Credential::Browser(&member_browser);
    let worker = f.agent(DeliveryPurpose::Work).await;
    let agent = Credential::Bearer(&worker.credential);
    let m = f.root(MACHINE);
    let b = f.root(BROWSER);
    let policy = format!("{b}/auto-archive-policy");
    let machine_policy = format!("{m}/auto-archive-policy");
    assert_eq!(get(&f, owner, &policy).await, json!({"days":null}));
    let result = send(
        &f.app,
        owner,
        Method::PUT,
        &policy,
        json!({"expected_days":null,"days":14}),
        S::OK,
    )
    .await;
    assert_eq!(result, json!({"days":14}));
    for (caller, path) in [
        (member, &policy),
        (agent, &machine_policy),
        (Credential::Bearer(&pat), &machine_policy),
    ] {
        assert_eq!(get(&f, caller, path).await, result);
    }
    for (caller, path, status) in [
        (member, &policy, S::FORBIDDEN),
        (agent, &machine_policy, S::METHOD_NOT_ALLOWED),
    ] {
        send(
            &f.app,
            caller,
            Method::PUT,
            path,
            json!({"expected_days":14,"days":7}),
            status,
        )
        .await;
    }
    let conflict = send(
        &f.app,
        owner,
        Method::PUT,
        &policy,
        json!({"expected_days":null,"days":null}),
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        conflict,
        json!({"code":"stale_auto_archive_policy","current_days":14})
    );
    send(
        &f.app,
        owner,
        Method::PUT,
        &policy,
        json!({"expected_days":14,"days":0}),
        S::BAD_REQUEST,
    )
    .await;
    let board = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/boards"),
        json!({"name":"Custom","auto_archive_completed_days_override":3}),
        S::CREATED,
    )
    .await;
    let board_path = format!("{b}/boards/{}", uid(&board["id"]));
    assert_eq!(
        get(&f, owner, &board_path).await["auto_archive_completed_days_override"],
        3
    );
    let board = send(
        &f.app,
        owner,
        Method::PATCH,
        &board_path,
        json!({"name":"Keep","expected_revision":board["revision"]}),
        S::OK,
    )
    .await;
    assert_eq!(
        get(&f, owner, &board_path).await["auto_archive_completed_days_override"],
        3
    );
    let board = send(&f.app, owner, Method::PATCH, &board_path, json!({"name":"Disable","expected_revision":board["revision"],"auto_archive_completed_days_override":0}), S::OK).await;
    assert_eq!(
        get(&f, owner, &board_path).await["auto_archive_completed_days_override"],
        0
    );
    send(&f.app, owner, Method::PATCH, &board_path, json!({"name":"Inherit","expected_revision":board["revision"],"auto_archive_completed_days_override":null}), S::OK).await;
    assert_eq!(
        get(&f, owner, &board_path).await["auto_archive_completed_days_override"],
        Value::Null
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn card_view_snapshots_replay_all_public_invalidations_without_personal_writes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let b = f.root(BROWSER);
    let board = uid(&add_board(&f, owner, &b, "Replay").await["id"]);
    let mut cursors = Vec::new();
    for path in [
        format!("{b}/cards?view_id=default"),
        format!("{b}/boards/{board}/cards?view_id=default"),
    ] {
        let (cursor, rows) = snapshot(&f, &browser, &path).await;
        assert_eq!(rows, json!([]));
        cursors.push(cursor);
    }
    let empty = definition(json!({}), json!({}));
    let private = create_view(&f, owner, &b, view("personal", Some(board), empty.clone())).await;
    send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{b}/saved-view-defaults/personal?board_id={board}"),
        json!({"view_id":private["id"]}),
        S::NO_CONTENT,
    )
    .await;
    for cursor in &cursors {
        assert_eq!(
            get(&f, owner, &format!("{b}/events?cursor={cursor}")).await["events"],
            json!([])
        );
    }
    let milestone = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/milestones"),
        json!({"name":"M"}),
        S::CREATED,
    )
    .await;
    let label = send(
        &f.app,
        owner,
        Method::POST,
        &format!("{b}/labels"),
        json!({"name":"L","color":"#000000"}),
        S::CREATED,
    )
    .await;
    let card = create_organized_card(
        &f,
        owner,
        &b,
        board,
        json!({"title":"C","milestone_id":milestone["id"],"label_ids":[label["id"]]}),
    )
    .await;
    let shared = create_view(&f, owner, &b, view("shared", Some(board), empty)).await;
    send(
        &f.app,
        owner,
        Method::PUT,
        &format!("{b}/saved-view-defaults/workspace?board_id={board}"),
        json!({"view_id":shared["id"]}),
        S::NO_CONTENT,
    )
    .await;
    for cursor in cursors {
        let replay = get(&f, owner, &format!("{b}/events?cursor={cursor}")).await;
        let events = replay["events"].as_array().unwrap();
        assert!(events.iter().any(
            |event| event["event_type"] == "card.created" && event["resource_id"] == card["id"]
        ));
        for (kind, event, id) in [
            ("milestone", "milestone.created", &milestone["id"]),
            ("label", "label.created", &label["id"]),
            ("saved_view", "saved_view.created", &shared["id"]),
            (
                "saved_view_default",
                "saved_view_default.set",
                &shared["id"],
            ),
        ] {
            let event = events
                .iter()
                .find(|row| row["event_type"] == event)
                .unwrap();
            assert_eq!(event["resource_kind"], "workspace");
            assert_eq!(event["resource_id"], json!(f.scope.workspace_id));
            assert_eq!(event["payload"]["id"], *id);
            if kind.starts_with("saved_view") {
                assert_eq!(
                    event["payload"],
                    json!({"kind":kind,"id":id,"anchor":board,"revision":1})
                );
            }
        }
        assert!(
            !events
                .iter()
                .any(|event| event["payload"]["id"] == private["id"])
        );
    }
}
