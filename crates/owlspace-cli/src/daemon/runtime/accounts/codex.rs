//! Codex app-server account, device login, and quota evidence.

use std::{io, path::Path, time::Duration};

use owlspace_client::MachineClient;
use owlspace_types::runtime_accounts::{
    RuntimeDeviceChallenge, RuntimeDevicePage, RuntimeLoginClaim, RuntimeLoginUpdate,
    RuntimeNativeLogin, RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};
use uuid::Uuid;

use super::{
    NativeObservation, PROBE, account_status_output, invalid, probe_command, read_credits, request,
    unavailable, valid_user_code,
};
use crate::daemon::runtime::{rpc::Rpc, stdio::Stdio};

const DEVICE_URL: &str = "https://auth.openai.com/codex/device";
const CODEX_OVERRIDES: &[&str] = &[
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_ORG_ID",
    "OPENAI_PROJECT_ID",
    "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    "CODEX_CHATGPT_BASE_URL",
    "CODEX_OPENAI_BASE_URL",
];

pub(in crate::daemon::runtime) fn isolated(command: &mut Command, home: &Path) {
    // The file backend is scoped to CODEX_HOME; keychain entries and ambient API
    // keys are shared by the OS user and cannot participate in an isolated slot.
    for key in CODEX_OVERRIDES {
        command.env_remove(key);
    }
    command
        .env("CODEX_HOME", home)
        .env_remove("CODEX_USE_KEYRING")
        .args([
            "-c",
            "cli_auth_credentials_store=\"file\"",
            "-c",
            "forced_login_method=\"chatgpt\"",
            "-c",
            "model_provider=\"openai\"",
        ]);
}

pub(in crate::daemon::runtime) async fn initialize(
    rpc: &mut Rpc,
    experimental: bool,
) -> io::Result<()> {
    let capabilities = if experimental {
        json!({"experimentalApi":true})
    } else {
        Value::Null
    };
    let id = rpc.request("initialize", json!({"clientInfo":{"name":"owlspace","version":env!("CARGO_PKG_VERSION")},"capabilities":capabilities})).await?;
    let initialized = rpc.reply(id, |_| None).await?;
    if !initialized["userAgent"].is_string() {
        return Err(invalid());
    }
    rpc.notify("initialized", None).await
}

async fn codex_account(rpc: &mut Rpc) -> io::Result<(Value, bool)> {
    let id = rpc
        .request("account/read", json!({"refreshToken":false}))
        .await?;
    let mut reply = rpc.reply(id, |_| None).await?;
    let requires_auth = reply["requiresOpenaiAuth"] == true;
    let account = reply.get_mut("account").ok_or_else(invalid)?.take();
    Ok((account, requires_auth))
}

pub(in crate::daemon::runtime) async fn fingerprint(rpc: &mut Rpc) -> io::Result<String> {
    codex_fingerprint(&codex_account(rpc).await?.0).ok_or_else(invalid)
}

fn codex_fingerprint(account: &Value) -> Option<String> {
    let email = account["email"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 254)?;
    (account["type"] == "chatgpt").then(|| hex::encode(Sha256::digest(email.as_bytes())))
}

fn app_server(program: &Path, home: &Path) -> io::Result<Rpc> {
    let mut command = probe_command(program)?;
    command
        .current_dir(home)
        .args(["app-server", "--listen", "stdio://"]);
    isolated(&mut command, home);
    Ok(Rpc::new(Stdio::spawn(command)?, false))
}

fn read_window(frame: &Value, bucket: RuntimeQuotaBucket) -> Option<RuntimeQuotaWindow> {
    let used_percent = frame["usedPercent"]
        .as_f64()
        .filter(|p| (0.0..=100.0).contains(p))?;
    Some(RuntimeQuotaWindow {
        bucket: Some(bucket),
        used_percent: Some(used_percent),
        duration_minutes: frame["windowDurationMins"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=525_600).contains(n)),
        resets_at: frame["resetsAt"]
            .as_i64()
            .filter(|n| (0..=253_402_300_799).contains(n)),
    })
}

