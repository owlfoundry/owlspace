use std::{collections::HashSet, net::SocketAddr, time::Duration};

use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use owlspace_types::cloud_agents::{
    AnthropicCatalogAgent, AnthropicCatalogEnvironment, AnthropicEnvironmentKind,
    AnthropicNetworkingMode, AnthropicNetworkingSummary, AnthropicPackageSummary,
    AnthropicSessionResource, CloudAgentBinding, CloudCatalogResource, CloudProviderCatalog,
    CloudProviderKind,
};
use reqwest::{
    Client, Method, RequestBuilder, StatusCode,
    multipart::{Form, Part},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::Url;

use super::driver::{
    ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudCatalog,
    CloudDriverCapabilities, CloudDriverError as Error, CloudDriverFuture, CloudSubmitReceipt,
    CloudTurnSubmit, ContextCreateAttempt, ContextCreateRequest, DecryptedCloudConnection,
    PendingApprovals, RemoteContextRef, RemoteRunHandle, RemoteRunObservation, RemoteRunState,
    SteerMode, StopDisposition, SubmissionMode, TurnSubmitAttempt,
};
use super::{
    PreparedSkills, SkillSnapshot,
    skills::{Mapping, decode_upload},
};
use crate::dispatch::{Availability, ExecutorFuture, UnavailableReason};

const PROVIDER: CloudProviderKind = CloudProviderKind::AnthropicManaged;
const MAX_PAGES: usize = 20;
const PAGE_SIZE: &str = "100";
const CONTEXT_KEY: &str = "owlspace_context_key";
const OBSERVATION_EVENTS: &[&str] = &[
    "user.message",
    "user.interrupt",
    "user.tool_confirmation",
    "user.custom_tool_result",
    "user.tool_result",
    "agent.message",
    "agent.custom_tool_use",
    "agent.mcp_tool_use",
    "agent.tool_use",
    "agent.tool_result",
    "agent.mcp_tool_result",
    "session.status_idle",
    "session.status_running",
    "session.status_rescheduled",
    "session.status_terminated",
];
const STOP_EVENTS: &[&str] = &[
    "user.message",
    "user.interrupt",
    "user.tool_confirmation",
    "session.status_idle",
    "session.status_running",
    "session.status_rescheduled",
    "session.status_terminated",
];

/// Adapter for the Claude Managed Agents beta API.
pub struct AnthropicManagedDriver {
    client: Client,
    loopback_base_url: Option<Url>,
}

impl Default for AnthropicManagedDriver {
    fn default() -> Self {
        Self {
            client: Self::client_builder()
                .build()
                .expect("build Anthropic HTTPS client"),
            loopback_base_url: None,
        }
    }
}

impl AnthropicManagedDriver {
    fn client_builder() -> reqwest::ClientBuilder {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
    }

    /// Inject a local HTTP mock without changing the connection's fixed-origin policy.
    ///
    /// # Errors
    /// Returns `Rejected` for a non-loopback address or `Unavailable` if the client cannot initialize.
    #[doc(hidden)]
    pub fn for_loopback_test(address: SocketAddr) -> Result<Self, Error> {
        if !address.ip().is_loopback() {
            return Err(Error::Rejected);
        }
        Ok(Self {
            client: Self::client_builder()
                .no_proxy()
                .build()
                .map_err(|_| Error::Unavailable)?,
            loopback_base_url: Some(
                Url::parse(&format!("http://{address}")).map_err(|_| Error::Rejected)?,
            ),
        })
    }

    fn request(
        &self,
        conn: &DecryptedCloudConnection,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<RequestBuilder, Error> {
        if conn.provider_kind != PROVIDER
            || path.iter().any(|part| matches!(*part, "" | "." | ".."))
        {
            return Err(Error::Rejected);
        }
        let base = super::secrets::base_url(PROVIDER, Some(&conn.base_url))
            .map_err(|_| Error::Rejected)?;
        let mut url = match &self.loopback_base_url {
            Some(url) => url.clone(),
            None => Url::parse(&base).map_err(|_| Error::Rejected)?,
        };
        url.path_segments_mut()
            .map_err(|()| Error::Rejected)?
            .extend(std::iter::once("v1").chain(path.iter().copied()));
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        let mut request = self.client.request(method, url);
        request = if path == ["files"] {
            request
                .header("x-api-key", conn.api_key.expose())
                .header("anthropic-version", "2023-06-01")
                .header("anthropic-beta", "files-api-2025-04-14")
        } else {
            request
                .bearer_auth(conn.api_key.expose())
                .header("anthropic-version", "2026-10-21")
                .header("anthropic-beta", "managed-agents-2026-04-01")
        };
        if let Some(scope) = &conn.external_scope_id {
            request = request.header("anthropic-workspace-id", scope);
        }
        Ok(request)
    }

    async fn pages<T: DeserializeOwned>(
        &self,
        conn: &DecryptedCloudConnection,
        path: &[&str],
        query: &[(&str, &str)],
        stop_after: impl Fn(&T) -> bool,
    ) -> Result<Vec<T>, Error> {
        let mut items = Vec::new();
        let mut cursor = None::<String>;
        let mut seen = HashSet::new();
        for _ in 0..MAX_PAGES {
            let mut params = vec![("limit", PAGE_SIZE)];
            params.extend_from_slice(query);
            if let Some(cursor) = &cursor {
                params.push(("page", cursor));
            }
            let page: Page<T> = decode(self.request(conn, Method::GET, path, &params)?).await?;
            for item in page.data {
                let stop = stop_after(&item);
                items.push(item);
                if stop {
                    return Ok(items);
                }
            }
            let Some(next) = page.next_page else {
                return Ok(items);
            };
            if next.is_empty() || !seen.insert(next.clone()) {
                return Err(Error::Unavailable);
            }
            cursor = Some(next);
        }
        // An incomplete scan is not evidence of absence for a mutation retry.
        Err(Error::Unavailable)
    }

    async fn events(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        types: &[&str],
        anchor: Option<&str>,
    ) -> Result<Vec<Event>, Error> {
        let mut query = vec![("order", "desc")];
        query.extend(types.iter().map(|kind| ("types[]", *kind)));
        self.pages(
            conn,
            &["sessions", session, "events"],
            &query,
            |event: &Event| anchor == Some(event.id.as_str()),
        )
        .await
        .map_err(|_| Error::Unavailable)
    }

    async fn send_events(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        events: Vec<Value>,
    ) -> Result<Vec<Event>, Error> {
        let count = events.len();
        let result: SentEvents = decode(
            self.request(conn, Method::POST, &["sessions", session, "events"], &[])?
                .json(&json!({"events": events})),
        )
        .await?;
        if result.data.len() != count || result.data.iter().any(|event| event.id.is_empty()) {
            return Err(Error::Unavailable);
        }
        Ok(result.data)
    }

    async fn catalog_agent(
        &self,
        conn: &DecryptedCloudConnection,
        agent: Agent,
    ) -> Result<AnthropicCatalogAgent, Error> {
        let mut versions = vec![agent.version];
        match self
            .pages::<AgentVersion>(conn, &["agents", &agent.id, "versions"], &[], |_| false)
            .await
        {
            Ok(items) => versions.extend(items.into_iter().map(|item| item.version)),
            Err(Error::Absent) => {} // Older deployments may expose only the current version.
            Err(error) => return Err(error),
        }
        versions.sort_unstable_by(|a, b| b.cmp(a));
        versions.dedup();
        Ok(AnthropicCatalogAgent {
            id: agent.id,
            name: agent.name,
            description: agent.description,
            versions,
        })
    }
}

async fn send(request: RequestBuilder) -> Result<reqwest::Response, Error> {
    let (client, request) = request.build_split();
    let request = request.map_err(|_| Error::Rejected)?;
    let get = request.method() == Method::GET;
    let response = client
        .execute(request)
        .await
        .map_err(|_| Error::Unavailable)?;
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::NOT_FOUND if get => Err(Error::Absent),
        StatusCode::BAD_REQUEST
        | StatusCode::UNAUTHORIZED
        | StatusCode::FORBIDDEN
        | StatusCode::NOT_FOUND
        | StatusCode::UNPROCESSABLE_ENTITY => Err(Error::Rejected),
        // These responses do not establish that the provider made no change.
        _ => Err(Error::Unavailable),
    }
}

async fn decode<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Error> {
    send(request)
        .await?
        .json()
        .await
        .map_err(|_| Error::Unavailable)
}

#[derive(Deserialize)]
struct Page<T> {
    data: Vec<T>,
    next_page: Option<String>,
}

#[derive(Deserialize)]
struct AgentVersion {
    version: i64,
}

#[derive(Deserialize)]
struct Agent {
    id: String,
    version: i64,
    name: Option<String>,
    description: Option<String>,
    archived_at: Option<String>,
    #[serde(default)]
    mcp_servers: Vec<McpServer>,
}

#[derive(Deserialize)]
struct McpServer {
    #[serde(rename = "type")]
    kind: String,
    url: Option<String>,
}

#[derive(Deserialize)]
struct Environment {
    id: String,
    name: Option<String>,
    archived_at: Option<String>,
    config: EnvironmentConfig,
}

#[derive(Deserialize)]
struct EnvironmentConfig {
    #[serde(rename = "type")]
    kind: AnthropicEnvironmentKind,
    networking: Option<Networking>,
    packages: Option<AnthropicPackageSummary>,
}

#[derive(Deserialize)]
struct Networking {
    #[serde(rename = "type")]
    mode: AnthropicNetworkingMode,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    allow_package_managers: Option<bool>,
    allow_mcp_servers: Option<bool>,
}

impl From<Environment> for AnthropicCatalogEnvironment {
    fn from(env: Environment) -> Self {
        Self {
            id: env.id,
            name: env.name,
            kind: env.config.kind,
            networking: env
                .config
                .networking
                .map(|network| AnthropicNetworkingSummary {
                    mode: network.mode,
                    allowed_hosts: network.allowed_hosts,
                    allow_package_managers: network.allow_package_managers,
                }),
            packages: env.config.packages,
        }
    }
}

#[derive(Deserialize)]
struct Vault {
    id: String,
    display_name: Option<String>,
    archived_at: Option<String>,
}

#[derive(Deserialize)]
struct UploadedFile {
    id: String,
}

#[derive(Deserialize)]
struct Session {
    id: String,
    #[serde(default)]
    metadata: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct SessionStatus {
    status: SessionState,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SessionState {
    Idle,
    Running,
    Rescheduling,
    Terminated,
}

#[derive(Deserialize)]
struct SentEvents {
    data: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    processed_at: Option<String>,
    #[serde(default)]
    content: Vec<Content>,
    stop_reason: Option<StopReason>,
    evaluated_permission: Option<String>,
    #[serde(alias = "mcp_tool_use_id", alias = "custom_tool_use_id")]
    tool_use_id: Option<String>,
    result: Option<Value>,
}

#[derive(Deserialize)]
struct Content {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct StopReason {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    event_ids: Vec<String>,
}

fn http_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    if url.path().ends_with('/') {
        url.path_segments_mut().ok()?.pop_if_empty();
    }
    Some(url)
}

fn allows_host(pattern: &str, host: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    let pattern = pattern.trim_end_matches('.');
    pattern == host
        || pattern.strip_prefix("*.").is_some_and(|suffix| {
            host.strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with('.'))
        })
}

fn one_match<T>(mut items: impl Iterator<Item = T>) -> Result<Option<T>, Error> {
    let first = items.next();
    if items.next().is_some() {
        return Err(Error::Unavailable);
    }
    Ok(first)
}

fn session_id(context: Option<&RemoteContextRef>) -> Result<&str, Error> {
    match context {
        Some(RemoteContextRef::Session(id)) => Ok(id),
        _ => Err(Error::Rejected),
    }
}

pub(super) fn skill_file_budget(binding: &CloudAgentBinding) -> usize {
    const SESSION_RESOURCE_LIMIT: usize = 500;
    const NATIVE_SKILL_FILE_LIMIT: usize = 100;
    let existing = match binding {
        CloudAgentBinding::AnthropicManaged { resources, .. } => {
            resources.as_ref().map_or(0, Vec::len)
        }
        _ => return 0,
    };
    SESSION_RESOURCE_LIMIT
        .saturating_sub(existing)
        .min(NATIVE_SKILL_FILE_LIMIT)
}

fn resource_body(resource: &AnthropicSessionResource) -> Value {
    match resource {
        AnthropicSessionResource::GitHubRepository {
            url,
            reference,
            mount_path,
        } => {
            let mut resource =
                json!({"type": "github_repository", "url": url, "mount_path": mount_path});
            if let Some(reference) = reference {
                resource["checkout"] = if reference.len() == 40
                    && reference.bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    json!({"type": "commit", "sha": reference})
                } else {
                    json!({"type": "branch", "name": reference})
                };
            }
            resource
        }
        _ => json!(resource),
    }
}

fn receipt(session: &str, event: Event) -> Result<CloudSubmitReceipt, Error> {
    if event.kind != "user.message" || event.id.is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(CloudSubmitReceipt {
        context_ref: RemoteContextRef::Session(session.to_owned()),
        run_ref: None,
        entry_ref: Some(event.id),
        state: RemoteRunState::Queued,
    })
}

struct Turn<'a> {
    anchor: &'a Event,
    events: &'a [Event],
    has_successor: bool,
}

