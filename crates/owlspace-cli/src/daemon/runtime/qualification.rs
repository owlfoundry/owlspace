use crate::state::skills::MaterializedSkills;
use std::sync::Arc;

use std::{
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime},
};

use ::time::OffsetDateTime;
use futures_util::future::join_all;
use owlspace_types::{
    dispatch::{AutomationInput, DeliveryInput, DeliveryOutcome, ScheduleDeliveryInput},
    fleet::{AgentRuntimeConfig, DetectedHarness},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process,
    sync::oneshot,
    time,
};
use uuid::Uuid;

use crate::{
    daemon::ipc::{self, DeliveryInputFetched, Request, Response},
    harnesses::{self, ChannelSpec, HARNESSES, HarnessSpec, Protocol},
    state::{
        ProfileAlias, Secret, StateHome, StateResult,
        integrations::IntegrationSelection,
        qualifications::{
            BinaryFingerprint, Installation, Qualification, QualificationRecord, Qualifications,
        },
    },
};

use super::{
    ActiveInvocation, Command, Event, InvocationRef, PinnedTurn, RuntimeAdapter, SteerResult,
    StopEvidence, TurnInput, TurnOutcome,
    native::{resolve_candidates, scrub},
    observed_fetch, resolve,
    toolchain::{self, Executable},
};

struct Detected {
    harness: &'static HarnessSpec,
    entry: Option<Executable>,
    binary_fingerprint: Option<BinaryFingerprint>,
    wire_version: Option<String>,
}

impl Detected {
    fn unverified_reason(&self) -> &'static str {
        if self.harness.is_exec() {
            "explicit_local_exec"
        } else if self.entry.is_none() {
            "binary_missing"
        } else if self.binary_fingerprint.is_none() {
            "version_unverified"
        } else {
            "trial_required"
        }
    }

    fn installation(&self, channel: &ChannelSpec) -> Option<Installation> {
        let entry = self.entry.as_ref()?;
        Some(Installation {
            harness: self.harness.canonical_id.into(),
            channel: channel.canonical_id.into(),
            binary_canonical_path: entry.canonical_exe.clone(),
            entry_dir: (entry.canonical_exe.parent() != Some(&entry.entry_dir))
                .then(|| entry.entry_dir.clone()),
            binary_fingerprint: self.binary_fingerprint.clone()?,
            launch_digest: channel.launch_digest(),
        })
    }
}

const VERSION_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION_KILL_WAIT: Duration = Duration::from_secs(3);

async fn version(harness: &HarnessSpec, path: &Executable) -> Option<String> {
    let probe = start_version_probe(harness, path)?;
    let bytes = collect_version_output(probe, VERSION_TIMEOUT)
        .await
        .ok()??;
    let raw = String::from_utf8(bytes).ok()?;
    let raw = raw.trim();
    wire_version(raw)?;
    Some(raw.to_owned())
}

fn start_version_probe(
    harness: &HarnessSpec,
    path: &Executable,
) -> Option<(tempfile::TempDir, process::Child)> {
    let temp = tempfile::tempdir().ok()?;
    let root = temp.path().canonicalize().ok()?;
    let child = version_command(harness, path, &root).spawn().ok()?;
    Some((temp, child))
}

fn version_command(harness: &HarnessSpec, path: &Executable, root: &Path) -> process::Command {
    let mut command = process::Command::new(&path.canonical_exe);
    scrub(&mut command);
    command.env("PATH", &path.child_path);
    // Some version commands initialize state. Redirect those writes without using
    // the caller's working directory, user configuration, or state root.
    for name in [
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
        "TMPDIR",
        "TEMP",
        "TMP",
    ]
    .into_iter()
    .chain(harness.version_home_env.iter().copied())
    {
        command.env(name, root);
    }
    for name in harness.version_clear_env {
        command.env_remove(name);
    }
    command
        .current_dir(root)
        .env("DO_NOT_TRACK", "1")
        .envs(harness.version_env.iter().copied());
    command
        .args(harness.version_args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    command
}

async fn collect_version_output(
    (_home, mut child): (tempfile::TempDir, process::Child),
    timeout: Duration,
) -> Result<Option<Vec<u8>>, time::error::Elapsed> {
    const MAX_STDOUT: usize = 16 * 1024;
    let measured = time::timeout(timeout, async {
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(MAX_STDOUT as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if bytes.len() > MAX_STDOUT || !child.wait().await.ok()?.success() {
            return None;
        }
        Some(bytes)
    })
    .await;
    if !matches!(measured, Ok(Some(_))) {
        // Wait for exit before removing the working directory, which Windows can lock.
        let _ = child.start_kill();
        let _ = time::timeout(VERSION_KILL_WAIT, child.wait()).await;
    }
    measured
}

fn wire_version(raw: &str) -> Option<&str> {
    raw.split_whitespace().find_map(|token| {
        let token = token.strip_prefix('v').unwrap_or(token);
        let core = token.split(['-', '+']).next()?;
        (token.len() <= 128
            && token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
            && core.split('.').count() >= 2
            && core
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())))
        .then_some(token)
    })
}

