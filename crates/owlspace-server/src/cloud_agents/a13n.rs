//! A13N Service adapter. Provider payloads stay private to this module.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use a13n::{
    Client, Secret, UploadFile,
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
use reqwest::StatusCode;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::dispatch::{Availability, ExecutorFuture, UnavailableReason};

use super::{
    ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudCatalog,
    CloudDriverCapabilities, CloudDriverError as Error, CloudDriverFuture, CloudSubmitReceipt,
    CloudTurnSubmit, DecryptedCloudConnection, PendingApprovals, PreparedSkills, RemoteContextRef,
    RemoteRunHandle, RemoteRunObservation, RemoteRunState, SkillSnapshot, SteerMode,
    StopDisposition, SubmissionMode,
    skills::{A13nRunSkills, CloudSkillPackage, Mapping},
};

const SUBMISSION_LABEL: &str = "owlspace.submission";
const PAGE_SIZE: i32 = 50;
const CATALOG_PAGES: usize = 4;
const AGENT_PAGES: usize = 2;
const REVISION_PAGES: usize = 2;
const RECOVERY_PAGES: usize = 8;
const MAX_STOP_RUNS: usize = 8;
const PARALLEL_READS: usize = 8;
const MAX_RESPONSE_BYTES: usize = super::MAX_PROVIDER_RESPONSE_BYTES;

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
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .response_limit(MAX_RESPONSE_BYTES)
            .max_retries(0)
            .build()
            .map_err(sdk_error)?;
        Ok(Self {
            client,
            expected_scope: connection.external_scope_id.as_deref(),
        })
    }

    fn resources(&self) -> sdk::ServiceResources<'_> {
        raw::resources(&self.client)
    }

    async fn upload_skill(
        &self,
        package: &CloudSkillPackage,
        content: &HashMap<String, Vec<u8>>,
    ) -> Result<Mapping, Error> {
        let resources = self.resources();
        let file = UploadFile {
            name: format!("{}.zip", package.slug),
            content_type: "application/zip".into(),
            body: package.zip(content).map_err(|_| Error::Rejected)?.into(),
        };
        let upload = resources
            .uploads()
            .create(
                file,
                sdk::UploadsCreateOptions {
                    idempotency_key: format!("owlspace-skill-{}", package.digest),
                    ..Default::default()
                },
            )
            .await
            .map_err(sdk_error)?
            .data;
        let body = models::SkillCreate::new(models::Source::Upload(Box::new(
            models::UploadSource::new(models::upload_source::Kind::Upload, upload.upload_id),
        )));
        let skill = resources
            .skills()
            .create(&body, sdk::SkillsCreateOptions::default())
            .await
            .map_err(sdk_error)?
            .data;
        let version = skill
            .default_revision_id
            .filter(|id| !id.is_empty())
            .ok_or(Error::Unavailable)?;
        if skill.id.is_empty() {
            return Err(Error::Unavailable);
        }
        Ok(Mapping {
            id: skill.id,
            version,
            name: package.slug.clone(),
        })
    }

    async fn prepare_run_skills(
        &self,
        binding: &Binding,
        skills: &mut SkillSnapshot,
    ) -> Result<PreparedSkills, Error> {
        let Binding::A13nService {
            remote_agent_id,
            revision_id,
            environment,
            ..
        } = binding
        else {
            return Err(Error::Rejected);
        };
        if matches!(environment, Environment::RunNone) {
            return Ok(PreparedSkills::None);
        }
        let resources = self.resources();
        let agent = resources.agents().at(remote_agent_id);
        let revision_id = if let Some(id) = revision_id {
            id.clone()
        } else {
            agent
                .get(sdk::AgentGetOptions::default())
                .await
                .map_err(sdk_error)?
                .data
                .default_revision_id
                .ok_or(Error::Unavailable)?
        };
        let response = agent
            .revisions()
            .at(&revision_id)
            .get(sdk::AgentRevisionGetOptions::default())
            .await
            .map_err(sdk_error)?;
        let models::ResponseGetAgentRevision::AnyOf0(revision) = response.data else {
            return Err(Error::Unavailable);
        };
        ensure_identity(&revision.id, &revision_id)?;
        ensure_identity(&revision.agent_id, remote_agent_id)?;
        if matches!(environment, Environment::AgentDefault)
            && !matches!(
                revision.config.default_environment_id,
                a13n::Patch::Value(_)
            )
            && !matches!(
                revision.config.default_environment_template_id,
                a13n::Patch::Value(_)
            )
        {
            return Ok(PreparedSkills::None);
        }
        let mut selections = revision.config.skills.unwrap_or_default();
        let mut changed = false;
        let mut names: HashSet<_> = revision
            .config
            .builtin_skills
            .into_iter()
            .flatten()
            .map(|name| name.to_string())
            .collect();
        for selection in &mut selections {
            let (name, version) = self.resolved_skill(selection).await?;
            names.insert(name);
            if !matches!(selection.revision_id, Some(Some(_))) {
                selection.revision_id = Some(Some(version));
                changed = true;
            }
        }
        for package in &skills.packages {
            if !names.insert(package.slug.clone()) {
                continue;
            }
            if skills.mappings.get(&package.digest).is_none() {
                let mapping = self.upload_skill(package, &skills.content).await?;
                skills.mappings.record(package.digest.clone(), mapping);
            }
            let mapping = skills
                .mappings
                .get(&package.digest)
                .expect("skill mapping exists");
            changed = true;
            selections.push(models::SkillSelection {
                revision_id: Some(Some(mapping.version.clone())),
                ..models::SkillSelection::new(mapping.id.clone())
            });
        }
        if !changed {
            return Ok(PreparedSkills::None);
        }
        Ok(PreparedSkills::A13n(A13nRunSkills {
            revision_id,
            selections,
        }))
    }

    async fn resolved_skill(
        &self,
        selection: &models::SkillSelection,
    ) -> Result<(String, String), Error> {
        let resources = self.resources();
        let skill = resources.skills().at(&selection.skill_id);
        let version = if let Some(Some(id)) = &selection.revision_id {
            id.clone()
        } else {
            skill
                .get(sdk::SkillGetOptions::default())
                .await
                .map_err(sdk_error)?
                .data
                .default_revision_id
                .ok_or(Error::Unavailable)?
        };
        let pinned = skill
            .revisions()
            .at(&version)
            .get(sdk::SkillRevisionGetOptions::default())
            .await
            .map_err(sdk_error)?
            .data;
        ensure_identity(&pinned.id, &version)?;
        ensure_identity(&pinned.skill_id, &selection.skill_id)?;
        Ok((pinned.config.name, version))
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

    async fn entry(&self, thread: &str, entry: &str) -> Result<models::EntryView, Error> {
        let view = self
            .client
            .threads()
            .handle(thread)
            .inbox()
            .handle(entry)
            .get()
            .await
            .map_err(sdk_error)?;
        ensure_identity(&view.id, entry)?;
        ensure_identity(&view.thread_id, thread)?;
        Ok(view)
    }

    async fn run(&self, thread: &str, id: &str) -> Result<models::RunView, Error> {
        let run = self
            .client
            .runs()
            .handle(id)
            .get()
            .await
            .map_err(sdk_error)?;
        ensure_identity(&run.thread_id, thread)?;
        ensure_identity(&run.id, id)?;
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
        let pager = self
            .resources()
            .threads()
            .at(thread)
            .inbox()
            .pages(sdk::InboxListOptions {
                kind: Some("message".into()),
                view: Some("detailed".into()),
                limit: Some(PAGE_SIZE),
                ..Default::default()
            });
        let (entries, _) = collect_pages(pager, RECOVERY_PAGES, |page| match page {
            models::ResponseListInbox::AnyOf0(page) => Ok(page.items),
            models::ResponseListInbox::AnyOf1(_) => Err(Error::Unavailable),
        })
        .await?;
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
        let current = self
            .client
            .threads()
            .handle(thread)
            .get()
            .send_raw()
            .await
            .map_err(sdk_error)?;
        ensure_identity(&current.value.id, thread)?;
        let etag = current.etag().ok_or(Error::Unavailable)?.to_owned();
        // The public withdraw method returns a handle, not the withdrawal state in the receipt.
        let receipt = self
            .resources()
            .threads()
            .at(thread)
            .inbox()
            .at(id)
            .delete(sdk::EntryDeleteOptions {
                if_match: etag,
                ..Default::default()
            })
            .await
            .map_err(sdk_error)?
            .data;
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
            let response = self.client.runs().handle(&id).cancel().await;
            let (run, conflict) = match response {
                Ok(run) => (run, false),
                Err(error) if error.status() == Some(StatusCode::CONFLICT.as_u16()) => {
                    let Ok(run) = self.run(thread, &id).await else {
                        return Ok(StopDisposition::Unknown);
                    };
                    (run, true)
                }
                Err(error) => return Err(sdk_error(error)),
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
    // Keep ambiguous SDK mutation outcomes recoverable and never surface provider data.
    match error {
        a13n::Error::InvalidInput | a13n::Error::MissingParameter(_) => Error::Rejected,
        a13n::Error::Api(error)
            if StatusCode::from_u16(error.status).is_ok_and(|status| {
                status.is_client_error()
                    && !matches!(
                        status,
                        StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
                    )
            }) =>
        {
            Error::Rejected
        }
        _ => Error::Unavailable,
    }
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

fn entry_state(entry: &models::EntryView) -> Result<RemoteRunState, Error> {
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

fn run_state(run: models::RunView) -> Result<RemoteRunState, Error> {
    use models::RunStatus;

    Ok(match run.status {
        RunStatus::Accepted => RemoteRunState::Queued,
        RunStatus::Running => RemoteRunState::Running,
        RunStatus::Completed => RemoteRunState::Completed {
            summary: run
                .output
                .as_deref()
                .and_then(Value::as_str)
                .map(|text| text.chars().take(1024).collect()),
        },
        RunStatus::Failed => RemoteRunState::Failed {
            reason: "A13N run failed".into(),
        },
        RunStatus::Cancelled => RemoteRunState::Cancelled,
        RunStatus::Waiting => {
            if run.wait_reason == Some(models::WaitReason::Approval)
                && let Some(models::Pending1::AnyOf0(pending)) = run.pending.map(|pending| *pending)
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
    let overrides = request
        .a13n_skill_override
        .map_or(a13n::Patch::Omit, |prepared| {
            a13n::Patch::Value(Box::new(models::AgentOverride {
                skills: a13n::Patch::Value(prepared.selections.clone()),
                ..models::AgentOverride::new()
            }))
        });
    let options = Some(Box::new(models::RunOptions {
        environment: run_environment(environment),
        overrides,
        labels: Some(labels.clone()),
        ..Default::default()
    }));
    let input = models::MessagePayload::new(input_parts(request.input));
    let revision = request
        .a13n_skill_override
        .map(|prepared| prepared.revision_id.clone())
        .or_else(|| revision_id.clone())
        .map(Some);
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
    use models::RunEnvironment;

    let selection = match environment {
        Environment::RunExisting { environment_id } => RunEnvironment::existing(environment_id),
        Environment::RunFresh { template_id } => RunEnvironment::fresh(template_id),
        Environment::RunNone => RunEnvironment::none(),
        Environment::AgentDefault | Environment::ThreadInstance { .. } => return a13n::Patch::Omit,
    };
    a13n::Patch::Value(Box::new(selection))
}

fn input_parts(input: &Value) -> Vec<models::Part> {
    // Split at UTF-8 boundaries: the Core delivery budget may exceed one A13N TextPart.
    // Canonicalize the nested JSON text so the same idempotent request keeps the same bytes,
    // regardless of map insertion order or the workspace's serde_json features.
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

    fn prepare_skills<'a>(
        &'a self,
        conn: &'a DecryptedCloudConnection,
        binding: &'a Binding,
        skills: &'a mut SkillSnapshot,
    ) -> CloudDriverFuture<'a, PreparedSkills> {
        Box::pin(async move { Api::new(conn)?.prepare_run_skills(binding, skills).await })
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
            let receipt = match (thread, body) {
                (Some(id), Turn::Existing(message)) => {
                    api.client
                        .threads()
                        .handle(id)
                        .inbox()
                        .create(message)
                        .idempotency_key(key)
                        .send_receipt()
                        .await
                }
                (None, Turn::New(body)) => {
                    api.client
                        .threads()
                        .create(*body)
                        .idempotency_key(key)
                        .send_receipt()
                        .await
                }
                _ => return Err(Error::Rejected),
            }
            .map_err(sdk_error)?
            .value;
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
                    (Some(run.id.clone()), run_state(*run)?)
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
                let successor = api
                    .client
                    .runs()
                    .handle(&run)
                    .resume_request(body)
                    .idempotency_key(key)
                    .send_receipt()
                    .await
                    .map_err(sdk_error)?
                    .value;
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
