//! Kimi Code's local Web server owns its managed credential and usage API.

use std::{
    collections::HashSet,
    env, io,
    path::{Path, PathBuf},
    time::Duration,
};

use owlspace_types::runtime_accounts::{
    RuntimeBalance, RuntimeCurrency, RuntimeDeviceChallenge, RuntimeDevicePage, RuntimeNativeLogin,
    RuntimeQuotaBucket, RuntimeQuotaWindow, RuntimeUsage, RuntimeUsageStatus,
};
use reqwest::Url;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    time,
};

use super::{
    AccountTarget, NativeObservation, PROBE, REQUEST, invalid, reset_timestamp, scrub, unavailable,
    valid_user_code,
};
use crate::daemon::runtime::process::Tree;

const PROVIDER: &str = "managed:kimi-code";
const BODY_LIMIT: usize = 128 * 1024;
const OVERRIDES: &[&str] = &[
    "KIMI_CODE_BASE_URL",
    "KIMI_CODE_OAUTH_HOST",
    "KIMI_OAUTH_HOST",
    "KIMI_CODE_REGION_MARKER",
    "KIMI_MODEL_NAME",
    "KIMI_MODEL_API_KEY",
    "KIMI_MODEL_BASE_URL",
    "KIMI_BASE_URL",
    "KIMI_API_KEY",
    "MOONSHOT_API_KEY",
];

pub(super) async fn usage<'a>(
    program: &Path,
    targets: &'a [AccountTarget],
) -> io::Result<(NativeObservation, Vec<&'a AccountTarget>)> {
    time::timeout(PROBE, async {
        let unknown = || (NativeObservation::from_login(None), Vec::new());
        if OVERRIDES.iter().any(|key| env::var_os(key).is_some()) {
            return Ok(unknown());
        }
        let local = NativeWeb::start(program, None, None).await?;
        let cfg = local.api.get("config").await?;
        let default_route = cfg["default_model"]
            .as_str()
            .is_some_and(|model| managed_model(&cfg, model, true));
        // The native readiness snapshot checks its cached OAuth state. The
        // user-info and usage endpoints can refresh it, so use those only on
        // the existing, separately proven Agent usage route.
        let login = if default_route {
            local.api.get("auth").await.ok().and_then(|auth| {
                let managed = &auth["managed_provider"];
                if managed["name"] != PROVIDER {
                    return None;
                }
                match managed["status"].as_str()? {
                    "authenticated" if auth["models_ready"] == true => {
                        Some(RuntimeNativeLogin::SignedIn)
                    }
                    "unauthenticated" => Some(RuntimeNativeLogin::SignedOut),
                    _ => None,
                }
            })
        } else {
            None
        };
        if !targets
            .iter()
            .any(|target| target.slot_id.is_none() && target.model.is_some())
        {
            return Ok((NativeObservation::from_login(login), Vec::new()));
        }
        let home = env::var_os("KIMI_CODE_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                    .map(|home| PathBuf::from(home).join(".kimi-code"))
            });
        let local_oauth = if let Some(home) = home.filter(|home| home.is_absolute()) {
            configured_oauth(&home, false).await.unwrap_or(false)
        } else {
            false
        };
        let eligible: Vec<_> = targets
            .iter()
            .filter(|target| {
                target.slot_id.is_none()
                    && target
                        .model
                        .as_deref()
                        .is_some_and(|model| managed_model(&cfg, model, local_oauth))
            })
            .collect();
        if eligible.is_empty() {
            return Ok((NativeObservation::from_login(login), eligible));
        }
        let Ok(identity) = local.api.identity().await else {
            return Ok((NativeObservation::from_login(login), Vec::new()));
        };
        let Some(identity) = identity else {
            return Ok((
                NativeObservation::from_login(
                    default_route.then_some(RuntimeNativeLogin::SignedOut),
                ),
                Vec::new(),
            ));
        };
        let login = default_route.then_some(RuntimeNativeLogin::SignedIn);
        let Ok(Ok(usage)) = time::timeout(Duration::from_secs(2), local.api.usage()).await else {
            return Ok((NativeObservation::from_login(login), Vec::new()));
        };
        if !matches!(local.api.identity().await, Ok(Some(current)) if current == identity) {
            return Ok((NativeObservation::from_login(None), Vec::new()));
        }
        Ok((NativeObservation { login, usage }, eligible))
    })
    .await?
}