fn codex_bucket(id: &str, snapshot: &Value) -> RuntimeQuotaBucket {
    match id {
        "codex" => return RuntimeQuotaBucket::Codex,
        "codex_bengalfox" => return RuntimeQuotaBucket::CodexSpark,
        "gpt-reserve" | "gpt_reserve" => return RuntimeQuotaBucket::CodexReserve,
        "codex_other" => return RuntimeQuotaBucket::CodexOther,
        _ => {}
    }
    // Pass known public model/pool names through a closed vocabulary. Upstream
    // free-form names and opaque IDs are never included in the observation.
    for field in ["limitName", "normalModelSlug"] {
        if let Some(name) = snapshot[field].as_str() {
            if name.eq_ignore_ascii_case("GPT-5.3-Codex-Spark") {
                return RuntimeQuotaBucket::CodexSpark;
            }
            if name.eq_ignore_ascii_case("gpt-reserve") {
                return RuntimeQuotaBucket::CodexReserve;
            }
        }
    }
    RuntimeQuotaBucket::CodexAdditional
}

fn bucket_windows<'a>(
    id: &str,
    snapshot: &'a Value,
) -> impl Iterator<Item = RuntimeQuotaWindow> + use<'a> {
    let bucket = codex_bucket(id, snapshot);
    ["primary", "secondary"]
        .into_iter()
        .filter_map(move |key| read_window(&snapshot[key], bucket))
}

fn limited_credits(snapshot: &Value) -> Option<String> {
    let credits = &snapshot["credits"];
    (credits["unlimited"] == false)
        .then(|| read_credits(&credits["balance"]))
        .flatten()
}

fn rate_limits(frame: &Value) -> RuntimeUsage {
    let legacy = &frame["rateLimits"];
    let legacy_id = legacy["limitId"].as_str().unwrap_or("codex");
    let by_id = frame["rateLimitsByLimitId"].as_object();
    let primary = by_id.and_then(|map| map.get(legacy_id));
    let bucket = codex_bucket(legacy_id, primary.unwrap_or(legacy));
    let mut windows: Vec<_> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            primary
                .and_then(|snapshot| read_window(&snapshot[key], bucket))
                .or_else(|| read_window(&legacy[key], bucket))
        })
        .collect();
    if let Some(map) = by_id {
        windows.extend(
            map.iter()
                .filter(|(id, _)| id.as_str() != legacy_id)
                .flat_map(|(id, snapshot)| bucket_windows(id, snapshot))
                .take(8 - windows.len()),
        );
    }
    let credits = primary
        .filter(|snapshot| snapshot["credits"].is_object())
        .map_or_else(|| limited_credits(legacy), limited_credits);
    if windows.is_empty() && credits.is_none() {
        return unavailable();
    }
    RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows,
        credits,
        balance: None,
    }
}