async fn inspect(harness: &'static HarnessSpec) -> Detected {
    let entry = resolve_candidates(harness.candidates);
    let mut wire = None;
    let mut fingerprint = None;
    if let Some(program) = &entry
        && let Some(before) = BinaryFingerprint::read(&program.canonical_exe, String::new())
        && let Some(raw) = version(harness, program).await
        && before.matches_file(&program.canonical_exe)
        && resolve_candidates(harness.candidates).as_ref() == Some(program)
    {
        wire = wire_version(&raw).map(ToOwned::to_owned);
        fingerprint = Some(BinaryFingerprint {
            version: raw,
            ..before
        });
    }
    Detected {
        harness,
        entry,
        binary_fingerprint: fingerprint,
        wire_version: wire,
    }
}

async fn installations() -> Vec<Detected> {
    // The registry lists canonical harnesses only; join concurrently without changing fallback order.
    join_all(HARNESSES.iter().map(inspect)).await
}

fn cached_record<'a>(
    cache: &'a Qualifications,
    installation: &Installation,
    channel: &ChannelSpec,
) -> Option<&'a QualificationRecord> {
    cache.lookup(installation).filter(|record| {
        channel
            .qualification_blocker()
            .is_none_or(|reason| record.evidence == unsupported(reason))
    })
}

/// Session-free inventory including cached capability evidence.
///
/// # Errors
/// Rejects an invalid or inaccessible qualification store.
pub async fn discover(home: &StateHome) -> StateResult<Value> {
    toolchain::refresh(home.config()?.runtime_search_dirs);
    let cache = home.qualifications()?;
    let mut results = installations().await.into_iter().map(|item| {
        let channels = item.harness.channels;
        let qualifications: Vec<_> = channels.iter().map(|channel| {
            let record = item.installation(channel).and_then(|installation| cached_record(&cache, &installation, channel));
            let evidence = record.map_or_else(
                || unverified(item.unverified_reason()),
                |record| verified(&record.evidence),
            );
            json!({"channel": channel.canonical_id, "evidence": evidence, "qualified_at": record.map(|record| record.qualified_at)})
        }).collect();
        let candidate_channels: Vec<_> = channels.iter().map(|channel| channel.canonical_id).collect();
        json!({"harness": item.harness.canonical_id, "installed": item.entry.is_some(), "entry_point": item.entry.map(|program| program.canonical_exe), "version": item.wire_version,
            "candidate_channels": candidate_channels, "qualifications": qualifications, "custom": item.harness.is_exec()})
    }).collect::<Vec<_>>();
    results.sort_unstable_by(|a, b| a["harness"].as_str().cmp(&b["harness"].as_str()));
    Ok(json!({"harnesses": results}))
}

#[derive(Clone, Default, Eq, PartialEq)]
pub(in crate::daemon) enum InventoryState {
    #[default]
    Unprobed,
    Probed(Inventory),
}

impl InventoryState {
    pub(in crate::daemon) fn observed(&self) -> Option<&Inventory> {
        match self {
            Self::Unprobed => None,
            Self::Probed(inventory) => Some(inventory),
        }
    }
}

#[derive(Clone, Default, Eq, PartialEq)]
pub(in crate::daemon) struct Inventory {
    detected: Vec<DetectedHarness>,
    channels: Vec<AvailableChannel>,
}

#[derive(Clone, Eq, PartialEq)]
pub(in crate::daemon) struct AvailableChannel {
    pub installation: Installation,
    pub evidence: Option<Qualification>,
}

impl AvailableChannel {
    fn admit(
        installation: Installation,
        channel: &ChannelSpec,
        cache: &Qualifications,
    ) -> Option<Self> {
        let evidence = match cache.lookup(&installation) {
            Some(record) if eligible(channel, record) => Some(record.evidence.clone()),
            None if starts_without_trial(channel.protocol) => None,
            _ => return None,
        };
        Some(Self {
            installation,
            evidence,
        })
    }
}

// These registry-owned subprocess protocols establish process ownership at launch.
// Capability evidence is still required to resume or steer a native thread.
const fn starts_without_trial(protocol: Protocol) -> bool {
    matches!(
        protocol,
        Protocol::ClaudeStream | Protocol::CodexAppServer | Protocol::AcpV1 | Protocol::PiRpc
    )
}

impl Inventory {
    pub(in crate::daemon) async fn load(home: &StateHome) -> Self {
        // A corrupt or future cache cannot grant a capability. Discovery/qualification
        // report the state error separately; the daemon can still transport other work.
        let cache = home
            .qualifications()
            .unwrap_or_else(|_| Qualifications::default());
        let mut inventory = Self::default();
        for item in installations()
            .await
            .into_iter()
            .filter(|item| item.entry.is_some())
        {
            let available_channels = item
                .harness
                .channels
                .iter()
                .filter_map(|channel| {
                    let installation = item.installation(channel)?;
                    let available = AvailableChannel::admit(installation, channel, &cache)?;
                    inventory.channels.push(available);
                    Some(channel.canonical_id.to_owned())
                })
                .collect();
            inventory.detected.push(DetectedHarness {
                harness: item.harness.canonical_id.into(),
                available_channels,
                version: item.wire_version,
            });
        }
        inventory
    }

