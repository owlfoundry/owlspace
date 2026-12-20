//! Read `OpenCode` Go allowance through the native CLI in the ACP session's directory.

use std::{
    env, io,
    path::{Path, PathBuf},
    time::Duration,
};

use owlspace_types::runtime_accounts::{
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use reqwest::Url;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};

use super::{invalid, native_json, observed::Sink, scrub};

const CONSOLE_HOST: &str = "opencode.ai";
const PROVIDER: &str = "opencode-go";
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

pub(in crate::daemon::runtime) fn observe(
    program: PathBuf,
    cwd: PathBuf,
    model: Option<&str>,
    sink: Sink,
) {
    if !sink.begin()
        || !model.is_some_and(is_go_model)
        || std::env::var_os("OPENCODE_API_KEY").is_some()
    {
        return;
    }
    tokio::spawn(async move {
        if let Ok(Ok((identity, usage))) = time::timeout(PROBE_TIMEOUT, usage(&program, &cwd)).await
        {
            sink.record(identity, usage);
        }
    });
}

pub(in crate::daemon::runtime) fn isolate(command: &mut Command, home: &Path) {
    for (key, _) in env::vars_os() {
        if key.to_str().is_some_and(|key| key.starts_with("OPENCODE_")) {
            command.env_remove(key);
        }
    }
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("OPENCODE_DB", home.join("opencode.db"))
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1")
        .env("OPENCODE_PURE", "1");
}

