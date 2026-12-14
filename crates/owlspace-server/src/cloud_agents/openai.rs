use std::{collections::HashSet, time::Duration};

use owlspace_types::cloud_agents::{
    CloudAgentBinding, CloudCatalogResource, CloudProviderCatalog, CloudProviderKind,
    OpenaiEnvironmentSelection,
};
use reqwest::{
    Client, Method, RequestBuilder, Response, StatusCode,
    multipart::{Form, Part},
};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::{Host, Url};

use crate::dispatch::{Availability, ExecutorFuture, UnavailableReason};

use super::{
    ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudCatalog,
    CloudDriverCapabilities, CloudDriverError, CloudDriverFuture, CloudSubmitReceipt,
    CloudTurnSubmit, ContextCreateAttempt, ContextCreateRequest, DecryptedCloudConnection,
    PendingApprovals, PreparedSkills, RemoteContextRef, RemoteRunHandle, RemoteRunObservation,
    RemoteRunState, SkillSnapshot, StopDisposition, SubmissionMode, base_url,
    skills::{Mapping, decode_upload},
};

const AGENTS: &[&str] = &["v1", "agents"];
const TEMPLATES: &[&str] = &["v1", "agents", "environments", "templates"];
const VAULTS: &[&str] = &["v1", "vaults"];
const SESSIONS: &[&str] = &["v1", "agents", "sessions"];
const CONTEXT_KEY: &str = "owlspace_context_key";
const MARKER_PREFIX: &str = "OwlSpace submission reference: ";
const PAGE_LIMIT: usize = 20;
const PAGE_SIZE: &str = "100";

type DriverResult<T> = Result<T, CloudDriverError>;
use CloudDriverError::{Rejected, Unavailable};

/// Adapter for the `OpenAI` Agents API public beta.
pub struct OpenAiAgentsDriver {
    http: Client,
    test_base_url: Option<Url>,
}

impl Default for OpenAiAgentsDriver {
    fn default() -> Self {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .expect("static OpenAI HTTP client configuration");
        Self {
            http,
            test_base_url: None,
        }
    }
}

