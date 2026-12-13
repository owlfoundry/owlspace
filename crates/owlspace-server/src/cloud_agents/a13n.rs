//! A13N Service adapter. Provider payloads stay private to this module.

use std::{collections::HashMap, time::Duration};

use a13n::{
    Client, Secret,
    raw::{self, models, resources as sdk},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{
    StreamExt, TryStreamExt,
    stream::{self, FuturesUnordered},
};
use owlspace_types::cloud_agents::{
    A13nCatalogAgent, A13nEnvironmentSelection as Environment, A13nMemoryAccess,
    CloudAgentBinding as Binding, CloudCatalogResource, CloudProviderCatalog, CloudProviderKind,
};
use reqwest::{Method, RequestBuilder, StatusCode};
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
const PAGE_SIZE: i32 = 50;
const CATALOG_PAGES: usize = 4;
const AGENT_PAGES: usize = 2;
const REVISION_PAGES: usize = 2;
const RECOVERY_PAGES: usize = 8;
const MAX_STOP_RUNS: usize = 8;
const PARALLEL_READS: usize = 8;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct A13nServiceDriver;

struct Api<'a> {
    client: Client,
    expected_scope: Option<&'a str>,
}

impl<'a> Api<'a> {
    fn new(connection: &'a DecryptedCloudConnection) -> Result<Self, Error> {
        // Build for this credential scope without retaining decrypted credentials between calls.
        // The SDK appends paths to the base URL and forcibly disables redirects and HTTP retries.
        let client = Client::builder(&connection.base_url)
            .bearer(Secret::new(connection.api_key.expose()))
            .http_builder(
                reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(2))
                    .timeout(Duration::from_secs(8)),
            )
            .response_limit(MAX_RESPONSE_BYTES)
            .max_retries(0)
            .build()
            .map_err(sdk_error)?;
        Ok(Self {
            client,
            expected_scope: connection.external_scope_id.as_deref(),
        })
    }

    // The public SDK handle API projects submit/resume receipts down to handles. The generated
    // resource API retains the related Thread, Entry and Run IDs without another network read.
    fn resources(&self) -> sdk::ServiceResources<'_> {
        raw::resources(&self.client)
    }

    async fn workspace(&self) -> Result<(), Error> {
        // A Workspace key reads only its own Workspace; never set the login-session scope header.
        let page = self
            .resources()
            .workspaces()
            .list(sdk::WorkspacesListOptions {
                limit: Some(PAGE_SIZE),
                ..Default::default()
            })
            .await
            .map_err(sdk_error)?
            .data;
        let [workspace] = page.items.as_slice() else {
            return Err(Error::Rejected);
        };
        if page.next_cursor.is_some() || self.expected_scope.is_some_and(|id| id != workspace.id) {
            return Err(Error::Rejected);
        }
        Ok(())
    }

    async fn resource(&self, kind: ResourceKind, id: &str) -> Result<(), Error> {
        let resources = self.resources();
        let available = match kind {
            ResourceKind::Template => {
                let found = resources
                    .environment_templates()
                    .at(id)
                    .get(sdk::EnvironmentTemplateGetOptions::default())
                    .await
                    .map_err(sdk_error)?
                    .data;
                ensure_identity(&found.id, id)?;
                found.enabled
            }
            ResourceKind::Environment => {
                let found = resources
                    .environments()
                    .at(id)
                    .get(sdk::EnvironmentGetOptions::default())
                    .await
                    .map_err(sdk_error)?
                    .data;
                ensure_identity(&found.id, id)?;
                !matches!(found.status.as_str(), "disabled" | "deleting" | "deleted")
            }
            ResourceKind::Browser => {
                let found = resources
                    .browsers()
                    .at(id)
                    .get(sdk::BrowserGetOptions::default())
                    .await
                    .map_err(sdk_error)?
                    .data;
                ensure_identity(&found.id, id)?;
                !matches!(
                    found.status,
                    models::BrowserStatus::Lost
                        | models::BrowserStatus::Deleting
                        | models::BrowserStatus::Deleted
                )
            }
            ResourceKind::Memory => {
                let found = resources
                    .memories()
                    .at(id)
                    .get(sdk::MemoryGetOptions::default())
                    .await
                    .map_err(sdk_error)?
                    .data;
                ensure_identity(&found.id, id)?;
                true
            }
        };
        available.then_some(()).ok_or(Error::Rejected)
    }

    async fn entry(&self, thread: &str, entry: &str) -> Result<EntryView, Error> {
        let view: EntryView = self
            .project(
                Method::GET,
                &["threads", thread, "inbox", entry],
                |request| request,
            )
            .await?;
        ensure_identity(&view.id, entry)?;
        ensure_identity(&view.thread_id, thread)?;
        Ok(view)
    }

    async fn run(&self, thread: &str, id: &str) -> Result<RunView, Error> {
        let run: RunView = self
            .project(Method::GET, &["runs", id], |request| request)
            .await?;
        ensure_identity(&run.thread_id, thread)?;
        ensure_identity(&run.id, id)?;
        Ok(run)
    }

    // a13n 0.19.0's generated RunEnvironment deserializer rejects the Service's valid
    // `fresh` and `existing` discriminators. Responses embedding RunOptions therefore use a
    // narrow projection, using the SDK's authenticated and configured HTTP client. Requests
    // still use generated input models; never replay a mutation after a decode failure.
    async fn project<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        configure: impl FnOnce(RequestBuilder) -> RequestBuilder,
    ) -> Result<T, ProjectError> {
        if path.iter().any(|part| matches!(*part, "" | "." | "..")) {
            return Err(ProjectError::Rejected);
        }
        self.client
            .execute(async move |configuration| {
                let mut url =
                    Url::parse(&configuration.base_path).map_err(|_| ProjectError::Rejected)?;
                url.path_segments_mut()
                    .map_err(|()| ProjectError::Rejected)?
                    .pop_if_empty()
                    .extend(["api", "v1"])
                    .extend(path.iter().copied());
                let mut response = configure(configuration.client.request(method, url))
                    .send()
                    .await
                    .map_err(|_| ProjectError::Unavailable)?;
                let status = response.status();
                if !status.is_success() {
                    return Err(ProjectError::Status(status));
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| ProjectError::Unavailable)?
                {
                    if chunk.len() > MAX_RESPONSE_BYTES.saturating_sub(bytes.len()) {
                        return Err(ProjectError::Unavailable);
                    }
                    bytes.extend_from_slice(&chunk);
                }
                serde_json::from_slice(&bytes).map_err(|_| ProjectError::Unavailable)
            })
            .await
            .map_err(|error| match error {
                raw::CallError::Operation(error) => error,
                raw::CallError::Closed => ProjectError::Unavailable,
            })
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
        let mut cursor: Option<String> = None;
        let mut entries = Vec::new();
        for _ in 0..RECOVERY_PAGES {
            let page: EntryPage = self
                .project(Method::GET, &["threads", thread, "inbox"], |request| {
                    let request = request
                        .query(&[("kind", "message")])
                        .query(&[("limit", PAGE_SIZE)]);
                    match cursor.as_ref() {
                        Some(cursor) => request.query(&[("cursor", cursor)]),
                        None => request,
                    }
                })
                .await?;
            entries.extend(page.items);
            if page.next_cursor.is_none() {
                break;
            }
            if page.next_cursor == cursor || page.next_cursor.as_deref() == Some("") {
                return Err(Error::Unavailable);
            }
            cursor = page.next_cursor;
        }
        let entry = unique_match(entries, |entry| {
            entry.thread_id == thread && has_marker(entry.options.labels.as_ref(), marker)
        })?
        .ok_or(Error::Unavailable)?;
        let state = entry_state(&entry)?;
        Ok(CloudSubmitReceipt {
            context_ref: RemoteContextRef::Thread(thread.to_owned()),
            run_ref: entry.assigned_run_id,
            entry_ref: Some(entry.id),
            state,
        })
    }

    async fn recover_first(&self, marker: &str) -> Result<CloudSubmitReceipt, Error> {
        // The idempotency ledger is private. Search by the exact recovery marker; replaying a POST
        // may create work and is not recovery-only.
        let resources = self.resources();
        let sessions = resources
            .sessions()
            .list(sdk::SessionsListOptions {
                application: Some("owlspace".into()),
                label: Some(vec![format!("{SUBMISSION_LABEL}:{marker}")]),
                limit: Some(PAGE_SIZE),
                ..Default::default()
            })
            .await
            .map_err(sdk_error)?
            .data;
        let models::ResponseListSessions::AnyOf0(sessions) = sessions else {
            return Err(Error::Unavailable);
        };
        let session = unique_match(sessions.items, |item| {
            has_marker(Some(&item.labels), marker)
        })?
        .ok_or(Error::Unavailable)?;
        let threads = resources
            .threads()
            .list(sdk::ThreadsListOptions {
                session_id: Some(session.id),
                origin: Some(vec!["new".into()]),
                limit: Some(PAGE_SIZE),
                ..Default::default()
            })
            .await
            .map_err(sdk_error)?
            .data;
        let models::ResponseListThreads::AnyOf0(threads) = threads else {
            return Err(Error::Unavailable);
        };
        let thread = unique_match(threads.items, |_| true)?.ok_or(Error::Unavailable)?;
        self.recover_entry(&thread.id, marker).await
    }

    async fn stop_entry(&self, thread: &str, id: &str) -> Result<StopDisposition, Error> {
        let entry = self.entry(thread, id).await?;
        if let Some(run) = entry.assigned_run_id {
            return self.stop_run(thread, &run).await;
        }
        if matches!(
            entry.status,
            models::EntryStatus::Failed | models::EntryStatus::Withdrawn
        ) {
            return Ok(StopDisposition::ConfirmedStopped);
        }
        if entry.status != models::EntryStatus::Pending {
            return Err(Error::Unavailable);
        }
        // A13N fences withdrawal with the current Thread ETag. If acceptance races with it,
        // the next poll resolves the assignment and cancels the exact Run instead.
        let thread_resource = self.resources().threads().at(thread);
        let current = thread_resource
            .get(sdk::ThreadGetOptions::default())
            .await
            .map_err(sdk_error)?;
        ensure_identity(&current.data.id, thread)?;
        let etag = current.etag().ok_or(Error::Unavailable)?.to_owned();
        let receipt: Submitted = self
            .project(
                Method::DELETE,
                &["threads", thread, "inbox", id],
                |request| request.header(reqwest::header::IF_MATCH, etag),
            )
            .await?;
        ensure_identity(&receipt.thread.id, thread)?;
        ensure_identity(&receipt.entry.id, id)?;
        ensure_identity(&receipt.entry.thread_id, thread)?;
        if receipt.entry.status != models::EntryStatus::Withdrawn
            || receipt.entry.assigned_run_id.is_some()
        {
            return Err(Error::Unavailable);
        }
        Ok(StopDisposition::ConfirmedStopped)
    }

    async fn successor(&self, thread: &str, parent: &str) -> Result<Option<String>, Error> {
        let pager =
            self.resources()
                .threads()
                .at(thread)
                .runs()
                .pages(sdk::ThreadRunsListOptions {
                    limit: Some(PAGE_SIZE),
                    ..Default::default()
                });
        let (runs, complete) = collect_pages(pager, RECOVERY_PAGES, |page| Ok(page.items)).await?;
        let successor = unique_match(runs, |run| {
            is_resume_of(
                &run.id,
                &run.thread_id,
                run.parent_run_id.as_deref(),
                &run.trigger,
                thread,
                parent,
            )
        })?;
        match successor {
            Some(run) => Ok(Some(run.id)),
            None if complete => Ok(None),
            None => Err(Error::Unavailable),
        }
    }

    async fn stop_run(&self, thread: &str, id: &str) -> Result<StopDisposition, Error> {
        use models::RunStatus;

        let mut id = id.to_owned();
        for _ in 0..MAX_STOP_RUNS {
            let response = self
                .project(Method::POST, &["runs", &id, "cancel"], |request| request)
                .await;
            let (run, conflict) = match response {
                Ok(run) => (run, false),
                Err(ProjectError::Status(StatusCode::CONFLICT)) => {
                    let Ok(run) = self.run(thread, &id).await else {
                        return Ok(StopDisposition::Unknown);
                    };
                    (run, true)
                }
                Err(error) => return Err(error.into()),
            };
            ensure_identity(&run.thread_id, thread)?;
            ensure_identity(&run.id, &id)?;
            let waiting = run.status == RunStatus::Waiting;
            if conflict || waiting {
                // A sealed waiting Run can already have an active resume successor. An empty
                // history cannot establish that none exists for a waiting parent.
                match self.successor(thread, &id).await {
                    Ok(Some(successor)) => {
                        id = successor;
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
                _ => StopDisposition::Unknown,
            });
        }
        Ok(StopDisposition::Unknown)
    }
}