impl Turn<'_> {
    fn has_interrupt(&self) -> bool {
        self.events
            .iter()
            .any(|event| event.kind == "user.interrupt")
    }
}

// Keep the boundary as well as the slice; a later user message changes what we may do.
fn turn_events<'a>(events: &'a [Event], entry: &str) -> Result<Turn<'a>, Error> {
    let Some(anchor) = events
        .last()
        .filter(|event| event.id == entry && event.kind == "user.message")
    else {
        return Err(Error::Unavailable);
    };
    let after = &events[..events.len() - 1];
    let successor = after.iter().rposition(|event| event.kind == "user.message");
    Ok(Turn {
        anchor,
        events: &after[successor.map_or(0, |position| position + 1)..],
        has_successor: successor.is_some(),
    })
}

fn confirmation<'a>(events: &'a [Event], id: &str) -> Option<&'a Event> {
    events.iter().find(|event| {
        event.kind == "user.tool_confirmation" && event.tool_use_id.as_deref() == Some(id)
    })
}

fn tool_resolved(events: &[Event], id: &str) -> bool {
    events.iter().any(|event| {
        matches!(
            event.kind.as_str(),
            "agent.tool_result"
                | "agent.mcp_tool_result"
                | "user.tool_result"
                | "user.custom_tool_result"
        ) && event.tool_use_id.as_deref() == Some(id)
    })
}

