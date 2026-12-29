//! Real PostgreSQL/Core/Gateway/daemon tests. Only the enrolled runtime is a fixture.

use std::sync::atomic::AtomicBool;

use axum::response::IntoResponse as _;
use owlspace_server::kanban::Category;
use tempfile::TempDir;
use tokio::{process::Child, sync::Notify};

use super::*;

#[path = "native.rs"]
mod native;

const RUNTIME: &str = r"
import json, os, pathlib, select, subprocess, sys
root = pathlib.Path(sys.argv[1])
turn = json.loads(sys.stdin.readline())
native = turn.get('resume_thread') or ('fixture-' + turn['invocation']['id'])
def send(**event):
    print(json.dumps(event), flush=True)
def log(**entry):
    with (root / 'events.ndjson').open('a') as output:
        output.write(json.dumps(entry) + '\n')
log(event='turn', turn=turn, cwd=os.getcwd(), native=native,
    inherited_owlspace=sorted(k for k in os.environ if k.upper().startswith('OWLSPACE_')))
steer = (root / 'live-steer').exists()
send(type='adopted', native_thread_id=native)
send(type='running', steer=steer, input_id=turn['input_id'])
cursor = turn['input'].get('omitted_after_seq')
if cursor is not None:
    # The daemon strips inherited OWLSPACE_* secrets and passes only its trusted
    # non-secret OWLSPACE_HOME so scoped CLI calls resolve the active state root.
    command = [sys.argv[2], *turn['tool'][1:], '--json', '--non-interactive', 'delivery', 'input']
    for field, flag in [('delivery_id', '--delivery'), ('attempt_generation', '--attempt-generation'),
                        ('claim_generation', '--claim-generation'), ('carrier_epoch', '--carrier-epoch')]:
        command.extend([flag, str(turn[field])])
    page = json.loads(subprocess.check_output([*command, '--cursor', str(cursor)], timeout=8))['data']
    log(event='page', delivery=turn['delivery_id'], cursor=cursor, kind=page['kind'],
        epoch=page['thread_epoch'], upper=page['to_seq'], seqs=[message['seq'] for message in page['messages']])
while True:
    if (root / ('release-' + turn['delivery_id'])).exists():
        send(type='result', outcome='succeeded', summary='fixture result', native_thread_id=native)
        break
    if not select.select([sys.stdin], [], [], 0.02)[0]:
        continue
    line = sys.stdin.readline()
    if not line:
        break
    request = json.loads(line)
    if request['type'] == 'stop':
        log(event='stop', delivery=turn['delivery_id'])
        break
    if request['type'] == 'steer':
        log(event='steer', turn=request, native=native)
        send(type='steer_ack', input_id=request['input_id'], incorporated=steer)
";

#[derive(Default)]
struct Traffic {
    deny_bindings: AtomicBool,
    binding_reads: AtomicUsize,
    pause_claim: AtomicBool,
    pause_complete: AtomicBool,
    stall_report: AtomicBool,
    report_started: Notify,
    reports: AtomicUsize,
    claims: AtomicUsize,
    completions: AtomicUsize,
    renewals: AtomicUsize,
    renewed: Notify,
    prepared_logins: AtomicUsize,
    lose_first_preparation: AtomicBool,
    pause_preparation: AtomicBool,
    preparation_committed: Notify,
    release_preparation: Notify,
    pause_unconfirmed_report: AtomicBool,
    lose_account_receipts: AtomicBool,
    unconfirmed_report_started: Notify,
    release_unconfirmed_report: Notify,
    unconfirmed_report_committed: Notify,
}

async fn observe_account_report(traffic: &Traffic, request: Request, next: Next) -> Response {
    let (head, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 128 * 1024).await.unwrap();
    let unconfirmed = serde_json::from_slice::<Value>(&body).is_ok_and(|value| {
        value["unconfirmed_slots"]
            .as_array()
            .is_some_and(|slots| !slots.is_empty())
    });
    if unconfirmed && traffic.pause_unconfirmed_report.load(Ordering::Relaxed) {
        traffic.unconfirmed_report_started.notify_one();
        traffic.release_unconfirmed_report.notified().await;
    }
    let response = next.run(Request::from_parts(head, Body::from(body))).await;
    if unconfirmed && response.status().is_success() {
        traffic.unconfirmed_report_committed.notify_one();
        if traffic.lose_account_receipts.load(Ordering::Relaxed) {
            return std::future::pending().await;
        }
    }
    response
}

