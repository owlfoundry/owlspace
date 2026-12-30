//! Account RPCs use the same native executable and credential context as a turn.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    future::Future,
    io,
    path::{Path, PathBuf},
    process::Stdio as ProcessStdio,
    sync::Arc,
    time::Duration,
};

use owlspace_client::{ClientError, MachineClient};
use owlspace_types::runtime_accounts::{
    MAX_RUNTIME_ACCOUNT_OBSERVATIONS, ReportRuntimeAccounts, RuntimeAccountLink,
    RuntimeAccountObservation, RuntimeAccountProvider, RuntimeLoginClaim, RuntimeLoginProvider,
    RuntimeLoginUpdate, RuntimeNativeLogin, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::Value;
use tokio::{io::AsyncReadExt, process::Command, sync::watch, time};
use uuid::Uuid;

use super::{
    native::{invalid, scrub},
    process::Tree,
    rpc::Rpc,
    stdio::Stdio,
    toolchain,
};
use crate::{
    daemon::{profile::Refresh, report::Report},
    state::{ProfileState, StateError, StateResult},
};

pub(super) mod acp;
mod antigravity;
pub(super) mod claude;
pub(super) mod codex;
mod copilot;
pub(super) mod grok;
pub(super) mod kimi;
mod kiro;
pub(super) mod minimax;
pub(in crate::daemon) mod observed;
pub(super) mod opencode;
mod qoder;
pub(super) mod qwen;
pub(super) mod trae;

const REQUEST: Duration = Duration::from_secs(5);
const PROBE: Duration = Duration::from_secs(6);
const LOGIN_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(15),
];
async fn json_command(command: Command) -> io::Result<Value> {
    let (status, value) = json_command_status(command).await?;
    if status != 0 {
        return Err(invalid());
    }
    Ok(value)
}

async fn json_command_status(command: Command) -> io::Result<(i32, Value)> {
    let (code, bytes) = account_status_output(command, false).await?;
    Ok((code, serde_json::from_slice(&bytes).map_err(|_| invalid())?))
}

async fn account_status_output(
    mut command: Command,
    use_stderr: bool,
) -> io::Result<(i32, Vec<u8>)> {
    async fn capture(mut output: impl tokio::io::AsyncRead + Unpin) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        (&mut output).take(65_537).read_to_end(&mut bytes).await?;
        if bytes.len() > 65_536 {
            return Err(invalid());
        }
        Ok(bytes)
    }
    time::timeout(PROBE, async {
        command.stdin(ProcessStdio::null());
        let mut tree = Tree::spawn(command, true)?;
        let (stdin, mut stdout, mut stderr) = tree.pipes();
        drop(stdin);
        let mut sink = tokio::io::sink();
        let (bytes, _) = if use_stderr {
            tokio::try_join!(capture(stderr), tokio::io::copy(&mut stdout, &mut sink))?
        } else {
            tokio::try_join!(capture(stdout), tokio::io::copy(&mut stderr, &mut sink))?
        };
        Ok((tree.wait().await?.code().ok_or_else(invalid)?, bytes))
    })
    .await?
}

fn observed_at() -> i64 {
    ::time::OffsetDateTime::now_utc().unix_timestamp()
}

pub(in crate::daemon) struct AccountTarget {
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub slot_id: Option<Uuid>,
    pub model: Option<String>,
    pub program: PathBuf,
    pub runtime_identity: String,
}

fn probe_command(entry: impl AsRef<Path>) -> io::Result<Command> {
    let program = toolchain::executable(entry).ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(program.canonical_exe);
    scrub(&mut command);
    command.env("PATH", program.child_path);
    Ok(command)
}

fn unavailable() -> RuntimeUsage {
    RuntimeUsage {
        status: RuntimeUsageStatus::Unavailable,
        windows: Vec::new(),
        balance: None,
        credits: None,
    }
}

async fn request<T>(
    future: impl Future<Output = Result<T, owlspace_client::ClientError>>,
) -> io::Result<T> {
    time::timeout(REQUEST, future)
        .await?
        .map_err(|_| io::ErrorKind::ConnectionAborted.into())
}

fn valid_user_code(code: &str) -> bool {
    (6..=16).contains(&code.len())
        && code
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-')
}

async fn authenticate(
    program: &Path,
    home: &Path,
    machine: &MachineClient,
    claim: &RuntimeLoginClaim,
) -> io::Result<String> {
    match claim.provider {
        RuntimeLoginProvider::Codex => codex::authenticate(program, home, machine, claim).await,
        RuntimeLoginProvider::KimiCode => {
            kimi::authenticate(program, home, async |challenge| {
                request(machine.update_runtime_login(
                    claim.operation_id,
                    &RuntimeLoginUpdate::Challenge {
                        claim_id: claim.claim_id,
                        challenge,
                    },
                ))
                .await
            })
            .await
        }
    }
}

