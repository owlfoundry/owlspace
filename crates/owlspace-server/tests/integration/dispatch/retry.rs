use axum::{
    Router,
    http::{Method, StatusCode as S},
    response::Response,
};
use serde_json::{Value, json};

use super::{
    http::{owner, pat, root},
    lifecycle::core,
    *,
};
use crate::{
    channels::http::{Credential, MACHINE, json_request, uid},
    common::auth::{BROWSER, registration, session},
};

pub(super) async fn retry(
    app: &Router,
    auth: Credential<'_>,
    channel: &str,
    delivery: Uuid,
    key: Option<&str>,
) -> Response {
    json_request(
        app,
        auth,
        Method::POST,
        &format!("{channel}/deliveries/{delivery}/retry"),
        Value::Null,
        key,
    )
    .await
}

pub(super) async fn activities(app: &Router, auth: Credential<'_>, path: &str) -> Value {
    crate::common::auth::expect(
        json_request(app, auth, Method::GET, path, Value::Null, None).await,
        S::OK,
    )
    .await["agent_activities"]
        .clone()
}

async fn expire_pending(f: &Fixture, delivery: Uuid) {
    sqlx::query("UPDATE deliveries SET pending_since=clock_timestamp()-interval '16 minutes',retry_at=clock_timestamp()-interval '1 second' WHERE id=$1")
        .bind(delivery).execute(&f.pool).await.unwrap();
}