fn account(value: &Value) -> io::Result<&str> {
    let mut matching = value
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .filter(|entry| entry["id"] == "opencode");
    let connections = matching.next().ok_or_else(invalid)?["connections"]
        .as_array()
        .ok_or_else(invalid)?;
    // A slot holds exactly one first-party Go OAuth connection. Without an
    // effective account marker, multiple stored or environment entries are ambiguous.
    let [entry] = connections.as_slice() else {
        return Err(invalid());
    };
    if matching.next().is_some()
        || entry["type"] != "credential"
        || entry["method"] != "oauth"
        || !entry["status"].is_null()
    {
        return Err(invalid());
    }
    entry["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256)
        .ok_or_else(invalid)
}

pub(in crate::daemon::runtime) async fn identity(
    program: &Path,
    home: &Path,
    cwd: &Path,
) -> io::Result<String> {
    bounded(PROBE_TIMEOUT, read_identity(program, home, cwd)).await
}

async fn bounded<T>(limit: Duration, probe: impl Future<Output = io::Result<T>>) -> io::Result<T> {
    time::timeout(limit, probe).await.map_err(io::Error::from)?
}

async fn read_identity(program: &Path, home: &Path, cwd: &Path) -> io::Result<String> {
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .args(["auth", "list", "--format", "json", "--standalone"]);
    scrub(&mut command);
    isolate(&mut command, home);
    let response = native_json(command).await?;
    let id = account(&response)?;
    go_provider(program, cwd, Some(home)).await?;
    Ok(hex::encode(Sha256::digest(id.as_bytes())))
}

pub(super) async fn inspect(
    program: &Path,
    home: &Path,
    usage: bool,
) -> io::Result<(String, RuntimeUsage)> {
    bounded(PROBE_TIMEOUT, async {
        let before = read_identity(program, home, home).await?;
        let usage = if usage {
            let usage = read(program, home, "/api/experimental/usage/limits", Some(home))
                .await
                .ok()
                .and_then(|response| normalize(&response["data"]).map(|(_, usage)| usage));
            if read_identity(program, home, home).await? != before {
                return Err(invalid());
            }
            usage.unwrap_or_else(super::unavailable)
        } else {
            super::unavailable()
        };
        Ok((before, usage))
    })
    .await
}

pub(in crate::daemon::runtime) fn is_go_model(model: &str) -> bool {
    model.split_once('/').is_some_and(|(provider, model)| {
        provider == PROVIDER && !model.is_empty() && !model.contains('/')
    })
}

async fn read(program: &Path, cwd: &Path, route: &str, home: Option<&Path>) -> io::Result<Value> {
    let directory = cwd.to_str().ok_or_else(invalid)?;
    let mut location = Url::parse("http://localhost/").map_err(|_| invalid())?;
    location
        .query_pairs_mut()
        .append_pair("location[directory]", directory);
    let route = format!("{route}?{}", location.query().ok_or_else(invalid)?);
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .args(["api", "get", &route, "--standalone"]);
    scrub(&mut command);
    if let Some(home) = home {
        isolate(&mut command, home);
    }
    let response = native_json(command).await?;
    if response["location"]["directory"].as_str().map(Path::new) != Some(cwd) {
        return Err(invalid());
    }
    Ok(response)
}

async fn go_provider(program: &Path, cwd: &Path, home: Option<&Path>) -> io::Result<()> {
    let provider = read(program, cwd, "/api/provider/opencode-go", home).await?;
    let provider = &provider["data"];
    if provider["id"] != PROVIDER
        || provider["integrationID"] != "opencode"
        || provider["activation"] == "disabled"
    {
        return Err(invalid());
    }
    Ok(())
}

async fn usage(program: &Path, cwd: &Path) -> io::Result<([u8; 32], RuntimeUsage)> {
    go_provider(program, cwd, None).await?;
    let response = read(program, cwd, "/api/experimental/usage/limits", None).await?;
    normalize(&response["data"]).ok_or_else(invalid)
}

fn normalize(data: &Value) -> Option<([u8; 32], RuntimeUsage)> {
    let workspace = &data["workspace"];
    let url = Url::parse(workspace["usageURL"].as_str()?).ok()?;
    if url.scheme() != "https" || url.host_str() != Some(CONSOLE_HOST) || url.port().is_some() {
        return None;
    }
    let id = workspace["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256)?;
    let windows: Vec<_> = [
        ("rolling", RuntimeQuotaBucket::OpenCodeRolling, None),
        ("weekly", RuntimeQuotaBucket::OpenCodeWeekly, Some(10_080)),
        ("monthly", RuntimeQuotaBucket::OpenCodeMonthly, None),
    ]
    .into_iter()
    .filter_map(|(name, bucket, duration_minutes)| {
        let window = &data["go"][name];
        let used_percent = window["percent"]
            .as_f64()
            .filter(|value| (0.0..=100.0).contains(value))?;
        let resets_at = window["resetsAt"]
            .as_i64()?
            .checked_div(1_000)
            .filter(|value| (1..=253_402_300_799).contains(value))?;
        Some(RuntimeQuotaWindow {
            bucket: Some(bucket),
            used_percent: Some(used_percent),
            duration_minutes,
            resets_at: Some(resets_at),
        })
    })
    .collect();
    (!windows.is_empty()).then(|| {
        (
            Sha256::digest(id.as_bytes()).into(),
            RuntimeUsage {
                status: RuntimeUsageStatus::Available,
                windows,
                balance: None,
                credits: None,
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn blocked_native_probe_times_out_without_stalling_a_healthy_slot() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        // The native process reports a physical path, including under macOS's /var alias.
        let cwd = root.path().canonicalize().unwrap();
        let blocked = cwd.join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        let program = cwd.join("opencode");
        std::fs::write(&program, r#"#!/bin/sh
case "$PWD" in */blocked) exec sleep 60 ;; esac
if [ "$1" = auth ]; then
  printf '%s\n' '[{"id":"opencode","connections":[{"type":"credential","id":"fixture","method":"oauth"}]}]'
else
  printf '{"data":{"id":"opencode-go","integrationID":"opencode"},"location":{"directory":"%s"}}\n' "$PWD"
fi
"#).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (slow, healthy) = tokio::join!(
            bounded(
                Duration::from_millis(200),
                read_identity(&program, &blocked, &blocked)
            ),
            identity(&program, &cwd, &cwd),
        );
        assert_eq!(slow.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(healthy.unwrap(), hex::encode(Sha256::digest(b"fixture")));
    }

    #[test]
    fn slot_proof_requires_one_unambiguous_oauth_credential() {
        let valid = json!([{"id":"opencode","connections":[{"type":"credential","id":"synthetic-slot","method":"oauth"}]}]);
        assert_eq!(account(&valid).unwrap(), "synthetic-slot");
        let mut ambiguous = valid.clone();
        ambiguous[0]["connections"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"environment","name":"OPENCODE_API_KEY"}));
        assert!(account(&ambiguous).is_err());
        let mut expired = valid;
        expired[0]["connections"][0]["status"] = json!({"status":"needs_auth"});
        assert!(account(&expired).is_err());
    }

    #[test]
    fn console_allowance_excludes_spend_limits_and_unverified_hosts() {
        let data = json!({"workspace":{"id":"private","usageURL":"https://opencode.ai/t/private/activity/overview"},
            "budgets":[{"spent":95.0,"limit":110.0}], "go":{
                "weekly":{"percent":42.5,"resetsAt":1_797_811_200_000_i64},
                "monthly":{"percent":102,"resetsAt":1_798_761_600_000_i64}
            }
        });
        let (_, usage) = normalize(&data).unwrap();
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(
            usage.windows[0].bucket,
            Some(RuntimeQuotaBucket::OpenCodeWeekly)
        );
        assert_eq!(usage.windows[0].resets_at, Some(1_797_811_200));
        assert!(usage.balance.is_none() && usage.credits.is_none());
        let mut unverified = data;
        unverified["workspace"]["usageURL"] = json!("https://opencode.ai.example.test/");
        assert!(normalize(&unverified).is_none());
        assert!(is_go_model("opencode-go/example"));
        assert!(!is_go_model("custom/opencode-go"));
    }
}