impl OpenAiAgentsDriver {
    /// Route a directly injected test driver to a loopback HTTP fixture.
    /// Saved provider connections still go through the production origin policy.
    #[doc(hidden)]
    pub fn with_test_base_url(url: Url) -> DriverResult<Self> {
        let loopback = match url.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if url.scheme() != "http"
            || !loopback
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Rejected);
        }
        Ok(Self {
            test_base_url: Some(url),
            ..Self::default()
        })
    }

    fn request(
        &self,
        conn: &DecryptedCloudConnection,
        method: Method,
        path: &[&str],
    ) -> DriverResult<RequestBuilder> {
        self.request_query(conn, method, path, &[])
    }

    fn request_query(
        &self,
        conn: &DecryptedCloudConnection,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> DriverResult<RequestBuilder> {
        if conn.provider_kind != CloudProviderKind::OpenaiAgents {
            return Err(Rejected);
        }
        let fixed = base_url(conn.provider_kind, Some(&conn.base_url)).map_err(|_| Rejected)?;
        let mut url = match &self.test_base_url {
            Some(url) => url.clone(),
            None => Url::parse(&fixed).map_err(|_| Rejected)?,
        };
        // A remote ID is one opaque path segment, never an endpoint or traversal.
        if path
            .iter()
            .any(|segment| matches!(*segment, "" | "." | ".."))
        {
            return Err(Rejected);
        }
        url.path_segments_mut()
            .map_err(|()| Rejected)?
            .pop_if_empty()
            .extend(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        Ok(self
            .http
            .request(method, url)
            .bearer_auth(conn.api_key.expose())
            .header("OpenAI-Beta", "agents=v1"))
    }

    async fn get<T: DeserializeOwned>(
        &self,
        conn: &DecryptedCloudConnection,
        path: &[&str],
    ) -> DriverResult<T> {
        decode(self.request(conn, Method::GET, path)?).await
    }

    async fn page<T: DeserializeOwned>(
        &self,
        conn: &DecryptedCloudConnection,
        path: &[&str],
        after: Option<&str>,
    ) -> DriverResult<Page<T>> {
        let mut query = vec![("limit", PAGE_SIZE), ("order", "desc")];
        if let Some(after) = after {
            query.push(("after", after));
        }
        decode(self.request_query(conn, Method::GET, path, &query)?).await
    }

    async fn catalog_list(
        &self,
        conn: &DecryptedCloudConnection,
        path: &[&str],
    ) -> DriverResult<Vec<CloudCatalogResource>> {
        let mut resources = Vec::new();
        let mut cursor = Cursor::default();
        loop {
            let page = self
                .page::<CloudCatalogResource>(conn, path, cursor.after())
                .await?;
            let more = cursor.advance(&page)?;
            resources.extend(page.data);
            if !more {
                return Ok(resources);
            }
        }
    }

    async fn recover_session(
        &self,
        conn: &DecryptedCloudConnection,
        key: &str,
    ) -> DriverResult<Option<String>> {
        let mut matched = None;
        let mut cursor = Cursor::default();
        loop {
            // Scan without the eventually indexed metadata filter. A failed read
            // cannot resolve a create whose response was lost.
            let page = self
                .page::<SavedSession>(conn, SESSIONS, cursor.after())
                .await
                .map_err(|_| Unavailable)?;
            let more = cursor.advance(&page)?;
            for session in page.data {
                if session.metadata.get(CONTEXT_KEY).and_then(Value::as_str) == Some(key) {
                    if matched.is_some() || session.id.is_empty() {
                        return Err(Unavailable);
                    }
                    matched = Some(session.id);
                }
            }
            if !more {
                return Ok(matched);
            }
        }
    }

    async fn latest_root(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
    ) -> DriverResult<Option<Turn>> {
        let path = ["v1", "agents", "sessions", session, "turns"];
        let mut cursor = Cursor::default();
        loop {
            let page = self.page::<Turn>(conn, &path, cursor.after()).await?;
            let more = cursor.advance(&page)?;
            if let Some(turn) = page
                .data
                .into_iter()
                .find(|turn| turn.subagent_id.is_none())
            {
                return Ok(Some(turn.checked_root(session, None)?));
            }
            if !more {
                return Ok(None);
            }
        }
    }

    async fn require_active_root(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        turn_id: &str,
    ) -> DriverResult<()> {
        let latest = self.latest_root(conn, session).await?.ok_or(Unavailable)?;
        if latest.id != turn_id || latest.status.terminal().is_some() {
            return Err(Unavailable);
        }
        Ok(())
    }

    async fn get_turn(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        id: &str,
    ) -> DriverResult<Option<Turn>> {
        let response = send(self.request(
            conn,
            Method::GET,
            &["v1", "agents", "sessions", session, "turns", id],
        )?)
        .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(
            body::<Turn>(response)
                .await?
                .checked_root(session, Some(id))?,
        ))
    }

    async fn root_input_marker(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        turn: &Turn,
    ) -> DriverResult<Option<String>> {
        // Only the opening message identifies a new turn. A matching item added
        // later can be a steer into somebody else's active turn.
        let path = [
            "v1", "agents", "sessions", session, "turns", &turn.id, "items",
        ];
        let page: Page<Item> = decode(self.request_query(
            conn,
            Method::GET,
            &path,
            &[("limit", "20"), ("order", "asc")],
        )?)
        .await?;
        let first_user_message = page.data.iter().find(|item| item.is_user_message());
        Ok(first_user_message.and_then(Item::marker).map(str::to_owned))
    }

    async fn find_turn(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        marker: &str,
        baseline: Option<&str>,
    ) -> DriverResult<Option<Turn>> {
        // A 202 has no turn ID. The persisted root user message carries our marker
        // and the provider's turn ID, even if the turn finishes before the next poll.
        let path = ["v1", "agents", "sessions", session, "items"];
        let mut cursor = Cursor::default();
        let mut matched = None;
        'pages: loop {
            let page = self.page::<Item>(conn, &path, cursor.after()).await?;
            let more = cursor.advance(&page)?;
            for item in page.data {
                if baseline.is_some() && item.turn_id.as_deref() == baseline {
                    if item.marker() == Some(marker) {
                        return Err(Unavailable); // The message steered the old turn.
                    }
                    break 'pages;
                }
                if let Some(found) = item.marker() {
                    if found != marker {
                        // Core serializes OwlSpace turns within a context. A different
                        // durable OwlSpace submission is the end of this recovery window.
                        break 'pages;
                    }
                    let id = item
                        .turn_id
                        .filter(|id| !id.is_empty())
                        .ok_or(Unavailable)?;
                    if matched.is_some() {
                        return Err(Unavailable);
                    }
                    matched = Some(id);
                }
            }
            if !more {
                break;
            }
        }
        match matched {
            Some(id) => {
                let turn = self
                    .get_turn(conn, session, &id)
                    .await?
                    .ok_or(Unavailable)?;
                if self
                    .root_input_marker(conn, session, &turn)
                    .await?
                    .as_deref()
                    == Some(marker)
                {
                    Ok(Some(turn))
                } else {
                    Err(Unavailable)
                }
            }
            None => Ok(None),
        }
    }

    async fn resolve_turn(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        run: &RemoteRunHandle,
    ) -> DriverResult<Option<Turn>> {
        if let Some(id) = run.run_ref.as_deref() {
            return self
                .get_turn(conn, session, id)
                .await?
                .map(Some)
                .ok_or(Unavailable);
        }
        let Some(entry) = run.entry_ref.as_deref() else {
            return Ok(None);
        };
        let receipt: Entry = serde_json::from_str(entry).map_err(|_| Unavailable)?;
        // Read the start of the latest root directly. Its opening message stays
        // reachable even when a long turn pushes it out of recent session items.
        if let Some(root) = self.latest_root(conn, session).await?
            && receipt.baseline.as_deref() != Some(root.id.as_str())
            && self
                .root_input_marker(conn, session, &root)
                .await?
                .as_deref()
                == Some(&receipt.marker)
        {
            return Ok(Some(root));
        }
        self.find_turn(conn, session, &receipt.marker, receipt.baseline.as_deref())
            .await
    }

    async fn post_event_batch(
        &self,
        conn: &DecryptedCloudConnection,
        session: &str,
        key: &str,
        events: Value,
    ) -> DriverResult<()> {
        let response = send(
            self.request(
                conn,
                Method::POST,
                &["v1", "agents", "sessions", session, "events"],
            )?
            .header("Idempotency-Key", key)
            .json(&json!({ "events": events })),
        )
        .await?;
        if response.status() == StatusCode::ACCEPTED {
            return Ok(());
        }
        accepted(response)?;
        Err(Unavailable)
    }
}

