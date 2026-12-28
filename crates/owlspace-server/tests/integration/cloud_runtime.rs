use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_server::{
    authority::{DefaultAccess, HumanCaller, WorkspaceLifecycle},
    automation::{
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
        triggers::{EventTriggerFields, EventTriggers},
    },
    channels::{
        self, Channel, ChannelFields, Channels, Command, Content, Kind, Participant, PostingPolicy,
        Role,
    },
    cloud_agents::{
        ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudCatalog,
        CloudDriverCapabilities, CloudDriverError, CloudDriverFuture, CloudSubmitReceipt,
        CloudTurnSubmit, ContextCreateAttempt, ContextCreateRequest, DecryptedCloudConnection,
        PendingApprovals, PreparedSkills, RemoteContextRef, RemoteRunHandle, RemoteRunObservation,
        RemoteRunState, SkillSnapshot, StopDisposition, SubmissionMode,
    },
    dispatch::{Availability, ExecutorFuture},
    jobs::JobRunner,
    kanban::{Card, Category, CommentContent, CommentEdit, CommentTarget, links::CardLinkScope},
};
use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderKind};
use ring::hmac;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use tokio::sync::Notify;
use tower::ServiceExt;
use uuid::Uuid;

use crate::{
    cloud::{Catalogs, a13n_binding, cloud_skill, fixture, org, verified_agent},
    common::{
        self,
        auth::{BROWSER, call, expect},
    },
    kanban::{Fixture, human, rev},
};

#[derive(Clone, Copy, Default)]
enum Observation {
    #[default]
    Queued,
    Running,
    Offline,
    Approval,
    Intervention,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PauseAt {
    PrepareSkills,
    Submit,
    Observe,
}

#[derive(Default)]
struct Remote {
    created_contexts: HashMap<Uuid, RemoteContextRef>,
    context_attempts: Vec<ContextCreateAttempt>,
    lose_create_receipt: bool,
    submit_error: Option<CloudDriverError>,
    pause_at: Option<PauseAt>,
    stop_unknown: bool,
    observation: Observation,
    turns: Vec<(String, RemoteContextRef, Value)>,
    observations: Vec<String>,
    health_checks: usize,
    approvals: Vec<String>,
    stops: Vec<RemoteRunHandle>,
}

impl Remote {
    fn take_pause(&mut self, at: PauseAt) -> bool {
        if self.pause_at == Some(at) {
            self.pause_at = None;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Fake {
    remote: Arc<Mutex<Remote>>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    empty_first: bool,
}

impl Fake {
    pub(super) fn take_health_checks(&self) -> usize {
        std::mem::take(&mut self.remote.lock().unwrap().health_checks)
    }
}

static CATALOG: Catalogs = Catalogs {
    verifies: true,
    kind: CloudProviderKind::A13nService,
};

impl CloudAgentDriver for Fake {
    fn provider_kind(&self) -> CloudProviderKind {
        CATALOG.kind
    }
    fn capabilities(&self) -> CloudDriverCapabilities {
        CloudDriverCapabilities {
            requires_empty_context_first: self.empty_first,
            supports_cancel: true,
            ..CloudDriverCapabilities::default()
        }
    }
    fn check_health<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability> {
        Box::pin(async {
            self.remote.lock().unwrap().health_checks += 1;
            Availability::Available
        })
    }
    fn discover_catalog<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudCatalog> {
        CATALOG.discover_catalog(conn)
    }
    fn verify_binding<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        binding: &'a CloudAgentBinding,
        expected: CloudBindingVerification<'a>,
    ) -> CloudDriverFuture<'a, ()> {
        CATALOG.verify_binding(conn, binding, expected)
    }
    fn prepare_skills<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: &'a CloudAgentBinding,
        _: &'a mut SkillSnapshot,
    ) -> CloudDriverFuture<'a, PreparedSkills> {
        Box::pin(async move {
            let pause = self
                .remote
                .lock()
                .unwrap()
                .take_pause(PauseAt::PrepareSkills);
            if pause {
                self.entered.notify_one();
                self.release.notified().await;
            }
            Ok(PreparedSkills::None)
        })
    }
    fn create_context<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        request: ContextCreateRequest<'a>,
    ) -> CloudDriverFuture<'a, RemoteContextRef> {
        Box::pin(async move {
            let mut remote = self.remote.lock().unwrap();
            remote.context_attempts.push(request.attempt_mode);
            if request.mode == SubmissionMode::RecoverOnly
                || request.attempt_mode == ContextCreateAttempt::RecoverUncertain
            {
                return remote
                    .created_contexts
                    .get(&request.key)
                    .cloned()
                    .ok_or(CloudDriverError::Absent);
            }
            let context = RemoteContextRef::Session(format!("session-{}", request.key));
            assert!(
                remote
                    .created_contexts
                    .insert(request.key, context.clone())
                    .is_none()
            );
            if std::mem::take(&mut remote.lose_create_receipt) {
                Err(CloudDriverError::Unavailable)
            } else {
                Ok(context)
            }
        })
    }
    fn submit_turn<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        context: Option<&'a RemoteContextRef>,
        request: CloudTurnSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSubmitReceipt> {
        Box::pin(async move {
            let (context_ref, pause) = {
                let mut remote = self.remote.lock().unwrap();
                if let Some(error) = remote.submit_error {
                    return Err(error);
                }
                if let Some((_, context, _)) = remote
                    .turns
                    .iter()
                    .find(|(key, ..)| key == request.submission_key)
                {
                    (context.clone(), false)
                } else {
                    if request.mode == SubmissionMode::RecoverOnly {
                        return Err(CloudDriverError::Absent);
                    }
                    assert!(!self.empty_first || context.is_some());
                    let context_ref = context.cloned().unwrap_or_else(|| {
                        RemoteContextRef::Thread(format!("thread-{}", request.submission_key))
                    });
                    remote.turns.push((
                        request.submission_key.into(),
                        context_ref.clone(),
                        request.input.clone(),
                    ));
                    (context_ref, remote.take_pause(PauseAt::Submit))
                }
            };
            if pause {
                self.entered.notify_one();
                self.release.notified().await;
            }
            Ok(CloudSubmitReceipt {
                context_ref,
                run_ref: Some(format!("run-{}", request.submission_key)),
                entry_ref: Some("entry".into()),
                state: RemoteRunState::Queued,
            })
        })
    }
    fn observe_run<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation> {
        Box::pin(async move {
            let (observation, pause) = {
                let mut remote = self.remote.lock().unwrap();
                remote.observations.push(run.run_ref.clone().unwrap());
                (remote.observation, remote.take_pause(PauseAt::Observe))
            };
            if pause {
                self.entered.notify_one();
                self.release.notified().await;
            }
            let state = match observation {
                Observation::Queued => RemoteRunState::Queued,
                Observation::Running => RemoteRunState::Running,
                Observation::Offline => return Err(CloudDriverError::Unavailable),
                Observation::Approval => RemoteRunState::AwaitingApproval {
                    pending_approvals: vec!["approval-1".into()],
                },
                Observation::Intervention => RemoteRunState::Intervention {
                    reason: "custom tool output required".into(),
                },
                Observation::Done => RemoteRunState::Completed {
                    summary: Some("finished".into()),
                },
            };
            Ok(RemoteRunObservation { state })
        })
    }
    fn approve_pending<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
        ids: &'a PendingApprovals,
        mode: SubmissionMode,
    ) -> CloudDriverFuture<'a, ApprovalResumeReceipt> {
        Box::pin(async move {
            assert_eq!(ids, &["approval-1"]);
            assert_eq!(mode, SubmissionMode::StartOrRecover);
            let mut remote = self.remote.lock().unwrap();
            remote.approvals.push(run.run_ref.clone().unwrap());
            remote.observation = Observation::Done;
            Ok(ApprovalResumeReceipt {
                successor_run_ref: Some("successor".into()),
            })
        })
    }
    fn request_stop<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, StopDisposition> {
        Box::pin(async move {
            let mut remote = self.remote.lock().unwrap();
            remote.stops.push(run.clone());
            Ok(if remote.stop_unknown {
                StopDisposition::Unknown
            } else {
                StopDisposition::ConfirmedStopped
            })
        })
    }
}