async fn latest(f: &Fixture, channel: Uuid) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM deliveries WHERE channel_id=$1 ORDER BY reserved_at DESC,id DESC LIMIT 1",
    )
    .bind(channel)
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_retry_authority_race_replay_and_loop_guard() {
    use crate::common::auth::{call, expect};
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let token = pat(&f, &owner).await;
    let auth = Credential::Browser(&owner);
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let public = channel(&f, Kind::Public, "Retry test").await;
    let private = channel(&f, Kind::Private, "Hidden retry test").await;
    let path = format!("{}/channels/{}", root(&f, BROWSER), public.id);
    let private_path = format!("{}/channels/{}", root(&f, BROWSER), private.id);
    let machine_path = format!("{}/channels/{}", root(&f, MACHINE), public.id);
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let agent_id = target.agent_id;
    let (viewer, viewer_info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("retry-viewer@example.test"),
            None,
        )
        .await,
    )
    .await;
    sqlx::query("UPDATE organization_members SET role='viewer' WHERE account_id=$1")
        .bind(uid(&viewer_info["account_id"]))
        .execute(&f.pool)
        .await
        .unwrap();
    let viewer = Credential::Browser(&viewer);

    let mention = send(
        &f,
        &service,
        caller,
        &public,
        "Retry this mention",
        Some(agent_id),
    )
    .await
    .message
    .unwrap();
    let parent = latest(&f, public.id).await;
    let pending = activities(&f.app, auth, &path).await;
    assert_eq!(pending[0]["status"], "thinking");
    assert_eq!(pending[0]["retryable"], false);
    assert_eq!(pending[0]["reason"], Value::Null);
    let list = expect(
        json_request(
            &f.app,
            auth,
            Method::GET,
            &format!("{}/channels", root(&f, BROWSER)),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("agent_activities").is_none())
    );
    expire_pending(&f, parent).await;
    let built = core(url, std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let failed = activities(&f.app, auth, &path).await;
    assert_eq!(failed[0]["status"], "failed");
    assert_eq!(failed[0]["reason"], "delivery_deadline_expired");
    assert_eq!(failed[0]["retryable"], true);
    assert_eq!(failed[0]["agent_id"], json!(agent_id));
    assert_eq!(
        failed,
        activities(&f.app, Credential::Bearer(&token), &machine_path).await
    );
    let failure_seq: i64 =
        sqlx::query_scalar("SELECT failure_channel_seq FROM deliveries WHERE id=$1")
            .bind(parent)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(failure_seq, mention.seq);

    sqlx::query("INSERT INTO guard_counters (organization_id,workspace_id,id,channel_id,consecutive,paused,warning_emitted)
        VALUES ($1,$2,$3,$4,30,true,true)").bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(Uuid::new_v4()).bind(public.id).execute(&f.pool).await.unwrap();
    assert_eq!(
        retry(&f.app, auth, &path, parent, None).await.status(),
        S::BAD_REQUEST
    );
    assert_eq!(
        retry(&f.app, auth, &path, parent, Some("")).await.status(),
        S::BAD_REQUEST
    );
    assert_eq!(
        retry(
            &f.app,
            Credential::Bearer(&target.credential),
            &machine_path,
            parent,
            Some("agent")
        )
        .await
        .status(),
        S::FORBIDDEN
    );
    assert_eq!(
        retry(&f.app, viewer, &path, parent, Some("viewer"))
            .await
            .status(),
        S::FORBIDDEN
    );
    assert_eq!(
        retry(&f.app, viewer, &private_path, parent, Some("hidden"))
            .await
            .status(),
        S::NOT_FOUND
    );
    assert_eq!(
        retry(&f.app, auth, &private_path, parent, Some("wrong-channel"))
            .await
            .status(),
        S::NOT_FOUND
    );
    assert_eq!(counter(&f, public.id).await, Some((30, true, true)));

    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        expect(
            retry(&f.app, auth, &path, parent, Some("suspended")).await,
            S::FORBIDDEN
        )
        .await["code"],
        "organization_suspended"
    );
    assert_eq!(
        expect(
            retry(&f.app, viewer, &path, parent, Some("suspended")).await,
            S::FORBIDDEN
        )
        .await["code"],
        "forbidden"
    );
    assert_eq!(
        retry(&f.app, auth, &private_path, parent, Some("suspended"))
            .await
            .status(),
        S::NOT_FOUND
    );
    sqlx::query("UPDATE organizations SET name='Retry fixture' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();

    let (a, b) = tokio::join!(
        retry(&built.router, auth, &path, parent, Some("race-a")),
        retry(
            &built.router,
            Credential::Bearer(&token),
            &machine_path,
            parent,
            Some("race-b")
        )
    );
    let (accepted, conflicting, winning_key) = if a.status() == S::ACCEPTED {
        (a, b, "race-a")
    } else {
        (b, a, "race-b")
    };
    assert_eq!(conflicting.status(), S::CONFLICT);
    let has_wake = accepted.headers().contains_key("x-owlspace-next-wake-at");
    let child = uid(&expect(accepted, S::ACCEPTED).await["delivery_id"]);
    assert!(has_wake);
    assert_eq!(counter(&f, public.id).await, Some((0, false, false)));
    assert_eq!(
        activities(&f.app, auth, &path).await[0]["delivery_id"],
        json!(child)
    );
    let (of, causation, replay_from, replay_to): (Uuid, Uuid, Option<i64>, Option<i64>) = sqlx::query_as("SELECT retry_of_delivery_id,causation_id,replay_from_seq,replay_to_seq FROM deliveries WHERE id=$1").bind(child).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        (of, causation, replay_from, replay_to),
        (parent, parent, None, None)
    );
    assert_eq!(count(&f, public.id).await, 2);
    expire_pending(&f, child).await;
    // Keep reservation order while aging both attempts out of their delivery windows.
    sqlx::query("UPDATE deliveries SET reserved_at=reserved_at-interval '1 minute' WHERE id=$1")
        .bind(parent)
        .execute(&f.pool)
        .await
        .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        expect(
            retry(&built.router, auth, &path, parent, Some(winning_key)).await,
            S::ACCEPTED
        )
        .await["delivery_id"],
        json!(child)
    );
    assert_eq!(
        expect(
            retry(&built.router, auth, &path, child, Some(winning_key)).await,
            S::CONFLICT
        )
        .await["code"],
        "conflict"
    );
    let grandchild = uid(&expect(
        retry(
            &built.router,
            Credential::Bearer(&token),
            &machine_path,
            child,
            Some("second-child"),
        )
        .await,
        S::ACCEPTED,
    )
    .await["delivery_id"]);
    assert_ne!(grandchild, child);
    assert_eq!(count(&f, public.id).await, 3);
}