fn ensure_identity(actual: &str, expected: &str) -> Result<(), Error> {
    (actual == expected).then_some(()).ok_or(Error::Unavailable)
}

fn sdk_error(error: a13n::Error) -> Error {
    // The SDK exposes provider-controlled detail and error strings. Never log or propagate them.
    match error {
        a13n::Error::InvalidInput | a13n::Error::MissingParameter(_) => Error::Rejected,
        a13n::Error::Api(error) => StatusCode::from_u16(error.status)
            .map_or(Error::Unavailable, |status| {
                ProjectError::Status(status).into()
            }),
        _ => Error::Unavailable,
    }
}

enum ProjectError {
    Rejected,
    Unavailable,
    Status(StatusCode),
}

impl From<ProjectError> for Error {
    fn from(error: ProjectError) -> Self {
        match error {
            ProjectError::Rejected => Self::Rejected,
            ProjectError::Status(status)
                if status.is_client_error()
                    && !matches!(
                        status,
                        StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
                    ) =>
            {
                Self::Rejected
            }
            _ => Self::Unavailable,
        }
    }
}

#[derive(Deserialize)]
struct Identity {
    id: String,
}

#[derive(Deserialize)]
struct EntryView {
    id: String,
    thread_id: String,
    assigned_run_id: Option<String>,
    status: models::EntryStatus,
    options: EntryLabels,
}