async fn login(
    machine: &MachineClient,
    state: &ProfileState,
    program: &Path,
    claim: RuntimeLoginClaim,
) {
    let Ok(staging) = state.create_account_staging() else {
        let _ = request(machine.update_runtime_login(
            claim.operation_id,
            &RuntimeLoginUpdate::Failed {
                claim_id: claim.claim_id,
            },
        ))
        .await;
        return;
    };
    let home = staging.path().join("account");
    let mut timer = time::interval_at(time::Instant::now() + REQUEST, REQUEST);
    let auth = authenticate(program, &home, machine, &claim);
    tokio::pin!(auth);
    let deadline = time::sleep(Duration::from_secs(300));
    tokio::pin!(deadline);
    let result = loop {
        tokio::select! {
            () = &mut deadline => return,
            _ = timer.tick() => {
                if !state.runtime_accounts_enabled().unwrap_or(false)
                    || request(machine.update_runtime_login(claim.operation_id, &RuntimeLoginUpdate::Renew { claim_id: claim.claim_id })).await.is_err()
                {
                    return;
                }
            }
            result = &mut auth => break result,
        }
    };
    if let Ok(fingerprint) = result
        && let Ok(pending) =
            state.prepare_runtime_account(claim.operation_id, claim.provider, &staging, fingerprint)
    {
        let update = RuntimeLoginUpdate::Prepared {
            claim_id: claim.claim_id,
        };
        // Reconcile a lost preparation response on the same claim. Only a later
        // directory report proves the slot is installed and makes the operation succeed.
        for _ in 0..2 {
            if !state.runtime_accounts_enabled().unwrap_or(false) {
                return;
            }
            match time::timeout(
                REQUEST,
                machine.update_runtime_login(claim.operation_id, &update),
            )
            .await
            {
                Ok(Ok(())) => {
                    if state.runtime_accounts_enabled().unwrap_or(false)
                        && pending.publish().is_err()
                    {
                        let _ = request(machine.update_runtime_login(
                            claim.operation_id,
                            &RuntimeLoginUpdate::Failed {
                                claim_id: claim.claim_id,
                            },
                        ))
                        .await;
                    }
                    return;
                }
                Err(_) | Ok(Err(ClientError::Transport | ClientError::UnknownCommit)) => {}
                _ => return,
            }
        }
    } else {
        let _ = request(machine.update_runtime_login(
            claim.operation_id,
            &RuntimeLoginUpdate::Failed {
                claim_id: claim.claim_id,
            },
        ))
        .await;
    }
}

struct NativeObservation {
    login: Option<RuntimeNativeLogin>,
    usage: RuntimeUsage,
}

impl NativeObservation {
    fn from_login(login: Option<RuntimeNativeLogin>) -> Self {
        let mut usage = unavailable();
        if login == Some(RuntimeNativeLogin::SignedOut) {
            usage.status = RuntimeUsageStatus::SignedOut;
        }
        Self { login, usage }
    }

    fn from_usage(usage: RuntimeUsage) -> Self {
        let login = match usage.status {
            RuntimeUsageStatus::Available => Some(RuntimeNativeLogin::SignedIn),
            RuntimeUsageStatus::SignedOut => Some(RuntimeNativeLogin::SignedOut),
            RuntimeUsageStatus::Unavailable | RuntimeUsageStatus::Expired => None,
        };
        Self { login, usage }
    }
}

async fn report_native(
    state: &ProfileState,
    report: &Report,
    publication: &mut ReportRuntimeAccounts,
) {
    for (&provider, candidates) in &report.native_candidates {
        if publication.accounts.len() == MAX_RUNTIME_ACCOUNT_OBSERVATIONS
            || !state.runtime_accounts_enabled().unwrap_or(false)
        {
            break;
        }
        let Some(program) = unique_program(candidates) else {
            continue;
        };
        let targets: &[AccountTarget] = if provider == RuntimeAccountProvider::Codex {
            &report.codex_targets
        } else {
            report
                .shared_targets
                .get(&provider)
                .map_or(&[], Vec::as_slice)
        };
        let defaults = || targets.iter().filter(|target| target.slot_id.is_none());
        let from_usage = |usage| (NativeObservation::from_usage(usage), defaults().collect());
        let probe = match provider {
            RuntimeAccountProvider::Codex => {
                codex::inspect_default(program, defaults().next().is_some())
                    .await
                    .map(|observation| (observation, defaults().collect()))
            }
            RuntimeAccountProvider::Claude => claude::native_login(program)
                .await
                .map(|login| (NativeObservation::from_login(login), Vec::new())),
            RuntimeAccountProvider::KimiCode if kimi_web(report) => {
                kimi::usage(program, targets).await
            }
            RuntimeAccountProvider::Antigravity => {
                antigravity::usage(program).await.map(from_usage)
            }
            RuntimeAccountProvider::GrokBuild if defaults().next().is_some() => {
                grok::usage(program, targets)
                    .await
                    .map(|(usage, targets)| (NativeObservation::from_usage(usage), targets))
            }
            RuntimeAccountProvider::Copilot => copilot::usage(program).await.map(from_usage),
            RuntimeAccountProvider::Kiro => kiro::usage(program).await.map(from_usage),
            RuntimeAccountProvider::Qoder => qoder::usage(program).await.map(from_usage),
            _ => continue,
        };
        let Some(slot_id) = state.shared_account_slot(provider) else {
            continue;
        };
        let (observation, linked) =
            probe.unwrap_or_else(|_| (NativeObservation::from_login(None), Vec::new()));
        let available = observation.usage.status == RuntimeUsageStatus::Available;
        publication.accounts.push(RuntimeAccountObservation {
            slot_id,
            provider,
            selectable: false,
            native_login: observation.login,
            alias: None,
            observed_at: observed_at(),
            usage: observation.usage,
        });
        if available {
            link_accounts(
                publication,
                linked
                    .into_iter()
                    .filter(|target| target.slot_id.is_none())
                    .map(|target| (slot_id, target)),
            );
        }
    }
}