pub(in crate::daemon::runtime) fn isolate(command: &mut Command, home: &Path) {
    command
        .env("KIMI_CODE_HOME", home)
        .env("KIMI_DISABLE_TELEMETRY", "1")
        .env("KIMI_CODE_NO_AUTO_UPDATE", "1");
    for name in OVERRIDES {
        command.env_remove(name);
    }
}

pub(super) async fn authenticate(
    program: &Path,
    home: &Path,
    challenge: impl AsyncFnOnce(RuntimeDeviceChallenge) -> io::Result<()>,
) -> io::Result<String> {
    let local = time::timeout(PROBE, NativeWeb::start(program, Some(home), None)).await??;
    let first = local
        .api
        .request(
            reqwest::Method::POST,
            "oauth/login",
            Some(json!({"provider":PROVIDER})),
        )
        .await?;
    let flow = first["flow_id"]
        .as_str()
        .filter(|value| (1..=128).contains(&value.len()))
        .ok_or_else(invalid)?;
    let code = first["user_code"]
        .as_str()
        .filter(|value| valid_user_code(value))
        .ok_or_else(invalid)?;
    if first["status"] != "pending" || first["provider"] != PROVIDER {
        return Err(invalid());
    }
    let page = first["verification_uri"]
        .as_str()
        .and_then(device_page)
        .ok_or_else(invalid)?;
    challenge(RuntimeDeviceChallenge {
        page,
        user_code: code.to_owned(),
    })
    .await?;
    loop {
        time::sleep(Duration::from_secs(2)).await;
        let status = local
            .api
            .get("oauth/login?provider=managed%3Akimi-code")
            .await?;
        if status["flow_id"] != flow || status["provider"] != PROVIDER {
            return Err(invalid());
        }
        match status["status"].as_str() {
            Some("pending") => (),
            Some("authenticated") => break,
            _ => return Err(invalid()),
        }
    }
    drop(local);
    let (identity, _) = inspect(program, home, None, None).await?;
    Ok(identity)
}

fn device_page(value: &str) -> Option<RuntimeDevicePage> {
    match value {
        "https://www.kimi.com/code/authorize_device" | "https://kimi.com/code/authorize_device" => {
            Some(RuntimeDevicePage::KimiChina)
        }
        "https://www.kimi.ai/code/authorize_device" | "https://kimi.ai/code/authorize_device" => {
            Some(RuntimeDevicePage::KimiGlobal)
        }
        _ => None,
    }
}

pub(in crate::daemon::runtime) async fn inspect(
    program: &Path,
    home: &Path,
    cwd: Option<&Path>,
    model: Option<&str>,
) -> io::Result<(String, String)> {
    time::timeout(PROBE, async {
        let local = NativeWeb::start(program, Some(home), cwd).await?;
        let cfg = local.api.get("config").await?;
        let model = model
            .or_else(|| cfg["default_model"].as_str())
            .ok_or_else(invalid)?;
        if !managed_model(&cfg, model, configured_oauth(home, true).await?) {
            return Err(invalid());
        }
        let identity = local.api.identity().await?.ok_or_else(invalid)?;
        Ok((identity, model.to_owned()))
    })
    .await?
}

#[derive(PartialEq, Eq)]
pub(super) struct ManagedModels {
    models: HashSet<String>,
    default_managed: bool,
}

impl ManagedModels {
    fn from_config(config: &Value, local_oauth: bool) -> Self {
        let models: HashSet<_> = config["models"]
            .as_object()
            .into_iter()
            .flat_map(|models| models.keys())
            .filter(|model| managed_model(config, model, local_oauth))
            .cloned()
            .collect();
        let default_managed = config["default_model"]
            .as_str()
            .is_some_and(|model| models.contains(model));
        Self {
            models,
            default_managed,
        }
    }

    pub(super) fn allows(&self, model: Option<&str>) -> bool {
        model.map_or(self.default_managed, |model| self.models.contains(model))
    }
}