pub(super) async fn dispatch_card(f: &Fixture, agent: Uuid) -> (Card, Uuid) {
    let card = f
        .create(human(f.owner), f.board("Cloud work").await, "Work")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let id = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            agent,
            &format!("cloud-runtime-{}", card.id),
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    (card, id)
}

async fn tick(jobs: &JobRunner) {
    jobs.run_due_jobs(None).await.unwrap();
}

async fn due(pool: &PgPool, id: Uuid) {
    sqlx::query(
        "UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp() WHERE delivery_id=$1",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

async fn state(pool: &PgPool, id: Uuid) -> String {
    sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn cloud_state(pool: &PgPool, id: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT state FROM cloud_delivery_runs WHERE delivery_id=$1 ORDER BY attempt_generation DESC LIMIT 1")
        .bind(id).fetch_optional(pool).await.unwrap()
}

pub(super) async fn to_state(f: &Fixture, id: Uuid, want: &str) {
    for _ in 0..12 {
        if cloud_state(&f.pool, id).await.as_deref() == Some(want) {
            return;
        }
        due(&f.pool, id).await;
        tick(&f.jobs).await;
    }
    panic!(
        "run {id} did not reach {want}; cloud={:?} Core={}",
        cloud_state(&f.pool, id).await,
        state(&f.pool, id).await
    );
}

async fn delivery_for_message(pool: &PgPool, message: Uuid) -> Uuid {
    sqlx::query_scalar("SELECT id FROM deliveries WHERE latest_input_id=$1")
        .bind(message)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn channel_caller(f: &Fixture) -> channels::Caller<'static> {
    channels::Caller::Human(HumanCaller {
        account_id: f.owner,
    })
}

async fn channel(f: &Fixture, target: Uuid) -> Channel {
    let channels = Channels::new(&f.auth);
    let caller = channel_caller(f);
    let channel = channels
        .create(
            f.scope,
            caller,
            Kind::Private,
            ChannelFields {
                default_response_agent_id: None,
                name: "Cloud channel".into(),
                topic: String::new(),
                instructions: String::new(),
                project_id: None,
                posting_policy: PostingPolicy::AllMembers,
                loop_guard_warning_override: None,
                loop_guard_hard_stop_override: None,
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    channels
        .apply(
            f.scope,
            caller,
            channel.id,
            Command::SetMember {
                participant: Participant::Agent(target),
                role: Role::Member,
            },
        )
        .await
        .unwrap();
    channel
}

async fn attention(f: &Fixture, channel: &Channel, agent: Uuid, body: &str) -> Uuid {
    let message = Channels::new(&f.auth)
        .apply(
            f.scope,
            channel_caller(f),
            channel.id,
            Command::Append {
                expected_thread_epoch: channel.thread_epoch,
                content: Content {
                    body: body.into(),
                    mentioned_agent_ids: vec![agent],
                    ..Content::default()
                },
            },
        )
        .await
        .unwrap()
        .message_id
        .unwrap();
    delivery_for_message(&f.pool, message).await
}

async fn card_attention(f: &Fixture, card_id: Uuid, agent_id: Uuid, key: &str) -> Uuid {
    let revision = sqlx::query_scalar("SELECT revision FROM cards WHERE id=$1")
        .bind(card_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let comment = f
        .kanban()
        .write_comment(
            None,
            f.scope,
            human(f.owner),
            CommentEdit {
                target: CommentTarget::Create {
                    card: rev(card_id, revision),
                },
                idempotency_key: key,
                link_scope: CardLinkScope {
                    origin: &url::Url::parse("https://owl.example").unwrap(),
                    base_path: "",
                    organization: None,
                    workspace: "work",
                },
                attachments: vec![],
                content: CommentContent {
                    body: key.into(),
                    mentioned_agent_ids: BTreeSet::from([agent_id]),
                    ..CommentContent::default()
                },
            },
        )
        .await
        .unwrap();
    delivery_for_message(&f.pool, comment.id).await
}

async fn runtime_error(pool: &PgPool, id: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT last_error FROM cloud_delivery_runs WHERE delivery_id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn postpone(pool: &PgPool, id: Uuid) {
    sqlx::query("UPDATE cloud_delivery_runs SET next_poll_at=clock_timestamp()+interval '1 hour' WHERE delivery_id=$1")
        .bind(id).execute(pool).await.unwrap();
}

#[tokio::test]
async fn cloud_runtime_poisoned_reconciliation_releases_lease_and_backs_off_until_success() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (_, delivery) = dispatch_card(&f, agent).await;
    to_state(&f, delivery, "submitting").await;
    let original: Value =
        sqlx::query_scalar("SELECT offer_json FROM cloud_delivery_runs WHERE delivery_id=$1")
            .bind(delivery)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("UPDATE cloud_delivery_runs SET offer_json='{}'::jsonb WHERE delivery_id=$1")
        .bind(delivery)
        .execute(&pool)
        .await
        .unwrap();
    for (index, seconds) in [30, 60, 180, 300, 900].into_iter().enumerate() {
        due(&pool, delivery).await;
        let start = OffsetDateTime::now_utc();
        tick(&f.jobs).await;
        let end = OffsetDateTime::now_utc();
        let (count, safe, retry): (i16,bool,OffsetDateTime) = sqlx::query_as("SELECT reconcile_error_count,worker_lease_token IS NULL,next_poll_at FROM cloud_delivery_runs WHERE delivery_id=$1")
            .bind(delivery).fetch_one(&pool).await.unwrap();
        let shift = time::Duration::seconds(seconds);
        assert!((start + shift..=end + shift).contains(&retry));
        assert_eq!(count, i16::try_from(index + 1).unwrap());
        assert!(safe, "the fenced failure releases the worker lease");
    }
    sqlx::query("UPDATE cloud_delivery_runs SET offer_json=$2 WHERE delivery_id=$1")
        .bind(delivery)
        .bind(original)
        .execute(&pool)
        .await
        .unwrap();
    to_state(&f, delivery, "running").await;
    let count: i16 = sqlx::query_scalar(
        "SELECT reconcile_error_count FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn cloud_runtime_defers_a_locked_due_run_without_a_hot_tick() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (_, delivery) = dispatch_card(&f, agent).await;
    to_state(&f, delivery, "submitting").await;
    due(&pool, delivery).await;
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT delivery_id FROM cloud_delivery_runs WHERE delivery_id=$1 FOR UPDATE")
        .bind(delivery)
        .execute(&mut *lock)
        .await
        .unwrap();
    for ms in [500, 1_000, 2_000] {
        let before = OffsetDateTime::now_utc();
        let wake = f
            .jobs
            .run_due_jobs(None)
            .await
            .unwrap()
            .next_wake_at
            .unwrap();
        let after = OffsetDateTime::now_utc();
        let shift = time::Duration::milliseconds(ms);
        assert!((before + shift..=after + shift).contains(&wake));
    }
    lock.commit().await.unwrap();
    to_state(&f, delivery, "running").await;
}

#[tokio::test]
async fn cloud_runtime_claimed_card_work_has_priority_before_context_reservation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (card, work) = dispatch_card(&f, agent).await;
    to_state(&f, work, "submitting").await;
    assert_eq!(state(&pool, work).await, "claimed");
    postpone(&pool, work).await;
    let attention = card_attention(&f, card.id, agent, "attention before Work submission").await;
    to_state(&f, attention, "failed").await;
    assert_eq!(
        runtime_error(&pool, attention).await.as_deref(),
        Some("card_work_active")
    );
    assert_eq!(state(&pool, attention).await, "failed");
    assert_eq!(state(&pool, work).await, "claimed");
    let contexts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM cloud_context_bindings WHERE scope_id=$1")
            .bind(card.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(contexts, 0);
    assert_eq!(fake.remote.lock().unwrap().turns, []);
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, work, "succeeded").await;
    assert_eq!(state(&pool, work).await, "succeeded");
    assert_eq!(fake.remote.lock().unwrap().turns.len(), 1);
}

#[tokio::test]
async fn cloud_runtime_long_running_card_work_renews_despite_overlapping_attention() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (card, work) = dispatch_card(&f, agent).await;
    to_state(&f, work, "running").await;
    fake.remote.lock().unwrap().observation = Observation::Running;
    // Advance through multiple renewal windows without sleeping for the full claim lease.
    for key in ["first overlap", "second overlap"] {
        postpone(&pool, work).await;
        let before: OffsetDateTime = sqlx::query_scalar("UPDATE deliveries SET lease_until=clock_timestamp()+interval '30 seconds' WHERE id=$1 RETURNING lease_until")
            .bind(work).fetch_one(&pool).await.unwrap();
        let attention = card_attention(&f, card.id, agent, key).await;
        to_state(&f, attention, "failed").await;
        assert_eq!(
            runtime_error(&pool, attention).await.as_deref(),
            Some("card_work_active")
        );
        due(&pool, work).await;
        tick(&f.jobs).await;
        let (lease, status): (OffsetDateTime, String) =
            sqlx::query_as("SELECT lease_until,task_status FROM deliveries WHERE id=$1")
                .bind(work)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(lease > before);
        assert_eq!(status, "running");
    }
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, work, "succeeded").await;
    assert_eq!(state(&pool, work).await, "succeeded");
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.turns.len(), 1);
    assert!(remote.stops.is_empty());
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "hold real database locks across the signed ingress and Work reservation"
)]
async fn cloud_runtime_card_work_does_not_wait_for_a_prior_attention_context() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (machine, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let card = f
        .create(human(f.owner), f.board("Cloud work").await, "Work")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let attention = card_attention(&f, card.id, agent, "standalone Attention").await;
    to_state(&f, attention, "running").await;
    postpone(&pool, attention).await;
    let revision = sqlx::query_scalar("SELECT revision FROM cards WHERE id=$1")
        .bind(card.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let work = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, revision),
            agent,
            "work after Attention",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    let setup = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/cloud/webhooks/{machine}", org(&f)),
            json!({}),
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let secret = setup["webhook_secret"]
        .as_str()
        .unwrap()
        .strip_prefix("whsec_")
        .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, &STANDARD.decode(secret).unwrap());
    let mut old_run = pool.begin().await.unwrap();
    let (blocker, original_poll): (i32, OffsetDateTime) = sqlx::query_as(
        "SELECT pg_backend_pid(),next_poll_at FROM cloud_delivery_runs WHERE delivery_id=$1 FOR UPDATE",
    ).bind(attention).fetch_one(&mut *old_run).await.unwrap();
    let ingress = async {
        // The Work reservation holds its run and is waiting for the prior Attention run.
        // Ingress must skip both, commit its receipt, and leave the Attention deadline alone.
        let deadline = std::time::Duration::from_secs(5);
        tokio::time::timeout(deadline, async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)) AND query LIKE '%cloud_delivery_runs%')",
                ).bind(blocker).fetch_one(&pool).await.unwrap();
                if waiting { break; }
                tokio::task::yield_now().await;
            }
        }).await.expect("Work reached Attention isolation");
        let webhook_id = "during-attention-isolation";
        let body = r#"{"type":"agent.session.updated"}"#;
        let timestamp = OffsetDateTime::now_utc().unix_timestamp();
        let signature = STANDARD.encode(hmac::sign(
            &key,
            format!("{webhook_id}.{timestamp}.{body}").as_bytes(),
        ));
        let request = Request::post(format!("/api/cloud-agents/webhooks/{machine}"))
            .header("webhook-id", webhook_id)
            .header("webhook-timestamp", timestamp.to_string())
            .header("webhook-signature", format!("v1,{signature}"))
            .body(Body::from(body))
            .unwrap();
        let response = tokio::time::timeout(deadline, f.app.clone().oneshot(request))
            .await
            .expect("signed ingress must not wait on either run")
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert!(!response.headers().contains_key("x-owlspace-next-wake-at"));
        let (deadline_after, receipts): (OffsetDateTime, i64) = sqlx::query_as(
            "SELECT next_poll_at,(SELECT count(*) FROM cloud_webhook_receipts WHERE machine_id=$2 AND webhook_id=$3)
             FROM cloud_delivery_runs WHERE delivery_id=$1",
        ).bind(attention).bind(machine).bind(webhook_id).fetch_one(&pool).await.unwrap();
        assert_eq!((deadline_after, receipts), (original_poll, 1));
        old_run.commit().await.unwrap();
    };
    tokio::join!(to_state(&f, work, "running"), ingress);
    let contexts: Vec<(Uuid, bool, bool)> = sqlx::query_as("SELECT r.delivery_id,c.isolated_at IS NOT NULL,r.stop_requested_at IS NOT NULL
        FROM cloud_delivery_runs r JOIN cloud_context_bindings c ON r.context_binding_id=c.id WHERE c.scope_id=$1")
        .bind(card.id).fetch_all(&pool).await.unwrap();
    assert_eq!(contexts.len(), 2);
    assert!(contexts.contains(&(attention, true, true)));
    assert!(contexts.contains(&(work, false, false)));
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, work, "succeeded").await;
    to_state(&f, attention, "failed").await;
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.turns.len(), 2);
    assert_ne!(remote.turns[0].1, remote.turns[1].1);
    assert_eq!(remote.stops[0].context_ref, remote.turns[0].1);
}

