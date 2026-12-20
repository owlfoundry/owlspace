//! Observe Qwen's structured subscription-quota exhaustion on an actual ACP turn.

use std::{env, io, path::Path, time::Duration};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    time,
};
use uuid::Uuid;

use super::{Rpc, Stdio, Tree, invalid, scrub};

pub(in crate::daemon::runtime) fn isolate(command: &mut Command, home: &Path) {
    for (key, _) in env::vars_os() {
        if key.to_str().is_some_and(|key| key.starts_with("QWEN_")) {
            command.env_remove(key);
        }
    }
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("QWEN_HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("QWEN_USAGE_STATISTICS_ENABLED", "0");
}

fn listener(line: &str) -> Option<u16> {
    let authority = line.strip_prefix("qwen serve listening on http://127.0.0.1:")?;
    let (port, _) = authority.split_once(" (mode=")?;
    port.parse::<u16>().ok().filter(|port| *port != 0)
}

pub(in crate::daemon::runtime) async fn identity(
    program: &Path,
    home: &Path,
) -> io::Result<String> {
    // The native userinfo route performs an authenticated read from QWEN_HOME.
    // Limit the short-lived daemon to loopback with an ephemeral per-process bearer.
    let bearer = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let mut command = Command::new(program);
    scrub(&mut command);
    isolate(&mut command, home);
    command
        .current_dir(home)
        .env("QWEN_SERVER_TOKEN", &bearer)
        .env("NO_COLOR", "1")
        .args([
            "serve",
            "--hostname",
            "127.0.0.1",
            "--port",
            "0",
            "--require-auth",
            "--no-open",
            "--no-web",
            "--no-token-qr",
        ]);
    let mut child = Tree::spawn(command, true)?;
    let (_input, output, mut errors) = child.pipes();
    let stderr = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
    });
    let proof = time::timeout(Duration::from_secs(12), async {
        let mut reader = BufReader::new(output.take(65_536));
        let mut line = String::new();
        let port = loop {
            if reader.read_line(&mut line).await? == 0 {
                return Err(invalid());
            }
            if let Some(port) = listener(line.trim_end()) {
                break port;
            }
            line.clear();
        };
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| invalid())?;
        let mut response = client
            .post(format!(
                "http://127.0.0.1:{port}/auth/subscription/userinfo"
            ))
            .bearer_auth(bearer)
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .map_err(|_| invalid())?;
        if !response.status().is_success() {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| invalid())? {
            if bytes.len() + chunk.len() > 65_536 {
                return Err(invalid());
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let sub = value["sub"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .ok_or_else(invalid)?;
        Ok(hex::encode(Sha256::digest(sub.as_bytes())))
    })
    .await;
    let stopped = child.finish().await;
    stderr.abort();
    if !stopped {
        return Err(invalid());
    }
    proof?
}

pub(super) async fn inspect(program: &Path, home: &Path) -> io::Result<(String, String)> {
    let mut command = Command::new(program);
    scrub(&mut command);
    isolate(&mut command, home);
    command.current_dir(home).arg("--acp");
    let model = time::timeout(super::PROBE, async {
        let mut rpc = Rpc::new(Stdio::spawn(command)?, true);
        let id = rpc
            .request(
                "initialize",
                json!({"protocolVersion":1,"clientCapabilities":{}}),
            )
            .await?;
        let init = rpc.reply(id, |_| None).await?;
        if init["protocolVersion"] != 1 {
            return Err(invalid());
        }
        let id = rpc
            .request("session/new", json!({"cwd":home,"mcpServers":[]}))
            .await?;
        let reply = rpc.reply(id, |_| None).await?;
        let model = reply["configOptions"]
            .as_array()
            .and_then(|options| {
                options
                    .iter()
                    .find(|option| option["category"] == "model" && option["type"] == "select")
            })
            .and_then(|option| option["currentValue"].as_str())
            .filter(|model| subscription_model(Some(model)))
            .ok_or_else(invalid)?
            .to_owned();
        rpc.finish().await;
        Ok::<_, io::Error>(model)
    })
    .await??;
    Ok((identity(program, home).await?, model))
}

pub(in crate::daemon::runtime) fn subscription_model(model: Option<&str>) -> bool {
    model.is_some_and(|model| {
        model
            .strip_suffix("(qwen-subscription)")
            .is_some_and(|id| !id.is_empty())
    })
}

pub(in crate::daemon::runtime) fn quota(error: &Value) -> Option<RuntimeUsage> {
    // Only ACP's typed subscription-gateway response establishes exhaustion.
    // Neither the generic rate-limit error nor its human-readable message does.
    let quota = &error["data"]["subscriptionQuota"];
    if error["code"] != -32603 || quota["type"] != "subscription_quota" {
        return None;
    }
    let weekly = matches!(quota["memberType"].as_str(), Some("lite" | "plus" | "pro"));
    Some(RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows: vec![RuntimeQuotaWindow {
            bucket: Some(RuntimeQuotaBucket::QwenPlan),
            used_percent: None,
            duration_minutes: weekly.then_some(10_080),
            resets_at: quota["resetAt"]
                .as_i64()
                .filter(|value| (1..=253_402_300_799).contains(value)),
        }],
        balance: None,
        credits: None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn discovery_accepts_only_the_native_ephemeral_loopback_address() {
        assert_eq!(
            listener(
                "qwen serve listening on http://127.0.0.1:42171 (mode=http-bridge, workspace=/tmp/slot)"
            ),
            Some(42171)
        );
        for line in [
            "qwen serve listening on http://0.0.0.0:42171 (mode=http-bridge)",
            "qwen serve listening on http://127.0.0.1.test:42171 (mode=http-bridge)",
            "qwen serve listening on http://127.0.0.1:0 (mode=http-bridge)",
            "qwen serve listening on http://127.0.0.1:42171/extra (mode=http-bridge)",
        ] {
            assert_eq!(listener(line), None);
        }
    }

    #[test]
    fn accepts_only_the_subscription_model_and_typed_exhaustion() {
        assert!(subscription_model(Some("qwen3.7(qwen-subscription)")));
        assert!(!subscription_model(Some("qwen3.7(openai)")));
        assert!(!subscription_model(Some("route:opaque")));
        assert!(quota(&json!({"code": -32603, "message": "Rate limit exceeded"})).is_none());
        let usage = quota(&json!({"code": -32603, "data": {"subscriptionQuota": {
            "type": "subscription_quota", "memberType": "plus", "resetAt": 1_900_000_000,
            "requestId": "private-native-request"
        }}}))
        .unwrap();
        let window = &usage.windows[0];
        assert_eq!(window.duration_minutes, Some(10_080));
        assert_eq!(window.resets_at, Some(1_900_000_000));
        assert_eq!(window.used_percent, None);
        assert!(usage.credits.is_none() && usage.balance.is_none());
        assert!(
            !serde_json::to_string(&usage)
                .unwrap()
                .contains("private-native-request")
        );
    }
}
