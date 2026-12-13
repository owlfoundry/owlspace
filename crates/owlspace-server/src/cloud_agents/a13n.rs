//! A13N Service adapter. Provider payloads stay private to this module.

use std::{collections::BTreeMap, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{
    StreamExt, TryStreamExt,
    stream::{self, FuturesUnordered},
};
use owlspace_types::cloud_agents::{
    A13nCatalogAgent, A13nEnvironmentSelection as Environment, CloudAgentBinding as Binding,
    CloudCatalogResource, CloudProviderCatalog, CloudProviderKind,
};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, header, redirect};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::dispatch::{Availability, ExecutorFuture, UnavailableReason};

use super::{
    ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudCatalog,
    CloudDriverCapabilities, CloudDriverError as Error, CloudDriverFuture, CloudSubmitReceipt,
    CloudTurnSubmit, DecryptedCloudConnection, PendingApprovals, RemoteContextRef, RemoteRunHandle,
    RemoteRunObservation, RemoteRunState, SteerMode, StopDisposition, SubmissionMode,
};

const SUBMISSION_LABEL: &str = "owlspace.submission";
const PAGE_SIZE: &str = "50";
const CATALOG_PAGES: usize = 4;
const AGENT_PAGES: usize = 2;
const REVISION_PAGES: usize = 2;
const RECOVERY_PAGES: usize = 8;
const MAX_STOP_RUNS: usize = 8;
const PARALLEL_READS: usize = 8;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct A13nServiceDriver(Client);

impl Default for A13nServiceDriver {
    fn default() -> Self {
        Self(
            Client::builder()
                .redirect(redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(8))
                .build()
                .expect("A13N HTTP client configuration is valid"),
        )
    }
}

struct Api<'a> {
    client: &'a Client,
    connection: &'a DecryptedCloudConnection,
    base: Url,
}

impl<'a> Api<'a> {
    fn new(client: &'a Client, connection: &'a DecryptedCloudConnection) -> Result<Self, Error> {
        let base = Url::parse(&connection.base_url).map_err(|_| Error::Rejected)?;
        Ok(Self {
            client,
            connection,
            base,
        })
    }

    fn request(&self, method: Method, path: &[&str]) -> Result<RequestBuilder, Error> {
        self.request_with_query(method, path, [])
    }