fn approval_tool(event: &Event) -> bool {
    matches!(event.kind.as_str(), "agent.tool_use" | "agent.mcp_tool_use")
        && event.evaluated_permission.as_deref() == Some("ask")
}

fn active_tool(events: &[Event], id: &str) -> bool {
    confirmation(events, id).is_none() && !tool_resolved(events, id)
}

fn paused_reason(events: &[Event]) -> Option<&StopReason> {
    let (_, status) = latest_status(events)?;
    (status.kind == "session.status_idle")
        .then_some(status.stop_reason.as_ref())
        .flatten()
}

fn intervention(reason: &str) -> RemoteRunState {
    RemoteRunState::Intervention {
        reason: reason.into(),
    }
}

fn approval_state(events: &[Event]) -> RemoteRunState {
    let mut pending = Vec::new();
    if let Some(reason) = paused_reason(events) {
        if reason.kind != "requires_action" {
            return intervention("unknown_stop_reason");
        }
        if reason.event_ids.is_empty() {
            return intervention("missing_pending_tool_call");
        }
        for id in &reason.event_ids {
            let Some(call) = events.iter().find(|event| event.id == *id) else {
                return intervention("missing_pending_tool_call");
            };
            if call.kind == "agent.custom_tool_use" && !tool_resolved(events, id) {
                return intervention("custom_tool_required");
            }
            if !approval_tool(call) {
                return intervention("unsupported_pending_tool_call");
            }
            if active_tool(events, id) && !pending.contains(id) {
                pending.push(id.clone());
            }
        }
    } else {
        // An `ask` event can require confirmation while the session still reports running.
        for event in events {
            if event.kind == "agent.custom_tool_use"
                && matches!(event.evaluated_permission.as_deref(), Some("allow" | "ask"))
                && !tool_resolved(events, &event.id)
            {
                return intervention("custom_tool_required");
            }
            if approval_tool(event) && active_tool(events, &event.id) {
                pending.push(event.id.clone());
            }
        }
    }
    if pending.is_empty() {
        RemoteRunState::Running
    } else {
        RemoteRunState::AwaitingApproval {
            pending_approvals: pending,
        }
    }
}