#[tokio::test]
async fn cloud_runtime_stale_worker_cannot_renew_after_provider_io() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (_, id) = dispatch_card(&f, agent).await;
    to_state(&f, id, "running").await;
    let before: (OffsetDateTime, Option<String>) =
        sqlx::query_as("UPDATE deliveries SET lease_until=clock_timestamp()+interval '30 seconds' WHERE id=$1 RETURNING lease_until,task_status")
            .bind(id).fetch_one(&pool).await.unwrap();
    assert_ne!(before.1.as_deref(), Some("running"));
    {
        let mut remote = fake.remote.lock().unwrap();
        remote.observation = Observation::Running;
        remote.pause_at = Some(PauseAt::Observe);
    }
    due(&pool, id).await;
    let jobs = f.jobs.clone();
    let worker = TestWorker(tokio::spawn(async move { tick(&jobs).await }));
    let timeout = std::time::Duration::from_secs(5);
    tokio::time::timeout(timeout, fake.entered.notified())
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let blocker: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(f.scope.workspace_id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    fake.release.notify_one();
    // The returned observation passed the nonlocking worker read and is now waiting on Core's Workspace lock.
    tokio::time::timeout(timeout, async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker)
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let successor = Uuid::new_v4();
    sqlx::query("UPDATE cloud_delivery_runs SET worker_lease_token=$2, state='stopping', stop_requested_at=clock_timestamp() WHERE delivery_id=$1")
        .bind(id).bind(successor).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    worker.join().await;
    let after: (OffsetDateTime, Option<String>) =
        sqlx::query_as("SELECT lease_until,task_status FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(after, before);
    let runtime: (Uuid, String) = sqlx::query_as(
        "SELECT worker_lease_token,state FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(runtime, (successor, "stopping".into()));
}

#[tokio::test]
async fn cloud_runtime_card_work_renews_only_observed_leases_and_completes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (card, id) = dispatch_card(&f, agent).await;
    tick(&f.jobs).await;
    assert!(
        fake.remote.lock().unwrap().turns.is_empty(),
        "deliver must only persist intent"
    );
    to_state(&f, id, "running").await;
    let input = fake.remote.lock().unwrap().turns[0].2.clone();
    let (revision, fence): (i64, Uuid) = sqlx::query_as("SELECT c.revision,w.run_fence FROM cards c JOIN work_claims w ON w.card_id=c.id WHERE c.id=$1")
        .bind(card.id).fetch_one(&pool).await.unwrap();
    assert_eq!(input["workspace_id"], json!(f.scope.workspace_id));
    assert_eq!(input["card_id"], json!(card.id));
    assert_eq!(input["run_fence"], json!(fence));
    assert_eq!(input["expected_revision"], json!(revision));
    for observation in [
        Observation::Offline,
        Observation::Queued,
        Observation::Running,
        Observation::Running,
    ] {
        fake.remote.lock().unwrap().observation = observation;
        let before: OffsetDateTime = sqlx::query_scalar("UPDATE deliveries SET lease_until=statement_timestamp()+interval '30 seconds' WHERE id=$1 RETURNING lease_until")
            .bind(id).fetch_one(&pool).await.unwrap();
        due(&pool, id).await;
        tick(&f.jobs).await;
        let (after, status): (OffsetDateTime, Option<String>) =
            sqlx::query_as("SELECT lease_until,task_status FROM deliveries WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(after > before, !matches!(observation, Observation::Offline));
        assert_eq!(
            status.as_deref() == Some("running"),
            matches!(observation, Observation::Running)
        );
    }
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, id, "succeeded").await;
    assert_eq!(state(&pool, id).await, "succeeded");
}

#[tokio::test]
async fn cloud_runtime_channel_defers_concurrent_attention_and_dm_has_its_own_context() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let channel = channel(&f, agent).await;
    let first = attention(&f, &channel, agent, "first").await;
    to_state(&f, first, "running").await;
    let second = attention(&f, &channel, agent, "second").await;
    to_state(&f, second, "superseded").await;
    let parked: (String, Uuid) =
        sqlx::query_as("SELECT state,parked_blocker_delivery_id FROM deliveries WHERE id=$1")
            .bind(second)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(parked, ("parked".into(), first));
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, first, "succeeded").await;
    for _ in 0..8 {
        if state(&pool, second).await == "succeeded" {
            break;
        }
        due(&pool, second).await;
        tick(&f.jobs).await;
    }
    assert_eq!(state(&pool, second).await, "succeeded");
    let dm = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channel_caller(&f),
            agent,
            1,
            Content {
                body: "private DM".into(),
                ..Content::default()
            },
        )
        .await
        .unwrap();
    let dm_id = dm.channel.unwrap().id;
    let delivery = delivery_for_message(&pool, dm.message_id.unwrap()).await;
    to_state(&f, delivery, "succeeded").await;
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.turns.len(), 3);
    assert_eq!(remote.turns[0].1, remote.turns[1].1);
    assert_ne!(remote.turns[0].1, remote.turns[2].1);
    assert_eq!(remote.turns[0].2["channel_id"], json!(channel.id));
    assert_eq!(remote.turns[2].2["channel_id"], json!(dm_id));
    assert_eq!(remote.turns[2].2["expected_thread_epoch"], 1);
}