    fn request_with_query<'q>(
        &self,
        method: Method,
        path: &[&str],
        query: impl IntoIterator<Item = (&'q str, &'q str)>,
    ) -> Result<RequestBuilder, Error> {
        // Append encoded segments to the configured prefix; never join a provider-controlled URL.
        if path.iter().any(|part| matches!(*part, "" | "." | "..")) {
            return Err(Error::Rejected);
        }
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| Error::Rejected)?
            .pop_if_empty()
            .extend(["api", "v1"])
            .extend(path.iter().copied());
        let mut query = query.into_iter().peekable();
        if query.peek().is_some() {
            url.query_pairs_mut().extend_pairs(query);
        }
        // Workspace API keys act in their own Workspace. Scope is checked with GET /workspaces.
        Ok(self
            .client
            .request(method, url)
            .bearer_auth(self.connection.api_key.expose()))
    }

    async fn read<T: DeserializeOwned>(&self, path: &[&str]) -> Result<T, Error> {
        decode(send(self.request(Method::GET, path)?).await?).await
    }

    async fn pages<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
        limit: usize,
    ) -> Result<Page<T>, Error> {
        let mut result = Page {
            items: Vec::new(),
            next_cursor: None,
            unavailable: Vec::new(),
        };
        for _ in 0..limit {
            let query = query.iter().copied().chain([("limit", PAGE_SIZE)]).chain(
                result
                    .next_cursor
                    .as_deref()
                    .map(|cursor| ("cursor", cursor)),
            );
            let request = self.request_with_query(Method::GET, path, query)?;
            let page: Page<T> = decode(send(request).await?).await?;
            if page.next_cursor.is_some() && page.next_cursor == result.next_cursor {
                return Err(Error::Unavailable);
            }
            result.items.extend(page.items);
            result.unavailable.extend(page.unavailable);
            result.next_cursor = page.next_cursor;
            if result.next_cursor.is_none() {
                break;
            }
        }
        Ok(result)
    }

    async fn workspace(&self) -> Result<(), Error> {
        // Only one Workspace is readable with a Workspace API key, even for an organization admin.
        let page: Page<Identity> = self.pages(&["workspaces"], &[], 1).await?;
        let [workspace] = page.items.as_slice() else {
            return Err(Error::Rejected);
        };
        if page.next_cursor.is_some()
            || self
                .connection
                .external_scope_id
                .as_ref()
                .is_some_and(|expected| *expected != workspace.id)
        {
            return Err(Error::Rejected);
        }
        Ok(())
    }

    async fn resource(&self, kind: ResourceKind, id: &str) -> Result<(), Error> {
        let path = [kind.collection(), id];
        match kind {
            ResourceKind::Template => {
                let found: TemplateResource = self.read(&path).await?;
                ensure_identity(&found.id, id)?;
                found.enabled.then_some(()).ok_or(Error::Rejected)
            }
            ResourceKind::Environment | ResourceKind::Browser => {
                let found: StatefulResource = self.read(&path).await?;
                ensure_identity(&found.id, id)?;
                let status = found.status.as_str();
                if matches!(status, "deleting" | "deleted")
                    || matches!(
                        (kind, status),
                        (ResourceKind::Environment, "disabled") | (ResourceKind::Browser, "lost")
                    )
                {
                    return Err(Error::Rejected);
                }
                Ok(())
            }
            ResourceKind::Memory => {
                let found: Identity = self.read(&path).await?;
                ensure_identity(&found.id, id)
            }
        }
    }

    async fn entry(&self, thread: &str, entry: &str) -> Result<InboxEntry, Error> {
        let entry_view: InboxEntry = self.read(&["threads", thread, "inbox", entry]).await?;
        ensure_identity(&entry_view.id, entry)?;
        ensure_identity(&entry_view.thread_id, thread)?;
        Ok(entry_view)
    }

    async fn run(&self, thread: &str, id: &str) -> Result<Run, Error> {
        let run: Run = self.read(&["runs", id]).await?;
        run.check(thread, id)?;
        Ok(run)
    }

    async fn run_id(&self, handle: &RemoteRunHandle, thread: &str) -> Result<String, Error> {
        if let Some(id) = &handle.run_ref {
            return Ok(id.clone());
        }
        let entry = handle.entry_ref.as_deref().ok_or(Error::Unavailable)?;
        self.entry(thread, entry)
            .await?
            .assigned_run_id
            .ok_or(Error::Unavailable)
    }

    async fn recover_entry(&self, thread: &str, marker: &str) -> Result<CloudSubmitReceipt, Error> {
        let page: Page<InboxEntry> = self
            .pages(
                &["threads", thread, "inbox"],
                &[("kind", "message")],
                RECOVERY_PAGES,
            )
            .await?;
        let entry = page
            .find(|entry| {
                entry.thread_id == thread
                    && entry
                        .options
                        .labels
                        .get(SUBMISSION_LABEL)
                        .is_some_and(|id| id == marker)
            })?
            .ok_or(Error::Unavailable)?;
        let state = entry.unassigned_state();
        Ok(CloudSubmitReceipt {
            context_ref: RemoteContextRef::Thread(thread.to_owned()),
            run_ref: entry.assigned_run_id,
            entry_ref: Some(entry.id),
            state,
        })
    }

    async fn recover_first(&self, marker: &str) -> Result<CloudSubmitReceipt, Error> {
        // A13N keeps its idempotency ledger private. Find the atomically created Session, root
        // Thread and Entry by an exact marker; a POST replay may create work and is not recovery-only.
        let label = format!("{SUBMISSION_LABEL}:{marker}");
        let sessions: Page<LabeledIdentity> = self
            .pages(
                &["sessions"],
                &[("application", "owlspace"), ("label", &label)],
                1,
            )
            .await?;
        let session = sessions
            .find(|item| {
                item.labels
                    .get(SUBMISSION_LABEL)
                    .is_some_and(|id| id == marker)
            })?
            .ok_or(Error::Unavailable)?;
        let threads: Page<Identity> = self
            .pages(
                &["threads"],
                &[("session_id", &session.id), ("origin", "new")],
                1,
            )
            .await?;
        let thread = threads.find(|_| true)?.ok_or(Error::Unavailable)?;
        self.recover_entry(&thread.id, marker).await
    }

    async fn stop_entry(&self, thread: &str, id: &str) -> Result<StopDisposition, Error> {
        let entry = self.entry(thread, id).await?;
        if let Some(run) = entry.assigned_run_id {
            return self.stop_run(thread, &run).await;
        }
        if matches!(entry.status, EntryStatus::Failed | EntryStatus::Withdrawn) {
            return Ok(StopDisposition::ConfirmedStopped);
        }
        if entry.status != EntryStatus::Pending {
            return Err(Error::Unavailable);
        }
        // A13N fences withdrawal with the current Thread ETag. If acceptance races with it,
        // the next poll resolves the assignment and cancels the exact Run instead.
        let path = ["threads", thread];
        let response = send(self.request(Method::GET, &path)?).await?;
        let etag = response
            .headers()
            .get(header::ETAG)
            .ok_or(Error::Unavailable)?
            .clone();
        let receipt: Submitted = decode(
            send(
                self.request(Method::DELETE, &["threads", thread, "inbox", id])?
                    .header(header::IF_MATCH, etag),
            )
            .await?,
        )
        .await?;
        ensure_identity(&receipt.thread.id, thread)?;
        ensure_identity(&receipt.entry.id, id)?;
        ensure_identity(&receipt.entry.thread_id, thread)?;
        if receipt.entry.status != EntryStatus::Withdrawn || receipt.entry.assigned_run_id.is_some()
        {
            return Err(Error::Unavailable);
        }
        Ok(StopDisposition::ConfirmedStopped)
    }

    async fn successor(&self, thread: &str, parent: &str) -> Result<Option<RunIdentity>, Error> {
        let page: Page<RunIdentity> = self
            .pages(&["threads", thread, "runs"], &[], RECOVERY_PAGES)
            .await?;
        page.find(|identity| identity.is_resume_of(thread, parent))
    }

    async fn stop_run(&self, thread: &str, id: &str) -> Result<StopDisposition, Error> {
        let mut id = id.to_owned();
        for _ in 0..MAX_STOP_RUNS {
            let response = send(self.request(Method::POST, &["runs", &id, "cancel"])?).await?;
            let conflict = response.status() == StatusCode::CONFLICT;
            let run = if conflict {
                let Ok(run) = self.run(thread, &id).await else {
                    return Ok(StopDisposition::Unknown);
                };
                run
            } else {
                let run: Run = decode(response).await?;
                run.check(thread, &id)?;
                run
            };
            let waiting = matches!(run.status, RunStatus::Waiting);
            if conflict || waiting {
                // A sealed waiting Run cannot be cancelled. Resume starts a separate Run,
                // which may be active or may not yet be visible to a read of this Thread.
                match self.successor(thread, &id).await {
                    Ok(Some(successor)) => {
                        id = successor.id;
                        continue;
                    }
                    Ok(None) if !waiting => {}
                    _ => return Ok(StopDisposition::Unknown),
                }
            }
            return Ok(match run.status {
                RunStatus::Cancelled | RunStatus::Completed | RunStatus::Failed => {
                    StopDisposition::ConfirmedStopped
                }
                RunStatus::Accepted | RunStatus::Running => StopDisposition::StopRequested,
                RunStatus::Waiting => StopDisposition::Unknown,
            });
        }
        Ok(StopDisposition::Unknown)
    }
}