#[derive(Deserialize)]
struct EntryLabels {
    labels: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct EntryPage {
    items: Vec<EntryView>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct RunView {
    id: String,
    thread_id: String,
    parent_run_id: Option<String>,
    trigger: models::Trigger,
    status: models::RunStatus,
    wait_reason: Option<models::WaitReason>,
    pending: Option<models::Pending1>,
    output: Option<Value>,
}

#[derive(Deserialize)]
struct Submitted {
    thread: Identity,
    entry: EntryView,
    run: Option<RunView>,
}

async fn collect_pages<S: sdk::PageSource, T>(
    mut pages: sdk::Pages<S>,
    budget: usize,
    mut items: impl FnMut(S::Page) -> Result<Vec<T>, Error>,
) -> Result<(Vec<T>, bool), Error> {
    let mut result = Vec::new();
    for _ in 0..budget {
        let Some(page) = pages.next().await.map_err(sdk_error)? else {
            return Ok((result, true));
        };
        let cursor = S::cursor(&page.data);
        result.extend(items(page.data)?);
        match cursor.as_deref() {
            None => return Ok((result, true)),
            Some("") => return Err(Error::Unavailable),
            Some(_) => {}
        }
    }
    Ok((result, false))
}

fn unique_match<T>(items: Vec<T>, predicate: impl FnMut(&T) -> bool) -> Result<Option<T>, Error> {
    let mut matches = items.into_iter().filter(predicate);
    let first = matches.next();
    if matches.next().is_some() {
        return Err(Error::Unavailable);
    }
    Ok(first)
}

fn has_marker(labels: Option<&HashMap<String, String>>, marker: &str) -> bool {
    labels
        .and_then(|values| values.get(SUBMISSION_LABEL))
        .is_some_and(|id| id == marker)
}

#[derive(Clone, Copy)]
enum ResourceKind {
    Environment,
    Template,
    Browser,
    Memory,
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

fn entry_state(entry: &EntryView) -> Result<RemoteRunState, Error> {
    use models::EntryStatus;

    Ok(match entry.status {
        EntryStatus::Failed => RemoteRunState::Failed {
            reason: "A13N inbox entry failed".into(),
        },
        EntryStatus::Withdrawn => RemoteRunState::Cancelled,
        EntryStatus::Pending | EntryStatus::Assigned | EntryStatus::Consumed => {
            RemoteRunState::Queued
        }
        _ => return Err(Error::Unavailable),
    })
}

fn is_resume_of(
    id: &str,
    actual_thread: &str,
    parent_run_id: Option<&str>,
    trigger: &models::Trigger,
    thread: &str,
    parent: &str,
) -> bool {
    actual_thread == thread
        && parent_run_id == Some(parent)
        && id != parent
        && *trigger == models::Trigger::Resume
}

fn run_state(run: RunView) -> Result<RemoteRunState, Error> {
    use models::RunStatus;

    Ok(match run.status {
        RunStatus::Accepted => RemoteRunState::Queued,
        RunStatus::Running => RemoteRunState::Running,
        RunStatus::Completed => RemoteRunState::Completed {
            summary: run
                .output
                .as_ref()
                .and_then(Value::as_str)
                .map(|text| text.chars().take(1024).collect()),
        },
        RunStatus::Failed => RemoteRunState::Failed {
            reason: "A13N run failed".into(),
        },
        RunStatus::Cancelled => RemoteRunState::Cancelled,
        RunStatus::Waiting => {
            if run.wait_reason == Some(models::WaitReason::Approval)
                && let Some(models::Pending1::AnyOf0(pending)) = run.pending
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
                    return Ok(RemoteRunState::AwaitingApproval { pending_approvals });
                }
            }
            RemoteRunState::Intervention {
                reason: "A13N run requires external intervention".into(),
            }
        }
        _ => return Err(Error::Unavailable),
    })
}

fn thread_id(context: &RemoteContextRef) -> Result<&str, Error> {
    match context {
        RemoteContextRef::Thread(id) => Ok(id),
        RemoteContextRef::Session(_) => Err(Error::Rejected),
    }
}

enum Turn {
    New(Box<models::NewThread>),
    Existing(models::Message),
}

fn turn_body(request: &CloudTurnSubmit<'_>, first: bool, marker: &str) -> Result<Turn, Error> {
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
    let labels = HashMap::from([(SUBMISSION_LABEL.into(), marker.into())]);
    let options = Some(Box::new(models::RunOptions {
        environment: run_environment(environment),
        labels: Some(labels.clone()),
        ..Default::default()
    }));
    let input = models::MessagePayload::new(input_parts(request.input));
    let revision = revision_id.clone().map(Some);
    if !first {
        return Ok(Turn::Existing(models::Message {
            agent_revision_id: revision,
            delivery: Some(models::Delivery::NextRun),
            options,
            ..models::Message::new(remote_agent_id.clone(), input)
        }));
    }
    let primary = match environment {
        Environment::ThreadInstance { environment_id } => Some(models::MountCreate::new(
            environment_id.clone(),
            "workspace".into(),
        )),
        _ => None,
    };
    let environments = primary
        .into_iter()
        .chain(
            extra_environment_mounts
                .iter()
                .map(|mount| models::MountCreate {
                    working_directory: Some(mount.working_directory.clone()),
                    ..models::MountCreate::new(mount.environment_id.clone(), mount.name.clone())
                }),
        )
        .collect();
    let memories = memory_mounts
        .iter()
        .map(|mount| {
            let access = match mount.access {
                A13nMemoryAccess::Read => models::MemoryAccess::Read,
                A13nMemoryAccess::Write => models::MemoryAccess::Write,
            };
            models::MemoryMount {
                recall: mount.recall,
                ..models::MemoryMount::new(access, mount.memory_id.clone(), mount.name.clone())
            }
        })
        .collect();
    let browser_bindings = browser_ids
        .iter()
        .cloned()
        .map(models::BrowserBindingInput::AnyOf0)
        .collect();
    let origin = models::SessionOrigin {
        external_id: Some(Some(request.submission_key.to_owned())),
        ..models::SessionOrigin::new("owlspace".into())
    };
    Ok(Turn::New(Box::new(models::NewThread {
        agent_revision_id: revision,
        delivery: Some(models::Delivery::NextRun),
        options,
        session: Some(Some(Box::new(models::SessionCreate {
            origin: Some(Some(Box::new(origin))),
            labels: Some(labels),
            ..models::SessionCreate::new()
        }))),
        environments: Some(environments),
        browser_bindings: Some(browser_bindings),
        memories: Some(memories),
        ..models::NewThread::new(remote_agent_id.clone(), input)
    })))
}

fn run_environment(environment: &Environment) -> a13n::Patch<Box<models::RunEnvironment>> {
    match environment {
        Environment::RunExisting { environment_id } => {
            a13n::Patch::Value(Box::new(models::RunEnvironment::ExistingRunEnvironment(
                Box::new(models::ExistingRunEnvironment::new(
                    environment_id.clone(),
                    models::existing_run_environment::Mode::Existing,
                )),
            )))
        }
        Environment::RunFresh { template_id } => {
            a13n::Patch::Value(Box::new(models::RunEnvironment::FreshRunEnvironment(
                Box::new(models::FreshRunEnvironment::new(
                    models::fresh_run_environment::Mode::Fresh,
                    template_id.clone(),
                )),
            )))
        }
        Environment::RunNone => {
            a13n::Patch::Value(Box::new(models::RunEnvironment::None(Box::new(
                models::NoPrimaryEnvironment::new(models::no_primary_environment::Mode::None),
            ))))
        }
        Environment::AgentDefault | Environment::ThreadInstance { .. } => a13n::Patch::Omit,
    }
}

fn input_parts(input: &Value) -> Vec<models::Part> {
    // Split at UTF-8 boundaries: the Core delivery budget may exceed one A13N TextPart.
    // The SDK enables serde_json/preserve_order across the workspace. Preserve the pre-SDK
    // text bytes for the same idempotent request, whose nested input is serialized as a string.
    let mut input = input.clone();
    input.sort_all_objects();
    let text = input.to_string();
    let part = |text: &str| {
        models::Part::Text(Box::new(models::TextPart::new(
            text.to_owned(),
            models::text_part::Type::Text,
        )))
    };
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, _) in text.char_indices().step_by(65_536).skip(1) {
        parts.push(part(&text[start..index]));
        start = index;
    }
    parts.push(part(&text[start..]));
    parts
}

