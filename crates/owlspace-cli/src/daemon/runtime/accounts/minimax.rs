//! `MiniMax` Code's named OAuth profile, independent of native session usage.

use std::{io, path::Path};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};

use super::{PROBE, Rpc, Stdio, invalid, scrub};

const PROFILE: &str = "owlspace";
const ROUTE: &str = "minimax"; // Built-in Token Plan provider, distinct from minimax_api/BYOK.

pub(super) const REGIONS: &[(&str, &str)] = &[("cn", "cn"), ("en", "global")];

pub(in crate::daemon::runtime) fn isolate(command: &mut Command, home: &Path, region: &str) {
    for key in [
        "MINIMAX_DATA_DIR",
        "MAVIS_DATA_DIR",
        "MINIMAX_PROFILE",
        "__MAVIS_RUNTIME_DATA_DIR",
        "__MAVIS_RUNTIME_MANAGED",
        "__MAVIS_RUNTIME_PROFILE",
        "MCODE_PROVIDER_API_KEY",
        "MINIMAX_API_KEY",
        "MINIMAX_BASE_URL",
        "MAVIS_BUILD_ENV",
    ] {
        command.env_remove(key);
    }
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("MAVIS_REGION", region);
}

pub(super) fn login(command: &mut Command, home: &Path, public_region: &str) -> io::Result<()> {
    let (region, _) = REGIONS
        .iter()
        .find(|(_, public)| *public == public_region)
        .ok_or_else(invalid)?;
    isolate(command, home, region);
    command.args([
        "acp",
        "login",
        "--profile",
        PROFILE,
        "--region",
        public_region,
    ]);
    Ok(())
}

pub(in crate::daemon::runtime) fn acp(command: &mut Command, home: &Path, region: &str) {
    isolate(command, home, region);
    command.args(["--profile", PROFILE]);
}

pub(in crate::daemon::runtime) fn region(fingerprint: &str) -> io::Result<(&str, &str)> {
    let (region, _) = fingerprint.split_once(':').ok_or_else(invalid)?;
    REGIONS
        .iter()
        .copied()
        .find(|(known, _)| *known == region)
        .ok_or_else(invalid)
}

pub(in crate::daemon::runtime) fn initialized(value: &Value) -> bool {
    value["agentInfo"]["name"] == "minimax-code"
        && value["_meta"]["minimax-code/profile"] == PROFILE
}

pub(in crate::daemon::runtime) fn effective_model(
    value: &Value,
    model: Option<&str>,
) -> io::Result<String> {
    let catalog = &value["models"];
    let wanted = model
        .or_else(|| catalog["currentModelId"].as_str())
        .ok_or_else(invalid)?;
    catalog["availableModels"]
        .as_array()
        .and_then(|items| {
            items.iter().find(|item| {
                item["modelId"] == wanted
                    && item["_meta"]["minimax-code/model"]["providerId"] == ROUTE
            })
        })
        .ok_or_else(invalid)?;
    Ok(wanted.to_owned())
}

pub(in crate::daemon::runtime) async fn seat(
    program: &Path,
    home: &Path,
    region: &str,
    public_region: &str,
) -> io::Result<String> {
    let data = home.join(".minimax-owlspace");
    // A named profile returned by ACP alone does not prove the login store.
    if !tokio::fs::symlink_metadata(&data)
        .await?
        .file_type()
        .is_dir()
    {
        return Err(invalid());
    }
    let mut command = Command::new(program);
    scrub(&mut command);
    isolate(&mut command, home, region);
    command
        .current_dir(home)
        .args([
            "app-server",
            "--stdio",
            "--auth-mode",
            "remote-oauth",
            "--region",
            public_region,
        ])
        .arg("--data-dir")
        .arg(&data);
    time::timeout(PROBE, async {
        let mut rpc = Rpc::new(Stdio::spawn(command)?, false);
        let id = rpc.request("initialize", json!({"protocolVersion":1,"clientInfo":{"name":"owlspace"},"capabilities":{"desktopService":{"transportProtocolVersion":2}}})).await?;
        let init = rpc.reply(id, |_| None).await?;
        if init["serverInfo"]["name"] != "mcode-app-server" || init["protocolVersion"] != 1 { return Err(invalid()); }
        rpc.notify("initialized", None).await?;
        let id = rpc.request("account/read", json!({})).await?;
        let result = rpc.reply(id, |_| None).await?;
        let identity = seat_fingerprint(&result, region)?;
        rpc.finish().await;
        Ok(identity)
    }).await?
}

fn seat_fingerprint(result: &Value, region: &str) -> io::Result<String> {
    // The public app-server projects a seat generation, not a personal ID.
    // Never adopt a different generation, even when the change is a native refresh.
    let generation = result["generation"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(invalid)?;
    let now = ::time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
    if result["state"] != "authenticated"
        || result["region"] != region
        || result["refreshing"] == true
        || result["expiresAtMs"].as_i64().is_none_or(|ms| ms <= now)
    {
        return Err(invalid());
    }
    Ok(format!(
        "{region}:{}",
        hex::encode(Sha256::digest(generation.to_le_bytes()))
    ))
}

pub(super) async fn inspect(program: &Path, home: &Path) -> io::Result<(String, String)> {
    let mut found = None;
    for &(region, public) in REGIONS {
        if let Ok(identity) = seat(program, home, region, public).await
            && found.replace(identity).is_some()
        {
            return Err(invalid());
        }
    }
    let fingerprint = found.ok_or_else(invalid)?;
    let (region, _) = region(&fingerprint)?;
    let mut command = Command::new(program);
    command.current_dir(home).arg("acp");
    scrub(&mut command);
    acp(&mut command, home, region);
    time::timeout(PROBE, async {
        let mut rpc = Rpc::new(Stdio::spawn(command)?, true);
        let id = rpc
            .request(
                "initialize",
                json!({"protocolVersion":1,"clientCapabilities":{}}),
            )
            .await?;
        let reply = rpc.reply(id, |_| None).await?;
        if !initialized(&reply) || reply["protocolVersion"] != 1 {
            return Err(invalid());
        }
        let id = rpc
            .request("session/new", json!({"cwd":home,"mcpServers":[]}))
            .await?;
        let model = effective_model(&rpc.reply(id, |_| None).await?, None)?;
        rpc.finish().await;
        Ok((fingerprint, model))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_generation_and_managed_catalog_are_separate_proofs() {
        let valid = json!({"generation":42,"state":"authenticated","region":"en","expiresAtMs":4_000_000_000_000i64});
        assert!(seat_fingerprint(&valid, "en").is_ok());
        assert!(seat_fingerprint(&valid, "cn").is_err());
        let mut changed = valid.clone();
        changed["generation"] = json!(43);
        assert_ne!(
            seat_fingerprint(&valid, "en").unwrap(),
            seat_fingerprint(&changed, "en").unwrap()
        );
    }
}