fn ensure_identity(actual: &str, expected: &str) -> Result<(), Error> {
    (actual == expected).then_some(()).ok_or(Error::Unavailable)
}

async fn send(request: RequestBuilder) -> Result<Response, Error> {
    request.send().await.map_err(|_| Error::Unavailable)
}

async fn decode<T: DeserializeOwned>(mut response: Response) -> Result<T, Error> {
    let status = response.status();
    if !status.is_success() {
        // Network errors, throttling and server errors are inconclusive for a mutation.
        return Err(
            if status.is_client_error()
                && !matches!(
                    status,
                    StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
                )
            {
                Error::Rejected
            } else {
                Error::Unavailable
            },
        );
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(Error::Unavailable);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::Unavailable)
}

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
    #[serde(default)]
    unavailable: Vec<serde::de::IgnoredAny>,
}

impl<T> Page<T> {
    fn find(self, predicate: impl FnMut(&T) -> bool) -> Result<Option<T>, Error> {
        let mut matches = self.items.into_iter().filter(predicate);
        match (matches.next(), matches.next(), self.next_cursor) {
            (Some(value), None, _) => Ok(Some(value)),
            (None, None, None) if self.unavailable.is_empty() => Ok(None),
            _ => Err(Error::Unavailable),
        }
    }
}