async fn seed_cloud_context(f: &Fixture) {
    sqlx::query(
        "INSERT INTO instruction_items (organization_id, owner_account_id, id, scope, title, body)
        VALUES ($1,$2,gen_random_uuid(),'personal','Owner','owner context')",
    )
    .bind(f.scope.organization_id)
    .bind(f.owner)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO memory_files (organization_id, workspace_id, id, scope, owner_account_id, path, content, description, byte_len)
        VALUES ($1,NULL,gen_random_uuid(),'personal',$2,'MEMORY.md','# Owner facts','Owner facts',13)")
        .bind(f.scope.organization_id).bind(f.owner).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO memory_files (organization_id, workspace_id, id, scope, path, content, description, byte_len)
        SELECT $1,$2,gen_random_uuid(),'workspace', 'facts/' || n || '.md', repeat(chr(1),200), repeat(chr(1),200),200
        FROM generate_series(1,100) n")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coalescing, fitting, and continuation assertions together"
)]
async fn cloud_runtime_paginates_coalesced_dm_and_exposes_a_bounded_continuation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let channels = Channels::new(&f.auth);
    seed_cloud_context(&f).await;
    for batch in [0, 1] {
        let mut expected = Vec::new();
        let mut last = None;
        for i in 0..12 {
            let body = if batch == 0 {
                format!("small message {i}")
            } else {
                // JSON escaping leaves room for only a prefix of this batch in a Cloud turn.
                format!("large message {i}: {}", "\"".repeat(12 * 1024))
            };
            let sent = channels
                .send_dm(
                    f.scope,
                    channel_caller(&f),
                    agent,
                    1,
                    Content {
                        body: body.clone(),
                        ..Content::default()
                    },
                )
                .await
                .unwrap();
            expected.push(body);
            last = sent.message_id;
        }
        let delivery = delivery_for_message(&pool, last.unwrap()).await;
        fake.remote.lock().unwrap().observation = Observation::Done;
        to_state(&f, delivery, "succeeded").await;
        assert_eq!(state(&pool, delivery).await, "succeeded");
        let payload = {
            let remote = fake.remote.lock().unwrap();
            assert_eq!(remote.turns.len(), batch + 1);
            remote.turns[batch].2.clone()
        };
        let observed: Vec<(String, i64)> = sqlx::query_as(
            "SELECT kind, count(*) FROM delivery_context_observations WHERE delivery_id=$1 GROUP BY kind ORDER BY kind",
        ).bind(delivery).fetch_all(&pool).await.unwrap();
        assert_eq!(
            observed,
            [
                ("instruction".into(), 1),
                ("memory".into(), if batch == 0 { 101 } else { 1 })
            ]
        );
        let context = &payload["input"]["context"];
        assert_eq!(context["self"]["agent_id"], json!(agent));
        assert!(context["self"]["owner_account_id"].is_string());
        assert!(context["self"]["machine_id"].is_string());
        assert!(
            context["instructions"]
                .as_str()
                .unwrap()
                .contains("\nowner context\n</instruction>")
        );
        assert_eq!(
            context["memory"]["personal"]["always_load"]["content"],
            "# Owner facts"
        );
        let messages = payload["input"]["messages"].as_array().unwrap();
        let bodies: Vec<_> = messages
            .iter()
            .map(|m| m["body"].as_str().unwrap())
            .collect();
        if batch == 0 {
            assert_eq!(
                context["memory"]["workspace"]["index"]
                    .as_array()
                    .unwrap()
                    .len(),
                100
            );
            assert_eq!(bodies, expected);
            assert!(payload.get("mcp_continuation").is_none());
            assert!(payload["input"].get("omitted_after_seq").is_none());
        } else {
            assert!(context["memory"].get("workspace").is_none());
            assert!((8..expected.len()).contains(&messages.len()));
            assert_eq!(bodies, expected[..messages.len()]);
            let last_seq = &messages.last().unwrap()["seq"];
            assert_eq!(&payload["input"]["omitted_after_seq"], last_seq);
            let continuation = &payload["mcp_continuation"];
            assert_eq!(continuation["tool"], "call_read_tool");
            assert_eq!(
                continuation["arguments"]["tool"],
                "channels.get_channel_messages"
            );
            assert_eq!(
                continuation["arguments"]["arguments"]["channel_id"],
                payload["channel_id"]
            );
            assert_eq!(
                &continuation["arguments"]["arguments"]["after_seq"],
                last_seq
            );
            assert_eq!(continuation["through_seq"], payload["input"]["to_seq"]);
            assert!(last_seq.as_i64().unwrap() < continuation["through_seq"].as_i64().unwrap());
            assert!(serde_json::to_vec(&payload).unwrap().len() <= 240 * 1024);
        }
    }
}