fn unique_program(programs: &[PathBuf]) -> Option<&Path> {
    let first = programs.first()?;
    programs
        .iter()
        .all(|program| program == first)
        .then_some(first.as_path())
}

fn kimi_web(report: &Report) -> bool {
    // ACP qualification proves the turn protocol. Kimi's separate native
    // Web device and account contracts were verified starting at 2.9.1.
    report.runtime.first().is_some_and(|report| {
        report.harnesses.iter().any(|harness| {
            harness.harness == RuntimeLoginProvider::KimiCode.harness()
                && harness
                    .version
                    .as_deref()
                    .and_then(|value| semver::Version::parse(value).ok())
                    .is_some_and(|version| version >= semver::Version::new(2, 9, 1))
        })
    })
}

fn login_programs(report: &Report) -> BTreeMap<RuntimeLoginProvider, &Path> {
    report
        .native_candidates
        .iter()
        .filter_map(|(&provider, candidates)| {
            let login = RuntimeLoginProvider::for_account(provider)?;
            if login == RuntimeLoginProvider::KimiCode && !kimi_web(report) {
                return None;
            }
            Some((login, unique_program(candidates)?))
        })
        .collect()
}

fn account_targets(
    report: &Report,
) -> impl Iterator<Item = (RuntimeAccountProvider, &[AccountTarget])> {
    std::iter::once((
        RuntimeAccountProvider::Codex,
        report.codex_targets.as_slice(),
    ))
    .chain(
        report
            .shared_targets
            .iter()
            .map(|(&provider, targets)| (provider, targets.as_slice())),
    )
    .filter(|(provider, _)| provider.supports_local_registration())
}

fn isolated_targets(
    report: &Report,
) -> impl Iterator<Item = (RuntimeAccountProvider, Uuid, &AccountTarget)> {
    account_targets(report).flat_map(|(provider, targets)| {
        targets
            .iter()
            .filter_map(move |target| target.slot_id.map(|slot| (provider, slot, target)))
    })
}

fn pending_publication_slots(slots: &[(Uuid, bool)], enabled: bool) -> Vec<Uuid> {
    slots
        .iter()
        .filter_map(|&(slot, pending)| {
            // Disabled reports only reconcile Web operations. A local v8 assertion
            // must wait until its proof can be sent in the same report.
            (pending && (enabled || slot.get_version_num() != 8)).then_some(slot)
        })
        .collect()
}

async fn report_accounts(
    state: &ProfileState,
    report: &Report,
    programs: &BTreeMap<RuntimeLoginProvider, &Path>,
    observed: &observed::Observed,
    local_slots: Vec<(Uuid, bool)>,
) -> ReportRuntimeAccounts {
    let enabled = state.runtime_accounts_enabled().unwrap_or(false);
    let mut publication = ReportRuntimeAccounts {
        local_registrations: Vec::new(),
        unregistered_slots: state.unregistering_runtime_accounts().unwrap_or_default(),
        binding_version: report.binding_version,
        sequence: 0,
        device_login_providers: programs.keys().copied().collect(),
        enabled,
        accounts: Vec::new(),
        links: Vec::new(),
        unconfirmed_slots: pending_publication_slots(&local_slots, enabled),
    };
    publication
        .unconfirmed_slots
        .retain(|slot| !publication.unregistered_slots.contains(slot));
    if !enabled {
        return publication;
    }
    publication.local_registrations =
        state.pending_local_registrations(&publication.unconfirmed_slots);
    let mut local_programs: BTreeMap<_, _> = account_targets(report)
        .filter_map(|(provider, targets)| {
            let program = match targets.first() {
                Some(first) if targets.iter().all(|target| target.program == first.program) => {
                    first.program.clone()
                }
                Some(_) => return None,
                None => local_program(provider).ok()?,
            };
            Some((provider, program))
        })
        .collect();
    let selected: HashSet<_> = isolated_targets(report)
        .map(|(provider, slot, _)| (provider, slot))
        .collect();
    let mut slots: Vec<_> = local_slots
        .into_iter()
        .filter_map(|(id, _)| state.runtime_account(id).ok().map(|account| (id, account)))
        .filter(|(_, account)| {
            if !report.shared_targets.contains_key(&account.provider)
                && let std::collections::btree_map::Entry::Vacant(entry) =
                    local_programs.entry(account.provider)
                && let Ok(program) = local_program(account.provider)
            {
                entry.insert(program);
            }
            local_programs.contains_key(&account.provider)
        })
        .collect();
    // All enrolled local slots fit the same directory limit. Reserve their
    // selections first, including when comparison rows were enrolled later.
    slots.sort_unstable_by_key(|(slot, account)| {
        (
            !selected.contains(&(account.provider, *slot)),
            std::cmp::Reverse(*slot),
        )
    });
    let proof = report_isolated_slots(slots, &local_programs, &mut publication.accounts).await;
    link_accounts(
        &mut publication,
        isolated_targets(report).filter_map(|(_, slot, target)| {
            let allowed = match proof.get(&slot)? {
                IsolatedModels::Native => true,
                IsolatedModels::Current(model) => target
                    .model
                    .as_ref()
                    .is_none_or(|requested| model == requested),
                IsolatedModels::Kimi(models) => models.allows(target.model.as_deref()),
                IsolatedModels::OpenCode => {
                    target.model.as_deref().is_some_and(opencode::is_go_model)
                }
            };
            allowed.then_some((slot, target))
        }),
    );
    report_native(state, report, &mut publication).await;
    for provider in [
        RuntimeAccountProvider::Claude,
        RuntimeAccountProvider::OpenCode,
        RuntimeAccountProvider::QwenCode,
        RuntimeAccountProvider::Trae,
    ] {
        if let Some(targets) = report.shared_targets.get(&provider) {
            observed.report(provider, targets, &mut publication);
        }
    }
    publication
}