#[derive(Deserialize)]
struct Identity {
    id: String,
}

#[derive(Clone, Copy)]
enum ResourceKind {
    Environment,
    Template,
    Browser,
    Memory,
}

impl ResourceKind {
    const fn collection(self) -> &'static str {
        match self {
            Self::Environment => "environments",
            Self::Template => "environment-templates",
            Self::Browser => "browsers",
            Self::Memory => "memories",
        }
    }
}

#[derive(Deserialize)]
struct TemplateResource {
    id: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct StatefulResource {
    id: String,
    status: String,
}

#[derive(Deserialize)]
struct LabeledIdentity {
    id: String,
    labels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct AgentHead {
    id: String,
    name: String,
    description: String,
    default_revision_id: Option<String>,
    archived_at: Option<String>,
}

#[derive(Deserialize)]
struct RevisionSummary {
    id: String,
    number: u64,
}

#[derive(Deserialize)]
struct Revision {
    id: String,
    agent_id: String,
    config: RevisionConfig,
}

#[derive(Deserialize)]
struct RevisionConfig {
    connection_tools: Vec<ConnectionSelection>,
}

#[derive(Deserialize)]
struct ConnectionSelection {
    connection_id: String,
}

#[derive(Deserialize)]
struct ConnectionHead {
    id: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct ConnectionDetail {
    #[serde(flatten)]
    head: ConnectionHead,
    config: ConnectionConfig,
    status: String,
    enabled: bool,
    archived: bool,
}

#[derive(Deserialize)]
struct ConnectionConfig {
    url: Option<String>,
}

fn normalized_mcp_url(value: &str) -> Option<Url> {
    let (_, tail) = value.split_once("://")?;
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || value.contains('\\')
        || value.chars().any(char::is_whitespace)
        || tail.split(['/', '?', '#']).next()?.contains('@')
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    Some(url)
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntryStatus {
    Pending,
    Assigned,
    Consumed,
    Failed,
    Withdrawn,
}

#[derive(Deserialize)]
struct InboxEntry {
    id: String,
    thread_id: String,
    status: EntryStatus,
    assigned_run_id: Option<String>,
    options: EntryOptions,
}

impl InboxEntry {
    fn unassigned_state(&self) -> RemoteRunState {
        match self.status {
            EntryStatus::Failed => RemoteRunState::Failed {
                reason: "A13N inbox entry failed".into(),
            },
            EntryStatus::Withdrawn => RemoteRunState::Cancelled,
            _ => RemoteRunState::Queued,
        }
    }
}

#[derive(Deserialize)]
struct EntryOptions {
    labels: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Submitted {
    thread: Identity,
    entry: InboxEntry,
    run: Option<Run>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RunStatus {
    Accepted,
    Running,
    Waiting,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Deserialize)]
struct RunIdentity {
    id: String,
    thread_id: String,
    parent_run_id: Option<String>,
    trigger: String,
}

impl RunIdentity {
    fn is_resume_of(&self, thread: &str, parent: &str) -> bool {
        self.thread_id == thread
            && self.parent_run_id.as_deref() == Some(parent)
            && self.id != parent
            && self.trigger == "resume"
    }
}

#[derive(Deserialize)]
struct Run {
    #[serde(flatten)]
    identity: RunIdentity,
    status: RunStatus,
    wait_reason: Option<String>,
    pending: Option<Pending>,
    #[serde(default)]
    output: Value,
}

#[derive(Deserialize)]
struct Pending {
    approvals: Vec<PendingApproval>,
    calls: Vec<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct PendingApproval {
    tool_call_id: String,
}

impl Run {
    fn check(&self, thread: &str, id: &str) -> Result<(), Error> {
        ensure_identity(&self.identity.thread_id, thread)?;
        ensure_identity(&self.identity.id, id)
    }

    fn into_state(self) -> RemoteRunState {
        match self.status {
            RunStatus::Accepted => RemoteRunState::Queued,
            RunStatus::Running => RemoteRunState::Running,
            RunStatus::Completed => RemoteRunState::Completed {
                summary: self
                    .output
                    .as_str()
                    .map(|text| text.chars().take(1024).collect()),
            },
            RunStatus::Failed => RemoteRunState::Failed {
                reason: "A13N run failed".into(),
            },
            RunStatus::Cancelled => RemoteRunState::Cancelled,
            RunStatus::Waiting => {
                if self.wait_reason.as_deref() == Some("approval")
                    && let Some(pending) = self.pending
                    && pending.calls.is_empty()
                    && !pending.approvals.is_empty()
                    && pending.approvals.len() <= 128
                    && pending.approvals.iter().all(|item| {
                        item.tool_call_id.chars().count() <= 1024
                            && item.tool_call_id.chars().any(|ch| !ch.is_whitespace())
                    })
                {
                    let mut pending_approvals: Vec<_> = pending
                        .approvals
                        .into_iter()
                        .map(|item| item.tool_call_id)
                        .collect();
                    pending_approvals.sort_unstable();
                    if pending_approvals.windows(2).all(|ids| ids[0] != ids[1]) {
                        return RemoteRunState::AwaitingApproval { pending_approvals };
                    }
                }
                RemoteRunState::Intervention {
                    reason: "A13N run requires external intervention".into(),
                }
            }
        }
    }
}

fn thread_id(context: &RemoteContextRef) -> Result<&str, Error> {
    match context {
        RemoteContextRef::Thread(id) => Ok(id),
        RemoteContextRef::Session(_) => Err(Error::Rejected),
    }
}

fn turn_body(request: &CloudTurnSubmit<'_>, first: bool, marker: &str) -> Result<Value, Error> {
    let Binding::A13nService {
        remote_agent_id,
        revision_id,
        environment,
        extra_environment_mounts,
        browser_ids,
        memory_mounts,
    } = request.binding
    else {
        return Err(Error::Rejected);
    };
    let mut body = json!({
        "agent_id": remote_agent_id,
        "delivery": "next_run",
        "input": {"content": input_parts(request.input)},
        "options": {"labels": {SUBMISSION_LABEL: marker}},
    });
    if let Some(revision) = revision_id {
        body["agent_revision_id"] = json!(revision);
    }
    match environment {
        Environment::RunExisting { environment_id } => {
            body["options"]["environment"] =
                json!({"mode": "existing", "environment_id": environment_id});
        }
        Environment::RunFresh { template_id } => {
            body["options"]["environment"] = json!({"mode": "fresh", "template_id": template_id});
        }
        Environment::RunNone => {
            body["options"]["environment"] = json!({"mode": "none"});
        }
        Environment::AgentDefault | Environment::ThreadInstance { .. } => {}
    }
    if first {
        body["session"] = json!({
            "origin": {"application": "owlspace", "external_id": request.submission_key},
            "labels": {SUBMISSION_LABEL: marker},
        });
        let mut mounts = Vec::new();
        if let Environment::ThreadInstance { environment_id } = environment {
            mounts.push(json!({"name": "workspace", "environment_id": environment_id}));
        }
        mounts.extend(extra_environment_mounts.iter().map(|mount| json!(mount)));
        body["environments"] = json!(mounts);
        body["browser_bindings"] = json!(browser_ids);
        body["memories"] = Value::Array(memory_mounts.iter().map(|mount| {
            let mut payload = json!({"name": mount.name, "memory_id": mount.memory_id, "access": mount.access});
            if let Some(recall) = mount.recall {
                payload["recall"] = json!(recall);
            }
            payload
        }).collect());
    }
    Ok(body)
}

fn input_parts(input: &Value) -> Vec<Value> {
    // The Core's input budget can exceed one A13N TextPart (65,536 Unicode code points).
    // Preserve the complete serialized delivery and split at UTF-8 character boundaries.
    let text = input.to_string();
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, _) in text.char_indices().step_by(65_536).skip(1) {
        parts.push(json!({"type": "text", "text": &text[start..index]}));
        start = index;
    }
    parts.push(json!({"type": "text", "text": &text[start..]}));
    parts
}

fn digest(value: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value))
}

async fn catalog_agent(api: &Api<'_>, agent: AgentHead) -> Result<A13nCatalogAgent, Error> {
    let revisions: Page<RevisionSummary> = api
        .pages(
            &["agents", &agent.id, "revisions"],
            &[("view", "compact")],
            REVISION_PAGES,
        )
        .await?;
    Ok(A13nCatalogAgent {
        id: agent.id,
        name: Some(agent.name),
        description: Some(agent.description),
        revisions: revisions
            .items
            .into_iter()
            .map(|revision| CloudCatalogResource {
                id: revision.id,
                name: Some(format!("Revision {}", revision.number)),
            })
            .collect(),
    })
}

async fn catalog_connections(api: &Api<'_>) -> Result<Vec<CloudCatalogResource>, Error> {
    let page: Page<ConnectionHead> = api.pages(&["connections"], &[], CATALOG_PAGES).await?;
    Ok(page
        .items
        .into_iter()
        .filter(|item| item.kind == "mcp")
        .map(|item| CloudCatalogResource {
            id: item.id,
            name: Some(item.name),
        })
        .collect())
}

async fn catalog_resources(api: &Api<'_>, path: &str) -> Result<Vec<CloudCatalogResource>, Error> {
    Ok(api.pages(&[path], &[], CATALOG_PAGES).await?.items)
}

async fn verify_connection(api: &Api<'_>, revision: Revision, expected: &Url) -> Result<(), Error> {
    let mut results = stream::iter(revision.config.connection_tools)
        .map(|selection| async move {
            let connection: ConnectionDetail =
                api.read(&["connections", &selection.connection_id]).await?;
            ensure_identity(&connection.head.id, &selection.connection_id)?;
            Ok(connection.head.kind == "mcp"
                && connection.status == "ready"
                && connection.enabled
                && !connection.archived
                && connection
                    .config
                    .url
                    .as_deref()
                    .and_then(normalized_mcp_url)
                    .as_ref()
                    == Some(expected))
        })
        .buffer_unordered(PARALLEL_READS);
    let mut rejected = Error::Rejected;
    while let Some(result) = results.next().await {
        match result {
            Ok(true) => return Ok(()),
            Err(Error::Unavailable) => rejected = Error::Unavailable,
            _ => {}
        }
    }
    Err(rejected)
}

impl CloudAgentDriver for A13nServiceDriver {
    fn provider_kind(&self) -> CloudProviderKind {
        CloudProviderKind::A13nService
    }