pub(super) async fn observe_isolated(
    program: &Path,
    home: &Path,
) -> io::Result<(String, RuntimeUsage, ManagedModels)> {
    time::timeout(PROBE, async {
        let local = NativeWeb::start(program, Some(home), None).await?;
        let cfg = local.api.get("config").await?;
        let models = ManagedModels::from_config(&cfg, configured_oauth(home, true).await?);
        if models.models.is_empty() {
            return Err(invalid());
        }
        let identity = local.api.identity().await?.ok_or_else(invalid)?;
        let usage = time::timeout(Duration::from_secs(2), local.api.usage())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_else(unavailable);
        let verified_models = ManagedModels::from_config(
            &local.api.get("config").await?,
            configured_oauth(home, true).await?,
        );
        if models != verified_models || local.api.identity().await?.as_deref() != Some(&identity) {
            return Err(invalid());
        }
        Ok((identity, usage, models))
    })
    .await?
}

async fn configured_oauth(home: &Path, isolated: bool) -> io::Result<bool> {
    // Only the native config's credential reference is inspected. The vendor
    // owns the separate token store; its contents are never opened here.
    let path = home.join("config.toml");
    let mut text = String::new();
    tokio::fs::File::open(path)
        .await?
        .take((BODY_LIMIT + 1) as u64)
        .read_to_string(&mut text)
        .await?;
    if text.len() > BODY_LIMIT {
        return Err(invalid());
    }
    let config: toml::Value = toml::from_str(&text).map_err(|_| invalid())?;
    let Some(provider) = config
        .get("providers")
        .and_then(|value| value.get(PROVIDER))
    else {
        return Ok(false);
    };
    let oauth = provider.get("oauth");
    Ok(provider.get("registry").is_none()
        && provider.get("api_key_env").is_none()
        && provider
            .get("api_key")
            .is_none_or(|value| value.as_str() == Some(""))
        && match oauth
            .and_then(|value| value.get("storage"))
            .and_then(toml::Value::as_str)
        {
            Some("file") => true,
            Some("keyring") => !isolated,
            _ => false,
        }
        && oauth
            .and_then(|value| value.get("oauth_host"))
            .is_none_or(|value| {
                matches!(
                    value.as_str(),
                    Some("https://auth.kimi.com" | "https://auth.kimi.ai")
                )
            }))
}

struct NativeWeb {
    api: LocalApi,
    _tree: Tree,
    _cwd: tempfile::TempDir,
    output: [tokio::task::JoinHandle<io::Result<u64>>; 2],
}

impl NativeWeb {
    async fn start(program: &Path, home: Option<&Path>, work: Option<&Path>) -> io::Result<Self> {
        let cwd = tempfile::tempdir()?;
        let mut command = Command::new(program);
        scrub(&mut command);
        if let Some(home) = home {
            isolate(&mut command, home);
        }
        command
            .current_dir(work.unwrap_or_else(|| cwd.path()))
            .env("KIMI_DISABLE_TELEMETRY", "1")
            .env("KIMI_CODE_NO_AUTO_UPDATE", "1")
            .args([
                "web",
                "--host",
                "127.0.0.1",
                "--port",
                "0",
                "--json",
                "--no-open",
            ]);
        let mut tree = Tree::spawn(command, true)?;
        let (stdin, stdout, mut stderr) = tree.pipes();
        drop(stdin);
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        (&mut stdout)
            .take(4097)
            .read_until(b'\n', &mut line)
            .await?;
        if line.len() > 4096 {
            return Err(invalid());
        }
        let ready: Value = serde_json::from_slice(&line).map_err(|_| invalid())?;
        let api = LocalApi::new(&ready)?;
        let output = [
            tokio::spawn(async move { tokio::io::copy(&mut stdout, &mut tokio::io::sink()).await }),
            tokio::spawn(async move { tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await }),
        ];
        Ok(Self {
            api,
            _tree: tree,
            _cwd: cwd,
            output,
        })
    }
}

impl Drop for NativeWeb {
    fn drop(&mut self) {
        for task in &self.output {
            task.abort();
        }
    }
}

struct LocalApi {
    client: reqwest::Client,
    origin: Url,
    token: String,
}