fn link_accounts<'a>(
    publication: &mut ReportRuntimeAccounts,
    targets: impl Iterator<Item = (Uuid, &'a AccountTarget)>,
) {
    let accounts = &publication.accounts;
    publication.links.extend(
        targets
            .filter_map(|(slot_id, target)| {
                accounts
                    .iter()
                    .any(|account| account.slot_id == slot_id)
                    .then_some(RuntimeAccountLink {
                        workspace_id: target.workspace_id,
                        agent_id: target.agent_id,
                        slot_id,
                    })
            })
            .take(256 - publication.links.len()),
    );
}

enum IsolatedModels {
    Native,
    Current(String),
    Kimi(kimi::ManagedModels),
    OpenCode,
}

type IsolatedProbe = (RuntimeAccountObservation, IsolatedModels);

async fn inspect_local(
    provider: RuntimeAccountProvider,
    program: &Path,
    home: &Path,
    usage: bool,
) -> io::Result<(String, RuntimeUsage, IsolatedModels)> {
    let (identity, usage) = match provider {
        RuntimeAccountProvider::Codex => codex::inspect(program, home, usage).await?,
        RuntimeAccountProvider::Claude => claude::inspect(program, home, usage).await?,
        RuntimeAccountProvider::GrokBuild => {
            let (identity, usage, model) = grok::inspect(program, home).await?;
            return Ok((identity, usage, IsolatedModels::Current(model)));
        }
        RuntimeAccountProvider::MiniMaxCode => {
            let (identity, model) = minimax::inspect(program, home).await?;
            return Ok((identity, unavailable(), IsolatedModels::Current(model)));
        }
        RuntimeAccountProvider::QwenCode => {
            let (identity, model) = qwen::inspect(program, home).await?;
            return Ok((identity, unavailable(), IsolatedModels::Current(model)));
        }
        RuntimeAccountProvider::OpenCode => {
            let (identity, usage) = opencode::inspect(program, home, usage).await?;
            return Ok((identity, usage, IsolatedModels::OpenCode));
        }
        RuntimeAccountProvider::KimiCode if !usage => {
            let (identity, _) = kimi::inspect(program, home, None, None).await?;
            (identity, unavailable())
        }
        RuntimeAccountProvider::KimiCode => {
            let (identity, usage, models) = kimi::observe_isolated(program, home).await?;
            return Ok((identity, usage, IsolatedModels::Kimi(models)));
        }
        _ => return Err(invalid()),
    };
    Ok((identity, usage, IsolatedModels::Native))
}

fn local_program(provider: RuntimeAccountProvider) -> StateResult<PathBuf> {
    let harness = crate::harnesses::find(provider.harness())
        .filter(|_| provider.supports_local_registration())
        .ok_or(StateError::InvalidState)?;
    super::native::resolve_candidates(harness.candidates)
        .map(|program| program.entry)
        .ok_or(StateError::InvalidState)
}

/// Allocate a private, stable directory for the selected native runtime.
/// # Errors
/// Returns an error for an unsupported or uninstalled provider or invalid local state.
pub async fn prepare_local_account(
    state: &ProfileState,
    provider: RuntimeAccountProvider,
) -> StateResult<(Uuid, PathBuf)> {
    local_program(provider)?;
    state.prepare_local_account(provider)
}

/// Open the runtime's own interactive login in the reserved local directory.
/// # Errors
/// Returns an error if the slot, optional region, or native login is invalid.
pub async fn login_local_account(
    state: &ProfileState,
    slot: Uuid,
    region: Option<&str>,
) -> StateResult<()> {
    let (provider, home, _slot_lock) = state.local_account_operation(slot, true)?;
    let mut command = probe_command(local_program(provider)?)?;
    command.current_dir(&home);
    if provider != RuntimeAccountProvider::MiniMaxCode && region.is_some() {
        return Err(StateError::InvalidState);
    }
    match provider {
        RuntimeAccountProvider::Codex => {
            codex::isolated(&mut command, &home);
            command.arg("login");
        }
        RuntimeAccountProvider::Claude => {
            claude::isolate(&mut command, &home);
            command.args(["auth", "login"]);
        }
        RuntimeAccountProvider::KimiCode => {
            kimi::isolate(&mut command, &home);
        } // Operator runs /login in the native console.
        RuntimeAccountProvider::GrokBuild => {
            grok::isolate(&mut command, &home);
            command.arg("login");
        }
        RuntimeAccountProvider::MiniMaxCode => {
            minimax::login(&mut command, &home, region.ok_or(StateError::InvalidState)?)?;
        }
        RuntimeAccountProvider::QwenCode => qwen::isolate(&mut command, &home), // Native /auth.
        RuntimeAccountProvider::OpenCode => {
            opencode::isolate(&mut command, &home);
            command.args(["auth", "login", "opencode", "--standalone"]);
        }
        _ => return Err(StateError::InvalidState),
    }
    if !command.kill_on_drop(true).status().await?.success() {
        return Err(StateError::InvalidState);
    }
    Ok(())
}