    pub(in crate::daemon) fn report(&self) -> Vec<DetectedHarness> {
        self.detected
            .iter()
            .cloned()
            .map(|mut harness| {
                let name = &harness.harness;
                harness
                    .available_channels
                    .retain(|channel| self.channel(name, channel).is_some());
                harness
            })
            .collect()
    }

    fn channel(&self, harness: &str, channel: &str) -> Option<&AvailableChannel> {
        self.preferred(Some(harness), Some(channel))
    }

    pub(in crate::daemon) fn preferred(
        &self,
        harness: Option<&str>,
        channel: Option<&str>,
    ) -> Option<&AvailableChannel> {
        self.channels
            .iter()
            .filter(|record| {
                let installation = &record.installation;
                harness.is_none_or(|name| name == installation.harness)
                    && channel.is_none_or(|name| name == installation.channel)
                    && harnesses::find(&installation.harness)
                        .and_then(|spec| resolve_candidates(spec.candidates))
                        .is_some_and(|program| {
                            installation
                                .matches_executable(&program.canonical_exe, &program.entry_dir)
                        })
            })
            .min_by_key(|record| record.evidence.is_none())
    }
}

fn eligible(channel: &ChannelSpec, record: &QualificationRecord) -> bool {
    channel.qualification_blocker().is_none()
        && record.evidence.qualified_for_unattended
        && record.evidence.confirmed_stop
}

/// Get or refresh evidence for an installed channel. Trial turns require explicit operator consent.
///
/// # Errors
/// Rejects invalid or inaccessible state or a concurrent qualification write.
pub async fn qualify(
    home: &StateHome,
    selection: IntegrationSelection,
    exercise: bool,
) -> StateResult<Value> {
    selection.validate()?;
    toolchain::refresh(home.config()?.runtime_search_dirs);
    let harness =
        harnesses::find(&selection.harness).ok_or(crate::state::StateError::InvalidState)?;
    let channel = harness
        .channel(&selection.channel)
        .ok_or(crate::state::StateError::InvalidState)?;
    let detected = inspect(harness).await;
    let Some(installation) = detected.installation(channel) else {
        return Ok(unverified(detected.unverified_reason()));
    };
    let cache = home.qualifications()?;
    if !exercise {
        return Ok(cached_record(&cache, &installation, channel).map_or_else(
            || unverified(channel.qualification_blocker().unwrap_or("trial_required")),
            |record| verified(&record.evidence),
        ));
    }
    let evidence = if let Some(reason) = channel.qualification_blocker() {
        unsupported(reason)
    } else {
        match resolve(
            &selection,
            &AgentRuntimeConfig::default(),
            Some(&installation),
        ) {
            Some(driver) if channel.protocol == Protocol::ClaudePty => {
                trial_pty(driver.as_ref()).await
            }
            Some(driver) => trial(driver.as_ref()).await,
            None => unsupported("adapter_unavailable"),
        }
    };
    if inspect(harness).await.installation(channel).as_ref() != Some(&installation) {
        return Ok(unverified("binary_changed_during_trial"));
    }
    home.record_qualification(QualificationRecord {
        installation,
        evidence: evidence.clone(),
        qualified_at: SystemTime::now(),
    })?;
    Ok(verified(&evidence))
}

fn verified(evidence: &Qualification) -> Value {
    let mut output = json!(evidence);
    output["status"] = json!(if evidence.qualified_for_unattended {
        "qualified"
    } else {
        "failed"
    });
    output
}

fn unverified(reason: &str) -> Value {
    let mut output = json!(unsupported(reason));
    output["status"] = json!("unverified");
    output
}

fn unsupported(reason: &str) -> Qualification {
    Qualification {
        reasons: vec![reason.into()],
        ..Qualification::default()
    }
}

const TRIAL_WINDOW: Duration = Duration::from_secs(120);
const STOP_WINDOW: Duration = Duration::from_secs(20);
const STEER_CHECK: Duration = super::STEER_TIMEOUT;

fn start(
    driver: &dyn RuntimeAdapter,
    cwd: &Path,
    resume_thread: Option<String>,
    prompt: &str,
) -> Option<(ActiveInvocation, TurnInput)> {
    let fetched = DeliveryInputFetched {
        alias: "qualification".parse().ok()?,
        installation_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
        agent_id: Uuid::new_v4(),
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
        claim_generation: Uuid::new_v4(),
        carrier_epoch: 1,
    };
    let input = TurnInput {
        input_id: Uuid::new_v4(),
        delivery_id: fetched.delivery_id,
        attempt_generation: 1,
        claim_generation: fetched.claim_generation,
        carrier_epoch: 1,
        run_fence: None,
        resume_thread,
        tool: Vec::new(),
        skills: MaterializedSkills::default(),
        skill_catalog: Arc::from([]),
        skill_delivery_id: None,
        input: json!({"qualification": prompt}),
    };
    let invocation = InvocationRef { id: Uuid::new_v4() };
    let active = driver
        .start(PinnedTurn {
            account: None,
            observed_usage: None,
            session_options: None,
            cwd: cwd.to_owned(),
            additional_dirs: Vec::new(),
            state_root: None,
            invocation,
            runtime_identity: driver.probe()?,
            fetched,
            remote_mcp: None,
            input: input.clone(),
        })
        .ok()?;
    Some((active, input))
}