async fn send(request: RequestBuilder) -> DriverResult<Response> {
    request.send().await.map_err(|_| Unavailable)
}

fn accepted(response: Response) -> DriverResult<Response> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::BAD_REQUEST
        | StatusCode::UNAUTHORIZED
        | StatusCode::FORBIDDEN
        | StatusCode::NOT_FOUND
        | StatusCode::UNPROCESSABLE_ENTITY => Err(Rejected),
        // Conflict can mean a request with the same key is still in flight.
        _ => Err(Unavailable),
    }
}

async fn body<T: DeserializeOwned>(response: Response) -> DriverResult<T> {
    accepted(response)?.json().await.map_err(|_| Unavailable)
}

async fn decode<T: DeserializeOwned>(request: RequestBuilder) -> DriverResult<T> {
    body(send(request).await?).await
}

#[derive(Deserialize)]
struct Page<T> {
    data: Vec<T>,
    has_more: bool,
    last_id: Option<String>,
}

#[derive(Default)]
struct Cursor {
    seen: HashSet<String>,
    after: Option<String>,
}

impl Cursor {
    fn after(&self) -> Option<&str> {
        self.after.as_deref()
    }

    fn advance<T>(&mut self, page: &Page<T>) -> DriverResult<bool> {
        if !page.has_more {
            return Ok(false);
        }
        let next = page
            .last_id
            .as_ref()
            .filter(|id| !id.is_empty())
            .ok_or(Unavailable)?;
        if page.data.is_empty() || !self.seen.insert(next.clone()) || self.seen.len() >= PAGE_LIMIT
        {
            return Err(Unavailable);
        }
        self.after = Some(next.clone());
        Ok(true)
    }
}

#[derive(Deserialize)]
struct UploadedSkill {
    id: String,
    default_version: Option<String>,
    version: Option<String>,
}

#[derive(Deserialize)]
struct ResourceId {
    id: String,
}