/// Verify and register the account without requiring account usage.
/// # Errors
/// Returns an error when native identity, route or private state cannot be verified.
pub async fn register_local_account(
    state: &ProfileState,
    slot: Uuid,
) -> StateResult<RuntimeAccountProvider> {
    let (provider, home, _slot_lock) = state.local_account_operation(slot, false)?;
    let program = local_program(provider)?;
    let signature = crate::state::qualifications::BinaryFingerprint::read(&program, String::new())
        .ok_or(StateError::InvalidState)?;
    let (fingerprint, _, _) = inspect_local(provider, &program, &home, false)
        .await
        .map_err(|_| StateError::InvalidState)?;
    if !signature.matches_file(&program) || local_program(provider)? != program {
        return Err(StateError::InvalidState);
    }
    state.confirm_local_account(slot, provider, &home, fingerprint)?;
    Ok(provider)
}

async fn report_isolated_slots(
    slots: Vec<(Uuid, crate::state::NativeAccount)>,
    programs: &BTreeMap<RuntimeAccountProvider, PathBuf>,
    accounts: &mut Vec<RuntimeAccountObservation>,
) -> HashMap<Uuid, IsolatedModels> {
    let mut probes = tokio::task::JoinSet::new();
    let mut proof = HashMap::new();
    for (slot, account) in slots.into_iter().take(32) {
        let provider = account.provider;
        let program = programs[&provider].clone();
        probes.spawn(async move {
            let (identity, usage, models) = inspect_local(provider, &program, &account.home, true)
                .await
                .ok()?;
            (identity == account.fingerprint).then_some((
                RuntimeAccountObservation {
                    slot_id: slot,
                    provider,
                    selectable: true,
                    native_login: None,
                    alias: account.alias,
                    observed_at: observed_at(),
                    usage,
                },
                models,
            ))
        });
        if probes.len() == 4 {
            collect_probe(&mut probes, accounts, &mut proof).await;
        }
    }
    while !probes.is_empty() {
        collect_probe(&mut probes, accounts, &mut proof).await;
    }
    proof
}

fn read_credits(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
    (!whole.is_empty()
        && whole.len() <= 12
        && whole.bytes().all(|b| b.is_ascii_digit())
        && !fraction.is_empty()
        && fraction.len() <= 6
        && fraction.bytes().all(|b| b.is_ascii_digit()))
    .then(|| text.to_owned())
}

async fn native_json(command: Command) -> io::Result<Value> {
    let mut tree = Tree::spawn(command, true)?;
    let (stdin, stdout, mut stderr) = tree.pipes();
    drop(stdin);
    let mut buffer = Vec::new();
    let mut output = stdout.take(128 * 1024 + 1);
    let mut sink = tokio::io::sink();
    tokio::try_join!(
        output.read_to_end(&mut buffer),
        tokio::io::copy(&mut stderr, &mut sink)
    )?;
    if buffer.len() > 128 * 1024 || !tree.wait_success().await? {
        return Err(invalid());
    }
    serde_json::from_slice(&buffer).map_err(|_| invalid())
}

fn reset_timestamp(raw: &str) -> Option<i64> {
    ::time::OffsetDateTime::parse(raw, &::time::format_description::well_known::Rfc3339)
        .ok()
        .map(::time::OffsetDateTime::unix_timestamp)
        .filter(|reset| (0..=253_402_300_799).contains(reset))
}

async fn collect_probe(
    probes: &mut tokio::task::JoinSet<Option<IsolatedProbe>>,
    accounts: &mut Vec<RuntimeAccountObservation>,
    proof: &mut HashMap<Uuid, IsolatedModels>,
) {
    if let Some(Ok(Some((account, models)))) = probes.join_next().await {
        proof.insert(account.slot_id, models);
        accounts.push(account);
    }
}

fn account_probe_delay() -> Duration {
    let jitter = u64::try_from(Uuid::new_v4().as_u128() % 31_000).expect("bounded jitter");
    Duration::from_secs(180) + Duration::from_millis(jitter)
}

fn next_account_probe(web_publication_pending: bool, retries: &mut usize) -> Duration {
    // Web slots need a fresh observation before Core's short publishing lease
    // expires. Keep retrying real probes briefly, then return to the idle cadence.
    if web_publication_pending {
        if let Some(&delay) = LOGIN_RETRY_DELAYS.get(*retries) {
            *retries += 1;
            return delay;
        }
    } else {
        *retries = 0;
    }
    account_probe_delay()
}

#[derive(Default)]
struct LoginClaims {
    signal: Option<(i64, u64)>,
    checked: bool,
    retries: usize,
    retry_at: Option<time::Instant>,
}