async fn cloud_context_tool(
    f: &Fixture,
    token: &str,
    delivery: Uuid,
    target: (&str, &str),
    mut args: Value,
) -> Value {
    args["workspace_id"] = json!(f.scope.workspace_id);
    args["scope"] = json!("workspace");
    args["delivery_id"] = json!(delivery);
    cloud_tool(f, token, crate::common::mcp::call_params(target, args)).await
}

async fn cloud_tool(f: &Fixture, token: &str, params: Value) -> Value {
    let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":params});
    let response = f
        .app
        .clone()
        .oneshot(
            Request::post("/api/mcp")
                .header("authorization", format!("Bearer {token}"))
                .header("host", "localhost:8080")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = expect(response, StatusCode::OK).await;
    assert!(body["result"]["isError"] == false, "{body}");
    body["result"]["structuredContent"].clone()
}

async fn queue_near_budget_dm(f: &Fixture, agent: Uuid) -> Uuid {
    let channels = Channels::new(&f.auth);
    let mut last = None;
    for i in 0..10 {
        // Quotes take two JSON bytes, leaving room for message metadata.
        let quotes = if i == 9 { 8 * 1024 } else { 12 * 1024 };
        let sent = channels
            .send_dm(
                f.scope,
                channel_caller(f),
                agent,
                1,
                Content {
                    body: format!("{i}: {}", "\"".repeat(quotes)),
                    ..Content::default()
                },
            )
            .await
            .unwrap();
        last = sent.message_id;
    }
    delivery_for_message(&f.pool, last.unwrap()).await
}

#[tokio::test]
async fn maintenance_removes_old_cloud_receipts_and_only_unrecoverable_context_observations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (machine, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let thread = channel(&f, agent).await;
    let finished = attention(&f, &thread, agent, "First claim").await;
    to_state(&f, finished, "running").await;
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, finished, "succeeded").await;
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT submit_input IS NULL FROM cloud_delivery_runs WHERE delivery_id=$1"
        )
        .bind(finished)
        .fetch_one(&pool)
        .await
        .unwrap()
    );
    fake.remote.lock().unwrap().observation = Observation::Running;
    let active = attention(&f, &thread, agent, "Second claim").await;
    to_state(&f, active, "running").await;
    sqlx::query("INSERT INTO delivery_context_observations
            (organization_id,workspace_id,delivery_id,claim_generation,kind,scope,resource_key,updated_at)
        SELECT d.organization_id,d.workspace_id,d.id,CASE WHEN item.key='live' THEN d.claim_generation ELSE gen_random_uuid() END,
            'memory','workspace',item.key,statement_timestamp()-make_interval(hours=>item.hours)
        FROM deliveries d JOIN (VALUES ($1::uuid,'terminal',25),($1,'recent-terminal',2),($2,'replaced',25),
                                      ($2,'recent-replaced',2),($2,'live',25)) item(delivery,key,hours) ON item.delivery=d.id")
        .bind(finished).bind(active).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO cloud_webhook_receipts (organization_id,machine_id,webhook_id,event_type,received_at)
          SELECT $1,$2,entry.id,'agent.session.updated',statement_timestamp()-make_interval(days=>entry.days)
          FROM (VALUES ('old',8),('inside-window',6)) entry(id,days)")
        .bind(f.scope.organization_id).bind(machine).execute(&pool).await.unwrap();
    f.jobs.run_maintenance(None).await.unwrap();
    let kept: Vec<String> = sqlx::query_scalar("SELECT resource_key FROM delivery_context_observations
           WHERE delivery_id IN ($1,$2) AND resource_key IN ('terminal','recent-terminal','replaced','recent-replaced','live') ORDER BY resource_key")
        .bind(finished).bind(active).fetch_all(&pool).await.unwrap();
    assert_eq!(kept, ["live", "recent-replaced", "recent-terminal"]);
    let receipts: Vec<String> =
        sqlx::query_scalar("SELECT webhook_id FROM cloud_webhook_receipts WHERE machine_id=$1")
            .bind(machine)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(receipts, ["inside-window"]);
}

#[tokio::test]
async fn cloud_runtime_observes_only_fitted_channel_context() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, token) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let root = format!("{}/workspaces/{}", org(&f), f.scope.workspace_id);
    let instructions = format!("{root}/instructions");
    let memory = format!("{root}/memories/workspace/file");
    let item = expect(
        call(
            &f.app,
            Method::POST,
            &instructions,
            json!({"title":"Fitted out","body":"&".repeat(3100)}),
            Some(&owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let path = "MEMORY.md";
    let first_memory = expect(
        call(
            &f.app,
            Method::PUT,
            &memory,
            json!({"path":path,"content":"facts ".repeat(1024)}),
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;

    let delivery = queue_near_budget_dm(&f, agent).await;
    to_state(&f, delivery, "running").await;
    let payload = fake.remote.lock().unwrap().turns[0].2.clone();
    assert_eq!(payload["input"]["messages"].as_array().unwrap().len(), 10);
    assert!((234 * 1024..=240 * 1024).contains(&serde_json::to_vec(&payload).unwrap().len()));
    let observations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM delivery_context_observations WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        observations, 0,
        "the discarded claim snapshot must not leave observations"
    );

    expect(
        call(
            &f.app,
            Method::PATCH,
            &format!("{instructions}/{}", item["id"].as_str().unwrap()),
            json!({"body":"Browser changed it","expected_revision":item["revision"]}),
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    expect(
        call(&f.app, Method::PUT, &memory, json!({"path":path,"content":"Browser changed it","expected_file_id":first_memory["file_id"],"expected_revision":first_memory["revision"]}), Some(&owner)).await,
        StatusCode::OK,
    )
    .await;
    let updated = cloud_context_tool(
        &f,
        &token,
        delivery,
        ("call_write_tool", "context.instruction_update"),
        json!({"id":item["id"],"title":"Agent title"}),
    )
    .await;
    assert_eq!(updated["body"], "Browser changed it");
    let appended = cloud_context_tool(
        &f,
        &token,
        delivery,
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":path,"content":"Agent append"}),
    )
    .await;
    assert_eq!(appended["revision"], 3);
}

struct TestWorker(tokio::task::JoinHandle<()>);

impl TestWorker {
    async fn join(mut self) {
        tokio::time::timeout(std::time::Duration::from_secs(10), &mut self.0)
            .await
            .expect("test worker did not finish before the deadline")
            .unwrap();
    }
}

impl Drop for TestWorker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[tokio::test]
async fn cloud_runtime_settles_when_binding_changes_before_staging_input() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    seed_cloud_context(&f).await;
    let sent = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channel_caller(&f),
            agent,
            1,
            Content {
                body: "Rebind while Core prepares this turn".into(),
                ..Content::default()
            },
        )
        .await
        .unwrap();
    let delivery = delivery_for_message(&pool, sent.message_id.unwrap()).await;

    // The Cloud claim commits without projecting context. Hold the first read until
    // the binding has changed, when the current worker must settle without staging.
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE instruction_items IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let jobs = f.jobs.clone();
    let worker_pool = pool.clone();
    let worker = TestWorker(tokio::spawn(async move {
        for _ in 0..12 {
            due(&worker_pool, delivery).await;
            tick(&jobs).await;
            if cloud_state(&worker_pool, delivery).await.as_deref() == Some("settling_failure") {
                break;
            }
        }
    }));
    let change = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while state(&pool, delivery).await != "claimed" {
            tokio::task::yield_now().await;
        }
        let binding = format!(
            "{}/workspaces/{}/cloud/binding/{agent}",
            org(&f),
            f.scope.workspace_id
        );
        let mut desired = a13n_binding();
        desired["auto_approve"] = json!(false);
        call(&f.app, Method::PUT, &binding, desired, Some(&owner)).await
    })
    .await;
    let response = match change {
        Ok(response) if response.status() == StatusCode::OK => {
            tokio::time::timeout(std::time::Duration::from_secs(5), blocker.commit())
                .await
                .unwrap()
                .unwrap();
            response
        }
        result => {
            let rollback =
                tokio::time::timeout(std::time::Duration::from_secs(5), blocker.rollback()).await;
            panic!(
                "binding PUT did not succeed while the projection lock was held: {result:?}; rollback: {rollback:?}"
            );
        }
    };
    expect(response, StatusCode::OK).await;
    worker.join().await;
    assert_eq!(
        cloud_state(&pool, delivery).await.as_deref(),
        Some("settling_failure")
    );
    let observed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM delivery_context_observations WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(observed, 0);
    to_state(&f, delivery, "failed").await;
    assert_eq!(state(&pool, delivery).await, "failed");
    assert_eq!(fake.remote.lock().unwrap().turns, []);
}

#[tokio::test]
async fn cloud_runtime_schedule_forwards_run_and_claim_fences() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &ScheduleFields {
                name: "Cloud automation".into(),
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() + Duration::hours(1),
                },
                timezone: "UTC".into(),
                prompt: "Use the automation run anchor".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![agent],
                failure_limit: 2,
            },
            "cloud-schedule",
        )
        .await
        .unwrap();
    sqlx::query("UPDATE schedules SET next_run_at=statement_timestamp() WHERE id=$1")
        .bind(schedule.id)
        .execute(&pool)
        .await
        .unwrap();
    tick(&f.jobs).await;
    let (id, run, attempt): (Uuid, Uuid, i64) = sqlx::query_as(
        "SELECT id,schedule_run_id,attempt_generation FROM deliveries WHERE purpose='automation'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, id, "succeeded").await;
    let generation: Uuid =
        sqlx::query_scalar("SELECT claim_generation FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let input = fake.remote.lock().unwrap().turns[0].2.clone();
    assert_eq!(input["schedule_run_id"], json!(run));
    assert_eq!(input["attempt_generation"], json!(attempt));
    assert_eq!(input["claim_generation"], json!(generation));
    let state: String = sqlx::query_scalar("SELECT state FROM schedule_runs WHERE id=$1")
        .bind(run)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "succeeded");
}