fn digest(value: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value))
}

async fn catalog_agent(api: &Api<'_>, agent: models::Agent) -> Result<A13nCatalogAgent, Error> {
    let pager =
        api.resources()
            .agents()
            .at(&agent.id)
            .revisions()
            .pages(sdk::AgentRevisionsListOptions {
                view: Some("compact".into()),
                limit: Some(PAGE_SIZE),
                ..Default::default()
            });
    let revision = |id, number| CloudCatalogResource {
        id,
        name: Some(format!("Revision {number}")),
    };
    let (revisions, _) = collect_pages(pager, REVISION_PAGES, |page| {
        Ok(match page {
            models::ResponseListAgentRevisions::AnyOf0(page) => page
                .items
                .into_iter()
                .map(|item| revision(item.id, item.number))
                .collect(),
            models::ResponseListAgentRevisions::AnyOf1(page) => page
                .items
                .into_iter()
                .map(|item| revision(item.id, item.number))
                .collect(),
        })
    })
    .await?;
    Ok(A13nCatalogAgent {
        id: agent.id,
        name: Some(agent.name),
        description: Some(agent.description),
        revisions,
    })
}

async fn catalog_resources<S: sdk::PageSource>(
    pages: sdk::Pages<S>,
    project: impl FnMut(S::Page) -> Result<Vec<CloudCatalogResource>, Error>,
) -> Result<Vec<CloudCatalogResource>, Error> {
    collect_pages(pages, CATALOG_PAGES, project)
        .await
        .map(|(items, _)| items)
}