impl LocalApi {
    fn new(ready: &Value) -> io::Result<Self> {
        let origin =
            Url::parse(ready["origin"].as_str().ok_or_else(invalid)?).map_err(|_| invalid())?;
        if origin.scheme() != "http"
            || origin.host_str() != Some("127.0.0.1")
            || origin.port().is_none()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
            || !origin.username().is_empty()
            || origin.password().is_some()
        {
            return Err(invalid());
        }
        let token = ready["token"]
            .as_str()
            .filter(|token| {
                (16..=256).contains(&token.len())
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
            .ok_or_else(invalid)?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST)
            .build()
            .map_err(|_| invalid())?;
        Ok(Self {
            client,
            origin,
            token: token.into(),
        })
    }

    async fn get(&self, resource: &str) -> io::Result<Value> {
        self.request(reqwest::Method::GET, resource, None).await
    }

    async fn identity(&self) -> io::Result<Option<String>> {
        let data = self
            .get("oauth/userinfo?provider=managed%3Akimi-code")
            .await?;
        if data["kind"] == "error"
            && data["status"] == 401
            && data["message"].as_str().is_some_and(|message| {
                message.starts_with("No token for ")
                    && message.ends_with(". Run /login to authenticate.")
            })
        {
            return Ok(None);
        }
        if data["kind"] != "ok" {
            return Err(invalid());
        }
        let user = &data["userInfo"];
        let id = user["userId"]
            .as_str()
            .filter(|value| (1..=128).contains(&value.len()))
            .ok_or_else(invalid)?;
        let region = user["region"]
            .as_str()
            .filter(|value| (1..=24).contains(&value.len()))
            .ok_or_else(invalid)?;
        let domain = user["domain"].as_i64().ok_or_else(invalid)?;
        let mut hash = Sha256::new();
        hash.update(b"kimi-code\0");
        hash.update(domain.to_be_bytes());
        hash.update(region.as_bytes());
        hash.update([0]);
        hash.update(id.as_bytes());
        Ok(Some(hex::encode(hash.finalize())))
    }

    async fn usage(&self) -> io::Result<RuntimeUsage> {
        Ok(normalize(
            &self.get("oauth/usage?provider=managed%3Akimi-code").await?,
        ))
    }

    async fn request(
        &self,
        method: reqwest::Method,
        resource: &str,
        body: Option<Value>,
    ) -> io::Result<Value> {
        let url = self
            .origin
            .join(&format!("/api/v1/{resource}"))
            .map_err(|_| invalid())?;
        let mut request = self.client.request(method, url).bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| invalid())?
            .error_for_status()
            .map_err(|_| invalid())?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| invalid())? {
            if data.len() + chunk.len() > BODY_LIMIT {
                return Err(invalid());
            }
            data.extend_from_slice(&chunk);
        }
        let mut envelope: Value = serde_json::from_slice(&data).map_err(|_| invalid())?;
        if envelope["code"] != 0 {
            return Err(invalid());
        }
        envelope
            .get_mut("data")
            .map(Value::take)
            .ok_or_else(invalid)
    }
}