#[tokio::test]
async fn cloud_runtime_approval_policies_and_intervention() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let mut projected = Vec::new();
    for (auto, observation, want, reason) in [
        (true, Observation::Approval, "succeeded", None),
        (
            false,
            Observation::Approval,
            "failed",
            Some("approval_required"),
        ),
        (
            true,
            Observation::Intervention,
            "failed",
            Some("intervention_required"),
        ),
    ] {
        let mut binding = a13n_binding();
        binding["auto_approve"] = json!(auto);
        let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", binding).await;
        let (card, id) = dispatch_card(&f, agent).await;
        fake.remote.lock().unwrap().observation = observation;
        to_state(&f, id, want).await;
        let (error, remote_run): (Option<String>, Option<String>) = sqlx::query_as(
            "SELECT last_error,remote_run_id FROM cloud_delivery_runs WHERE delivery_id=$1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(error.as_deref(), reason);
        assert_eq!(state(&pool, id).await, want);
        let path = format!(
            "{BROWSER}/organizations/{}/workspaces/{}/cards/{}",
            f.scope.organization_id, f.scope.workspace_id, card.id
        );
        let snapshot = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&owner)).await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(snapshot["task_status"]["delivery_id"], json!(id));
        assert_eq!(
            snapshot["task_status"]["intervention_reason"],
            json!(reason)
        );
        assert!(snapshot["task_status"].get("remote_run_id").is_none());
        if want == "succeeded" {
            assert_eq!(remote_run.as_deref(), Some("successor"));
        }
        projected.push((path, id, reason));
    }
    let aged = sqlx::query("UPDATE cloud_delivery_runs SET updated_at=now()-interval '35 days',stop_confirmed_at=now()-interval '35 days'
        WHERE stop_confirmed_at IS NOT NULL").execute(&pool).await.unwrap().rows_affected();
    assert_eq!(aged, 3);
    f.jobs.run_maintenance(Some(20)).await.unwrap();
    let retained: i64 = sqlx::query_scalar("SELECT count(*) FROM cloud_delivery_runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        retained, 2,
        "only exact attempts that supply an intervention are retained"
    );
    for (path, id, reason) in projected {
        let snapshot = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&owner)).await,
            StatusCode::OK,
        )
        .await;
        assert_eq!(snapshot["task_status"]["delivery_id"], json!(id));
        assert_eq!(
            snapshot["task_status"]["intervention_reason"],
            json!(reason)
        );
    }
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.approvals.len(), 1);
    assert_eq!(remote.stops.len(), 2);
    assert!(remote.observations.contains(&"successor".into()));
}

#[tokio::test]
async fn cloud_retention_preserves_channel_mention_intervention() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let channel = channel(&f, agent).await;
    let id = attention(&f, &channel, agent, "needs an operator").await;
    fake.remote.lock().unwrap().observation = Observation::Intervention;
    to_state(&f, id, "failed").await;
    let message: Uuid = sqlx::query_scalar(
        "UPDATE deliveries SET updated_at=now()-interval '35 days' WHERE id=$1 RETURNING source_id",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let aged = sqlx::query("UPDATE cloud_delivery_runs SET updated_at=now()-interval '35 days',stop_confirmed_at=now()-interval '35 days'
        WHERE delivery_id=$1 AND stop_confirmed_at IS NOT NULL").bind(id).execute(&pool).await.unwrap().rows_affected();
    assert_eq!(aged, 1);

    f.jobs.run_maintenance(Some(20)).await.unwrap();
    let path = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/channels/{}/messages/{message}",
        f.scope.organization_id, f.scope.workspace_id, channel.id
    );
    let snapshot = expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&owner)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        snapshot["mention_deliveries"],
        json!([{"agent_id": agent, "status": "failed", "reason": "intervention_required"}])
    );
}