    fn capabilities(&self) -> CloudDriverCapabilities {
        CloudDriverCapabilities {
            requires_empty_context_first: false,
            steer_mode: SteerMode::Unsupported,
            supports_cancel: true,
        }
    }

    fn check_health<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability> {
        Box::pin(async move {
            let check = async {
                let api = Api::new(&self.0, connection)?;
                api.workspace().await?;
                let request = api.request_with_query(Method::GET, &["agents"], [("limit", "1")])?;
                let _: Page<Identity> = decode(send(request).await?).await?;
                Ok::<(), Error>(())
            };
            match check.await {
                Ok(()) => Availability::Available,
                Err(_) => Availability::Unavailable(UnavailableReason::Offline),
            }
        })
    }

    fn discover_catalog<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudCatalog> {
        Box::pin(async move {
            let api = Api::new(&self.0, connection)?;
            api.workspace().await?;
            let agents = async {
                let page: Page<AgentHead> = api
                    .pages(&["agents"], &[("archived", "false")], AGENT_PAGES)
                    .await?;
                stream::iter(page.items)
                    .filter(|head| std::future::ready(head.archived_at.is_none()))
                    .map(|head| catalog_agent(&api, head))
                    .buffered(PARALLEL_READS)
                    .try_collect()
                    .await
            };
            let (agents, environments, environment_templates, browsers, memories, connections) = tokio::try_join!(
                agents,
                catalog_resources(&api, "environments"),
                catalog_resources(&api, "environment-templates"),
                catalog_resources(&api, "browsers"),
                catalog_resources(&api, "memories"),
                catalog_connections(&api),
            )?;
            Ok(CloudProviderCatalog::A13nService {
                agents,
                environments,
                environment_templates,
                browsers,
                memories,
                connections,
            })
        })
    }