pub(super) async fn inspect(
    program: &Path,
    home: &Path,
    include_usage: bool,
) -> io::Result<(String, RuntimeUsage)> {
    time::timeout(PROBE, async {
        let mut rpc = app_server(program, home)?;
        initialize(&mut rpc, false).await?;
        let id = fingerprint(&mut rpc).await?;
        let usage = if include_usage {
            time::timeout(Duration::from_secs(3), async {
                let request = rpc.request("account/rateLimits/read", Value::Null).await?;
                let output = rpc.reply(request, |_| None).await?;
                Ok::<_, io::Error>(rate_limits(&output))
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(unavailable)
        } else {
            unavailable()
        };
        rpc.finish().await;
        Ok((id, usage))
    })
    .await?
}

pub(super) async fn inspect_default(
    program: &Path,
    with_usage: bool,
) -> io::Result<NativeObservation> {
    // Keep the native credential context intact. An ambient authentication or
    // endpoint override makes this source ambiguous, even if account/read says ChatGPT.
    if CODEX_OVERRIDES
        .iter()
        .any(|key| std::env::var_os(key).is_some())
    {
        return Ok(NativeObservation::from_login(None));
    }
    let work = tempfile::tempdir()?;
    let mut command = probe_command(program)?;
    command.current_dir(work.path());
    if !with_usage {
        // The native status command only loads the stored login. The app-server's
        // backend usage and startup routing can refresh it, so keep that probe
        // in the existing Agent usage lane.
        command.args(["login", "status"]);
        let (code, output) = account_status_output(command, true).await?;
        let status = std::str::from_utf8(&output).map_err(|_| invalid())?.trim();
        let login = match (code, status) {
            (0, "Logged in using ChatGPT") => Some(RuntimeNativeLogin::SignedIn),
            (1, "Not logged in") => Some(RuntimeNativeLogin::SignedOut),
            _ => None,
        };
        return Ok(NativeObservation::from_login(login));
    }
    command.args(["app-server", "--listen", "stdio://"]);
    let mut rpc = Rpc::new(Stdio::spawn(command)?, false);
    let result = probe_default_codex(&mut rpc).await;
    rpc.finish().await;
    result
}

async fn probe_default_codex(rpc: &mut Rpc) -> io::Result<NativeObservation> {
    let (account, requires_auth) = time::timeout(PROBE, async {
        initialize(rpc, false).await?;
        let id = rpc
            .request("config/read", json!({"includeLayers":false}))
            .await?;
        let conf = rpc.reply(id, |_| None).await?;
        if !default_codex_provider(&conf["config"]) {
            return Ok((Value::Null, false));
        }
        codex_account(rpc).await
    })
    .await??;
    let Some(identity) = codex_fingerprint(&account) else {
        return Ok(NativeObservation::from_login(
            (account.is_null() && requires_auth).then_some(RuntimeNativeLogin::SignedOut),
        ));
    };
    let quota = time::timeout(Duration::from_secs(3), async {
        let id = rpc.request("account/rateLimits/read", Value::Null).await?;
        rpc.reply(id, |_| None).await
    })
    .await;
    // The account read establishes the sign-in even without a quota sample.
    // Attribute quota only after a second account read matches the first.
    let signed_in = || NativeObservation::from_login(Some(RuntimeNativeLogin::SignedIn));
    Ok(
        match time::timeout(Duration::from_secs(2), codex_account(rpc)).await {
            Ok(Ok((current, _))) if codex_fingerprint(&current).as_deref() == Some(&identity) => {
                NativeObservation {
                    usage: quota
                        .ok()
                        .and_then(Result::ok)
                        .as_ref()
                        .map_or_else(unavailable, rate_limits),
                    ..signed_in()
                }
            }
            Ok(Ok((current, requires_auth))) => NativeObservation::from_login(
                (current.is_null() && requires_auth).then_some(RuntimeNativeLogin::SignedOut),
            ),
            _ => signed_in(),
        },
    )
}

fn default_codex_provider(config: &Value) -> bool {
    config.is_object()
        && (config["model_provider"].is_null() || config["model_provider"] == "openai")
        && config["openai_base_url"].is_null()
        && config["chatgpt_base_url"].is_null()
        && config["model_providers"]["openai"].is_null()
}

pub(super) async fn authenticate(
    program: &Path,
    home: &Path,
    machine: &MachineClient,
    claim: &RuntimeLoginClaim,
) -> io::Result<String> {
    let mut rpc = app_server(program, home)?;
    let response = time::timeout(PROBE, async {
        initialize(&mut rpc, false).await?;
        let id = rpc
            .request("account/login/start", json!({"type":"chatgptDeviceCode"}))
            .await?;
        rpc.reply(id, |_| None).await
    })
    .await??;
    if response["type"] != "chatgptDeviceCode" || response["verificationUrl"] != DEVICE_URL {
        return Err(invalid());
    }
    let login = response["loginId"]
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(invalid)?;
    let code = response["userCode"].as_str().ok_or_else(invalid)?;
    if !valid_user_code(code) {
        return Err(invalid());
    }
    request(machine.update_runtime_login(
        claim.operation_id,
        &RuntimeLoginUpdate::Challenge {
            claim_id: claim.claim_id,
            challenge: RuntimeDeviceChallenge {
                page: RuntimeDevicePage::Codex,
                user_code: code.to_owned(),
            },
        },
    ))
    .await?;
    loop {
        let frame = rpc.next().await?;
        if frame["method"] != "account/login/completed" {
            if frame.get("id").is_some() && frame.get("method").is_some() {
                return Err(invalid());
            }
            continue;
        }
        let params = &frame["params"];
        if params["loginId"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
            != Some(login)
        {
            continue;
        }
        if params["success"] != true {
            return Err(invalid());
        }
        break;
    }
    rpc.finish().await;
    let (identity, _) = inspect(program, home, false).await?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_uses_populated_buckets_without_repeating_the_legacy_default() {
        let snapshot = json!({
            "accountId":"private-id",
            "rateLimits":{
                "limitId":"codex", "primary":{"usedPercent":16},
                "credits":{"unlimited":false,"balance":"4.20"}
            },
            "rateLimitsByLimitId":{
                "codex":{"limitId":"codex","primary":{"usedPercent":32,"windowDurationMins":300},
                         "secondary":{"usedPercent":45,"windowDurationMins":10080}},
                "codex_bengalfox":{"limitId":"codex_bengalfox","limitName":"GPT-5.3-Codex-Spark",
                                    "primary":{"usedPercent":77}},
                "gpt-reserve":{"limitId":"gpt-reserve","primary":{"usedPercent":1}},
                "private-id":{"limitName":"private@example.test","primary":{"usedPercent":14}},
                "empty":null
            }
        });
        let usage = rate_limits(&snapshot);
        assert_eq!(usage.status, RuntimeUsageStatus::Available);
        assert_eq!(usage.credits.as_deref(), Some("4.20"));
        assert_eq!(usage.windows.len(), 5);
        assert_eq!(usage.windows[0].bucket, Some(RuntimeQuotaBucket::Codex));
        assert!((usage.windows[0].used_percent.unwrap() - 32.0).abs() < f64::EPSILON);
        assert_eq!(usage.windows[1].duration_minutes, Some(10_080));
        assert_eq!(
            usage.windows[2].bucket,
            Some(RuntimeQuotaBucket::CodexSpark)
        );
        assert_eq!(
            usage.windows[3].bucket,
            Some(RuntimeQuotaBucket::CodexReserve)
        );
        assert_eq!(
            usage.windows[4].bucket,
            Some(RuntimeQuotaBucket::CodexAdditional)
        );
        assert!(!serde_json::to_string(&usage).unwrap().contains("private"));
    }

    #[test]
    fn codex_prefers_valid_new_windows_individually_and_fills_missing_or_invalid_ones() {
        for modern_secondary in [Value::Null, json!({"usedPercent": 101})] {
            let usage = rate_limits(&json!({
                "rateLimits": {
                    "limitId":"codex", "primary":{"usedPercent":10,"windowDurationMins":300},
                    "secondary":{"usedPercent":55,"windowDurationMins":10080}
                },
                "rateLimitsByLimitId": {
                    "codex": {"primary":{"usedPercent":25,"windowDurationMins":300},"secondary":modern_secondary},
                    "codex_bengalfox":{"primary":{"usedPercent":85,"windowDurationMins":300}}
                }
            }));
            assert_eq!(
                usage
                    .windows
                    .iter()
                    .map(|window| (window.bucket, window.used_percent, window.duration_minutes))
                    .collect::<Vec<_>>(),
                [
                    (Some(RuntimeQuotaBucket::Codex), Some(25.0), Some(300)),
                    (Some(RuntimeQuotaBucket::Codex), Some(55.0), Some(10_080)),
                    (Some(RuntimeQuotaBucket::CodexSpark), Some(85.0), Some(300)),
                ]
            );
        }
    }

    #[test]
    fn codex_keeps_legacy_windows_when_the_corresponding_bucket_is_empty() {
        let usage = rate_limits(&json!({
            "rateLimits":{"primary":{"usedPercent":32}},
            "rateLimitsByLimitId":{"codex": {"primary":null}, "codex_other": {"primary":{"usedPercent":16}}}
        }));
        assert_eq!(usage.windows.len(), 2);
        assert_eq!(usage.windows[0].bucket, Some(RuntimeQuotaBucket::Codex));
        assert_eq!(
            usage.windows[1].bucket,
            Some(RuntimeQuotaBucket::CodexOther)
        );
    }
}
