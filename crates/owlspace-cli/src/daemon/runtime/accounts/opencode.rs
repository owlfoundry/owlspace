//! Read `OpenCode` Go allowance through the native CLI in the ACP session's directory.

use std::{
    io,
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

fn is_go_model(model: &str) -> bool {
    model.split_once('/').is_some_and(|(provider, model)| {
        provider == PROVIDER && !model.is_empty() && !model.contains('/')
    })
}

async fn read(program: &Path, cwd: &Path, route: &str) -> io::Result<Value> {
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
    let response = native_json(command).await?;
    if response["location"]["directory"].as_str().map(Path::new) != Some(cwd) {
        return Err(invalid());
    }
    Ok(response)
}

async fn usage(program: &Path, cwd: &Path) -> io::Result<([u8; 32], RuntimeUsage)> {
    let provider = read(program, cwd, "/api/provider/opencode-go").await?;
    let provider = &provider["data"];
    if provider["id"] != PROVIDER
        || provider["integrationID"] != "opencode"
        || provider["activation"] == "disabled"
    {
        return Err(invalid());
    }
    let response = read(program, cwd, "/api/experimental/usage/limits").await?;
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