#[tokio::test]
async fn cloud_rejection_confirms_quiescence_and_allows_workspace_purge() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (mut f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let authority = f.auth.authority();
    let caller = HumanCaller {
        account_id: f.owner,
    };
    let mut tx = f.auth.begin().await.unwrap();
    f.scope = authority
        .create_workspace(
            &mut tx,
            caller,
            f.scope.organization_id,
            "Rejected run",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    fake.remote.lock().unwrap().submit_error = Some(CloudDriverError::Unavailable);
    let (card, delivery) = dispatch_card(&f, agent).await;
    for _ in 0..4 {
        tick(&f.jobs).await;
    }
    let unresolved: (bool, bool) = sqlx::query_as(
        "SELECT turn_submit_started_at IS NOT NULL,stop_confirmed_at IS NULL
        FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unresolved, (true, true));
    fake.remote.lock().unwrap().submit_error = Some(CloudDriverError::Rejected);
    to_state(&f, delivery, "failed").await;
    let confirmed: bool = sqlx::query_scalar(
        "SELECT stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed);
    let mut tx = f.auth.begin().await.unwrap();
    authority
        .set_workspace_lifecycle(&mut tx, caller, f.scope, WorkspaceLifecycle::Delete)
        .await
        .unwrap()
        .commit(tx, authority)
        .await
        .unwrap();
    assert_deleted_workspace_run_purged(&f, card.id, delivery).await;
}

async fn assert_deleted_workspace_run_purged(f: &Fixture, card: Uuid, delivery: Uuid) {
    sqlx::query("UPDATE workspaces SET deleted_at=now()-interval '25 hours' WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    f.jobs.run_maintenance(Some(32)).await.unwrap();
    let purged: bool = sqlx::query_scalar(
        "SELECT cleanup_completed_at IS NOT NULL
        AND NOT EXISTS (SELECT FROM cards WHERE id=$2)
        AND NOT EXISTS (SELECT FROM cloud_delivery_runs WHERE delivery_id=$3)
        FROM workspaces WHERE id=$1 AND status='deleted'",
    )
    .bind(f.scope.workspace_id)
    .bind(card)
    .bind(delivery)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(purged);
}

#[tokio::test]
async fn cloud_cancelled_unsent_plan_confirms_stop_and_allows_workspace_purge() {
    for (empty_first, operation) in [(false, "submit"), (true, "create")] {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let fake = Fake {
            empty_first,
            ..Fake::default()
        };
        let (mut f, owner) =
            fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
        let authority = f.auth.authority();
        let caller = HumanCaller {
            account_id: f.owner,
        };
        let mut tx = f.auth.begin().await.unwrap();
        f.scope = authority
            .create_workspace(
                &mut tx,
                caller,
                f.scope.organization_id,
                "Unsent plan",
                DefaultAccess::Write,
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
        let (card, delivery) = dispatch_card(&f, agent).await;
        let mut planned = false;
        for _ in 0..4 {
            tick(&f.jobs).await;
            planned = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cloud_delivery_runs WHERE delivery_id=$1
                AND external_operation=$2 AND state='submitting'
                AND context_create_started_at IS NULL AND turn_submit_started_at IS NULL)",
            )
            .bind(delivery)
            .bind(operation)
            .fetch_one(&pool)
            .await
            .unwrap();
            if planned {
                break;
            }
        }
        assert!(planned, "{operation} was recorded but not dispatched");

        let mut tx = f.auth.begin().await.unwrap();
        authority
            .set_workspace_lifecycle(&mut tx, caller, f.scope, WorkspaceLifecycle::Delete)
            .await
            .unwrap()
            .commit(tx, authority)
            .await
            .unwrap();
        for _ in 0..4 {
            tick(&f.jobs).await;
        }
        let stopped: bool = sqlx::query_scalar(
            "SELECT state IN ('stopped','superseded','failed') AND next_poll_at IS NULL
            AND external_operation IS NULL AND context_create_started_at IS NULL
            AND turn_submit_started_at IS NULL AND stop_confirmed_at IS NOT NULL
            FROM cloud_delivery_runs WHERE delivery_id=$1",
        )
        .bind(delivery)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(stopped, "{operation} stopped without reaching the provider");
        {
            let remote = fake.remote.lock().unwrap();
            assert_eq!(remote.context_attempts, []);
            assert_eq!(remote.turns, []);
            assert_eq!(remote.observations, Vec::<String>::new());
            assert_eq!(remote.stops.len(), 0);
        }
        assert_deleted_workspace_run_purged(&f, card.id, delivery).await;
    }
}

#[tokio::test]
async fn cloud_runtime_empty_context_recovers_the_same_session_after_a_lost_receipt() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake {
        empty_first: true,
        ..Fake::default()
    };
    fake.remote.lock().unwrap().lose_create_receipt = true;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (_, id) = dispatch_card(&f, agent).await;
    for _ in 0..4 {
        tick(&f.jobs).await;
    }
    assert_eq!(
        fake.remote.lock().unwrap().context_attempts,
        [ContextCreateAttempt::Fresh]
    );
    let started: bool = sqlx::query_scalar(
        "SELECT context_create_started_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(started);
    assert_eq!(fake.remote.lock().unwrap().turns, []);
    drop(f);
    let (fresh, _) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    due(&pool, id).await;
    tick(&fresh.jobs).await;
    let saved: String = sqlx::query_scalar(
        "SELECT remote_session_id FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(fake.remote.lock().unwrap().turns, []);
    let saved_context: String =
        sqlx::query_scalar("SELECT remote_session_id FROM cloud_context_bindings")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved, saved_context);
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&fresh, id, "succeeded").await;
    let remote = fake.remote.lock().unwrap();
    assert_eq!(
        remote.context_attempts,
        [
            ContextCreateAttempt::Fresh,
            ContextCreateAttempt::RecoverUncertain
        ]
    );
    assert_eq!(remote.created_contexts.len(), 1);
    assert_eq!(remote.turns[0].1, RemoteContextRef::Session(saved));
}

#[tokio::test]
async fn cloud_runtime_lease_covers_native_skill_preparation_and_turn_receipt() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    cloud_skill(&f, &owner, "workspace", "lease-test").await;
    let channel = channel(&f, agent).await;
    let id = attention(&f, &channel, agent, "prepare and submit").await;
    tick(&f.jobs).await;
    tick(&f.jobs).await;

    fake.remote.lock().unwrap().pause_at = Some(PauseAt::PrepareSkills);
    let jobs = f.jobs.clone();
    let worker = TestWorker(tokio::spawn(async move { tick(&jobs).await }));
    let wait = || tokio::time::timeout(std::time::Duration::from_secs(5), fake.entered.notified());
    wait()
        .await
        .expect("worker entered native Skill preparation");
    fake.remote.lock().unwrap().pause_at = Some(PauseAt::Submit);
    fake.release.notify_one();
    wait().await.expect("worker reached remote turn submission");

    // Model 20s preparation plus a 45s provider operation against PostgreSQL's
    // clock without making the test sleep through either timeout.
    sqlx::query("UPDATE cloud_delivery_runs SET worker_lease_until=worker_lease_until - interval '65 seconds' WHERE delivery_id=$1")
        .bind(id).execute(&pool).await.unwrap();
    fake.release.notify_one();
    worker.join().await;

    let receipt: (String, Option<String>, Option<Uuid>) = sqlx::query_as(
        "SELECT state,remote_run_id,worker_lease_token FROM cloud_delivery_runs WHERE delivery_id=$1",
    ).bind(id).fetch_one(&pool).await.unwrap();
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.turns.len(), 1);
    assert_eq!(
        receipt,
        (
            "running".into(),
            Some(format!("run-{}", remote.turns[0].0)),
            None
        )
    );
}