fn latest_status(events: &[Event]) -> Option<(usize, &Event)> {
    events.iter().enumerate().find(|(_, event)| {
        matches!(
            event.kind.as_str(),
            "session.status_idle"
                | "session.status_running"
                | "session.status_rescheduled"
                | "session.status_terminated"
        )
    })
}

fn terminal_event(event: &Event) -> bool {
    event.kind == "session.status_terminated"
        || (event.kind == "session.status_idle"
            && event.stop_reason.as_ref().is_some_and(|reason| {
                matches!(reason.kind.as_str(), "end_turn" | "budget_reached")
            }))
}

fn terminal_outcome(events: &[Event]) -> Option<RemoteRunState> {
    let (position, terminal) = events
        .iter()
        .enumerate()
        .find(|(_, event)| terminal_event(event))?;
    if terminal.kind == "session.status_terminated" {
        return Some(terminated());
    }
    if terminal.stop_reason.as_ref()?.kind == "budget_reached" {
        return Some(RemoteRunState::Failed {
            reason: "budget_reached".into(),
        });
    }
    let before = &events[position + 1..];
    let interrupted = before
        .iter()
        .take_while(|event| !event.kind.starts_with("session.status_"))
        .any(|event| event.kind == "user.interrupt" && event.processed_at.is_some());
    if interrupted {
        return Some(RemoteRunState::Cancelled);
    }
    let summary = before
        .iter()
        .find(|event| event.kind == "agent.message")
        .and_then(|event| event.content.iter().find(|block| block.kind == "text"))
        .and_then(|block| block.text.as_ref())
        .map(|text| text.chars().take(1024).collect());
    Some(RemoteRunState::Completed { summary })
}

