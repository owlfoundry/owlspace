//! Read the Claude Code SDK /usage projection from the process running the turn.

use std::{io, path::Path};

use owlspace_types::runtime_accounts::{
    RuntimeNativeLogin, RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};
use uuid::Uuid;

use super::{PROBE, Stdio, invalid, observed::Sink, reset_timestamp, scrub, unavailable};

const OVERRIDES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_REMOTE",
    "CLAUDE_CODE_REMOTE_SESSION_ID",
];

pub(in crate::daemon::runtime) fn isolate(command: &mut Command, home: &Path) {
    for key in OVERRIDES {
        command.env_remove(key);
    }
    command.env("CLAUDE_CONFIG_DIR", home);
}

pub(super) async fn native_login(program: &Path) -> io::Result<Option<RuntimeNativeLogin>> {
    if OVERRIDES.iter().any(|key| std::env::var_os(key).is_some()) {
        return Ok(None);
    }
    let cwd = tempfile::tempdir()?;
    let mut command = Command::new(program);
    command
        .current_dir(cwd.path())
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        .args(["auth", "status"]);
    scrub(&mut command);
    let (code, frame) = super::json_command_status(command).await?;
    Ok(
        match (
            code,
            frame["loggedIn"].as_bool(),
            frame["authMethod"].as_str(),
        ) {
            (0, Some(true), Some("claude.ai"))
                if frame["configDirectory"]
                    .as_str()
                    .is_some_and(|dir| Path::new(dir).is_absolute()) =>
            {
                if frame["loginExpiresAt"].is_null()
                    || frame["loginExpiresAt"]
                        .as_str()
                        .and_then(|at| {
                            ::time::OffsetDateTime::parse(
                                at,
                                &::time::format_description::well_known::Rfc3339,
                            )
                            .ok()
                        })
                        .is_some_and(|at| at > ::time::OffsetDateTime::now_utc())
                {
                    Some(RuntimeNativeLogin::SignedIn)
                } else {
                    None
                }
            }
            (1, Some(false), Some("none")) => Some(RuntimeNativeLogin::SignedOut),
            _ => None,
        },
    )
}

pub(in crate::daemon::runtime) async fn status(
    program: &Path,
    home: &Path,
    cwd: &Path,
) -> io::Result<()> {
    let mut command = Command::new(program);
    command.current_dir(cwd).args(["auth", "status"]);
    scrub(&mut command);
    isolate(&mut command, home);
    let frame = super::json_command(command).await?;
    if frame["loggedIn"] != true
        || frame["authMethod"] != "claude.ai"
        || frame["configDirectory"].as_str().map(Path::new) != Some(home)
    {
        return Err(invalid());
    }
    Ok(())
}

pub(in crate::daemon::runtime) async fn verify(io: &mut Stdio) -> io::Result<String> {
    let value = control(io, "initialize").await?;
    let account = &value["account"];
    let source = &account["apiKeySource"];
    if !(source.is_null() || *source == "none") {
        return Err(invalid());
    }
    identity(account).map(hex::encode).ok_or_else(invalid)
}

async fn control(io: &mut Stdio, subtype: &str) -> io::Result<Value> {
    let id = Uuid::new_v4().to_string();
    io.send(&json!({"type":"control_request","request_id":id,"request":{"subtype":subtype}}))
        .await?;
    while let Some(mut frame) = io.next::<Value>().await? {
        if frame["type"] == "control_request" || frame["type"] == "result" {
            return Err(invalid());
        }
        if frame["type"] == "control_response" && frame["response"]["request_id"] == id {
            let reply = &mut frame["response"];
            return if reply["subtype"] == "success" {
                Ok(reply["response"].take())
            } else {
                Err(invalid())
            };
        }
    }
    Err(invalid())
}

pub(super) async fn inspect(
    program: &Path,
    home: &Path,
    usage: bool,
) -> io::Result<(String, RuntimeUsage)> {
    status(program, home, home).await?;
    let mut command = Command::new(program);
    command.current_dir(home).args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-mode=dontAsk",
        "--strict-mcp-config",
        "--mcp-config={\"mcpServers\":{}}",
    ]);
    scrub(&mut command);
    isolate(&mut command, home);
    let mut io = Stdio::spawn(command)?;
    let id = time::timeout(PROBE, verify(&mut io)).await??;
    let value = if usage {
        time::timeout(
            std::time::Duration::from_secs(3),
            control(&mut io, "get_usage"),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|value| normalize(&value))
        .unwrap_or_else(unavailable)
    } else {
        unavailable()
    };
    io.finish().await;
    Ok((id, value))
}