#[derive(Deserialize)]
struct SavedSession {
    id: String,
    metadata: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
struct SessionState {
    status: SessionStatus,
    required_actions: Vec<RequiredAction>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SessionStatus {
    Idle,
    InProgress,
    RequiresAction,
    Failed,
    BudgetReached,
}

#[derive(Deserialize)]
struct RequiredAction {
    #[serde(rename = "type")]
    kind: String,
    request_id: Option<String>,
    turn_id: Option<String>,
}

impl RequiredAction {
    fn approval_id(&self, turn: &Turn) -> DriverResult<&str> {
        if self.turn_id.as_deref() != Some(turn.id.as_str()) {
            return Err(Unavailable);
        }
        self.request_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .ok_or(Unavailable)
    }
}

#[derive(Deserialize)]
struct Turn {
    id: String,
    session_id: String,
    subagent_id: Option<String>,
    status: TurnStatus,
}

impl Turn {
    fn checked_root(self, session: &str, expected: Option<&str>) -> DriverResult<Self> {
        if self.id.is_empty()
            || self.session_id != session
            || self.subagent_id.is_some()
            || expected.is_some_and(|id| id != self.id)
        {
            return Err(Unavailable);
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TurnStatus {
    Queued,
    InProgress,
    Waiting,
    Completed,
    Failed,
    Cancelled,
}

impl TurnStatus {
    fn terminal(self) -> Option<RemoteRunState> {
        match self {
            Self::Completed => Some(RemoteRunState::Completed { summary: None }),
            Self::Cancelled => Some(RemoteRunState::Cancelled),
            Self::Failed => Some(RemoteRunState::Failed {
                reason: "OpenAI root turn failed".to_owned(),
            }),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    role: Option<String>,
    turn_id: Option<String>,
    #[serde(default)]
    content: Value,
}

impl Item {
    fn is_user_message(&self) -> bool {
        self.kind == "message" && self.role.as_deref() == Some("user")
    }

    fn marker(&self) -> Option<&str> {
        if !self.is_user_message() {
            return None;
        }
        let part = self.content.get(1)?;
        if part.get("type")?.as_str()? != "input_text" {
            return None;
        }
        let text = part.get("text")?.as_str()?;
        let digest = text.strip_prefix(MARKER_PREFIX)?;
        (digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(text)
    }
}

#[derive(serde::Serialize, Deserialize)]
struct Entry {
    marker: String,
    baseline: Option<String>,
}

fn normalized_mcp_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Some(url)
}

fn environment_config(environment: &OpenaiEnvironmentSelection) -> Value {
    match environment {
        OpenaiEnvironmentSelection::Template {
            environment_template_id,
            settings,
        } => {
            let mut value =
                json!({"type":"openai_hosted", "environment_template_id":environment_template_id});
            if let Some(settings) = settings {
                if let Some(size) = settings.container_size {
                    value["container_size"] = json!(size);
                }
                if let Some(enabled) = settings.desktop_enabled {
                    value["desktop"] = json!({"enabled":enabled});
                }
            }
            value
        }
        OpenaiEnvironmentSelection::SelfHosted {
            workspace_directory,
            capability_directories,
        } => {
            json!({"type":"self_hosted", "workspace_directory":workspace_directory, "capability_directories":capability_directories})
        }
    }
}

fn session_id(context: &RemoteContextRef) -> DriverResult<&str> {
    match context {
        RemoteContextRef::Session(id) if !id.is_empty() => Ok(id),
        _ => Err(Rejected),
    }
}

fn stable_key(operation: &str, parts: &impl serde::Serialize) -> String {
    let data = serde_json::to_vec(parts).expect("serializable OpenAI operation key parts");
    format!(
        "owlspace-{operation}-{}",
        hex::encode(digest(&SHA256, &data))
    )
}

fn receipt(session: &str, entry: &Entry, turn: Option<Turn>) -> CloudSubmitReceipt {
    CloudSubmitReceipt {
        context_ref: RemoteContextRef::Session(session.to_owned()),
        run_ref: turn.map(|turn| turn.id),
        entry_ref: Some(
            serde_json::to_string(entry).expect("serializable OpenAI submission marker"),
        ),
        state: RemoteRunState::Queued,
    }
}

fn intervention(reason: &str) -> RemoteRunState {
    RemoteRunState::Intervention {
        reason: reason.to_owned(),
    }
}

impl CloudAgentDriver for OpenAiAgentsDriver {
    fn provider_kind(&self) -> CloudProviderKind {
        CloudProviderKind::OpenaiAgents
    }

    fn capabilities(&self) -> CloudDriverCapabilities {
        CloudDriverCapabilities {
            requires_empty_context_first: true,
            supports_cancel: true,
            ..CloudDriverCapabilities::default()
        }
    }

    fn check_health<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability> {
        Box::pin(async move {
            if let Ok(request) = self.request_query(conn, Method::GET, AGENTS, &[("limit", "1")])
                && let Ok(response) = send(request).await
                && response.status() == StatusCode::OK
            {
                Availability::Available
            } else {
                Availability::Unavailable(UnavailableReason::Offline)
            }
        })
    }

    fn discover_catalog<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudCatalog> {
        Box::pin(async move {
            let (agents, environment_templates, vaults) = tokio::try_join!(
                self.catalog_list(conn, AGENTS),
                self.catalog_list(conn, TEMPLATES),
                self.catalog_list(conn, VAULTS),
            )?;
            Ok(CloudProviderCatalog::OpenaiAgents {
                agents,
                environment_templates,
                vaults,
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
            let CloudAgentBinding::OpenaiAgents {
                remote_agent_id,
                environment,
                vault_ids,
            } = binding
            else {
                return Err(Rejected);
            };
            // Verify provider configuration, not live MCP identity: saved tools
            // omit credentials and a Vault ID does not identify its token holder.
            let mcp_url = normalized_mcp_url(expected.mcp_url).ok_or(Rejected)?;
            let agent: Value = self.get(conn, &["v1", "agents", remote_agent_id]).await?;
            if agent["id"].as_str() != Some(remote_agent_id)
                || !agent["tools"].as_array().is_some_and(|tools| {
                    tools.iter().any(|tool| {
                        tool["type"] == "mcp"
                            && tool["transport"]["server_url"]
                                .as_str()
                                .or_else(|| tool["server_url"].as_str())
                                .and_then(normalized_mcp_url)
                                .as_ref()
                                == Some(&mcp_url)
                    })
                })
            {
                return Err(Rejected);
            }
            if let Some(OpenaiEnvironmentSelection::Template {
                environment_template_id: id,
                ..
            }) = environment
                && self
                    .get::<ResourceId>(conn, &["v1", "agents", "environments", "templates", id])
                    .await?
                    .id
                    != *id
            {
                return Err(Rejected);
            }
            for id in vault_ids {
                if self
                    .get::<ResourceId>(conn, &["v1", "vaults", id])
                    .await?
                    .id
                    != *id
                {
                    return Err(Rejected);
                }
            }
            Ok(())
        })
    }

    fn prepare_skills<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        binding: &'a CloudAgentBinding,
        skills: &'a mut SkillSnapshot,
    ) -> CloudDriverFuture<'a, PreparedSkills> {
        Box::pin(async move {
            let CloudAgentBinding::OpenaiAgents { environment, .. } = binding else {
                return Err(Rejected);
            };
            match environment {
                Some(OpenaiEnvironmentSelection::SelfHosted { .. }) => {
                    return Ok(PreparedSkills::None);
                }
                Some(OpenaiEnvironmentSelection::Template {
                    environment_template_id,
                    ..
                }) => {
                    // Inline skills override the template field. Preserve an existing template list.
                    let template: Value = self
                        .get(
                            conn,
                            &[
                                "v1",
                                "agents",
                                "environments",
                                "templates",
                                environment_template_id,
                            ],
                        )
                        .await?;
                    if template
                        .get("skills")
                        .and_then(Value::as_array)
                        .is_some_and(|s| !s.is_empty())
                    {
                        return Ok(PreparedSkills::None);
                    }
                }
                None => {}
            }
            let mut attachments = Vec::new();
            let mut names = HashSet::new();
            for package in &skills.packages {
                if !names.insert(&package.slug) {
                    continue;
                }
                if skills.mappings.get(&package.digest).is_none() {
                    let upload = async {
                        let zip = package.zip(&skills.content).map_err(|_| Rejected)?;
                        let part = Part::bytes(zip)
                            .file_name(format!("{}.zip", package.slug))
                            .mime_str("application/zip")
                            .map_err(|_| Rejected)?;
                        let request = self
                            .request(conn, Method::POST, &["v1", "skills"])?
                            .multipart(Form::new().part("files", part));
                        let skill: UploadedSkill =
                            decode_upload(accepted(send(request).await?)?).await?;
                        let version = skill
                            .default_version
                            .or(skill.version)
                            .filter(|v| !v.is_empty())
                            .ok_or(Unavailable)?;
                        if skill.id.is_empty() {
                            return Err(Unavailable);
                        }
                        Ok(Mapping {
                            id: skill.id,
                            version,
                            name: package.slug.clone(),
                        })
                    };
                    let Ok(mapping) = upload.await else {
                        continue;
                    };
                    skills.mappings.record(package.digest.clone(), mapping);
                }
                let mapping = skills
                    .mappings
                    .get(&package.digest)
                    .expect("skill mapping exists");
                attachments.push(json!({
                    "type": "skill_reference", "skill_id": mapping.id, "version": mapping.version,
                }));
            }
            Ok(PreparedSkills::Session(attachments))
        })
    }

    fn create_context<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        request: ContextCreateRequest<'a>,
    ) -> CloudDriverFuture<'a, RemoteContextRef> {
        Box::pin(async move {
            let CloudAgentBinding::OpenaiAgents {
                remote_agent_id,
                environment,
                vault_ids,
            } = request.binding
            else {
                return Err(Rejected);
            };
            let key = request.key.to_string();
            if request.attempt_mode != ContextCreateAttempt::Fresh
                || request.mode == SubmissionMode::RecoverOnly
            {
                // A zero-match list can lag a successful create. Never replay it.
                return self
                    .recover_session(conn, &key)
                    .await?
                    .map(RemoteContextRef::Session)
                    .ok_or(Unavailable);
            }
            // The API requires an environment. `none` requires initial input, so an
            // unspecified binding uses the default hosted sandbox for empty creation.
            let mut environment = environment
                .as_ref()
                .map_or_else(|| json!({"type":"openai_hosted"}), environment_config);
            if environment["type"] == "openai_hosted" && !request.skills.is_empty() {
                environment["skills"] = json!(request.skills);
            }
            let payload = json!({
                "agent_id":remote_agent_id, "environment":environment,
                "vault_ids":vault_ids, "metadata":{CONTEXT_KEY:key},
            });
            let session: ResourceId =
                decode(self.request(conn, Method::POST, SESSIONS)?.json(&payload)).await?;
            if session.id.is_empty() {
                return Err(Unavailable);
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
            let session = session_id(context.ok_or(Rejected)?)?;
            let marker = format!(
                "{MARKER_PREFIX}{}",
                hex::encode(digest(&SHA256, request.submission_key.as_bytes()))
            );
            let baseline = self
                .latest_root(conn, session)
                .await
                .map_err(|_| Unavailable)?;
            let mut entry = Entry {
                marker,
                baseline: None,
            };
            let baseline_marker = match &baseline {
                Some(root) => self
                    .root_input_marker(conn, session, root)
                    .await
                    .map_err(|_| Unavailable)?,
                None => None,
            };
            if baseline_marker.as_deref() == Some(&entry.marker) {
                return Ok(receipt(session, &entry, baseline));
            }
            if baseline_marker.is_none()
                && let Some(turn) = self
                    .find_turn(conn, session, &entry.marker, None)
                    .await
                    .map_err(|_| Unavailable)?
            {
                return Ok(receipt(session, &entry, Some(turn)));
            }
            if request.mode == SubmissionMode::RecoverOnly {
                // A 202 and its turn can be visible at different times, even
                // when the session still reports idle. Keep reconciling or isolate.
                return Err(Unavailable);
            }
            if baseline
                .as_ref()
                .is_some_and(|turn| turn.status.terminal().is_none())
            {
                // The API would steer an active turn. A different writer is not ours to steer or stop.
                return Err(Unavailable);
            }
            let state: SessionState = self
                .get(conn, &["v1", "agents", "sessions", session])
                .await?;
            if matches!(
                state.status,
                SessionStatus::InProgress | SessionStatus::RequiresAction
            ) {
                return Err(Unavailable); // A turn may have started before it is listed.
            }
            if !matches!(state.status, SessionStatus::Idle) {
                return Err(Rejected);
            }
            entry.baseline = baseline.map(|turn| turn.id);
            self.post_event_batch(
                conn,
                session,
                request.submission_key,
                json!([{
                    "type":"agent.session.input.message",
                    "input":[{"role":"user", "content":[
                        {"type":"input_text", "text":request.input.to_string()},
                        {"type":"input_text", "text":entry.marker},
                    ]}],
                }]),
            )
            .await?;
            // Preserve the accepted receipt even if the first read is temporarily unavailable.
            let turn = self
                .find_turn(conn, session, &entry.marker, entry.baseline.as_deref())
                .await
                .ok()
                .flatten();
            Ok(receipt(session, &entry, turn))
        })
    }

    fn observe_run<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation> {
        Box::pin(async move {
            let session = session_id(&run.context_ref)?;
            let path = ["v1", "agents", "sessions", session];
            let (snapshot, turn) = tokio::try_join!(
                self.get::<SessionState>(conn, &path),
                self.resolve_turn(conn, session, run),
            )?;
            // Core renews a queued run's lease. A session without a correlated
            // turn cannot justify a heartbeat, even after an accepted POST.
            let turn = turn.ok_or(Unavailable)?;
            let state = if let Some(terminal) = turn.status.terminal() {
                terminal
            } else if matches!(
                snapshot.status,
                SessionStatus::Failed | SessionStatus::BudgetReached
            ) {
                intervention("OpenAI session cannot continue")
            } else if !snapshot.required_actions.is_empty() {
                self.require_active_root(conn, session, &turn.id).await?;
                if snapshot
                    .required_actions
                    .iter()
                    .any(|action| action.kind != "mcp_approval_request")
                {
                    intervention("OpenAI session requires external input")
                } else {
                    let pending_approvals = snapshot
                        .required_actions
                        .iter()
                        .map(|action| action.approval_id(&turn).map(str::to_owned))
                        .collect::<DriverResult<_>>()?;
                    RemoteRunState::AwaitingApproval { pending_approvals }
                }
            } else {
                match turn.status {
                    TurnStatus::InProgress => RemoteRunState::Running,
                    TurnStatus::Queued => RemoteRunState::Queued,
                    _ => return Err(Unavailable),
                }
            };
            Ok(RemoteRunObservation { state })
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
            let session = session_id(&run.context_ref)?;
            // OpenAI resumes the same turn, so recovery never needs to send approval input.
            if mode == SubmissionMode::StartOrRecover && !pending.is_empty() {
                let turn = self
                    .resolve_turn(conn, session, run)
                    .await?
                    .ok_or(Unavailable)?;
                if turn.status.terminal().is_some() {
                    return Ok(ApprovalResumeReceipt {
                        successor_run_ref: None,
                    });
                }
                let snapshot: SessionState = self
                    .get(conn, &["v1", "agents", "sessions", session])
                    .await?;
                if snapshot
                    .required_actions
                    .iter()
                    .any(|action| action.kind != "mcp_approval_request")
                {
                    return Ok(ApprovalResumeReceipt {
                        successor_run_ref: None,
                    });
                }
                self.require_active_root(conn, session, &turn.id).await?;
                // Refuse the whole batch if any action is for a different turn.
                // An already resumed turn may expose only a subset of the saved IDs.
                let mut ids = snapshot
                    .required_actions
                    .iter()
                    .map(|action| action.approval_id(&turn))
                    .collect::<DriverResult<Vec<_>>>()?;
                ids.retain(|id| pending.iter().any(|saved| saved.as_str() == *id));
                if ids.is_empty() {
                    return Ok(ApprovalResumeReceipt {
                        successor_run_ref: None,
                    });
                }
                ids.sort_unstable();
                ids.dedup();
                let key = stable_key("approve", &(session, &ids));
                let events = ids.into_iter().map(|id| json!({
                    "type":"agent.session.input.mcp_approval_request_result", "request_id":id,
                    "response":{"type":"mcp_tool_call", "decision":"approve"},
                })).collect();
                self.post_event_batch(conn, session, &key, Value::Array(events))
                    .await?;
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
            let session = session_id(&run.context_ref)?;
            // A session reference alone is not proof that no turn was accepted.
            let turn = self
                .resolve_turn(conn, session, run)
                .await?
                .ok_or(Unavailable)?;
            if turn.status.terminal().is_some() {
                return Ok(StopDisposition::ConfirmedStopped);
            }
            // Cancel addresses the active session turn, not a turn ID. Never send it
            // when the correlated turn is not the current root.
            let latest = self.latest_root(conn, session).await?.ok_or(Unavailable)?;
            if latest.id != turn.id {
                return Err(Unavailable);
            }
            if latest.status.terminal().is_some() {
                return Ok(StopDisposition::ConfirmedStopped);
            }
            let key = stable_key("cancel", &(session, turn.id));
            self.post_event_batch(
                conn,
                session,
                &key,
                json!([{"type":"agent.session.input.cancel"}]),
            )
            .await?;
            Ok(StopDisposition::StopRequested)
        })
    }
}