fn terminated() -> RemoteRunState {
    RemoteRunState::Failed {
        reason: "session_terminated".into(),
    }
}

fn observe(status: SessionState, turn: &Turn<'_>) -> Result<RemoteRunState, Error> {
    if turn.anchor.processed_at.is_some()
        && let Some(outcome) = terminal_outcome(turn.events)
    {
        return Ok(outcome);
    }
    if turn.has_successor {
        return Err(Error::Unavailable);
    }
    if status == SessionState::Terminated {
        return Ok(terminated());
    }
    if turn.has_interrupt() {
        // Even a queued interrupt makes the turn unsafe to renew or approve.
        return Err(Error::Unavailable);
    }
    if turn.anchor.processed_at.is_none() {
        return Ok(RemoteRunState::Queued);
    }
    Ok(approval_state(turn.events))
}

impl CloudAgentDriver for AnthropicManagedDriver {
    fn provider_kind(&self) -> CloudProviderKind {
        PROVIDER
    }

    fn capabilities(&self) -> CloudDriverCapabilities {
        CloudDriverCapabilities {
            requires_empty_context_first: true,
            supports_cancel: true,
            steer_mode: SteerMode::Unsupported,
        }
    }

    fn check_health<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability> {
        Box::pin(async move {
            if let Ok(request) = self.request(conn, Method::GET, &["agents"], &[("limit", "1")])
                && let Ok(response) = send(request).await
                && response.status() == StatusCode::OK
            {
                return Availability::Available;
            }
            Availability::Unavailable(UnavailableReason::Offline)
        })
    }

    fn discover_catalog<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudCatalog> {
        Box::pin(async move {
            let active = [("include_archived", "false")];
            let (agents, environments, vaults) = tokio::try_join!(
                self.pages::<Agent>(conn, &["agents"], &active, |_| false),
                self.pages::<Environment>(conn, &["environments"], &active, |_| false),
                self.pages::<Vault>(conn, &["vaults"], &active, |_| false),
            )?;
            let agents = stream::iter(
                agents
                    .into_iter()
                    .filter(|agent| agent.archived_at.is_none()),
            )
            .map(|agent| self.catalog_agent(conn, agent))
            .buffered(8)
            .try_collect()
            .await?;
            Ok(CloudProviderCatalog::AnthropicManaged {
                agents,
                environments: environments
                    .into_iter()
                    .filter(|env| env.archived_at.is_none())
                    .map(Into::into)
                    .collect(),
                vaults: vaults
                    .into_iter()
                    .filter(|vault| vault.archived_at.is_none())
                    .map(|vault| CloudCatalogResource {
                        id: vault.id,
                        name: vault.display_name,
                    })
                    .collect(),
            })
        })
    }