#[tokio::test]
async fn cloud_runtime_late_handle_is_stopped_and_an_uncertain_stop_isolates_context() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    {
        let mut remote = fake.remote.lock().unwrap();
        remote.pause_at = Some(PauseAt::Submit);
        remote.stop_unknown = true;
    }
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let channel = channel(&f, agent).await;
    let id = attention(&f, &channel, agent, "late handle").await;
    tick(&f.jobs).await;
    tick(&f.jobs).await;
    let jobs = f.jobs.clone();
    let worker = TestWorker(tokio::spawn(async move { tick(&jobs).await }));
    tokio::time::timeout(std::time::Duration::from_secs(5), fake.entered.notified())
        .await
        .unwrap();
    // Exercise a committed cancellation while provider I/O is still outstanding.
    sqlx::query("UPDATE cloud_delivery_runs SET stop_requested_at=statement_timestamp(),next_poll_at=statement_timestamp() WHERE delivery_id=$1")
        .bind(id).execute(&pool).await.unwrap();
    // A second Core pass must not acquire the live worker lease or reach the held provider.
    tokio::time::timeout(std::time::Duration::from_secs(5), tick(&f.jobs))
        .await
        .expect("a second Core pass blocked behind the in-flight provider call");
    assert!(fake.remote.lock().unwrap().stops.is_empty());
    fake.release.notify_one();
    worker.join().await;
    to_state(&f, id, "failed").await;
    assert_eq!(fake.remote.lock().unwrap().stops.len(), 1);
    let isolated: bool = sqlx::query_scalar(
        "SELECT isolated_at IS NOT NULL FROM cloud_context_bindings WHERE scope_id=$1",
    )
    .bind(channel.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(isolated);
    let next = attention(&f, &channel, agent, "new invocation").await;
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, next, "succeeded").await;
    let remote = fake.remote.lock().unwrap();
    assert_ne!(remote.turns[0].1, remote.turns[1].1);
    assert_eq!(remote.turns[0].1, remote.stops[0].context_ref);
}

async fn trigger_delivery(f: &Fixture, agent: Uuid, instructions: &str) -> (Uuid, Uuid) {
    let board = f.board("Trigger source").await;
    EventTriggers::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &EventTriggerFields {
                name: "Cloud trigger".into(),
                board_id: Some(board),
                event_type: "card.created".into(),
                to_column_id: None,
                instructions: "Use the trigger run anchor".into(),
                target_agent_ids: vec![agent],
            },
            "cloud-trigger",
        )
        .await
        .unwrap();
    let card = f.create(human(f.owner), board, "Trigger source").await;
    // Set the saved snapshot before the scheduler claims the delivery. The size boundary
    // applies to the combined delivery input, independently of trigger config validation.
    let updated = sqlx::query("UPDATE trigger_runs SET instructions=$2 WHERE card_id=$1")
        .bind(card.id)
        .bind(instructions)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(updated.rows_affected(), 1);
    tick(&f.jobs).await;
    sqlx::query_as("SELECT id,trigger_run_id FROM deliveries WHERE purpose='automation'")
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn cloud_runtime_trigger_forwards_its_run_fence() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let instructions = "\"quoted prompt\"\n".repeat(4 * 1024);
    let (id, run) = trigger_delivery(&f, agent, &instructions).await;
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, id, "succeeded").await;
    let (attempt, generation): (i64, Uuid) =
        sqlx::query_as("SELECT attempt_generation,claim_generation FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let input = fake.remote.lock().unwrap().turns[0].2.clone();
    assert_eq!(input["trigger_run_id"], json!(run));
    assert_eq!(input["attempt_generation"], json!(attempt));
    assert_eq!(input["claim_generation"], json!(generation));
    assert_eq!(
        input["input"]["instructions"].as_str(),
        Some(instructions.as_str())
    );
}

#[tokio::test]
async fn cloud_runtime_rejects_oversized_trigger_before_provider_submission() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    // Exercise serialized size, not just string length: each quote becomes two bytes in JSON.
    let instructions = "\"".repeat(128 * 1024);
    let (id, run) = trigger_delivery(&f, agent, &instructions).await;
    to_state(&f, id, "failed").await;
    assert_eq!(state(&pool, id).await, "failed");
    assert_eq!(
        runtime_error(&pool, id).await.as_deref(),
        Some("delivery_input_too_large")
    );
    let trigger_state: String = sqlx::query_scalar("SELECT state FROM trigger_runs WHERE id=$1")
        .bind(run)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(trigger_state, "failed");
    let remote = fake.remote.lock().unwrap();
    assert_eq!(remote.turns, []);
    assert_eq!(remote.context_attempts, []);
}

#[tokio::test]
async fn cloud_runtime_natural_mcp_completion_wins_over_provider_stop_settlement() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, credential) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (card, id) = dispatch_card(&f, agent).await;
    to_state(&f, id, "running").await;
    let input = fake.remote.lock().unwrap().turns[0].2.clone();
    let location = |at: owlspace_server::kanban::Location| {
        json!({
            "board_id": at.board.id, "expected_board_revision": at.board.expected,
            "column_id": at.column.id, "expected_column_revision": at.column.expected,
        })
    };
    let args = json!({
        "workspace_id":f.scope.workspace_id,"card_id":card.id,"expected_revision":input["expected_revision"],
        "run_fence":input["run_fence"],"position":0,
        "from":location(f.location(card.board_id, Category::Active).await),
        "to":location(f.location(card.board_id, Category::Review).await),
    });
    let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":crate::common::mcp::call_params(("call_write_tool", "kanban.move_card"), args)});
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/mcp")
                .header("authorization", format!("Bearer {credential}"))
                .header("host", "localhost:8080")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(
        state(&pool, id).await,
        "succeeded",
        "{}",
        String::from_utf8_lossy(&body)
    );
    to_state(&f, id, "succeeded").await;
    assert_eq!(fake.remote.lock().unwrap().stops.len(), 1);
    let reason: String = sqlx::query_scalar("SELECT reason FROM deliveries WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(reason, "workflow_completed");
}

#[tokio::test]
async fn cloud_runtime_default_response_reaches_human_timeline_and_inbox_through_mcp() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(fake.clone())).await;
    let (_, agent, token) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let service = Channels::new(&f.auth);
    let room = service
        .create(
            f.scope,
            channel_caller(&f),
            Kind::Private,
            ChannelFields {
                name: "Support".into(),
                default_response_agent_id: Some(Some(agent)),
                ..ChannelFields::default()
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let parent = service
        .apply(
            f.scope,
            channel_caller(&f),
            room.id,
            Command::Append {
                expected_thread_epoch: room.thread_epoch,
                content: Content {
                    body: "When is the demo?".into(),
                    ..Content::default()
                },
            },
        )
        .await
        .unwrap()
        .message_id
        .unwrap();
    let delivery = delivery_for_message(&pool, parent).await;
    to_state(&f, delivery, "running").await;
    // Simulate the model filling in the supplied call. MCP and browser reads use real routes.
    let reply = fake.remote.lock().unwrap().turns[0].2["mcp_reply"].clone();
    let mut params = json!({"name":reply["tool"],"arguments":reply["arguments"]});
    params["arguments"]["arguments"]["body"] = json!("Friday at noon.");
    let sent = cloud_tool(&f, &token, params.clone()).await;
    assert_eq!(sent["message"]["reply_to_message_id"], json!(parent));
    assert_eq!(
        cloud_tool(&f, &token, params).await["message"]["id"],
        sent["message"]["id"]
    );
    let workspace_path = format!("{}/workspaces/{}", org(&f), f.scope.workspace_id);
    let history = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{workspace_path}/channels/{}/messages", room.id),
            Value::Null,
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let messages = history["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages.iter().any(|m| m["id"] == sent["message"]["id"]
        && m["body"] == "Friday at noon."
        && m["reply_to_message_id"] == json!(parent)));
    let inbox = expect(
        call(
            &f.app,
            Method::GET,
            &format!(
                "{workspace_path}/inbox/notices?anchor_kind=channel&anchor_id={}",
                room.id
            ),
            Value::Null,
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(inbox["notices"].as_array().unwrap().len(), 1);
    assert_eq!(inbox["notices"][0]["message_id"], sent["message"]["id"]);
    fake.remote.lock().unwrap().observation = Observation::Done;
    to_state(&f, delivery, "succeeded").await;
}