impl LoginClaims {
    async fn check(
        &mut self,
        machine: &MachineClient,
        signal: (i64, u64),
    ) -> Option<RuntimeLoginClaim> {
        if self.signal != Some(signal) {
            *self = Self {
                signal: Some(signal),
                ..Self::default()
            };
        }
        if self.checked
            || self.retries > LOGIN_RETRY_DELAYS.len()
            || self.retry_at.is_some_and(|at| time::Instant::now() < at)
        {
            return None;
        }
        self.retry_at = None;
        let retry = match time::timeout(REQUEST, machine.claim_runtime_login()).await {
            Ok(Ok(claim)) => {
                self.checked = true;
                return claim;
            }
            // The Core claims only a pending operation. A lost response cannot
            // cause a second local login for the same claim.
            Err(_)
            | Ok(Err(
                ClientError::Transport | ClientError::UnknownCommit | ClientError::RateLimited,
            )) => true,
            Ok(Err(ClientError::HttpStatus(status))) => status.is_server_error(),
            Ok(Err(_)) => false,
        };
        if retry {
            self.retry_at = LOGIN_RETRY_DELAYS
                .get(self.retries)
                .map(|delay| time::Instant::now() + *delay);
            self.retries += 1;
        } else {
            self.retries = LOGIN_RETRY_DELAYS.len() + 1;
        }
        None
    }
}

fn read_report(
    reports: &mut watch::Receiver<Option<Arc<Report>>>,
    probe: bool,
) -> (Option<Arc<Report>>, bool) {
    // A refresh or timer can win the select while a report is also ready.
    // Read the snapshot and its unseen bit together so consuming it always schedules a probe.
    let report = reports.borrow_and_update();
    (report.clone(), probe || report.has_changed())
}