    fn verify_binding<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        binding: &'a CloudAgentBinding,
        expected: CloudBindingVerification<'a>,
    ) -> CloudDriverFuture<'a, ()> {
        Box::pin(async move {
            let CloudAgentBinding::AnthropicManaged {
                remote_agent_id,
                version,
                environment_id,
                vault_ids,
                ..
            } = binding
            else {
                return Err(Error::Rejected);
            };
            // Verify remote configuration, MCP URL, and resource presence. These reads cannot
            // prove which credential the provider will use to authenticate to OwlSpace MCP.
            let expected_url = http_url(expected.mcp_url).ok_or(Error::Rejected)?;
            let host = expected_url.host_str().ok_or(Error::Rejected)?;
            let version_string = version.map(|version| version.to_string());
            let query = version_string
                .as_deref()
                .map(|version| ("version", version));
            let agent_request = self.request(
                conn,
                Method::GET,
                &["agents", remote_agent_id],
                query.as_slice(),
            )?;
            let (agent, env): (Agent, Environment) = tokio::try_join!(
                decode(agent_request),
                decode(self.request(conn, Method::GET, &["environments", environment_id], &[])?),
            )?;
            if agent.id != *remote_agent_id
                || agent.archived_at.is_some()
                || version.is_some_and(|version| version != agent.version)
                || !agent.mcp_servers.iter().any(|mcp| {
                    mcp.kind == "url"
                        && mcp.url.as_deref().and_then(http_url).as_ref() == Some(&expected_url)
                })
                || env.id != *environment_id
                || env.archived_at.is_some()
                || env.config.networking.is_some_and(|network| {
                    network.mode == AnthropicNetworkingMode::Limited
                        && network.allow_mcp_servers != Some(true)
                        && !network
                            .allowed_hosts
                            .iter()
                            .any(|pattern| allows_host(pattern, host))
                })
            {
                return Err(Error::Rejected);
            }
            stream::iter(vault_ids.clone())
                .map(|id| async move {
                    let vault: Vault =
                        decode(self.request(conn, Method::GET, &["vaults", &id], &[])?).await?;
                    if vault.id != id || vault.archived_at.is_some() {
                        return Err(Error::Rejected);
                    }
                    Ok(())
                })
                .buffer_unordered(8)
                .try_collect::<Vec<()>>()
                .await?;
            Ok(())
        })
    }

    fn prepare_skills<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        _binding: &'a CloudAgentBinding,
        skills: &'a mut SkillSnapshot,
    ) -> CloudDriverFuture<'a, PreparedSkills> {
        Box::pin(async move {
            let mut resources = Vec::new();
            let mut failed = HashSet::new();
            'packages: for package in &skills.packages {
                let mut mounts = Vec::new();
                for file in &package.files {
                    if failed.contains(&file.sha256) {
                        continue 'packages;
                    }
                    if skills.mappings.get(&file.sha256).is_none() {
                        let filename = file.path.rsplit('/').next().expect("file path has a name");
                        let upload = async {
                            let part = Part::bytes(
                                skills
                                    .content
                                    .get(&file.sha256)
                                    .ok_or(Error::Unavailable)?
                                    .clone(),
                            )
                            .file_name(filename.to_owned())
                            .mime_str("application/octet-stream")
                            .map_err(|_| Error::Rejected)?;
                            let request = self
                                .request(conn, Method::POST, &["files"], &[])?
                                .multipart(Form::new().part("file", part));
                            let uploaded: UploadedFile =
                                decode_upload(send(request).await?).await?;
                            if uploaded.id.is_empty() {
                                return Err(Error::Unavailable);
                            }
                            Ok(Mapping {
                                id: uploaded.id,
                                version: String::new(),
                                name: String::new(),
                            })
                        };
                        let Ok(mapping) = upload.await else {
                            failed.insert(&file.sha256);
                            continue 'packages;
                        };
                        skills.mappings.record(file.sha256.clone(), mapping);
                    }
                    let mapping = skills
                        .mappings
                        .get(&file.sha256)
                        .expect("file mapping exists");
                    mounts.push(json!({
                        "type": "file", "file_id": mapping.id,
                        "mount_path": format!("/owlspace-skills/{}/{}/{}", package.scope, package.slug, file.path),
                    }));
                }
                resources.extend(mounts);
            }
            Ok(PreparedSkills::Session(resources))
        })
    }

    fn create_context<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        request: ContextCreateRequest<'a>,
    ) -> CloudDriverFuture<'a, RemoteContextRef> {
        Box::pin(async move {
            let CloudAgentBinding::AnthropicManaged {
                remote_agent_id,
                version,
                environment_id,
                vault_ids,
                resources,
            } = request.binding
            else {
                return Err(Error::Rejected);
            };
            if environment_id.is_empty() {
                return Err(Error::Rejected);
            }
            let key = request.key.to_string();
            if request.attempt_mode == ContextCreateAttempt::RecoverUncertain {
                let sessions: Vec<Session> = self
                    .pages(
                        conn,
                        &["sessions"],
                        &[("agent_id", remote_agent_id), ("include_archived", "true")],
                        |_| false,
                    )
                    .await
                    .map_err(|_| Error::Unavailable)?;
                if let Some(session) = one_match(
                    sessions
                        .into_iter()
                        .filter(|session| session.metadata.get(CONTEXT_KEY) == Some(&key)),
                )? {
                    return Ok(RemoteContextRef::Session(session.id));
                }
                // A negative list result cannot rule out the first non-idempotent POST.
                return Err(Error::Unavailable);
            }
            if request.mode == SubmissionMode::RecoverOnly {
                return Err(Error::Absent);
            }
            let agent = version.map_or_else(
                || json!(remote_agent_id),
                |version| json!({"type": "agent", "id": remote_agent_id, "version": version}),
            );
            let mut body = json!({
                "agent": agent,
                "environment_id": environment_id,
                "vault_ids": vault_ids,
                "metadata": {CONTEXT_KEY: key},
            });
            if resources.is_some() || !request.skills.is_empty() {
                body["resources"] = Value::Array(
                    resources
                        .iter()
                        .flatten()
                        .map(resource_body)
                        .chain(request.skills.iter().cloned())
                        .collect(),
                );
            }
            let session: Session = decode(
                self.request(conn, Method::POST, &["sessions"], &[])?
                    .json(&body),
            )
            .await?;
            if session.id.is_empty() {
                return Err(Error::Unavailable);
            }
            Ok(RemoteContextRef::Session(session.id))
        })
    }

    fn submit_turn<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        context: Option<&'a RemoteContextRef>,
        request: CloudTurnSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSubmitReceipt> {
        Box::pin(async move {
            let session = session_id(context)?;
            let marker = format!("OwlSpace delivery correlation: {}", request.submission_key);
            if request.attempt_mode == TurnSubmitAttempt::RecoverUncertain {
                let events = self.events(conn, session, &["user.message"], None).await?;
                let event = one_match(events.into_iter().filter(|event| {
                    event.kind == "user.message"
                        && event.content.first().is_some_and(|block| {
                            block.kind == "text" && block.text.as_deref() == Some(&marker)
                        })
                }))?
                .ok_or(Error::Unavailable)?;
                return receipt(session, event);
            }
            if request.mode == SubmissionMode::RecoverOnly {
                return Err(Error::Absent);
            }
            let event = json!({"type": "user.message", "content": [
                {"type": "text", "text": marker},
                {"type": "text", "text": request.input.to_string()},
            ]});
            let mut events = self.send_events(conn, session, vec![event]).await?;
            receipt(session, events.remove(0))
        })
    }

    fn observe_run<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation> {
        Box::pin(async move {
            let session = session_id(Some(&run.context_ref))?;
            let entry = run.entry_ref.as_deref().ok_or(Error::Unavailable)?;
            let status: SessionStatus =
                decode(self.request(conn, Method::GET, &["sessions", session], &[])?).await?;
            let events = self
                .events(conn, session, OBSERVATION_EVENTS, Some(entry))
                .await?;
            let turn = turn_events(&events, entry)?;
            Ok(RemoteRunObservation {
                state: observe(status.status, &turn)?,
            })
        })
    }

    fn approve_pending<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
        pending: &'a PendingApprovals,
        mode: SubmissionMode,
    ) -> CloudDriverFuture<'a, ApprovalResumeReceipt> {
        Box::pin(async move {
            let session = session_id(Some(&run.context_ref))?;
            let entry = run.entry_ref.as_deref().ok_or(Error::Rejected)?;
            let status: SessionStatus =
                decode(self.request(conn, Method::GET, &["sessions", session], &[])?).await?;
            let history = self
                .events(conn, session, OBSERVATION_EVENTS, Some(entry))
                .await?;
            let turn = turn_events(&history, entry)?;
            if turn.has_successor || turn.anchor.processed_at.is_none() || pending.is_empty() {
                return Err(Error::Rejected);
            }
            let mut seen = HashSet::new();
            let mut missing = Vec::new();
            for id in pending {
                if !seen.insert(id)
                    || !turn
                        .events
                        .iter()
                        .any(|event| event.id == *id && approval_tool(event))
                {
                    return Err(Error::Rejected);
                }
                match confirmation(turn.events, id) {
                    Some(event) if event.result.as_ref().and_then(Value::as_str) == Some("allow") => {}
                    Some(_) => return Err(Error::Rejected),
                    None if tool_resolved(turn.events, id) => return Err(Error::Rejected),
                    None => missing.push(json!({"type": "user.tool_confirmation", "tool_use_id": id, "result": "allow"})),
                }
            }
            // A complete prior approval can be reconciled without any write, even if that
            // approval already let the same turn finish before our receipt arrived.
            if !missing.is_empty() {
                if turn.has_interrupt() {
                    return Err(Error::Rejected);
                }
                if mode == SubmissionMode::RecoverOnly {
                    return Err(Error::Absent);
                }
                let RemoteRunState::AwaitingApproval { pending_approvals } =
                    observe(status.status, &turn)?
                else {
                    return Err(Error::Rejected);
                };
                if missing.len() != pending.len()
                    || !pending.iter().all(|id| pending_approvals.contains(id))
                {
                    return Err(Error::Rejected);
                }
                self.send_events(conn, session, missing).await?;
            }
            Ok(ApprovalResumeReceipt {
                successor_run_ref: None,
            })
        })
    }

    fn request_stop<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, StopDisposition> {
        Box::pin(async move {
            let session = session_id(Some(&run.context_ref))?;
            let status: SessionStatus =
                decode(self.request(conn, Method::GET, &["sessions", session], &[])?).await?;
            if status.status == SessionState::Terminated {
                return Ok(StopDisposition::ConfirmedStopped);
            }
            let Some(entry) = run.entry_ref.as_deref() else {
                return Ok(StopDisposition::Unknown);
            };
            let history = self.events(conn, session, STOP_EVENTS, Some(entry)).await?;
            let Ok(turn) = turn_events(&history, entry) else {
                return Ok(StopDisposition::Unknown);
            };
            let processed = turn.anchor.processed_at.is_some();
            if turn.has_successor {
                return Ok(if processed && turn.events.iter().any(terminal_event) {
                    StopDisposition::ConfirmedStopped
                } else {
                    StopDisposition::Unknown
                });
            }
            if !processed {
                // The session may still be idle, or running unrelated work, while this turn queues.
                return Ok(StopDisposition::StopRequested);
            }
            if status.status == SessionState::Idle {
                let stable_idle = latest_status(turn.events).is_some_and(|(position, latest)| {
                    latest.kind == "session.status_idle"
                        && !turn.events[..position].iter().any(|event| {
                            event.kind == "user.tool_confirmation"
                                || (event.kind == "user.interrupt" && event.processed_at.is_none())
                        })
                });
                return Ok(if stable_idle {
                    StopDisposition::ConfirmedStopped
                } else {
                    StopDisposition::StopRequested
                });
            }
            if turn.events.iter().any(terminal_event) {
                return Ok(StopDisposition::ConfirmedStopped);
            }
            if turn.has_interrupt() {
                return Ok(StopDisposition::StopRequested);
            }
            self.send_events(conn, session, vec![json!({"type": "user.interrupt"})])
                .await?;
            Ok(StopDisposition::StopRequested)
        })
    }
}
