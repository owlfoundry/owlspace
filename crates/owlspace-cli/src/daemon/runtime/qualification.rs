use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime},
};

use owlspace_types::{
    dispatch::DeliveryOutcome,
    fleet::{AgentRuntimeConfig, DetectedHarness},
};
use serde_json::{Value, json};
use tokio::{io::AsyncReadExt, process, sync::oneshot, task::JoinSet, time};
use uuid::Uuid;

use crate::{
    daemon::ipc::DeliveryInputFetched,
    state::{
        StateHome, StateResult,
        integrations::{HARNESS_CHANNELS, IntegrationSelection},
        qualifications::{
            BinaryFingerprint, Installation, Qualification, QualificationRecord, Qualifications,
        },
    },
};

use super::{
    ActiveInvocation, Command, Event, InvocationRef, PinnedTurn, RuntimeAdapter, SteerResult,
    StopEvidence, TurnInput, TurnOutcome,
    native::{executable, scrub},
    resolve,
};

fn binary(harness: &str) -> &str {
    match harness {
        "cursor" => "cursor-agent",
        "agy" | "antigravity" => "agy",
        _ => harness,
    }
}

struct Detected {
    harness: &'static str,
    channels: &'static [&'static str],
    entry: Option<PathBuf>,
    binary_fingerprint: Option<BinaryFingerprint>,
    wire_version: Option<String>,
}

impl Detected {
    fn unverified_reason(&self) -> &'static str {
        if self.harness == "exec" {
            "explicit_local_exec"
        } else if self.entry.is_none() {
            "binary_missing"
        } else if self.binary_fingerprint.is_none() {
            "version_unverified"
        } else {
            "trial_required"
        }
    }

    fn installation(&self, channel: &str) -> Option<Installation> {
        let canonical = IntegrationSelection {
            harness: self.harness.into(),
            channel: channel.into(),
            exec: None,
        }
        .canonical();
        Some(Installation {
            harness: canonical.harness,
            channel: canonical.channel,
            binary_canonical_path: self.entry.clone()?,
            binary_fingerprint: self.binary_fingerprint.clone()?,
        })
    }
}