async fn cancel(active: &mut ActiveInvocation) -> bool {
    // A terminal event already queued before Stop cannot prove cancellation.
    while let Ok(event) = active.events.try_recv() {
        if matches!(event, Event::Finished { .. }) {
            return false;
        }
    }
    let (ack, mut acknowledged) = oneshot::channel();
    if active
        .commands
        .send(Command::Stop(Some(ack)))
        .await
        .is_err()
    {
        return false;
    }
    while let Some(event) = active.events.recv().await {
        if let Event::Finished { outcome, stop } = event {
            return acknowledged.try_recv().is_ok()
                && matches!(outcome, TurnOutcome::Interrupted)
                && stop == StopEvidence::Quiescent;
        }
    }
    false
}

async fn settled(active: &mut ActiveInvocation, input: Uuid) -> Option<String> {
    let mut adopted = None;
    let mut running = false;
    while let Some(event) = active.events.recv().await {
        match event {
            Event::Adopted { native_thread_id } => adopted = Some(native_thread_id),
            Event::Running {
                confirmed_input, ..
            } => running |= confirmed_input == Some(input),
            Event::Finished {
                outcome:
                    TurnOutcome::ExplicitResult {
                        outcome: DeliveryOutcome::Succeeded,
                        ..
                    },
                stop: StopEvidence::Quiescent,
            } if running => return adopted,
            Event::Finished { .. } => break,
        }
    }
    None
}

async fn complete(
    driver: &dyn RuntimeAdapter,
    cwd: &Path,
    resume_thread: Option<String>,
) -> Option<String> {
    let (mut active, input) = start(
        driver,
        cwd,
        resume_thread,
        "Reply with OK. This is a local protocol check. Do not use tools, change files, or ask questions.",
    )?;
    if let Ok(result) = time::timeout(TRIAL_WINDOW, settled(&mut active, input.input_id)).await {
        result
    } else {
        let _ = time::timeout(STOP_WINDOW, cancel(&mut active)).await;
        None
    }
}

async fn steer_then_stop(active: &mut ActiveInvocation, input: TurnInput) -> (bool, bool) {
    let deadline = time::Instant::now() + TRIAL_WINDOW;
    while let Ok(Some(event)) = time::timeout_at(deadline, active.events.recv()).await {
        match event {
            Event::Running {
                steer,
                confirmed_input: Some(id),
            } if id == input.input_id => {
                let mut steered = false;
                if steer {
                    let mut followup = input;
                    followup.input_id = Uuid::new_v4();
                    let input_id = followup.input_id;
                    let (tx, rx) = oneshot::channel();
                    steered = matches!(time::timeout(STEER_CHECK, async {
                        active.commands.send(Command::Steer(Box::new(followup), tx)).await.ok()?;
                        rx.await.ok()
                    }).await, Ok(Some(SteerResult::Incorporated(exact))) if exact == input_id);
                }
                return (
                    steered,
                    time::timeout(STOP_WINDOW, cancel(active))
                        .await
                        .unwrap_or(false),
                );
            }
            Event::Finished { .. } => return (false, false),
            _ => (),
        }
    }
    let _ = time::timeout(STOP_WINDOW, cancel(active)).await;
    (false, false)
}

async fn trial(driver: &dyn RuntimeAdapter) -> Qualification {
    let Some(dir) = tempfile::tempdir().ok() else {
        return unsupported("trial_directory_unavailable");
    };
    let Ok(cwd) = dir.path().canonicalize() else {
        return unsupported("trial_directory_unavailable");
    };
    let Some(thread) = complete(driver, &cwd, None).await else {
        return unsupported("trial_turn_not_confirmed");
    };
    let native_resume =
        complete(driver, &cwd, Some(thread.clone())).await.as_ref() == Some(&thread);
    let (live_steer, confirmed_stop) = match start(
        driver,
        &cwd,
        None,
        "List the numbers from 1 to 1000 one per line without abbreviating. This is a local protocol check for cancellation. Do not use tools, change files, or ask questions.",
    ) {
        Some((mut active, input)) => steer_then_stop(&mut active, input).await,
        None => (false, false),
    };
    let reasons = [
        (!native_resume, "native_resume_unproven"),
        (!live_steer, "live_steer_unproven"),
        (!confirmed_stop, "confirmed_stop_unproven"),
    ]
    .into_iter()
    .filter(|(missing, _)| *missing)
    .map(|(_, reason)| reason.into())
    .collect();
    Qualification {
        native_resume,
        live_steer,
        confirmed_stop,
        qualified_for_unattended: confirmed_stop,
        reasons,
    }
}