async fn observe(State(traffic): State<Arc<Traffic>>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if path == "/api/machine/runtime-accounts" && request.method() == Method::PUT {
        return observe_account_report(&traffic, request, next).await;
    }
    if path == "/api/machine/bindings" && request.method() == Method::GET {
        traffic.binding_reads.fetch_add(1, Ordering::Relaxed);
        if traffic.deny_bindings.load(Ordering::Relaxed) {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    if path.starts_with("/api/machine/runtime-logins/") && request.method() == Method::PUT {
        let (head, body) = request.into_parts();
        let body = axum::body::to_bytes(body, 8192).await.unwrap();
        let prepared =
            serde_json::from_slice::<Value>(&body).is_ok_and(|value| value["action"] == "prepared");
        let response = next.run(Request::from_parts(head, Body::from(body))).await;
        if prepared && response.status().is_success() {
            traffic.prepared_logins.fetch_add(1, Ordering::Relaxed);
            traffic.preparation_committed.notify_one();
            if traffic
                .lose_first_preparation
                .swap(false, Ordering::Relaxed)
            {
                // The PUT committed in Core, but the daemon sees no response.
                return std::future::pending().await;
            }
            if traffic.pause_preparation.load(Ordering::Relaxed) {
                traffic.release_preparation.notified().await;
            }
        }
        return response;
    }
    if path.contains("/deliveries/") {
        if path.ends_with("/claim") {
            traffic.claims.fetch_add(1, Ordering::Relaxed);
            if traffic.pause_claim.load(Ordering::Relaxed) {
                return Response::builder()
                    .status(StatusCode::SERVICE_UNAVAILABLE)
                    .body(Body::empty())
                    .unwrap();
            }
        } else if path.ends_with("/complete") {
            traffic.completions.fetch_add(1, Ordering::Relaxed);
            if traffic.pause_complete.load(Ordering::Relaxed) {
                return Response::builder()
                    .status(StatusCode::SERVICE_UNAVAILABLE)
                    .body(Body::empty())
                    .unwrap();
            }
        } else if path.ends_with("/renew") {
            let response = next.run(request).await;
            if response.status().is_success() {
                traffic.renewals.fetch_add(1, Ordering::Relaxed);
                traffic.renewed.notify_one();
            }
            return response;
        } else if path.ends_with("/report") {
            traffic.reports.fetch_add(1, Ordering::Relaxed);
            if traffic.stall_report.load(Ordering::Relaxed) {
                // Do not send a response: the CLI must really hit its report deadline.
                traffic.report_started.notify_one();
                return std::future::pending().await;
            }
        }
    }
    next.run(request).await
}

struct Harness {
    f: Fixture,
    cli: Cli,
    owner: Browser,
    pat: WorkspaceClient<ScopedPat>,
    machine: MachineClient,
    agent: Uuid,
    sandbox: PathBuf,
    traffic: Arc<Traffic>,
    _server: Running,
    _scratch: TempDir,
    _database: common::TestDatabase,
}

impl Harness {
    async fn load(live_steer: bool) -> Option<Self> {
        Self::load_with(live_steer, None).await
    }

    async fn load_with(live_steer: bool, native: Option<native::Channel>) -> Option<Self> {
        let binary = cli_binary()?;
        let (database, url, pool) = common::postgres_migrated().await?;
        let f = kanban::fixture(url, pool).await;
        let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
            .fetch_one(&f.pool)
            .await
            .unwrap();
        assert_eq!(version / 10_000, 17);
        let scratch = tempfile::tempdir().unwrap();
        let sandbox = scratch.path().canonicalize().unwrap();
        let traffic = Arc::new(Traffic::default());
        let (origin, server) = serve(
            f.app
                .clone()
                .layer(middleware::from_fn_with_state(traffic.clone(), observe)),
        )
        .await;
        let cli = Cli {
            binary,
            home: sandbox.join("home"),
            workspace: f.scope.workspace_id,
        };
        let owner = owner(&f).await;
        let (machine_id, metadata) = setup_profiles(&cli, &f, &owner, &origin).await;
        let (agent, secret) = register_agent(&f, &owner, machine_id).await;
        if let Some(native) = native {
            native.connect(&cli, agent, &secret).await;
        } else {
            let runtime = sandbox.join("exec_fixture.py");
            fs::write(&runtime, RUNTIME).unwrap();
            if live_steer {
                fs::write(sandbox.join("live-steer"), "").unwrap();
            }
            cli.scoped(
                &[
                    "integrate",
                    "connect",
                    "--agent",
                    &agent.to_string(),
                    "--harness",
                    "exec",
                    "--channel",
                    "exec",
                    "--exec-bin",
                    "python3",
                    "--exec-arg",
                    runtime.to_str().unwrap(),
                    "--exec-arg",
                    sandbox.to_str().unwrap(),
                    "--exec-arg",
                    cli.binary.to_str().unwrap(),
                    "--yes",
                    "--agent-secret-stdin",
                ],
                Some(&secret),
                0,
            )
            .await;
        }
        let client = OwlSpaceClient::new(&origin).unwrap();
        let pat = client
            .workspace_pat(
                f.scope.organization_id,
                cli.workspace,
                ScopedPat::new(&cli.stored_secret("owls_pat_"), &metadata).unwrap(),
            )
            .unwrap();
        let machine =
            client.machine(MachineCredential::new(&cli.stored_secret("owls_machine_")).unwrap());
        Some(Self {
            f,
            cli,
            owner,
            pat,
            machine,
            agent,
            sandbox,
            traffic,
            _server: server,
            _scratch: scratch,
            _database: database,
        })
    }

    fn api(&self) -> String {
        format!(
            "{BROWSER}/organizations/{}/workspaces/{}",
            self.f.scope.organization_id, self.cli.workspace
        )
    }

    async fn browser(&self, method: Method, path: &str, body: Value, status: StatusCode) -> Value {
        expect(
            call(
                &self.f.app,
                method,
                &format!("{}{}", self.api(), path),
                body,
                Some(&self.owner),
            )
            .await,
            status,
        )
        .await
    }

    async fn start(&self, after_epoch: i64) -> (Child, i64) {
        self.start_with(after_epoch, |_| {}).await
    }

    async fn start_with(
        &self,
        after_epoch: i64,
        configure: impl FnOnce(&mut tokio::process::Command),
    ) -> (Child, i64) {
        let mut command = tokio::process::Command::new(&self.cli.binary);
        configure(&mut command);
        if let Some(bin) = self.cli.fixture_path() {
            command.env("PATH", bin);
        }
        let child = command
            .arg("daemon")
            .env("OWLSPACE_HOME", &self.cli.home)
            .env("HOME", &self.sandbox)
            .env("OWLSPACE_TEST_SECRET", "runtime must not inherit this")
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let snapshot = self.machine.get_bindings().await.unwrap();
        let epoch = eventually_state("daemon carrier and binding acknowledgement", async || {
            self.run_jobs().await;
            let epoch: Option<i64> = sqlx::query_scalar("SELECT max(connection_epoch) FROM ws_connections WHERE machine_id=$1 AND state='open'")
                .bind(snapshot.machine_id).fetch_one(&self.f.pool).await.unwrap();
            let ack: i64 = sqlx::query_scalar("SELECT acked_binding_version FROM machines WHERE id=$1")
                .bind(snapshot.machine_id).fetch_one(&self.f.pool).await.unwrap();
            epoch.filter(|epoch| *epoch > after_epoch && ack == snapshot.binding_version)
                .ok_or((epoch, after_epoch, ack, snapshot.binding_version))
        }).await;
        (child, epoch)
    }

    async fn stop(&self, mut child: Child) {
        self.cli.run(&["daemon", "stop"], None, 0).await;
        assert!(
            time::timeout(WAIT, child.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
    }

    async fn run_jobs(&self) {
        self.f.jobs.run_due_jobs(None).await.unwrap();
    }

    async fn project_fallback(&self) -> PathBuf {
        let path = self.sandbox.join("fixture-project");
        fs::create_dir(&path).unwrap();
        self.cli
            .scoped(
                &[
                    "project",
                    "add",
                    path.to_str().unwrap(),
                    "--name",
                    "fixture-project",
                ],
                None,
                0,
            )
            .await;
        let project = self
            .browser(
                Method::POST,
                "/projects",
                json!({"name":"fixture-project"}),
                StatusCode::CREATED,
            )
            .await;
        self.browser(
            Method::PUT,
            "/default-project",
            json!({"default_project_id":project["project_id"]}),
            StatusCode::NO_CONTENT,
        )
        .await;
        path
    }

    async fn card(&self) -> Uuid {
        let board = self.f.board("Daemon delivery tests").await;
        let card = self
            .f
            .create(kanban::human(self.f.owner), board, "Owned execution")
            .await;
        let card = self.f.move_default(&card, Category::Ready).await;
        card.id
    }

    async fn dispatch(&self, card: Uuid, operation: &str) -> Uuid {
        let id = card.to_string();
        let rev = self.pat.get_card(&id, None).await.unwrap().card.revision;
        let dispatch = self
            .cli
            .scoped(
                &[
                    "card",
                    "dispatch",
                    &id,
                    "--expected-revision",
                    &rev.to_string(),
                    "--idempotency-key",
                    operation,
                    "--target-agent",
                    &self.agent.to_string(),
                ],
                None,
                0,
            )
            .await;
        uuid(&dispatch["data"]["delivery_id"])
    }

    async fn attention(&self, card: Uuid) -> Uuid {
        let id = card.to_string();
        let rev = self.pat.get_card(&id, None).await.unwrap().card.revision;
        self.cli
            .scoped(
                &[
                    "card",
                    "comment",
                    &id,
                    "--expected-revision",
                    &rev.to_string(),
                    "--idempotency-key",
                    &Uuid::new_v4().to_string(),
                    "--body",
                    "Attention from the human",
                    "--mention-agent",
                    &self.agent.to_string(),
                ],
                None,
                0,
            )
            .await;
        sqlx::query_scalar("SELECT id FROM deliveries WHERE card_id=$1 AND purpose='attention' ORDER BY reserved_at DESC LIMIT 1")
            .bind(card).fetch_one(&self.f.pool).await.unwrap()
    }

    fn entries(&self, event: &str, delivery: Uuid) -> Vec<Value> {
        let id = delivery.to_string();
        fs::read_to_string(self.sandbox.join("events.ndjson"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| {
                line["event"] == event
                    && (line["turn"]["delivery_id"] == id || line["delivery"] == id)
            })
            .collect()
    }

    async fn entry(&self, event: &str, delivery: Uuid, index: usize) -> Value {
        let until = time::Instant::now() + WAIT;
        loop {
            self.run_jobs().await;
            if let Some(entry) = self.entries(event, delivery).get(index).cloned() {
                return entry;
            }
            if time::Instant::now() >= until {
                let state: Value = sqlx::query_scalar("SELECT to_jsonb(d) FROM (SELECT state, reason, attempt_generation, task_status, thread_epoch, parked_blocker_delivery_id, retry_at FROM deliveries WHERE id=$1) d").bind(delivery).fetch_one(&self.f.pool).await.unwrap();
                panic!(
                    "expected runtime {event} #{index} for {delivery}; DB={state} ledger={}",
                    self.attempt(delivery, state["attempt_generation"].as_i64().unwrap())
                );
            }
            time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn profile_dir(&self) -> PathBuf {
        self.cli.home.join("profiles").join(ALIAS)
    }

    fn attempt(&self, delivery: Uuid, generation: i64) -> Value {
        let path = self.profile_dir().join("ledger.json");
        let Ok(bytes) = fs::read(path) else {
            return Value::Null;
        };
        let ledger: Value = serde_json::from_slice(&bytes).unwrap();
        ledger["workspaces"][self.cli.workspace.to_string()][delivery.to_string()]["attempts"]
            [generation.to_string()]
        .clone()
    }

    async fn running(&self, delivery: Uuid) -> (Uuid, String, Option<String>, i64) {
        eventually(async || {
            self.run_jobs().await;
            sqlx::query_as::<_, (Uuid, String, Option<String>, i64)>("SELECT claim_generation,lease_until::text,route_resolution,attempt_generation FROM deliveries WHERE id=$1 AND state='claimed' AND task_status='running'")
                .bind(delivery).fetch_optional(&self.f.pool).await.unwrap()
        }).await
    }

    fn release(&self, delivery: Uuid) {
        fs::write(self.sandbox.join(format!("release-{delivery}")), "").unwrap();
    }

    async fn succeeded(&self, delivery: Uuid) -> Uuid {
        eventually(async || {
            self.run_jobs().await;
            sqlx::query_scalar(
                "SELECT terminal_operation_id FROM deliveries WHERE id=$1 AND state='succeeded'",
            )
            .bind(delivery)
            .fetch_optional(&self.f.pool)
            .await
            .unwrap()
        })
        .await
    }

    async fn dm(&self) -> Uuid {
        uuid(
            &self
                .browser(
                    Method::PUT,
                    &format!("/agent-dms/{}", self.agent),
                    Value::Null,
                    StatusCode::OK,
                )
                .await["id"],
        )
    }

    async fn post(&self, channel: Uuid, epoch: i64, body: &str) {
        self.browser(
            Method::POST,
            &format!("/channels/{channel}/messages"),
            json!({"expected_thread_epoch":epoch,"body":body}),
            StatusCode::CREATED,
        )
        .await;
    }

    async fn channel_delivery(&self, channel: Uuid, epoch: i64, excluded: &[Uuid]) -> Uuid {
        eventually(async || {
            self.run_jobs().await;
            sqlx::query_scalar("SELECT id FROM deliveries WHERE channel_id=$1 AND thread_epoch=$2 AND NOT (id=ANY($3)) ORDER BY reserved_at LIMIT 1")
                .bind(channel).bind(epoch).bind(excluded).fetch_optional(&self.f.pool).await.unwrap()
        }).await
    }
}

#[tokio::test]
async fn pg17_cli_daemon_card_work_renews_and_steers_exact_attention_input() {
    let Some(h) = Harness::load(true).await else {
        return;
    };
    let project_dir = h.project_fallback().await;
    let card = h.card().await;
    let (daemon, _) = h.start(0).await;
    fs::remove_dir(project_dir).unwrap();
    let work = h.dispatch(card, "live-steer-work").await;
    let launch = h.entry("turn", work, 0).await;
    let (claim, until, route, _) = h.running(work).await;
    assert_eq!(route.as_deref(), Some("greenfield_fallback"));
    assert_eq!(
        launch["cwd"],
        json!(
            h.sandbox
                .join("opt/owlspace")
                .join(h.cli.workspace.to_string())
        )
    );
    assert_eq!(launch["inherited_owlspace"], json!(["OWLSPACE_HOME"]));
    assert!(launch["turn"]["input"]["description_preview"].is_string());
    let receipt = h.attempt(work, 1);
    assert_eq!(receipt["plan"]["pin"]["cwd"], launch["cwd"]);
    assert_eq!(receipt["fence"]["claim_generation"], json!(claim));
    let attention = h.attention(card).await;
    let steer = h.entry("steer", attention, 0).await;
    h.succeeded(attention).await;
    assert_eq!(
        steer["turn"]["input_id"],
        h.attempt(attention, 1)["turn_input_id"]
    );
    let attention_record = h.attempt(attention, 1);
    for field in ["attempt_generation", "claim_generation", "carrier_epoch"] {
        assert_eq!(steer["turn"][field], attention_record["fence"][field]);
    }
    assert_eq!(steer["native"], launch["native"]);
    assert!(steer["turn"]["input"]["description_preview"].is_null());
    assert!(steer["turn"]["input"]["revision"].is_number());
    assert!(h.traffic.renewals.load(Ordering::Relaxed) > 0);
    let (_, later, _, _) = h.running(work).await;
    assert!(
        later > until,
        "work lease was renewed while its runtime was active"
    );
    h.release(work);
    h.succeeded(work).await;
    assert_eq!(h.entries("turn", work).len(), 1);
    assert_eq!(h.entries("turn", attention), [] as [Value; 0]);
    assert_eq!(h.entries("stop", work), [] as [Value; 0]);
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_card_attention_stops_and_resumes_same_work_fence() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let directory = h.project_fallback().await;
    let card = h.card().await;
    let (daemon, _) = h.start(0).await;
    let work = h.dispatch(card, "interrupted-work").await;
    let first = h.entry("turn", work, 0).await;
    let (claim, _, _, _) = h.running(work).await;
    assert_eq!(first["cwd"], json!(directory));
    let snapshot = |s| serde_json::to_value(s).unwrap();
    let before = snapshot(h.machine.get_bindings().await.unwrap());
    let project = &before["bindings"][0]["projects"][0];
    let project_id = uuid(&project["project_id"]);
    assert_eq!(
        before["bindings"][0]["default_project_id"],
        json!(project_id)
    );
    let renamed = h
        .browser(
            Method::PUT,
            &format!("/projects/{project_id}"),
            json!({"name": "Renamed default", "expected_revision": 1,
                "roots": [{"root_id": project["primary_root_id"], "primary": true}]}),
            StatusCode::OK,
        )
        .await;
    assert_eq!(renamed["name"], "Renamed default");
    assert_eq!(snapshot(h.machine.get_bindings().await.unwrap()), before);
    let attention = h.attention(card).await;
    let resumed = h.entry("turn", work, 1).await;
    h.succeeded(attention).await;
    assert_eq!(h.entries("stop", work).len(), 1);
    assert_eq!(resumed["turn"]["resume_thread"], first["native"]);
    assert!(resumed["turn"]["input"]["description_preview"].is_null());
    assert!(resumed["turn"]["input"]["revision"].is_number());
    for field in [
        "delivery_id",
        "attempt_generation",
        "claim_generation",
        "carrier_epoch",
        "run_fence",
    ] {
        assert_eq!(resumed["turn"][field], first["turn"][field]);
    }
    assert_ne!(resumed["turn"]["input_id"], first["turn"]["input_id"]);
    assert_eq!(
        resumed["turn"]["input_id"],
        h.attempt(attention, 1)["turn_input_id"]
    );
    assert_eq!(h.running(work).await.0, claim);
    h.release(work);
    h.succeeded(work).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_defers_and_coalesces_dm_then_rebuilds_at_new_context() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let (daemon, _) = h.start(0).await;
    let dm = h.dm().await;
    h.post(dm, 1, "First message").await;
    let first = h.channel_delivery(dm, 1, &[]).await;
    let initial = h.entry("turn", first, 0).await;
    let (claim, _, _, _) = h.running(first).await;
    h.post(dm, 1, "Second message is deferred").await;
    let parked = h.channel_delivery(dm, 1, &[first]).await;
    let blocker: (Uuid, Uuid) = eventually(async || {
        h.run_jobs().await;
        sqlx::query_as("SELECT parked_blocker_delivery_id,parked_blocker_claim_generation FROM deliveries WHERE id=$1 AND state='parked'")
            .bind(parked).fetch_optional(&h.f.pool).await.unwrap()
    }).await;
    assert_eq!(blocker, (first, claim));
    assert!(h.attempt(parked, 1).is_null());
    h.post(dm, 1, "A third message coalesces").await;
    let continuations = || async {
        sqlx::query_as::<_, (Uuid, String, i64)>(
            "SELECT id,state,latest_input_seq FROM deliveries WHERE channel_id=$1 AND id<>$2",
        )
        .bind(dm)
        .bind(first)
        .fetch_all(&h.f.pool)
        .await
        .unwrap()
    };
    // No second delivery may compete for the lane when this one becomes due.
    assert_eq!(continuations().await, [(parked, "parked".into(), 3)]);
    h.release(first);
    // Let completion settle without driving the next offer, then publish on
    // the other side of that commit while the continuation is still pending.
    eventually(async || (continuations().await == [(parked, "pending".into(), 3)]).then_some(()))
        .await;
    h.post(dm, 1, "A fourth message coalesces after unpark")
        .await;
    assert_eq!(continuations().await, [(parked, "pending".into(), 4)]);
    let continued = h.entry("turn", parked, 0).await;
    assert_eq!(continued["turn"]["resume_thread"], initial["native"]);
    assert_eq!(continued["turn"]["input"]["thread_epoch"], 1);
    assert_eq!(
        continued["turn"]["input"]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["body"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "Second message is deferred",
            "A third message coalesces",
            "A fourth message coalesces after unpark",
        ]
    );
    assert_eq!(h.entries("stop", first), [] as [Value; 0]);
    h.release(parked);
    h.succeeded(parked).await;
    let reset = h
        .browser(
            Method::POST,
            &format!("/channels/{dm}/reset-thread"),
            json!({"expected_thread_epoch":1}),
            StatusCode::OK,
        )
        .await;
    assert_eq!(reset["message"]["thread_epoch"], 2);
    h.post(dm, 2, "New context").await;
    let new = h.channel_delivery(dm, 2, &[]).await;
    let new_context = h.entry("turn", new, 0).await;
    assert_eq!(new_context["turn"]["input"]["thread_epoch"], 2);
    assert!(new_context["turn"]["resume_thread"].is_null());
    assert_ne!(new_context["native"], initial["native"]);
    h.release(new);
    h.succeeded(new).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_unanchored_automation_pins_the_schedule_run() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let (daemon, _) = h.start(0).await;
    let due = (::time::OffsetDateTime::now_utc() - ::time::Duration::seconds(1))
        .format(&::time::format_description::well_known::Rfc3339)
        .unwrap();
    let definition = request_file(
        &h.sandbox,
        "due.json",
        &json!({"name":"One-off", "timing":{"kind":"once","once_at":due}, "timezone":"UTC", "prompt":"Test automation", "target_agent_ids":[h.agent]}),
    );
    h.cli
        .scoped(
            &[
                "schedule",
                "create",
                "--request",
                definition.to_str().unwrap(),
                "--idempotency-key",
                "daemon-auto",
            ],
            None,
            0,
        )
        .await;
    let (delivery, run): (Uuid, Uuid) = eventually(async || {
        h.run_jobs().await;
        sqlx::query_as("SELECT id,schedule_run_id FROM deliveries WHERE purpose='automation'")
            .fetch_optional(&h.f.pool)
            .await
            .unwrap()
    })
    .await;
    let entry = h.entry("turn", delivery, 0).await;
    let cwd = h
        .sandbox
        .join("opt/owlspace")
        .join(h.cli.workspace.to_string())
        .join("runs")
        .join(run.to_string());
    assert_eq!(entry["cwd"], json!(cwd));
    assert_eq!(entry["turn"]["input"]["schedule_run_id"], json!(run));
    assert_eq!(h.attempt(delivery, 1)["plan"]["pin"]["cwd"], entry["cwd"]);
    h.release(delivery);
    h.succeeded(delivery).await;
    let state: String = sqlx::query_scalar("SELECT state FROM schedule_runs WHERE id=$1")
        .bind(run)
        .fetch_one(&h.f.pool)
        .await
        .unwrap();
    assert_eq!(state, "succeeded");
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_reconciles_receipt_and_replays_terminal_operation_after_restart() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let dm = h.dm().await;
    h.traffic.pause_claim.store(true, Ordering::Relaxed);
    let (mut first, epoch) = h.start(0).await;
    h.post(dm, 1, "Recover receipt then complete").await;
    let delivery = h.channel_delivery(dm, 1, &[]).await;
    eventually(async || {
        h.run_jobs().await;
        let receipt: bool = sqlx::query_scalar("SELECT receipted_at IS NOT NULL AND claim_generation IS NULL FROM deliveries WHERE id=$1")
            .bind(delivery).fetch_one(&h.f.pool).await.unwrap();
        (receipt && h.traffic.claims.load(Ordering::Relaxed) > 0).then_some(())
    }).await;
    let pinned = h.attempt(delivery, 1);
    assert_eq!(pinned["evidence"], "claim_unknown");
    assert!(pinned["invocation_ref"].is_null());
    first.kill().await.unwrap();
    h.traffic.pause_claim.store(false, Ordering::Relaxed);
    h.traffic.pause_complete.store(true, Ordering::Relaxed);
    let (mut second, epoch) = h.start(epoch).await;
    let launch = h.entry("turn", delivery, 0).await;
    assert_eq!(launch["cwd"], pinned["plan"]["pin"]["cwd"]);
    h.release(delivery);
    let operation = eventually(async || {
        let record = h.attempt(delivery, 1);
        (record["evidence"] == "terminal_unreported"
            && h.traffic.completions.load(Ordering::Relaxed) > 0)
            .then(|| uuid(&record["pending_outcome"]["operation_id"]))
    })
    .await;
    second.kill().await.unwrap();
    h.traffic.pause_complete.store(false, Ordering::Relaxed);
    let (third, _) = h.start(epoch).await;
    assert_eq!(h.succeeded(delivery).await, operation);
    assert_eq!(h.entries("turn", delivery).len(), 1);
    h.stop(third).await;
}

#[tokio::test]
async fn pg17_cli_daemon_reoffers_a_single_root_receipt_after_restart_when_the_folder_disappears() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let directory = h.project_fallback().await;
    h.traffic.pause_claim.store(true, Ordering::Relaxed);
    let (mut first, epoch) = h.start(0).await;
    let delivery = h
        .dispatch(h.card().await, "single-root-changed-after-receipt")
        .await;
    eventually(async || {
        h.run_jobs().await;
        let receipted: bool = sqlx::query_scalar(
            "SELECT state='receipted' AND claim_generation IS NULL FROM deliveries WHERE id=$1",
        )
        .bind(delivery)
        .fetch_one(&h.f.pool)
        .await
        .unwrap();
        (receipted && h.traffic.claims.load(Ordering::Relaxed) > 0).then_some(())
    })
    .await;
    let first_attempt = h.attempt(delivery, 1);
    let deadline = first_attempt["claim_by"].as_str().unwrap();
    let first_pin = &first_attempt["plan"]["pin"];
    assert_eq!(first_pin["cwd"], json!(directory));
    assert_eq!(first_pin["project"]["roots"].as_object().unwrap().len(), 1);
    first.kill().await.unwrap();
    fs::remove_dir(&directory).unwrap();
    h.traffic.pause_claim.store(false, Ordering::Relaxed);
    let (daemon, _) = h.start(epoch).await;
    let turn = h.entry("turn", delivery, 0).await;
    let attempt: i64 = sqlx::query_scalar(
        "SELECT attempt_generation FROM deliveries WHERE id=$1 AND state='claimed'",
    )
    .bind(delivery)
    .fetch_one(&h.f.pool)
    .await
    .unwrap();
    assert_eq!(attempt, 2);
    let new_attempt = h.attempt(delivery, attempt);
    assert_eq!(new_attempt["claim_by"], deadline);
    let new_pin = &new_attempt["plan"]["pin"];
    for id in ["project_id", "primary_root_id"] {
        assert_eq!(new_pin["project"][id], first_pin["project"][id]);
    }
    assert_eq!(new_pin["project"]["roots"], json!({}));
    assert_eq!(
        turn["cwd"],
        json!(
            h.sandbox
                .join("opt/owlspace")
                .join(h.cli.workspace.to_string())
        )
    );
    assert_eq!(turn["cwd"], new_pin["cwd"]);
    assert_eq!(
        h.running(delivery).await.2.as_deref(),
        Some("greenfield_fallback")
    );
    assert_eq!(&h.attempt(delivery, 1)["plan"]["pin"], first_pin);
    assert!(h.attempt(delivery, 1)["invocation_ref"].is_null());
    h.release(delivery);
    h.succeeded(delivery).await;
    h.stop(daemon).await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow the same fenced attempt across three daemon processes"
)]
async fn pg17_cli_daemon_reports_removed_additional_root_from_a_restarted_receipt() {
    let Some(h) = Harness::load_with(false, Some(native::CODEX)).await else {
        return;
    };
    let primary = h.sandbox.join("frontend");
    let additional = h.sandbox.join("backend");
    for directory in [&primary, &additional] {
        fs::create_dir(directory).unwrap();
        h.cli
            .scoped(&["project", "add", directory.to_str().unwrap()], None, 0)
            .await;
    }
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    h.traffic.pause_claim.store(true, Ordering::Relaxed);
    let (mut first, epoch) = h.start(0).await;
    eventually(async || {
        let count = h
            .browser(
                Method::GET,
                &format!("/machines/{machine}/project-directories"),
                Value::Null,
                StatusCode::OK,
            )
            .await["directories"]
            .as_array()
            .unwrap()
            .len();
        (count >= 2).then_some(())
    })
    .await;
    let project = h
        .browser(
            Method::POST,
            "/projects",
            json!({
                "name": "Restart fixture", "machine_id": machine, "roots": [
                    {"path": primary, "primary": true}, {"path": additional, "primary": false}
                ]
            }),
            StatusCode::CREATED,
        )
        .await;
    h.browser(
        Method::PUT,
        "/default-project",
        json!({"default_project_id": project["project_id"]}),
        StatusCode::NO_CONTENT,
    )
    .await;
    let card = h.card().await;
    let delivery = h.dispatch(card, "remove-extra-after-receipt").await;
    eventually(async || {
        h.run_jobs().await;
        let receipt: bool = sqlx::query_scalar(
            "SELECT state='receipted' AND claim_generation IS NULL FROM deliveries WHERE id=$1",
        )
        .bind(delivery)
        .fetch_one(&h.f.pool)
        .await
        .unwrap();
        (receipt && h.traffic.claims.load(Ordering::Relaxed) > 0).then_some(())
    })
    .await;
    let pinned = h.attempt(delivery, 1);
    assert_eq!(pinned["plan"]["pin"]["cwd"], json!(primary));
    assert_eq!(
        pinned["plan"]["pin"]["project"]["roots"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    first.kill().await.unwrap();
    fs::remove_dir(&additional).unwrap();
    h.traffic.pause_claim.store(false, Ordering::Relaxed);
    h.traffic.pause_complete.store(true, Ordering::Relaxed);
    let (mut second, epoch) = h.start(epoch).await;
    let operation = eventually(async || {
        let attempt = h.attempt(delivery, 1);
        (attempt["pending_outcome"]["outcome"] == "project_roots_unavailable"
            && h.traffic.completions.load(Ordering::Relaxed) > 0)
            .then(|| uuid(&attempt["pending_outcome"]["operation_id"]))
    })
    .await;
    assert!(h.attempt(delivery, 1)["invocation_ref"].is_null());
    second.kill().await.unwrap();
    // Restoring the directory does not convert the fenced failure into a turn.
    fs::create_dir(&additional).unwrap();
    h.traffic.pause_complete.store(false, Ordering::Relaxed);
    let (third, _) = h.start(epoch).await;
    eventually(async || {
        h.run_jobs().await;
        let observed: (String, Option<String>, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
            "SELECT state,reason,claim_generation,terminal_operation_id FROM deliveries WHERE id=$1",
        ).bind(delivery).fetch_one(&h.f.pool).await.unwrap();
        (observed.0 == "failed").then(|| {
            assert_eq!(observed.1.as_deref(), Some("project_roots_unavailable"));
            assert!(observed.2.is_some());
            assert_eq!(observed.3, Some(operation));
        })
    }).await;
    let card =
        serde_json::to_value(h.pat.get_card(&card.to_string(), None).await.unwrap()).unwrap();
    assert_eq!(card["blocking_gate"]["reason"], "project_roots_unavailable");
    assert_eq!(card["blocking_gate"]["system_opened"], false);
    assert_eq!(
        card["blocking_gate"]["opened_by_principal_id"],
        json!(h.agent)
    );
    assert!(h.attempt(delivery, 1)["invocation_ref"].is_null());
    assert!(!h.profile_dir().join("threads.json").exists());
    h.stop(third).await;
}

#[tokio::test]
async fn pg17_cli_daemon_settles_finished_while_report_retries_timeout() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let card = h.card().await;
    h.traffic.stall_report.store(true, Ordering::Relaxed);
    let (daemon, _) = h
        .start_with(0, |command| {
            command.env("OWLSPACE_TEST_FAST_REPORT_TIMING", "1");
        })
        .await;
    let delivery = h.dispatch(card, "slow-report").await;
    h.entry("turn", delivery, 0).await;
    time::timeout(Duration::from_secs(40), h.traffic.renewed.notified())
        .await
        .expect("Core commits a renewal while the report is stalled");
    assert!(h.traffic.renewals.load(Ordering::Relaxed) > 0);
    // The first renewal and the reports are independent; let the middleware
    // observe at least two reports and then the next retry before releasing work.
    let before_retry = h.traffic.reports.load(Ordering::Relaxed).max(2);
    let reports = time::timeout(WAIT, async {
        loop {
            let count = h.traffic.reports.load(Ordering::Relaxed);
            if count > before_retry {
                break count;
            }
            h.traffic.report_started.notified().await;
        }
    })
    .await
    .expect("another report starts after renewal");
    h.release(delivery);
    time::timeout(Duration::from_secs(6), h.succeeded(delivery))
        .await
        .expect(
            "after the in-flight report times out, Finished takes precedence over the next retry",
        );
    assert_eq!(
        h.traffic.reports.load(Ordering::Relaxed),
        reports,
        "Finished must settle without starting another report"
    );
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_exec_change_refuses_pinned_receipt_and_rebuilds_thread() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let card = h.card().await;
    let dm = h.dm().await;
    let (mut daemon, epoch) = h.start(0).await;
    let work = h.dispatch(card, "runtime-a").await;
    let first = h.entry("turn", work, 0).await;
    h.release(work);
    h.succeeded(work).await;

    h.traffic.pause_claim.store(true, Ordering::Relaxed);
    h.post(dm, 1, "Receipt pinned to runtime A").await;
    let old = h.channel_delivery(dm, 1, &[]).await;
    let pin_a = eventually(async || {
        h.run_jobs().await;
        let attempt = h.attempt(old, 1);
        let receipted: bool = sqlx::query_scalar("SELECT receipted_at IS NOT NULL AND claim_generation IS NULL FROM deliveries WHERE id=$1")
            .bind(old).fetch_one(&h.f.pool).await.unwrap();
        (receipted && attempt["evidence"] == "claim_unknown")
            .then(|| attempt["plan"]["runtime_identity"].clone())
    }).await;
    assert_eq!(pin_a.as_str().unwrap().len(), 64);
    daemon.kill().await.unwrap();

    let manifest = h
        .profile_dir()
        .join("integrations")
        .join(h.cli.workspace.to_string())
        .join(h.agent.to_string())
        .join("integrate.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let runtime_b = h.sandbox.join("different_exec_fixture.py");
    fs::write(&runtime_b, RUNTIME).unwrap();
    config["selection"]["exec"]["args"][0] = json!(runtime_b);
    fs::write(&manifest, serde_json::to_vec(&config).unwrap()).unwrap();
    h.traffic.pause_claim.store(false, Ordering::Relaxed);
    let (daemon, _) = h.start(epoch).await;
    eventually(async || (h.attempt(old, 1)["settled"] == true).then_some(())).await;
    assert!(h.attempt(old, 1)["invocation_ref"].is_null());
    assert_eq!(h.entries("turn", old), [] as [Value; 0]);

    let new = h.attention(card).await;
    let fresh = h.entry("turn", new, 0).await;
    assert_eq!(fresh["turn"]["resume_thread"], Value::Null);
    assert_ne!(fresh["native"], first["native"]);
    assert!(fresh["turn"]["input"]["description_preview"].is_string());
    let pin_b = &h.attempt(new, 1)["plan"]["runtime_identity"];
    assert_eq!(pin_b.as_str().unwrap().len(), 64);
    assert_ne!(pin_b, &pin_a);
    h.release(new);
    h.succeeded(new).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_exec_reads_omitted_dm_page_with_supplied_fence() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let dm = h.dm().await;
    let (daemon, _) = h.start(0).await;
    h.post(dm, 1, "Hold the lane while more messages arrive")
        .await;
    let first = h.channel_delivery(dm, 1, &[]).await;
    h.running(first).await;
    h.post(dm, 1, "Park the continuation").await;
    let queued = h.channel_delivery(dm, 1, &[first]).await;
    eventually(async || {
        h.run_jobs().await;
        let state: String = sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
            .bind(queued)
            .fetch_one(&h.f.pool)
            .await
            .unwrap();
        (state == "parked").then_some(())
    })
    .await;
    let body = "x".repeat(3900);
    for index in 0..72 {
        h.post(dm, 1, &format!("Paged message {index}: {body}"))
            .await;
    }
    h.release(first);
    let turn = h.entry("turn", queued, 0).await;
    let page = h.entry("page", queued, 0).await;
    assert_eq!(page["cursor"], turn["turn"]["input"]["omitted_after_seq"]);
    let cursor = page["cursor"].as_i64().unwrap();
    assert_eq!(page["kind"], "channel");
    assert_eq!(page["epoch"], 1);
    assert_eq!(page["upper"], turn["turn"]["input"]["to_seq"]);
    let seqs = page["seqs"].as_array().unwrap();
    assert_eq!(seqs[0].as_i64().unwrap(), cursor + 1);
    assert!(seqs.last().unwrap().as_i64().unwrap() <= page["upper"].as_i64().unwrap());
    let generation = turn["turn"]["attempt_generation"].as_i64().unwrap();
    assert!(generation > 1, "the parked delivery was offered again");
    let receipt = h.attempt(queued, generation);
    for field in ["attempt_generation", "claim_generation", "carrier_epoch"] {
        assert_eq!(turn["turn"][field], receipt["fence"][field]);
    }
    h.release(queued);
    h.succeeded(queued).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_refuses_receipt_at_durable_ledger_capacity() {
    let Some(h) = Harness::load(false).await else {
        return;
    };
    let other_workspace = Uuid::new_v4();
    let receipts: serde_json::Map<String, Value> = (1..=128)
        .map(|id| {
            (
                Uuid::from_u128(id).to_string(),
                json!({"attempts":{"1":{"agent_id":h.agent,"claim_by":"2026-01-01T00:00:00Z"}}}),
            )
        })
        .collect();
    let path = h.profile_dir().join("ledger.json");
    let bytes = serde_json::to_vec(
        &json!({"schema_version":2,"workspaces":{other_workspace.to_string(): receipts}}),
    )
    .unwrap();
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
    let (mut daemon, _) = h.start(0).await;
    let work = h.dispatch(h.card().await, "ledger-full").await;
    eventually(async || {
        h.run_jobs().await;
        let refused: bool = sqlx::query_scalar(
            "SELECT reason='capacity' AND receipted_at IS NULL FROM deliveries WHERE id=$1",
        )
        .bind(work)
        .fetch_one(&h.f.pool)
        .await
        .unwrap_or(false);
        refused.then_some(())
    })
    .await;
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(h.traffic.claims.load(Ordering::Relaxed), 0);
    daemon.kill().await.unwrap();
}