fn managed_model(config: &Value, model: &str, local_oauth: bool) -> bool {
    let provider = &config["providers"][PROVIDER];
    config["models"][model]["provider"] == PROVIDER
        && provider["type"] == "kimi"
        && config["models"][model]["has_api_key"] != true
        && local_oauth
        && provider["api_key_env"].is_null()
        && provider["base_url"]
            .as_str()
            .and_then(|url| Url::parse(url).ok())
            .is_some_and(|url| {
                url.scheme() == "https"
                    && matches!(
                        (url.host_str(), url.path().trim_end_matches('/')),
                        (Some("code.kimi.com" | "code.kimi.ai"), "/kimi-code")
                            | (Some("api.kimi.com" | "api.kimi.ai"), "/coding/v1")
                    )
                    && url.port().is_none()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
}

fn normalize(body: &Value) -> RuntimeUsage {
    if body["kind"] != "ok" {
        return unavailable();
    }
    let quota = &body["quota"];
    let mut windows = Vec::new();
    for (name, bucket, duration_minutes) in [
        ("limit5h", RuntimeQuotaBucket::KimiPlan, Some(300)),
        ("limit7d", RuntimeQuotaBucket::KimiPlan, Some(10_080)),
        ("monthTotal", RuntimeQuotaBucket::KimiMonthly, None),
        ("monthCode", RuntimeQuotaBucket::KimiCode, None),
    ] {
        let w = &quota["usages"][name];
        if let Some(used) = w["usedRatio"]
            .as_f64()
            .filter(|used| (0.0..=1.0).contains(used))
        {
            windows.push(RuntimeQuotaWindow {
                bucket: Some(bucket),
                duration_minutes,
                used_percent: Some(used * 100.0),
                resets_at: w["resetAt"].as_str().and_then(reset_timestamp),
            });
        }
    }
    let balance = wallet(&quota["extraUsage"]);
    if windows.is_empty() && balance.is_none() {
        return unavailable();
    }
    RuntimeUsage {
        status: RuntimeUsageStatus::Available,
        windows,
        balance,
        credits: None,
    }
}

fn wallet(wallet: &Value) -> Option<RuntimeBalance> {
    let cents = wallet["balanceCents"]
        .as_u64()
        .filter(|cents| *cents < 100_000_000_000_000)?;
    let currency = match wallet["currency"].as_str()? {
        "USD" | "usd" => RuntimeCurrency::Usd,
        "CNY" | "cny" => RuntimeCurrency::Cny,
        "EUR" | "eur" => RuntimeCurrency::Eur,
        "GBP" | "gbp" => RuntimeCurrency::Gbp,
        _ => return None,
    };
    Some(RuntimeBalance {
        amount: format!("{}.{:02}", cents / 100, cents % 100),
        currency,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kimi_usage_is_account_quota_and_money_not_session_totals() {
        let frame = json!({"kind":"ok", "email":"hidden@example.test", "quota":{
            "usages":{"limit5h":{"usedRatio":0.51,"resetAt":"2027-01-06T08:09:10Z"},
                      "limit7d":{"usedRatio":0.8},"monthCode":{"usedRatio":0.2}},
            "extraUsage":{"balanceCents":2309,"currency":"CNY","totalCents":9000},
            "tokens":500
        }});
        let usage = normalize(&frame);
        assert_eq!(usage.windows.len(), 3);
        assert_eq!(usage.windows[0].duration_minutes, Some(300));
        assert!(usage.windows[0].resets_at.is_some());
        assert_eq!(usage.windows[2].bucket, Some(RuntimeQuotaBucket::KimiCode));
        assert_eq!(usage.balance.unwrap().amount, "23.09");
        assert_eq!(
            normalize(&json!({"kind":"error"})).status,
            RuntimeUsageStatus::Unavailable
        );
    }

    #[test]
    fn isolated_kimi_models_match_each_agents_route_independently() {
        let mut config = json!({
            "default_model": "custom",
            "models": {
                "managed": {"provider": PROVIDER},
                "alternate": {"provider": PROVIDER},
                "override": {"provider": PROVIDER, "has_api_key": true},
                "custom": {"provider": "other"}
            },
            "providers": {(PROVIDER): {"type": "kimi", "base_url": "https://code.kimi.ai/kimi-code"}}
        });
        let routes = ManagedModels::from_config(&config, true);
        assert!(routes.allows(Some("managed")));
        assert!(routes.allows(Some("alternate")));
        assert!(!routes.allows(Some("override")));
        assert!(!routes.allows(Some("custom")));
        assert!(!routes.allows(None));

        config["default_model"] = json!("managed");
        let routes = ManagedModels::from_config(&config, true);
        assert!(routes.allows(None));
        assert!(!routes.allows(Some("removed")));
    }

    #[test]
    fn kimi_requires_the_native_managed_model_without_a_key_override() {
        let mut config = json!({"models":{"kimi":{"provider":"managed:kimi-code"},"api":{"provider":"other"}},
                            "providers":{"managed:kimi-code":{"type":"kimi","has_api_key":false,"base_url":"https://code.kimi.ai/kimi-code"}}});
        assert!(managed_model(&config, "kimi", true));
        assert!(!managed_model(&config, "kimi", false));
        assert!(!managed_model(&config, "api", true));
        config["providers"][PROVIDER]["api_key_env"] = json!("API_KEY");
        assert!(!managed_model(&config, "kimi", true));
        for origin in [
            "https://127.0.0.1:3456",
            "http://127.0.0.1:3456/path",
            "http://evil.test:3456",
            "http://host@127.0.0.1:3456",
        ] {
            assert!(
                LocalApi::new(&json!({"origin": origin,"token":"01234567890123456789"})).is_err()
            );
        }
    }
}