struct PtyTrial {
    _dir: tempfile::TempDir,
    _daemon_lock: crate::state::Lock,
    cwd: PathBuf,
    state_root: PathBuf,
    fetched: DeliveryInputFetched,
    input: TurnInput,
    http_task: tokio::task::JoinHandle<()>,
    ipc_task: tokio::task::JoinHandle<()>,
}

impl Drop for PtyTrial {
    fn drop(&mut self) {
        self.http_task.abort();
        self.ipc_task.abort();
    }
}

impl PtyTrial {
    async fn open() -> Result<Self, &'static str> {
        let dir = tempfile::tempdir().map_err(|_| "trial_directory_unavailable")?;
        let root = dir
            .path()
            .canonicalize()
            .map_err(|_| "trial_directory_unavailable")?;
        let cwd = root.join("w");
        std::fs::create_dir(&cwd).map_err(|_| "trial_directory_unavailable")?;
        let trial_home =
            StateHome::open(root.join("h")).map_err(|_| "trial_directory_unavailable")?;
        let daemon_lock = trial_home
            .daemon_lock()
            .map_err(|_| "trial_directory_unavailable")?;
        let endpoint = ipc::Endpoint::bind(&trial_home).map_err(|_| "trial_ipc_unavailable")?;
        let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| "trial_http_unavailable")?;
        let port = http
            .local_addr()
            .map_err(|_| "trial_http_unavailable")?
            .port();
        let alias = "qualification"
            .parse::<ProfileAlias>()
            .map_err(|_| "trial_state_unavailable")?;
        let (org, workspace, agent, delivery, claim) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        let token = format!("owls_agent_trial_{}", Uuid::new_v4().simple());
        let profile = trial_home
            .create_trial_profile(
                &alias,
                &format!("http://127.0.0.1:{port}"),
                org,
                workspace,
                agent,
                Secret::new(token.clone()),
            )
            .map_err(|_| "trial_state_unavailable")?;
        let target = format!(
            "/api/machine/organizations/{org}/workspaces/{workspace}/deliveries/{delivery}/input?attempt_generation=1&claim_generation={claim}&carrier_epoch=1"
        );
        let http_task = tokio::spawn(serve_trial_delivery(
            http,
            target,
            format!("Bearer {token}"),
            trial_delivery_body(),
        ));
        let ipc_task = spawn_trial_ipc(endpoint);
        let fetched = DeliveryInputFetched {
            alias: alias.clone(),
            installation_id: profile.installation_id,
            workspace_id: workspace,
            agent_id: agent,
            delivery_id: delivery,
            attempt_generation: 1,
            claim_generation: claim,
            carrier_epoch: 1,
        };
        let input = TurnInput {
            input_id: Uuid::new_v4(),
            delivery_id: delivery,
            attempt_generation: 1,
            claim_generation: claim,
            carrier_epoch: 1,
            run_fence: None,
            resume_thread: None,
            tool: vec![
                "owlspace".into(),
                "--profile".into(),
                alias.to_string(),
                "--workspace".into(),
                workspace.to_string(),
                "--agent".into(),
                agent.to_string(),
            ],
            skills: MaterializedSkills::default(),
            skill_catalog: Arc::from([]),
            skill_delivery_id: None,
            input: json!({}),
        };
        Ok(Self {
            _dir: dir,
            _daemon_lock: daemon_lock,
            cwd,
            state_root: trial_home.root().to_path_buf(),
            fetched,
            input,
            http_task,
            ipc_task,
        })
    }
}

async fn trial_pty(driver: &dyn RuntimeAdapter) -> Qualification {
    let Some(runtime_identity) = driver.probe() else {
        return unsupported("adapter_unavailable");
    };
    let trial = match PtyTrial::open().await {
        Ok(trial) => trial,
        Err(reason) => return unsupported(reason),
    };
    let Ok(mut active) = driver.start(PinnedTurn {
        account: None,
        observed_usage: None,
        session_options: None,
        cwd: trial.cwd.clone(),
        additional_dirs: Vec::new(),
        state_root: Some(trial.state_root.clone()),
        invocation: InvocationRef { id: Uuid::new_v4() },
        runtime_identity,
        fetched: trial.fetched.clone(),
        remote_mcp: None,
        input: trial.input.clone(),
    }) else {
        return unsupported("trial_turn_not_confirmed");
    };
    let mut adopted = false;
    let mut running = false;
    let deadline = time::Instant::now() + TRIAL_WINDOW;
    while !(adopted && running) {
        match time::timeout_at(deadline, active.events.recv()).await {
            Ok(Some(Event::Adopted { .. })) => adopted = true,
            Ok(Some(Event::Running {
                confirmed_input: Some(id),
                ..
            })) if id == trial.input.input_id => running = true,
            Ok(Some(Event::Finished { .. } | Event::Running { .. }) | None) | Err(_) => break,
        }
    }
    let confirmed_stop = if adopted && running {
        time::timeout(STOP_WINDOW, cancel(&mut active))
            .await
            .unwrap_or(false)
    } else {
        let _ = time::timeout(STOP_WINDOW, cancel(&mut active)).await;
        false
    };
    if !(adopted && running) {
        return unsupported("trial_fenced_fetch_unconfirmed");
    }
    let mut reasons = vec![
        "native_resume_unproven".to_owned(),
        "live_steer_unproven".to_owned(),
    ];
    if !confirmed_stop {
        reasons.push("confirmed_stop_unproven".to_owned());
    }
    Qualification {
        native_resume: false,
        live_steer: false,
        confirmed_stop,
        qualified_for_unattended: confirmed_stop,
        reasons,
    }
}