    fn verify_binding<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        binding: &'a Binding,
        expected: CloudBindingVerification<'a>,
    ) -> CloudDriverFuture<'a, ()> {
        Box::pin(async move {
            let Binding::A13nService {
                remote_agent_id,
                revision_id,
                environment,
                extra_environment_mounts,
                browser_ids,
                memory_mounts,
            } = binding
            else {
                return Err(Error::Rejected);
            };
            let expected_url = normalized_mcp_url(expected.mcp_url).ok_or(Error::Rejected)?;
            let api = Api::new(&self.0, connection)?;
            api.workspace().await?;
            let head: AgentHead = api.read(&["agents", remote_agent_id]).await?;
            ensure_identity(&head.id, remote_agent_id)?;
            if head.archived_at.is_some() {
                return Err(Error::Rejected);
            }
            let revision_id = revision_id
                .as_ref()
                .or(head.default_revision_id.as_ref())
                .ok_or(Error::Rejected)?;
            let revision: Revision = api
                .read(&["agents", remote_agent_id, "revisions", revision_id])
                .await?;
            ensure_identity(&revision.id, revision_id)?;
            ensure_identity(&revision.agent_id, remote_agent_id)?;

            let primary = match environment {
                Environment::ThreadInstance { environment_id }
                | Environment::RunExisting { environment_id } => {
                    Some((ResourceKind::Environment, environment_id))
                }
                Environment::RunFresh { template_id } => {
                    Some((ResourceKind::Template, template_id))
                }
                Environment::AgentDefault | Environment::RunNone => None,
            };
            let mut selected: Vec<_> = primary.into_iter().collect();
            selected.extend(
                extra_environment_mounts
                    .iter()
                    .map(|mount| (ResourceKind::Environment, &mount.environment_id)),
            );
            selected.extend(browser_ids.iter().map(|id| (ResourceKind::Browser, id)));
            selected.extend(
                memory_mounts
                    .iter()
                    .map(|mount| (ResourceKind::Memory, &mount.memory_id)),
            );
            let resources = async {
                for batch in selected.chunks(PARALLEL_READS) {
                    let mut reads = FuturesUnordered::new();
                    for &(collection, id) in batch {
                        reads.push(api.resource(collection, id));
                    }
                    while reads.try_next().await?.is_some() {}
                }
                Ok(())
            };
            tokio::try_join!(resources, verify_connection(&api, revision, &expected_url))?;
            Ok(())
        })
    }