pub(in crate::daemon) async fn publish(
    machine: MachineClient,
    state: ProfileState,
    mut reports: watch::Receiver<Option<Arc<Report>>>,
    mut refresh: watch::Receiver<Refresh>,
    observed: observed::Observed,
) {
    let mut probe_at = time::Instant::now() + account_probe_delay();
    let mut probe = true;
    let mut claims = LoginClaims::default();
    let mut publication_retries = 0;
    let mut cleared = None;
    let mut logins = tokio::task::JoinSet::new();
    loop {
        let connection = refresh.borrow_and_update().connection_generation;
        let (report, should_probe) = read_report(&mut reports, probe);
        probe = should_probe;
        let mut web_publication_pending = false;
        if state.runtime_accounts_configured()
            && let Some(report) = report
        {
            let enabled = state.runtime_accounts_enabled().unwrap_or(false);
            let programs = if enabled {
                login_programs(&report)
            } else {
                BTreeMap::new()
            };
            if programs.is_empty() {
                claims = LoginClaims::default();
            } else if logins.is_empty()
                && let Some(claim) = claims
                    .check(&machine, (report.binding_version, connection))
                    .await
                && let Some(program) = programs.get(&claim.provider)
            {
                let (machine, state, program) =
                    (machine.clone(), state.clone(), program.to_path_buf());
                logins.spawn(async move { login(&machine, &state, &program, claim).await });
            }
            let slots = state.runtime_account_slots().unwrap_or_default();
            if probe
                && (enabled
                    || cleared != Some(report.binding_version)
                    || slots.iter().any(|(_, pending)| *pending)
                    || state
                        .unregistering_runtime_accounts()
                        .is_ok_and(|slots| !slots.is_empty()))
            {
                let mut input = report_accounts(&state, &report, &programs, &observed, slots).await;
                web_publication_pending = input
                    .unconfirmed_slots
                    .iter()
                    .any(|slot| slot.get_version_num() != 8);
                if enabled != state.runtime_accounts_enabled().unwrap_or(false) {
                    continue;
                }
                if let Ok(sequence) = state.next_runtime_account_sequence() {
                    input.sequence = sequence;
                    if let Ok(receipt) = request(machine.put_runtime_accounts(&input)).await
                        && state
                            .apply_runtime_account_receipt(
                                &input.unconfirmed_slots,
                                &input.unregistered_slots,
                                receipt,
                            )
                            .is_ok()
                    {
                        cleared = (!enabled).then_some(report.binding_version);
                        if web_publication_pending {
                            web_publication_pending =
                                state.runtime_account_slots().map_or(true, |slots| {
                                    slots.iter().any(|(slot, pending)| {
                                        *pending && slot.get_version_num() != 8
                                    })
                                });
                        }
                    }
                }
            }
        } else {
            claims = LoginClaims::default();
        }
        if probe {
            probe_at = time::Instant::now()
                + next_account_probe(web_publication_pending, &mut publication_retries);
        }
        probe = false;
        let claim_at = claims.retry_at;
        tokio::select! {
            changed = reports.changed() => {
                if changed.is_err() { return; }
                probe = true;
            },
            changed = refresh.changed() => if changed.is_err() { return },
            _ = logins.join_next(), if !logins.is_empty() => {
                claims = LoginClaims::default();
                publication_retries = 0;
                probe = true;
            },
            () = time::sleep_until(claim_at.unwrap_or(probe_at)), if claim_at.is_some() => {},
            () = time::sleep_until(probe_at) => probe = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::{
        Json, Router,
        http::StatusCode,
        response::IntoResponse,
        routing::{post, put},
    };
    use owlspace_client::{MachineCredential, OwlSpaceClient};
    use owlspace_types::runtime_accounts::RuntimeAccountReportReceipt;
    use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};

    use super::*;
    use crate::state::{CredentialBackend, StateHome, tests::write_profile};

    fn account_profile(dir: &tempfile::TempDir) -> ProfileState {
        let home = StateHome::open(dir.path().canonicalize().unwrap().join("state")).unwrap();
        let state = write_profile(&home, CredentialBackend::File);
        state.set_runtime_accounts(true).unwrap();
        state
    }

    async fn account_server(mock: Router) -> (MachineClient, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let machine = OwlSpaceClient::new(&origin)
            .unwrap()
            .machine(MachineCredential::new("fixture-machine").unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        (machine, server)
    }

    fn account_report(binding_version: i64, program: &Path) -> Report {
        Report {
            runtime: Vec::new(),
            binding_version,
            native_candidates: BTreeMap::from([(
                RuntimeAccountProvider::Codex,
                vec![program.to_path_buf()],
            )]),
            codex_targets: Vec::new(),
            shared_targets: BTreeMap::new(),
            directories: crate::daemon::folders::DirectoryInventory::default(),
            unavailable: 0,
        }
    }

    #[test]
    fn disabled_reporting_leaves_pending_local_assertions_for_reenable() {
        let local = uuid::Builder::from_custom_bytes(*Uuid::new_v4().as_bytes()).into_uuid();
        let web = Uuid::parse_str("12345678-1234-7000-8000-123456789abc").unwrap();
        let active = Uuid::new_v4();
        let slots = [(local, true), (web, true), (active, false)];
        assert_eq!(pending_publication_slots(&slots, false), [web]);
        assert_eq!(pending_publication_slots(&slots, true), [local, web]);
    }

    #[test]
    fn a_report_arriving_on_a_non_probe_wakeup_still_requires_a_probe() {
        let report = |version| Arc::new(account_report(version, Path::new("unused-login-program")));
        let (reports, mut rx) = watch::channel(Some(report(1)));
        assert!(read_report(&mut rx, true).1);
        assert!(!read_report(&mut rx, false).1);

        // A refresh can wake the loop instead of reports.changed(). A manual
        // reload can also publish a new snapshot at the same binding version.
        for version in [2, 2] {
            let latest = report(version);
            reports.send_replace(Some(latest.clone()));
            let (snapshot, probe) = read_report(&mut rx, false);
            assert!(probe, "an unread report was consumed without a probe");
            assert!(Arc::ptr_eq(&snapshot.unwrap(), &latest));
            assert!(!read_report(&mut rx, false).1);
        }
    }

    #[tokio::test]
    async fn idle_account_probes_outlive_hibernation_and_login_claims_follow_signals() {
        async fn receive(
            event: &mut mpsc::UnboundedReceiver<(&'static str, time::Instant)>,
            expected: &str,
        ) -> time::Instant {
            let (kind, at) = time::timeout(Duration::from_secs(2), event.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(kind, expected);
            at
        }

        let temp = tempfile::tempdir().unwrap();
        let state = account_profile(&temp);
        let (events, mut event) = mpsc::unbounded_channel();
        let claims = events.clone();
        let mock = Router::new()
            .route(
                "/api/machine/runtime-logins/claim",
                post(move || async move {
                    claims.send(("claim", time::Instant::now())).unwrap();
                    Json(Value::Null)
                }),
            )
            .route(
                "/api/machine/runtime-accounts",
                put(move || async move {
                    events.send(("probe", time::Instant::now())).unwrap();
                    Json(RuntimeAccountReportReceipt::default())
                }),
            );
        let (machine, server) = account_server(mock).await;
        let report = |version| Arc::new(account_report(version, Path::new("unused-login-program")));
        let (reports, rx) = watch::channel(Some(report(1)));
        let (refresh, refresh_rx) = watch::channel(Refresh::default());
        let publisher = tokio::spawn(publish(
            machine,
            state,
            rx,
            refresh_rx,
            observed::Observed::default(),
        ));
        receive(&mut event, "claim").await;
        let first_probe = receive(&mut event, "probe").await;
        // Let the response finish before jumping over the former 60s interval.
        time::sleep(Duration::from_millis(25)).await;
        time::pause();
        time::advance(Duration::from_secs(60)).await;
        time::advance(Duration::from_secs(60)).await;
        assert!(event.try_recv().is_err());
        time::advance(Duration::from_secs(92)).await;
        time::resume();
        let second_probe = receive(&mut event, "probe").await;
        assert!(second_probe.duration_since(first_probe) > Duration::from_secs(120));
        assert!(second_probe.duration_since(first_probe) < Duration::from_secs(215));
        assert!((0..64).all(|_| {
            (Duration::from_secs(180)..Duration::from_secs(211)).contains(&account_probe_delay())
        }));

        assert!(reports.send(Some(report(2))).is_ok());
        receive(&mut event, "claim").await;
        receive(&mut event, "probe").await;
        Refresh::on_connect(&refresh);
        receive(&mut event, "claim").await;
        drop(reports);
        publisher.await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn login_claim_retries_a_transient_error_without_a_new_signal() {
        let temp = tempfile::tempdir().unwrap();
        let state = account_profile(&temp);
        let attempt = Arc::new(AtomicUsize::new(0));
        let operation_id = Uuid::new_v4();
        let claim_id = Uuid::new_v4();
        let (sent, mut updates) = mpsc::unbounded_channel();
        let mock = Router::new()
            .route(
                "/api/machine/runtime-logins/claim",
                post(move || async move {
                    match attempt.fetch_add(1, Ordering::Relaxed) {
                        0 => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                        1 => Json(Some(RuntimeLoginClaim {
                            provider: RuntimeLoginProvider::Codex,
                            operation_id,
                            claim_id,
                        }))
                        .into_response(),
                        _ => Json(Value::Null).into_response(),
                    }
                }),
            )
            .route(
                "/api/machine/runtime-logins/{operation}",
                put(move |Json(update): Json<RuntimeLoginUpdate>| async move {
                    sent.send(update).unwrap();
                    StatusCode::NO_CONTENT
                }),
            )
            .route(
                "/api/machine/runtime-accounts",
                put(|| async { Json(RuntimeAccountReportReceipt::default()) }),
            );
        let (machine, server) = account_server(mock).await;
        // A missing executable makes the worker acknowledge the claim with Failed.
        let report = Arc::new(account_report(1, &temp.path().join("missing-program")));
        let (reports, rx) = watch::channel(Some(report));
        let (_refresh, refresh_rx) = watch::channel(Refresh::default());
        let publisher = tokio::spawn(publish(
            machine,
            state,
            rx,
            refresh_rx,
            observed::Observed::default(),
        ));
        let update = time::timeout(Duration::from_secs(20), updates.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(update, RuntimeLoginUpdate::Failed { claim_id: id } if id == claim_id));
        drop(reports);
        publisher.await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn pending_web_login_retries_a_failed_publication_before_the_lease_expires() {
        use crate::daemon::runtime::protocol_tests::fixture_bin;

        let temp = tempfile::tempdir().unwrap();
        let state = account_profile(&temp);
        let slot = Uuid::new_v4();
        let staging = state.create_account_staging().unwrap();
        let home = staging.path().join("account");
        std::fs::write(home.join("fixture-auth"), "alternate").unwrap();
        let program = fixture_bin();
        let (identity, _) = codex::inspect(program, &home, false).await.unwrap();
        // Start with the same persisted Pending slot as a completed Web login.
        state
            .prepare_runtime_account(slot, RuntimeLoginProvider::Codex, &staging, identity)
            .unwrap()
            .publish()
            .unwrap();
        let (sent, mut received) = mpsc::unbounded_channel();
        let attempt = Arc::new(AtomicUsize::new(0));
        let mock = Router::new()
            .route(
                "/api/machine/runtime-logins/claim",
                post(|| async { Json(Value::Null) }),
            )
            .route(
                "/api/machine/runtime-accounts",
                put(
                    move |Json(report): Json<ReportRuntimeAccounts>| async move {
                        sent.send((time::Instant::now(), report)).unwrap();
                        if attempt.fetch_add(1, Ordering::Relaxed) == 0 {
                            return StatusCode::SERVICE_UNAVAILABLE.into_response();
                        }
                        Json(RuntimeAccountReportReceipt {
                            confirmed_slots: vec![slot],
                            ..Default::default()
                        })
                        .into_response()
                    },
                ),
            );
        let (machine, server) = account_server(mock).await;
        let mut report = account_report(1, program);
        report.codex_targets.push(AccountTarget {
            workspace_id: Uuid::new_v4(),
            agent_id: Uuid::new_v4(),
            slot_id: Some(slot),
            model: None,
            program: program.to_path_buf(),
            runtime_identity: String::new(),
        });
        let (reports, rx) = watch::channel(Some(Arc::new(report)));
        let (_refresh, refresh_rx) = watch::channel(Refresh::default());
        let publisher = tokio::spawn(publish(
            machine,
            state.clone(),
            rx,
            refresh_rx,
            observed::Observed::default(),
        ));
        let (first, initial) = time::timeout(Duration::from_secs(12), received.recv())
            .await
            .unwrap()
            .unwrap();
        let (next, retry) = time::timeout(Duration::from_secs(20), received.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(next.duration_since(first) < Duration::from_secs(90));
        assert!(retry.sequence > initial.sequence);
        for report in [initial, retry] {
            assert_eq!(report.unconfirmed_slots, [slot]);
            assert!(
                report
                    .accounts
                    .iter()
                    .any(|a| a.slot_id == slot && a.selectable)
            );
        }
        time::timeout(Duration::from_secs(2), async {
            while state.runtime_account_slots().unwrap() != [(slot, false)] {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        time::pause();
        time::advance(Duration::from_secs(30)).await;
        time::resume();
        assert!(received.try_recv().is_err());
        drop(reports);
        publisher.await.unwrap();
        server.abort();
    }

    #[tokio::test]
    async fn codex_native_readback_uses_isolated_home_and_only_reports_usage() {
        use crate::daemon::runtime::protocol_tests::fixture_bin;

        let home = tempfile::tempdir().unwrap();
        std::fs::write(home.path().join("fixture-auth"), "alternate").unwrap();
        let (identity, value) = codex::inspect(fixture_bin(), home.path(), true)
            .await
            .unwrap();
        assert_eq!(
            identity,
            hex::encode(Sha256::digest(b"fixture-alternate@example.test"))
        );
        assert_eq!(value.windows[0].used_percent, Some(82.0));
        assert!(
            !serde_json::to_string(&value)
                .unwrap()
                .contains("example.test")
        );
    }
}