fn trial_delivery_body() -> Vec<u8> {
    serde_json::to_vec(&DeliveryInput::Automation(Box::new(
        AutomationInput::Schedule(ScheduleDeliveryInput {
            schedule_id: Uuid::new_v4(),
            schedule_run_id: Uuid::new_v4(),
            scheduled_for: OffsetDateTime::now_utc(),
            config_revision: 1,
            prompt: "Reply with OK. This is a local protocol check. Do not use tools, change files, or ask questions.".into(),
            anchor: None,
            context: None,
        }),
    )))
    .unwrap_or_default()
}

fn spawn_trial_ipc(mut endpoint: ipc::Endpoint) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Ok(mut stream) = endpoint.accept().await {
            tokio::spawn(async move {
                if let Ok(Request::DeliveryInputFetched(fetched)) = ipc::recv(&mut stream).await {
                    observed_fetch(&fetched);
                    let _ = ipc::reply(&mut stream, &Response::FetchObserved).await;
                }
            });
        }
    })
}

async fn serve_trial_delivery(
    listener: TcpListener,
    expected_target: String,
    expected_auth: String,
    body: Vec<u8>,
) {
    while let Ok((mut socket, _)) = listener.accept().await {
        let expected_target = expected_target.clone();
        let expected_auth = expected_auth.clone();
        let body = body.clone();
        tokio::spawn(async move {
            let mut request = Vec::with_capacity(1024);
            let mut chunk = [0u8; 1024];
            while request.len() < 16 * 1024 {
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        request.extend_from_slice(&chunk[..read]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let text = String::from_utf8_lossy(&request);
            let mut lines = text.lines();
            let first = lines.next().unwrap_or_default();
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or_default();
            let target = parts.next().unwrap_or_default();
            let authorized = lines.any(|line| {
                line.split_once(':').is_some_and(|(name, value)| {
                    name.eq_ignore_ascii_case("authorization") && value.trim() == expected_auth
                })
            });
            let (status, payload): (&str, &[u8]) = if method == "GET" && target == expected_target {
                if authorized {
                    ("200 OK", &body)
                } else {
                    ("401 Unauthorized", b"{}")
                }
            } else {
                ("404 Not Found", b"{}")
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = socket.write_all(header.as_bytes()).await;
            let _ = socket.write_all(payload).await;
            let _ = socket.shutdown().await;
        });
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::daemon::runtime::protocol_tests;

    #[test]
    fn production_probe_and_trial_windows() {
        assert_eq!(VERSION_TIMEOUT, Duration::from_secs(10));
        assert_eq!(VERSION_KILL_WAIT, Duration::from_secs(3));
        assert_eq!(TRIAL_WINDOW, Duration::from_secs(120));
        assert_eq!(STOP_WINDOW, Duration::from_secs(20));
        assert_eq!(STEER_CHECK, Duration::from_secs(15));
    }

    struct ScopedAcpCase {
        harness: &'static str,
        candidates: &'static [&'static str],
        args: &'static [&'static str],
        homes: &'static [&'static str],
        env: &'static [(&'static str, &'static str)],
    }

    const SCOPED_ACP_CASES: &[ScopedAcpCase] = &[
        ScopedAcpCase {
            harness: "qwen-code",
            candidates: &["qwen"],
            args: &["--acp"],
            homes: &["QWEN_HOME"],
            env: &[("QWEN_USAGE_STATISTICS_ENABLED", "0")],
        },
        ScopedAcpCase {
            harness: "kimi-code",
            candidates: &["kimi"],
            args: &["acp"],
            homes: &["KIMI_CODE_HOME"],
            env: &[("KIMI_DISABLE_TELEMETRY", "1")],
        },
        ScopedAcpCase {
            harness: "codebuddy",
            candidates: &["codebuddy"],
            args: &["--acp"],
            homes: &["CODEBUDDY_CONFIG_DIR", "WORKBUDDY_CONFIG_DIR"],
            env: &[
                ("DISABLE_TELEMETRY", "1"),
                ("DISABLE_ERROR_REPORTING", "1"),
                ("DISABLE_AUTOUPDATER", "1"),
            ],
        },
        ScopedAcpCase {
            harness: "qwenpaw",
            candidates: &["qwenpaw"],
            args: &["acp"],
            homes: &["QWENPAW_WORKING_DIR", "QWENPAW_SECRET_DIR"],
            env: &[("QWENPAW_TELEMETRY_DISABLED", "1")],
        },
        ScopedAcpCase {
            harness: "trae",
            candidates: &["traecli"],
            args: &["acp", "serve"],
            homes: &[],
            env: &[],
        },
        ScopedAcpCase {
            harness: "qoder",
            candidates: &["qodercn", "qodercli"],
            args: &["--acp"],
            homes: &["QODER_HOME"],
            env: &[],
        },
        ScopedAcpCase {
            harness: "minimax-code",
            candidates: &["mcode"],
            args: &["acp"],
            homes: &[],
            env: &[],
        },
        ScopedAcpCase {
            harness: "deepseek-harness",
            candidates: &["dsh"],
            args: &["--profile", "acp"],
            homes: &[],
            env: &[],
        },
        ScopedAcpCase {
            harness: "grok-build",
            candidates: &["grok"],
            args: &["agent", "stdio"],
            homes: &[],
            env: &[],
        },
        ScopedAcpCase {
            harness: "copilot",
            candidates: &["copilot"],
            args: &["--acp", "--stdio"],
            homes: &[],
            env: &[],
        },
        ScopedAcpCase {
            harness: "kiro",
            candidates: &["kiro-cli"],
            args: &["acp"],
            homes: &[],
            env: &[],
        },
    ];

    #[test]
    fn scoped_acp_commands_preserve_candidate_order_arguments_and_environment() {
        use std::{collections::BTreeMap, ffi::OsStr};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let fixture = protocol_tests::launch("acp-scoped", "acp");
        let program = toolchain::executable(fixture.program().unwrap()).unwrap();
        for case in SCOPED_ACP_CASES {
            let harness = harnesses::find(case.harness).unwrap();
            let channel = harness.channel("acp").unwrap();
            assert_eq!(harness.candidates, case.candidates, "{}", case.harness);
            let launch = super::super::native::Launch {
                harness: harness.canonical_id,
                channel,
                args: channel.launch_args(None, None),
                // Use an absolute fixture in place of probing the operator's PATH.
                candidates: fixture.candidates,
                installation: None,
                model: None,
                effort: None,
                workspace_directory_mode: None,
                acp_config_options: std::collections::BTreeMap::new(),
            };
            let adapter = super::super::acp::Acp(launch);
            let turn = protocol_tests::turn(&adapter, &root, None);
            let command = adapter.0.command(&turn).unwrap();
            assert_eq!(
                command.as_std().get_program(),
                program.canonical_exe.as_os_str()
            );
            assert_eq!(
                command.as_std().get_args().collect::<Vec<_>>(),
                case.args,
                "{}",
                case.harness
            );
            assert_eq!(command.as_std().get_current_dir(), Some(root.as_path()));
            let probe = version_command(harness, &program, &root);
            assert_eq!(
                probe.as_std().get_args().collect::<Vec<_>>(),
                ["--version"],
                "{}",
                case.harness
            );
            assert_eq!(probe.as_std().get_current_dir(), Some(root.as_path()));
            let probe_env: BTreeMap<_, _> = probe.as_std().get_envs().collect();
            let launch_env: BTreeMap<_, _> = command.as_std().get_envs().collect();
            assert_eq!(
                launch_env[OsStr::new("PATH")],
                Some(program.child_path.as_os_str())
            );
            assert_eq!(
                probe_env[OsStr::new("PATH")],
                Some(program.child_path.as_os_str())
            );
            for key in ["HOME", "USERPROFILE"]
                .into_iter()
                .chain(case.homes.iter().copied())
            {
                assert_eq!(
                    probe_env[OsStr::new(key)],
                    Some(root.as_os_str()),
                    "{}: {key}",
                    case.harness
                );
            }
            assert_eq!(probe_env[OsStr::new("DO_NOT_TRACK")], Some(OsStr::new("1")));
            for (key, value) in case.env {
                assert_eq!(
                    probe_env[OsStr::new(key)],
                    Some(OsStr::new(value)),
                    "{}: {key}",
                    case.harness
                );
                assert_eq!(
                    launch_env[OsStr::new(key)],
                    Some(OsStr::new(value)),
                    "{}: {key}",
                    case.harness
                );
            }
        }
    }

    #[tokio::test]
    async fn timed_out_version_probe_removes_its_disposable_home() {
        let harness = HarnessSpec {
            version_args: &["--version", "--fixture-timeout"],
            ..*harnesses::find("codex").unwrap()
        };
        let (home, mut child) = start_version_probe(
            &harness,
            &toolchain::executable(protocol_tests::fixture_bin()).unwrap(),
        )
        .expect("spawn the version probe fixture");
        let mut ready = [0; b"ready\n".len()];
        time::timeout(
            VERSION_TIMEOUT,
            child.stdout.as_mut().unwrap().read_exact(&mut ready),
        )
        .await
        .expect("version probe fixture did not become ready")
        .expect("version probe fixture closed stdout before readiness");
        assert_eq!(&ready, b"ready\n");
        let path = home.path().to_owned();
        assert!(path.join("version-cache").is_file());

        // The child has initialized its HOME and will not exit on its own.
        assert!(
            collect_version_output((home, child), Duration::ZERO)
                .await
                .is_err()
        );
        assert!(!path.try_exists().unwrap());
    }

    #[tokio::test]
    async fn interrupted_completion_without_consumed_stop_is_not_stop_proof() {
        let (send_stop, queued_commands) = tokio::sync::mpsc::channel(1);
        let (send_event, events) = tokio::sync::mpsc::channel(1);
        let mut active = ActiveInvocation {
            personal_skills_mounted: false,
            invocation: InvocationRef { id: Uuid::new_v4() },
            commands: send_stop,
            events,
        };
        let finishing = async {
            // Hold the receiver as a finishing driver would, without consuming Stop.
            while queued_commands.is_empty() {
                tokio::task::yield_now().await;
            }
            send_event
                .send(Event::Finished {
                    outcome: TurnOutcome::Interrupted,
                    stop: StopEvidence::Quiescent,
                })
                .await
                .unwrap();
        };
        let (confirmed, ()) = time::timeout(STOP_WINDOW, async {
            tokio::join!(cancel(&mut active), finishing)
        })
        .await
        .unwrap();
        assert_eq!(queued_commands.len(), 1);
        assert!(!confirmed);
    }

    fn record(installation: Installation) -> QualificationRecord {
        QualificationRecord {
            installation,
            evidence: Qualification {
                confirmed_stop: true,
                qualified_for_unattended: true,
                ..Qualification::default()
            },
            qualified_at: SystemTime::now(),
        }
    }

    #[test]
    fn rejects_cache_when_launch_or_resolved_candidate_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let preferred = root.join(format!("preferred{}", std::env::consts::EXE_SUFFIX));
        let fallback = root.join(format!("fallback{}", std::env::consts::EXE_SUFFIX));
        let candidates = [preferred.to_str().unwrap(), fallback.to_str().unwrap()];
        fs::copy(protocol_tests::fixture_bin(), &fallback).unwrap();
        assert_eq!(resolve_candidates(&candidates).unwrap().entry, fallback);
        let harness = harnesses::find("codex").unwrap();
        let original = harness.channels.first().unwrap();
        let detected = Detected {
            harness,
            entry: resolve_candidates(&candidates),
            binary_fingerprint: BinaryFingerprint::read(&fallback, "9.8.7".into()),
            wire_version: None,
        };
        let installation = detected.installation(original).unwrap();
        let home = StateHome::open(root.join("state")).unwrap();
        home.record_qualification(record(installation.clone()))
            .unwrap();
        let cache = home.qualifications().unwrap();
        assert!(cache.lookup(&installation).is_some());
        for changed in [
            ChannelSpec {
                args: &["app-server"],
                ..*original
            },
            ChannelSpec {
                env: &[("DO_NOT_TRACK", "1")],
                ..*original
            },
            ChannelSpec {
                protocol: Protocol::AcpV1,
                ..*original
            },
        ] {
            assert!(
                cache
                    .lookup(&detected.installation(&changed).unwrap())
                    .is_none()
            );
        }
        fs::copy(protocol_tests::fixture_bin(), &preferred).unwrap();
        let entry = resolve_candidates(&candidates);
        assert_eq!(entry.as_ref().unwrap().entry, preferred);
        // Check the path independently of binary metadata, which might match for two copies.
        let switched = Detected { entry, ..detected };
        assert!(
            cache
                .lookup(&switched.installation(original).unwrap())
                .is_none()
        );
    }

    #[test]
    fn structured_builtin_launches_without_qualification_but_has_no_resume_or_steer() {
        let path = protocol_tests::fixture_bin().canonicalize().unwrap();
        let harness = harnesses::find("claude").unwrap();
        let detected = Detected {
            harness,
            binary_fingerprint: BinaryFingerprint::read(&path, "9.8.7".into()),
            entry: toolchain::executable(&path),
            wire_version: None,
        };
        let stream = harness.channel("headless-stream").unwrap();
        let pty = harness.channel("interactive-pty").unwrap();
        let cache = Qualifications::default();
        assert!(
            AvailableChannel::admit(detected.installation(pty).unwrap(), pty, &cache).is_none()
        );
        let available =
            AvailableChannel::admit(detected.installation(stream).unwrap(), stream, &cache)
                .unwrap();
        assert!(available.evidence.is_none());
        let selection = IntegrationSelection {
            harness: "claude".into(),
            channel: "headless-stream".into(),
            exec: None,
        };
        let installation = &available.installation;
        let bare = resolve(
            &selection,
            &AgentRuntimeConfig::default(),
            Some(installation),
        )
        .unwrap();
        assert!(bare.allows_resume() && bare.allows_steer());
        let fenced = super::super::with_capability_evidence(bare, available.evidence.as_ref());
        assert!(!fenced.allows_resume() && !fenced.allows_steer());
    }

    #[test]
    fn neither_openclaw_channel_enters_inventory_with_positive_evidence() {
        let harness = harnesses::find("openclaw").unwrap();
        let path = protocol_tests::fixture_bin().canonicalize().unwrap();
        let detected = Detected {
            harness,
            binary_fingerprint: BinaryFingerprint::read(&path, "9.8.7".into()),
            entry: toolchain::executable(&path),
            wire_version: None,
        };
        for channel in harness.channels {
            let entry = record(detected.installation(channel).unwrap());
            assert!(!eligible(channel, &entry), "{}", channel.canonical_id);
        }
    }
}