fn named(id: String, name: String) -> CloudCatalogResource {
    CloudCatalogResource {
        id,
        name: Some(name),
    }
}

async fn verify_connection(
    api: &Api<'_>,
    revision: models::AgentRevision,
    expected: &Url,
) -> Result<(), Error> {
    let mut results = stream::iter(revision.config.connection_tools.unwrap_or_default())
        .map(|selection| async move {
            let connection = api
                .resources()
                .connections()
                .at(&selection.connection_id)
                .get(sdk::ConnectionGetOptions::default())
                .await
                .map_err(sdk_error)?
                .data;
            ensure_identity(&connection.id, &selection.connection_id)?;
            Ok(connection.r#type == "mcp"
                && connection.status == models::ConnectionStatus::Ready
                && connection.enabled
                && !connection.archived
                && matches!(*connection.config, models::ConnectionConfig::AnyOf0(config)
                    if normalized_mcp_url(&config.url).as_ref() == Some(expected)))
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
                let api = Api::new(connection)?;
                api.workspace().await?;
                api.resources()
                    .agents()
                    .list(sdk::AgentsListOptions {
                        limit: Some(1),
                        ..Default::default()
                    })
                    .await
                    .map_err(sdk_error)?;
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
            let api = Api::new(connection)?;
            api.workspace().await?;
            let resources = api.resources();
            let agents = async {
                let pager = resources.agents().pages(sdk::AgentsListOptions {
                    archived: Some(false),
                    limit: Some(PAGE_SIZE),
                    ..Default::default()
                });
                let (agents, _) = collect_pages(pager, AGENT_PAGES, |page| Ok(page.items)).await?;
                stream::iter(agents)
                    .filter(|head| std::future::ready(head.archived_at.is_none()))
                    .map(|head| catalog_agent(&api, head))
                    .buffered(PARALLEL_READS)
                    .try_collect()
                    .await
            };
            let (agents, environments, environment_templates, browsers, memories, connections) = tokio::try_join!(
                agents,
                catalog_resources(
                    resources
                        .environments()
                        .pages(sdk::EnvironmentsListOptions {
                            limit: Some(PAGE_SIZE),
                            ..Default::default()
                        }),
                    |page| Ok(page
                        .items
                        .into_iter()
                        .map(|item| named(item.id, item.name))
                        .collect())
                ),
                catalog_resources(
                    resources
                        .environment_templates()
                        .pages(sdk::EnvironmentTemplatesListOptions {
                            limit: Some(PAGE_SIZE),
                            ..Default::default()
                        }),
                    |page| Ok(page
                        .items
                        .into_iter()
                        .map(|item| named(item.id, item.name))
                        .collect())
                ),
                catalog_resources(
                    resources.browsers().pages(sdk::BrowsersListOptions {
                        limit: Some(PAGE_SIZE),
                        ..Default::default()
                    }),
                    |page| Ok(page
                        .items
                        .into_iter()
                        .map(|item| named(item.id, item.name))
                        .collect())
                ),
                catalog_resources(
                    resources.memories().pages(sdk::MemoriesListOptions {
                        limit: Some(PAGE_SIZE),
                        ..Default::default()
                    }),
                    |page| Ok(page
                        .items
                        .into_iter()
                        .map(|item| named(item.id, item.name))
                        .collect())
                ),
                catalog_resources(
                    resources.connections().pages(sdk::ConnectionsListOptions {
                        limit: Some(PAGE_SIZE),
                        ..Default::default()
                    }),
                    |page| Ok(page
                        .items
                        .into_iter()
                        .filter(|item| item.r#type == "mcp")
                        .map(|item| named(item.id, item.name))
                        .collect())
                ),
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
            let api = Api::new(connection)?;
            api.workspace().await?;
            let agent = api.resources().agents().at(remote_agent_id);
            let head = agent
                .get(sdk::AgentGetOptions::default())
                .await
                .map_err(sdk_error)?
                .data;
            ensure_identity(&head.id, remote_agent_id)?;
            if head.archived_at.is_some() {
                return Err(Error::Rejected);
            }
            let revision_id = revision_id
                .as_ref()
                .or(head.default_revision_id.as_ref())
                .ok_or(Error::Rejected)?;
            let response = agent
                .revisions()
                .at(revision_id)
                .get(sdk::AgentRevisionGetOptions::default())
                .await
                .map_err(sdk_error)?;
            let models::ResponseGetAgentRevision::AnyOf0(revision) = response.data else {
                return Err(Error::Unavailable);
            };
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
            let api = Api::new(connection)?;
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
            let key = request.submission_key;
            let receipt: Submitted = match (thread, body) {
                (Some(id), Turn::Existing(message)) => {
                    api.project(Method::POST, &["threads", id, "inbox"], |request| {
                        request.header("Idempotency-Key", key).json(&message)
                    })
                    .await?
                }
                (None, Turn::New(body)) => {
                    api.project(Method::POST, &["threads"], |request| {
                        request.header("Idempotency-Key", key).json(&body)
                    })
                    .await?
                }
                _ => return Err(Error::Rejected),
            };
            if let Some(thread) = thread {
                ensure_identity(&receipt.thread.id, thread)?;
            }
            ensure_identity(&receipt.entry.thread_id, &receipt.thread.id)?;
            let (run_ref, state) = match receipt.run {
                Some(run) => {
                    ensure_identity(&run.thread_id, &receipt.thread.id)?;
                    if receipt.entry.assigned_run_id.as_ref() != Some(&run.id) {
                        return Err(Error::Unavailable);
                    }
                    (Some(run.id.clone()), run_state(run)?)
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
            let api = Api::new(connection)?;
            let thread = thread_id(&handle.context_ref)?;
            let state = if let Some(id) = &handle.run_ref {
                run_state(api.run(thread, id).await?)?
            } else {
                let entry = api
                    .entry(
                        thread,
                        handle.entry_ref.as_deref().ok_or(Error::Unavailable)?,
                    )
                    .await?;
                if let Some(id) = entry.assigned_run_id {
                    run_state(api.run(thread, &id).await?)?
                } else {
                    entry_state(&entry)?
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
            let api = Api::new(connection)?;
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
            } else {
                let approvals: HashMap<_, _> = pending
                    .iter()
                    .map(|id| {
                        (
                            id.clone(),
                            models::ApprovalDecision::Approve(Box::new(models::Approve::new(
                                models::approve::Action::Approve,
                            ))),
                        )
                    })
                    .collect();
                if approvals.is_empty() || approvals.len() != pending.len() {
                    return Err(Error::Rejected);
                }
                let mut approval_ids: Vec<_> = approvals.keys().collect();
                approval_ids.sort_unstable();
                let identity = json!([&run, approval_ids]);
                let key = format!("owlspace-resume-{}", digest(identity.to_string()));
                let body = models::Resume::new(approvals, HashMap::new());
                let successor: RunView = api
                    .project(Method::POST, &["runs", &run, "resume"], |request| {
                        request.header("Idempotency-Key", key).json(&body)
                    })
                    .await?;
                if !is_resume_of(
                    &successor.id,
                    &successor.thread_id,
                    successor.parent_run_id.as_deref(),
                    &successor.trigger,
                    thread,
                    &run,
                ) {
                    return Err(Error::Unavailable);
                }
                successor.id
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
            let api = Api::new(connection)?;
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