    fn submit_turn<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        context: Option<&'a RemoteContextRef>,
        request: CloudTurnSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSubmitReceipt> {
        Box::pin(async move {
            let api = Api::new(&self.0, connection)?;
            let thread = context.map(thread_id).transpose()?;
            let marker = digest(request.submission_key);
            if request.mode == SubmissionMode::RecoverOnly {
                return match thread {
                    Some(id) => api.recover_entry(id, &marker).await,
                    None => api.recover_first(&marker).await,
                }
                .map_err(|_| Error::Unavailable);
            }
            let body = turn_body(&request, thread.is_none(), &marker)?;
            let post = match thread {
                Some(id) => api.request(Method::POST, &["threads", id, "inbox"]),
                None => api.request(Method::POST, &["threads"]),
            }?;
            let receipt: Submitted = decode(
                send(
                    post.header("Idempotency-Key", request.submission_key)
                        .json(&body),
                )
                .await?,
            )
            .await?;
            if let Some(thread) = thread {
                ensure_identity(&receipt.thread.id, thread)?;
            }
            ensure_identity(&receipt.entry.thread_id, &receipt.thread.id)?;
            let (run_ref, state) = match receipt.run {
                Some(run) => {
                    ensure_identity(&run.identity.thread_id, &receipt.thread.id)?;
                    if receipt.entry.assigned_run_id.as_ref() != Some(&run.identity.id) {
                        return Err(Error::Unavailable);
                    }
                    (Some(run.identity.id.clone()), run.into_state())
                }
                None if receipt.entry.assigned_run_id.is_none() => (None, RemoteRunState::Queued),
                None => return Err(Error::Unavailable),
            };
            Ok(CloudSubmitReceipt {
                context_ref: RemoteContextRef::Thread(receipt.thread.id),
                run_ref,
                entry_ref: Some(receipt.entry.id),
                state,
            })
        })
    }