#[tokio::test]
async fn channel_activity_uses_the_new_window_after_unparking() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let room = channel(&f, Kind::Public, "Unparked activity").await;
    let target = agent(&f, DeliveryPurpose::Attention).await.agent_id;
    let path = format!("{}/channels/{}", root(&f, BROWSER), room.id);
    send(
        &f,
        &Channels::new(&f.auth),
        channels::Caller::Human(account(&f)),
        &room,
        "Unparked delivery",
        Some(target),
    )
    .await;
    let delivery = latest(&f, room.id).await;
    // Seed the pending row left by unpark after the blocker outlived the original window.
    sqlx::query("UPDATE deliveries SET reserved_at = statement_timestamp() - interval '16 minutes',
        attempt_generation = 1, first_offered_at = NULL, updated_at = statement_timestamp() WHERE id = $1")
        .bind(delivery).execute(&f.pool).await.unwrap();
    let live = activities(&f.app, auth, &path).await;
    assert_eq!(live[0]["status"], "thinking");
    assert_eq!(live[0]["delivery_id"], json!(delivery));
    sqlx::query("UPDATE deliveries SET pending_since=statement_timestamp()-interval '14 minutes',updated_at=statement_timestamp()-interval '1 day' WHERE id = $1")
        .bind(delivery).execute(&f.pool).await.unwrap();
    assert_eq!(
        activities(&f.app, auth, &path).await[0]["delivery_id"],
        json!(delivery)
    );
    sqlx::query("UPDATE deliveries SET pending_since = reserved_at WHERE id = $1")
        .bind(delivery)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_failure_activity_tracks_message_sequence_and_only_latest_reservation() {
    use crate::common::auth::expect;
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let room = channel(&f, Kind::Public, "Sequence test").await;
    let target = agent(&f, DeliveryPurpose::Attention).await.agent_id;
    let path = format!("{}/channels/{}", root(&f, BROWSER), room.id);
    let post = send(&f, &service, caller, &room, "Original", Some(target))
        .await
        .message
        .unwrap();
    let parent = latest(&f, room.id).await;
    expire_pending(&f, parent).await;
    core(url, std::convert::identity)
        .await
        .jobs
        .unwrap()
        .run_due_jobs(None)
        .await
        .unwrap();
    let original = activities(&f.app, auth, &path).await;
    service
        .apply(
            f.scope,
            caller,
            room.id,
            channels::Command::Edit {
                message_id: post.id,
                expected_revision: post.revision,
                content: message("An edit preserves the sequence", Some(target)),
            },
        )
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, original);
    sqlx::query("UPDATE deliveries SET reason='executor_refused' WHERE id=$1")
        .bind(parent)
        .execute(&f.pool)
        .await
        .unwrap();
    let refusal = activities(&f.app, auth, &path).await;
    assert_eq!(refusal[0]["reason"], "executor_refused");
    assert_eq!(refusal[0]["retryable"], true);
    assert_eq!(refusal[0]["phase"], "failed");
    sqlx::query("UPDATE deliveries SET reason='business_skip_disabled' WHERE id=$1")
        .bind(parent)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await[0]["retryable"], false);
    assert_eq!(
        retry(&f.app, auth, &path, parent, Some("permanent"))
            .await
            .status(),
        S::CONFLICT
    );
    sqlx::query("UPDATE deliveries SET reason='executor_failed' WHERE id=$1")
        .bind(parent)
        .execute(&f.pool)
        .await
        .unwrap();
    let later = send(
        &f,
        &service,
        caller,
        &room,
        "Later message without mentions",
        None,
    )
    .await
    .message
    .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
    assert_eq!(
        retry(&f.app, auth, &path, parent, Some("later"))
            .await
            .status(),
        S::CONFLICT
    );
    service
        .apply(
            f.scope,
            caller,
            room.id,
            channels::Command::Delete {
                message_id: later.id,
                expected_revision: later.revision,
            },
        )
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
    assert_eq!(
        retry(&f.app, auth, &path, parent, Some("deleted-later"))
            .await
            .status(),
        S::CONFLICT
    );

    send(
        &f,
        &service,
        caller,
        &room,
        "Second reservation",
        Some(target),
    )
    .await;
    let newer = latest(&f, room.id).await;
    assert_ne!(newer, parent);
    // Seed a prior failure still eligible by its message sequence so the test isolates reservation selection.
    sqlx::query("UPDATE deliveries SET failure_channel_seq=(SELECT max(seq) FROM channel_messages WHERE channel_id=$2) WHERE id=$1").bind(parent).bind(room.id).execute(&f.pool).await.unwrap();
    assert_eq!(
        activities(&f.app, auth, &path).await[0]["delivery_id"],
        json!(newer)
    );
    sqlx::query("UPDATE deliveries SET retry_at=clock_timestamp()-interval '1 second',claim_by=clock_timestamp()-interval '1 second' WHERE id=$1").bind(newer).execute(&f.pool).await.unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
    for state in ["succeeded", "superseded"] {
        sqlx::query(
            "UPDATE deliveries SET state=$2,retry_at=NULL,claim_by=NULL,reason='test_settlement' WHERE id=$1",
        )
        .bind(newer)
        .bind(state)
        .execute(&f.pool)
        .await
        .unwrap();
        assert_eq!(activities(&f.app, auth, &path).await, json!([]), "{state}");
    }
    let (_, info) = crate::common::auth::session(
        crate::common::auth::call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("retry-human-dm@example.test"),
            None,
        )
        .await,
    )
    .await;
    let peer = uid(&info["account_id"]);
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member_with_presence(
            &mut tx,
            account(&f),
            f.scope,
            peer,
            Some(owlspace_server::authority::WorkspaceRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let path = format!("{}/human-dms/{peer}", root(&f, BROWSER));
    let dm = expect(
        json_request(&f.app, auth, Method::PUT, &path, Value::Null, None).await,
        S::OK,
    )
    .await;
    let dm_path = format!("{}/channels/{}", root(&f, BROWSER), uid(&dm["id"]));
    assert_eq!(activities(&f.app, auth, &dm_path).await, json!([]));
    assert_eq!(
        retry(&f.app, auth, &dm_path, parent, Some("human-dm"))
            .await
            .status(),
        S::NOT_FOUND
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn retry_blocks_deleted_sources_reset_threads_and_saturated_targets() {
    use crate::common::auth::expect;
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let target = agent(&f, DeliveryPurpose::Attention).await.agent_id;
    let deleted = channel(&f, Kind::Public, "Deleted mention test").await;
    let reset = channel(&f, Kind::Public, "Reset retry test").await;
    let saturated = channel(&f, Kind::Private, "Rate retry test").await;
    service
        .apply(
            f.scope,
            caller,
            saturated.id,
            channels::Command::SetMember {
                participant: Participant::Agent(target),
                role: Role::Member,
            },
        )
        .await
        .unwrap();
    let dm = service
        .send_dm(
            f.scope,
            caller,
            target,
            1,
            message("Deleted human DM input", None),
        )
        .await
        .unwrap();
    let dm_channel = dm.channel.unwrap();
    let dm_message = dm.message.unwrap();
    let deleted_message = send(
        &f,
        &service,
        caller,
        &deleted,
        "Deleted mention",
        Some(target),
    )
    .await
    .message
    .unwrap();
    send(&f, &service, caller, &reset, "About to reset", Some(target)).await;
    send(
        &f,
        &service,
        caller,
        &saturated,
        "Retry after capacity clears",
        Some(target),
    )
    .await;
    for room in [&deleted, &reset, &saturated, &dm_channel] {
        expire_pending(&f, latest(&f, room.id).await).await;
    }
    let built = core(url, std::convert::identity).await;
    built.jobs.unwrap().run_due_jobs(None).await.unwrap();
    let path = |room: &Channel| format!("{}/channels/{}", root(&f, BROWSER), room.id);
    for (room, post) in [(&deleted, deleted_message), (&dm_channel, dm_message)] {
        service
            .apply(
                f.scope,
                caller,
                room.id,
                channels::Command::Delete {
                    message_id: post.id,
                    expected_revision: post.revision,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            retry(
                &f.app,
                auth,
                &path(room),
                latest(&f, room.id).await,
                Some("deleted-source")
            )
            .await
            .status(),
            S::CONFLICT
        );
    }
    service
        .apply(
            f.scope,
            caller,
            reset.id,
            channels::Command::Reset {
                expected_thread_epoch: 1,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        retry(
            &f.app,
            auth,
            &path(&reset),
            latest(&f, reset.id).await,
            Some("reset-epoch")
        )
        .await
        .status(),
        S::CONFLICT
    );
    // The original test deliveries still count towards the rolling rate window.
    sqlx::query("UPDATE deliveries SET reserved_at=reserved_at-interval '10 minutes' WHERE (organization_id,workspace_id)=($1,$2)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
    let other = channel(&f, Kind::Public, "Rate budget usage").await;
    for i in 0..RatePolicy::DEFAULT.agent.burst {
        send(
            &f,
            &service,
            caller,
            &other,
            &format!("Rate budget {i}"),
            Some(target),
        )
        .await;
    }
    assert_eq!(
        count(&f, other.id).await,
        i64::from(RatePolicy::DEFAULT.agent.burst)
    );
    sqlx::query("INSERT INTO guard_counters (organization_id,workspace_id,id,channel_id,consecutive,paused,warning_emitted)
        VALUES ($1,$2,$3,$4,30,true,true)").bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(Uuid::new_v4()).bind(saturated.id).execute(&f.pool).await.unwrap();
    let parent = latest(&f, saturated.id).await;
    assert_eq!(
        expect(
            retry(
                &f.app,
                auth,
                &path(&saturated),
                parent,
                Some("rate-limited")
            )
            .await,
            S::TOO_MANY_REQUESTS
        )
        .await["code"],
        "rate_limited"
    );
    assert_eq!(count(&f, saturated.id).await, 1);
    assert_eq!(counter(&f, saturated.id).await, Some((30, true, true)));
    sqlx::query(
        "UPDATE deliveries SET reserved_at=reserved_at-interval '10 minutes' WHERE channel_id=$1",
    )
    .bind(other.id)
    .execute(&f.pool)
    .await
    .unwrap();
    expect(
        retry(
            &f.app,
            auth,
            &path(&saturated),
            parent,
            Some("rate-limited"),
        )
        .await,
        S::ACCEPTED,
    )
    .await;
    assert_eq!(counter(&f, saturated.id).await, Some((0, false, false)));
}

#[tokio::test]
async fn channel_responder_projection_and_retry_use_the_same_latest_intent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let a = agent(&f, DeliveryPurpose::Attention).await.agent_id;
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let room = service
        .create(
            f.scope,
            caller,
            Kind::Public,
            ChannelFields {
                name: "Retry status".into(),
                default_response_agent_id: Some(Some(a)),
                ..ChannelFields::default()
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let path = format!("{}/channels/{}", root(&f, BROWSER), room.id);
    send(&f, &service, caller, &room, "D1", None).await;
    let first = latest(&f, room.id).await;
    let second = send(&f, &service, caller, &room, "D2", None)
        .await
        .message_id
        .unwrap();
    let current = latest(&f, room.id).await;
    expire_pending(&f, first).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        activities(&f.app, auth, &path).await[0]["status"],
        "thinking"
    );
    service
        .apply(
            f.scope,
            caller,
            room.id,
            channels::Command::Edit {
                message_id: second,
                expected_revision: 1,
                content: Content {
                    body: "Directed".into(),
                    mentioned_account_ids: vec![f.owner],
                    ..Content::default()
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
    assert_eq!(
        retry(&f.app, auth, &path, first, Some("obsolete"))
            .await
            .status(),
        S::CONFLICT
    );
    assert_ne!(current, first);
    send(&f, &service, caller, &room, "D3", None).await;
    let third = latest(&f, room.id).await;
    expire_pending(&f, third).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(activities(&f.app, auth, &path).await[0]["retryable"], true);
    sqlx::query("UPDATE agents SET permissions=array_remove(permissions,'write') WHERE id=$1")
        .bind(a)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
    assert_eq!(
        retry(&f.app, auth, &path, third, Some("read-only"))
            .await
            .status(),
        S::CONFLICT
    );
}