async fn version(path: &Path) -> Option<String> {
    let mut command = process::Command::new(path);
    scrub(&mut command);
    // Even a version-only entry point can initialize caches (Codex does). Point
    // state roots at an existing non-directory so no home tree is initialized.
    for name in [
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "CODEX_HOME",
        "CLAUDE_CONFIG_DIR",
        "OPENCLAW_HOME",
        "OPENCLAW_STATE_DIR",
        "PI_CODING_AGENT_DIR",
    ] {
        command.env(name, path);
    }
    time::timeout(Duration::from_secs(2), async {
        let mut child = command
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(513)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if bytes.len() > 512 || !child.wait().await.ok()?.success() {
            return None;
        }
        let raw = String::from_utf8(bytes).ok()?;
        let raw = raw.trim();
        wire_version(raw)?;
        Some(raw.to_owned())
    })
    .await
    .ok()
    .flatten()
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

async fn inspect(harness: &'static str, channels: &'static [&'static str]) -> Detected {
    let entry = (harness != "exec")
        .then(|| executable(binary(harness)))
        .flatten();
    let mut wire = None;
    let mut fingerprint = None;
    if let Some(path) = &entry
        && let Some(before) = BinaryFingerprint::read(path, String::new())
        && let Some(raw) = version(path).await
        && before.matches_file(path)
        && executable(binary(harness)).as_ref() == Some(path)
    {
        wire = wire_version(&raw).map(ToOwned::to_owned);
        fingerprint = Some(BinaryFingerprint {
            version: raw,
            ..before
        });
    }
    Detected {
        harness,
        channels,
        entry,
        binary_fingerprint: fingerprint,
        wire_version: wire,
    }
}

async fn installations() -> Vec<Detected> {
    let mut pending = JoinSet::new();
    for &(harness, channels) in HARNESS_CHANNELS {
        if harness != "agy" {
            pending.spawn(inspect(harness, channels));
        }
    }
    let mut results = Vec::new();
    while let Some(result) = pending.join_next().await {
        if let Ok(result) = result {
            results.push(result);
        }
    }
    // Preserve the registry's fallback order, independent of version command timing.
    results.sort_unstable_by_key(|item| {
        HARNESS_CHANNELS
            .iter()
            .position(|(h, _)| *h == item.harness)
    });
    results
}

/// Session-free inventory including cached capability evidence.
///
/// # Errors
/// Rejects an invalid or inaccessible qualification store.
pub async fn discover(home: &StateHome) -> StateResult<Value> {
    let cache = home.qualifications()?;
    let mut results = installations().await.into_iter().map(|item| {
        let qualifications: Vec<_> = item.channels.iter().filter(|&&channel| channel != "gateway").map(|channel| {
            let record = item.installation(channel).and_then(|installation| cache.lookup(&installation));
            let evidence = record.map_or_else(
                || unverified(item.unverified_reason()),
                |record| verified(&record.evidence),
            );
            json!({"channel": channel, "evidence": evidence, "qualified_at": record.map(|record| record.qualified_at)})
        }).collect();
        json!({"harness": item.harness, "installed": item.entry.is_some(), "entry_point": item.entry, "version": item.wire_version,
            "candidate_channels": item.channels, "qualifications": qualifications, "custom": item.harness == "exec"})
    }).collect::<Vec<_>>();
    results.sort_unstable_by(|a, b| a["harness"].as_str().cmp(&b["harness"].as_str()));
    Ok(json!({"harnesses": results}))
}

#[derive(Clone, Default, Eq, PartialEq)]
pub(in crate::daemon) struct Inventory {
    detected: Vec<DetectedHarness>,
    qualified: Vec<QualificationRecord>,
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
                .channels
                .iter()
                .filter(|&&channel| channel != "gateway")
                .filter_map(|&channel| {
                    let installation = item.installation(channel)?;
                    let record = cache.lookup(&installation)?;
                    eligible(record).then(|| {
                        inventory.qualified.push(record.clone());
                        channel.to_owned()
                    })
                })
                .collect();
            inventory.detected.push(DetectedHarness {
                harness: item.harness.into(),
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
                    .retain(|channel| self.capabilities(name, channel).is_some());
                harness
            })
            .collect()
    }

    pub(in crate::daemon) fn capabilities(
        &self,
        harness: &str,
        channel: &str,
    ) -> Option<&Qualification> {
        self.qualified
            .iter()
            .find(|record| {
                let installation = &record.installation;
                installation.harness == harness
                    && installation.channel == channel
                    && installation
                        .binary_fingerprint
                        .matches_file(&installation.binary_canonical_path)
                    && executable(binary(harness)).as_ref()
                        == Some(&installation.binary_canonical_path)
            })
            .map(|record| &record.evidence)
    }
}

fn eligible(record: &QualificationRecord) -> bool {
    record.evidence.qualified_for_unattended
        && record.evidence.confirmed_stop
        && record.installation.channel != "gateway-ws"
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
    let selection = selection.canonical();
    selection.validate()?;
    let &(harness, channels) = HARNESS_CHANNELS
        .iter()
        .find(|(harness, _)| *harness == selection.harness)
        .ok_or(crate::state::StateError::InvalidState)?;
    let adapter = resolve(&selection, &AgentRuntimeConfig::default());
    let detected = inspect(harness, channels).await;
    let Some(installation) = detected.installation(&selection.channel) else {
        return Ok(unverified(detected.unverified_reason()));
    };
    let cache = home.qualifications()?;
    if !exercise {
        return Ok(cache.lookup(&installation).map_or_else(
            || unverified("trial_required"),
            |record| verified(&record.evidence),
        ));
    }
    let evidence = match selection.channel.as_str() {
        "gateway-ws" => unsupported("openclaw_remote_writer_quiescence_unproven"),
        "interactive-pty" | "one-shot" => unsupported("fenced_delivery_required_for_qualification"),
        _ => match adapter {
            Some(driver) => trial(driver.as_ref()).await,
            None => unsupported("adapter_unavailable"),
        },
    };
    if inspect(harness, channels)
        .await
        .installation(&selection.channel)
        .as_ref()
        != Some(&installation)
    {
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

const TRIAL_WINDOW: Duration = Duration::from_secs(30);
const STOP_WINDOW: Duration = Duration::from_secs(6);

fn start(
    driver: &dyn RuntimeAdapter,
    cwd: &Path,
    resume_thread: Option<String>,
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
        input: json!({"qualification": "Reply with OK. This is a local protocol check. Do not use tools, change files, or ask questions."}),
    };
    let invocation = InvocationRef { id: Uuid::new_v4() };
    let active = driver
        .start(PinnedTurn {
            cwd: cwd.to_owned(),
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
    if active.commands.send(Command::Stop).await.is_err() {
        return false;
    }
    while let Some(event) = active.events.recv().await {
        if let Event::Finished { outcome, stop } = event {
            return matches!(outcome, TurnOutcome::Interrupted) && stop == StopEvidence::Quiescent;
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
    let (mut active, input) = start(driver, cwd, resume_thread)?;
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
                    steered = matches!(time::timeout(Duration::from_secs(3), async {
                        active.commands.send(Command::Steer(followup, tx)).await.ok()?;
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
    let (live_steer, confirmed_stop) = match start(driver, &cwd, None) {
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