    fn observe_run<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        handle: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation> {
        Box::pin(async move {
            let api = Api::new(&self.0, connection)?;
            let thread = thread_id(&handle.context_ref)?;
            let state = if let Some(id) = &handle.run_ref {
                api.run(thread, id).await?.into_state()
            } else {
                let entry = api
                    .entry(
                        thread,
                        handle.entry_ref.as_deref().ok_or(Error::Unavailable)?,
                    )
                    .await?;
                if let Some(id) = entry.assigned_run_id {
                    api.run(thread, &id).await?.into_state()
                } else {
                    entry.unassigned_state()
                }
            };
            Ok(RemoteRunObservation { state })
        })
    }

    fn approve_pending<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        handle: &'a RemoteRunHandle,
        pending: &'a PendingApprovals,
        mode: SubmissionMode,
    ) -> CloudDriverFuture<'a, ApprovalResumeReceipt> {
        Box::pin(async move {
            let api = Api::new(&self.0, connection)?;
            let thread = thread_id(&handle.context_ref)?;
            let run = api
                .run_id(handle, thread)
                .await
                .map_err(|_| Error::Unavailable)?;
            let successor = if mode == SubmissionMode::RecoverOnly {
                api.successor(thread, &run)
                    .await
                    .map_err(|_| Error::Unavailable)?
                    .ok_or(Error::Unavailable)?
                    .id
            } else {
                let approvals: BTreeMap<_, _> = pending
                    .iter()
                    .map(|id| (id.as_str(), json!({"action": "approve"})))
                    .collect();
                if approvals.is_empty() || approvals.len() != pending.len() {
                    return Err(Error::Rejected);
                }
                let identity = json!([&run, approvals.keys().collect::<Vec<_>>()]);
                let key = format!("owlspace-resume-{}", digest(identity.to_string()));
                let post = api
                    .request(Method::POST, &["runs", &run, "resume"])?
                    .header("Idempotency-Key", key)
                    .json(&json!({"approvals": approvals, "calls": {}}));
                let successor: Run = decode(send(post).await?).await?;
                if !successor.identity.is_resume_of(thread, &run) {
                    return Err(Error::Unavailable);
                }
                successor.identity.id
            };
            Ok(ApprovalResumeReceipt {
                successor_run_ref: Some(successor),
            })
        })
    }

    fn request_stop<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        handle: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, StopDisposition> {
        Box::pin(async move {
            let api = Api::new(&self.0, connection)?;
            let thread = thread_id(&handle.context_ref)?;
            if let Some(run) = &handle.run_ref {
                api.stop_run(thread, run).await
            } else if let Some(entry) = &handle.entry_ref {
                api.stop_entry(thread, entry).await
            } else {
                Ok(StopDisposition::Unknown)
            }
        })
    }
}