pub(in crate::daemon::runtime) struct Reader {
    init: Uuid,
    usage: Uuid,
    account: Option<[u8; 32]>,
    sink: Sink,
}

impl Reader {
    pub(in crate::daemon::runtime) async fn start(io: &mut Stdio, sink: Sink) -> Option<Self> {
        if !sink.begin() {
            return None;
        }
        let init = Uuid::new_v4();
        let usage = Uuid::new_v4();
        // initialize and get_usage are control frames, not inference or a
        // permission reply. Keep ordinary input on its existing path.
        io.send(
            &json!({"type":"control_request","request_id":init,"request":{"subtype":"initialize"}}),
        )
        .await
        .ok()?;
        Some(Self {
            init,
            usage,
            account: None,
            sink,
        })
    }

    pub(in crate::daemon::runtime) async fn observe(&mut self, io: &mut Stdio, frame: &Value) {
        if frame["type"] != "control_response" {
            return;
        }
        let response = &frame["response"];
        if response["subtype"] != "success" {
            return;
        }
        let request = response["request_id"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok());
        let payload = &response["response"];
        if request == Some(self.init) && self.account.is_none() {
            if let Some(identity) = identity(&payload["account"]) {
                self.account = Some(identity);
                let _ = io.send(&json!({"type":"control_request","request_id":self.usage,"request":{"subtype":"get_usage","skip_behaviors":true}})).await;
            }
        } else if request == Some(self.usage)
            && let Some(identity) = self.account.take()
            && let Some(usage) = normalize(payload)
        {
            self.sink.record(identity, usage);
        }
    }
}

fn identity(account: &Value) -> Option<[u8; 32]> {
    if account["apiProvider"] != "firstParty" {
        return None;
    }
    let email = account["email"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 254)?;
    let organization = account["organization"].as_str().unwrap_or_default();
    // Account and organization names stay process-local and are never serialized.
    let mut digest = Sha256::new();
    digest.update(email.as_bytes());
    digest.update([0]);
    digest.update(organization.as_bytes());
    Some(digest.finalize().into())
}

fn normalize(payload: &Value) -> Option<RuntimeUsage> {
    if payload["rate_limits_available"] != true || payload["subscription_type"].as_str().is_none() {
        return None;
    }
    let data = &payload["rate_limits"];
    let windows: Vec<_> = [
        ("five_hour", RuntimeQuotaBucket::ClaudePlan, 300),
        ("seven_day", RuntimeQuotaBucket::ClaudePlan, 10_080),
        ("seven_day_opus", RuntimeQuotaBucket::ClaudeOpus, 10_080),
        ("seven_day_sonnet", RuntimeQuotaBucket::ClaudeSonnet, 10_080),
        (
            "seven_day_oauth_apps",
            RuntimeQuotaBucket::ClaudeApps,
            10_080,
        ),
    ]
    .into_iter()
    .filter_map(|(name, bucket, duration)| {
        let window = &data[name];
        let used_percent = window["utilization_precise"]
            .as_f64()
            .or_else(|| window["utilization"].as_f64())
            .filter(|n| (0.0..=100.0).contains(n))?;
        Some(RuntimeQuotaWindow {
            bucket: Some(bucket),
            duration_minutes: Some(duration),
            used_percent: Some(used_percent),
            resets_at: window["resets_at"].as_str().and_then(reset_timestamp),
        })
    })
    .collect();
    (!windows.is_empty()).then_some(RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows,
        balance: None,
        credits: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_windows_exclude_session_cost_and_add_on_spending() {
        let reply = json!({"rate_limits_available":true,"subscription_type":"max","rate_limits":{
            "five_hour":{"utilization":19,"utilization_precise":19.2,"resets_at":"2026-12-20T02:00:00Z"},
            "seven_day_opus":{"utilization":11},"seven_day_sonnet":{"utilization":151},
            "extra_usage":{"is_enabled":true,"used_credits":27,"currency":"USD"}
        },"session":{"total_cost_usd":74.4}});
        let data = normalize(&reply).unwrap();
        assert_eq!(data.windows.len(), 2);
        assert_eq!(data.windows[0].used_percent, Some(19.2));
        assert_eq!(data.windows[1].bucket, Some(RuntimeQuotaBucket::ClaudeOpus));
        assert!(data.balance.is_none() && data.credits.is_none());
        let mut external = reply;
        external["rate_limits_available"] = json!(false);
        assert!(normalize(&external).is_none());
    }
}
