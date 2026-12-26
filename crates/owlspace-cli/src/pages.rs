use std::{
    collections::BTreeMap,
    fs::{self, Metadata},
    path::{Path, PathBuf},
};

use clap::{Args, Subcommand, ValueEnum};
use owlspace_client::{ClientError, HostedPagesClient, SpaceFileUpload, WorkspaceClient};
use owlspace_types::pages::{
    MAX_UNPUBLISH_BATCH, PageConfigureRequest, PageKind, PageLimits, PagePublishRequest,
    PagePublishResponse, PagePublishStatus, PageSummary, PageTtlPreset, PageUnpublishResponse,
    PageVisibility,
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::json;
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

use crate::{
    Failure, Result, encode, read_secret_stdin,
    scope::{Authority, Context, with_workspace},
};

#[derive(Subcommand)]
pub(super) enum Command {
    /// Publish a Workspace file, Workspace directory, or local site.
    Publish(PublishArgs),
    /// Continue a publication using its original request key.
    Resume { request_key: Uuid },
    /// List Hosted Pages and current limits for this Workspace.
    List {
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Inspect a page.
    Get { page_id: Uuid },
    /// Change page settings without replacing its content.
    Configure {
        page_id: Uuid,
        /// Reuse the previous request key when retrying the same settings.
        #[arg(long)]
        request_key: Option<Uuid>,
        #[command(flatten)]
        settings: Settings,
    },
    /// Unpublish one or more pages from this Workspace.
    Unpublish {
        #[arg(required = true, num_args = 1..)]
        page_ids: Vec<Uuid>,
    },
}

#[derive(Args)]
pub(super) struct PublishArgs {
    /// A space:// URI, local Markdown file, or local directory.
    source: String,
    /// Republish an existing page.
    #[arg(long)]
    page_id: Option<Uuid>,
    /// Optional slug prefix for a new page.
    #[arg(long, conflicts_with = "page_id")]
    slug: Option<String>,
    #[command(flatten)]
    settings: Settings,
}

#[derive(Args)]
pub(super) struct Settings {
    #[arg(long, value_enum)]
    visibility: Option<VisibilityArg>,
    /// Read a custom private-page passphrase from stdin.
    #[arg(long, conflicts_with = "agent_secret_stdin")]
    password_stdin: bool,
    /// Replace the existing private-page passphrase.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", require_equals = true)]
    rotate_password: Option<bool>,
    #[arg(long, value_enum)]
    ttl: Option<TtlArg>,
    /// Serve the website's entrypoint for unmatched routes. Use =false to disable.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", require_equals = true)]
    spa_fallback: Option<bool>,
}

#[derive(Clone, Copy, ValueEnum)]
enum VisibilityArg {
    Public,
    Private,
}

impl From<VisibilityArg> for PageVisibility {
    fn from(value: VisibilityArg) -> Self {
        match value {
            VisibilityArg::Public => Self::Public,
            VisibilityArg::Private => Self::Private,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum TtlArg {
    #[value(name = "1d")]
    OneDay,
    #[value(name = "7d")]
    SevenDays,
    #[value(name = "30d")]
    ThirtyDays,
    #[value(name = "90d")]
    NinetyDays,
    Never,
}

impl From<TtlArg> for PageTtlPreset {
    fn from(value: TtlArg) -> Self {
        match value {
            TtlArg::OneDay => Self::OneDay,
            TtlArg::SevenDays => Self::SevenDays,
            TtlArg::ThirtyDays => Self::ThirtyDays,
            TtlArg::NinetyDays => Self::NinetyDays,
            TtlArg::Never => Self::Never,
        }
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let write = !matches!(command, Command::List { .. } | Command::Get { .. });
    let workspace = context.workspace(write, Authority::Workspace).await?;
    let org = context
        .scope
        .organization_id
        .expect("selected Organization");
    let workspace_id = context.scope.workspace_id.expect("selected Workspace");
    with_workspace!(&workspace, client => execute(context, client, org, workspace_id, command).await)
}

async fn execute<C>(
    context: &Context<'_>,
    client: &WorkspaceClient<C>,
    organization_id: Uuid,
    workspace_id: Uuid,
    command: Command,
) -> Result {
    let pages = client.hosted_pages().await?;
    match command {
        Command::Publish(args) => {
            context.announce("Publish Hosted Page");
            publish(context, client, &pages, organization_id, workspace_id, args).await
        }
        Command::Resume { request_key } => {
            context.announce("Resume Hosted Page publication");
            let key = request_key.to_string();
            let response = pages.resume_publish(&key).await;
            publish_outcome(context, &key, None, response)
        }
        Command::List { cursor, limit } => {
            encode(pages.list_pages(cursor.as_deref(), limit).await?)
        }
        Command::Get { page_id } => encode(pages.get_page(page_id).await?),
        Command::Configure {
            page_id,
            request_key,
            settings,
        } => {
            context.announce("Configure Hosted Page");
            let request_key = request_key.unwrap_or_else(Uuid::new_v4).to_string();
            let request = PageConfigureRequest {
                organization_id,
                workspace_id,
                request_key,
                visibility: settings.visibility.map(Into::into),
                password: page_password(settings.password_stdin)?,
                rotate_password: settings.rotate_password,
                ttl_preset: settings.ttl.map(Into::into),
                spa_fallback: settings.spa_fallback,
            };
            let response = pages
                .configure_page(page_id, &request)
                .await
                .map_err(|error| {
                    let mut failure = Failure::from(error);
                    let mut data = failure
                        .data
                        .take()
                        .map_or_else(|| json!({}), |value| *value);
                    data["request_key"] = json!(request.request_key);
                    if matches!(
                        failure.reason,
                        "unknown_commit" | "transport_failed" | "request_failed"
                    ) {
                        use std::fmt::Write as _;
                        let _ = write!(
                            failure.message,
                            "\nTo retry the same settings, reuse --request-key {}.",
                            request.request_key
                        );
                    }
                    failure.with_data(data)
                })?;
            encode(response)
        }
        Command::Unpublish { page_ids } => {
            context.announce("Unpublish Hosted Pages");
            unpublish(&pages, &page_ids).await
        }
    }
}

async fn unpublish<C>(pages: &HostedPagesClient<'_, C>, page_ids: &[Uuid]) -> Result {
    let mut result = PageUnpublishResponse {
        unpublished_ids: Vec::new(),
        already_inactive_ids: Vec::new(),
        pending_projection_ids: Vec::new(),
    };
    for ids in page_ids.chunks(MAX_UNPUBLISH_BATCH) {
        let batch = pages.unpublish_pages(ids).await.map_err(|error| {
            Failure::from(error).with_data(json!({ "completed_batches": result }))
        })?;
        result.unpublished_ids.extend(batch.unpublished_ids);
        result
            .already_inactive_ids
            .extend(batch.already_inactive_ids);
        result
            .pending_projection_ids
            .extend(batch.pending_projection_ids);
    }
    encode(result)
}

async fn publish<C>(
    context: &Context<'_>,
    client: &WorkspaceClient<C>,
    pages: &HostedPagesClient<'_, C>,
    organization_id: Uuid,
    workspace_id: Uuid,
    args: PublishArgs,
) -> Result {
    let limits = pages.list_pages(None, Some(1)).await?.limits;
    let prior = match args.page_id {
        Some(id) => Some(pages.get_page(id).await?),
        None => None,
    };
    let (visibility, ttl_preset) = publish_policy(&args.settings, &limits, prior.as_ref())?;
    let password = page_password(args.settings.password_stdin)?;
    let request_key = Uuid::new_v4().to_string();
    let (source_space_path, source_space_paths, kind) =
        if let Some(uri) = args.source.strip_prefix("space://") {
            let (namespace, path) = uri.split_once('/').ok_or_else(invalid_source)?;
            if namespace.parse::<Uuid>().ok() != Some(workspace_id) || path.is_empty() {
                return Err(invalid_source());
            }
            let kind = if is_markdown(Path::new(path)) {
                PageKind::Markdown
            } else {
                PageKind::Website
            };
            (format!("space://{workspace_id}/{path}"), None, kind)
        } else {
            let root = format!("space://{workspace_id}/pages/{request_key}");
            let source = LocalSource::read(Path::new(&args.source), &root, &limits)?;
            source.upload(client, &root).await?
        };
    let request = PagePublishRequest {
        organization_id,
        workspace_id,
        request_key,
        source_space_path,
        source_space_paths,
        kind,
        page_id: args.page_id,
        slug: args.slug,
        visibility,
        password,
        rotate_password: args.settings.rotate_password.unwrap_or(false),
        ttl_preset,
        spa_fallback: args
            .settings
            .spa_fallback
            .unwrap_or_else(|| prior.is_some_and(|page| page.spa_fallback)),
    };
    let response = pages.publish_page(&request).await;
    publish_outcome(
        context,
        &request.request_key,
        Some(&request.source_space_path),
        response,
    )
}

fn page_password(stdin: bool) -> Result<Option<String>> {
    if !stdin {
        return Ok(None);
    }
    let text = read_secret_stdin()?;
    let password = text.trim_end_matches(['\r', '\n']);
    if text.len() > 8192 || password.trim().is_empty() || password.chars().any(char::is_control) {
        return Err(Failure::input(
            "invalid_secret_input",
            "Expected one nonempty passphrase on stdin.",
        ));
    }
    Ok(Some(password.to_owned()))
}

fn publish_outcome(
    context: &Context<'_>,
    key: &str,
    source: Option<&str>,
    result: std::result::Result<PagePublishResponse, ClientError>,
) -> Result {
    let (mut failure, resume) = match result {
        Ok(response) if response.status == PagePublishStatus::Processing => (
            Failure::new(
                3,
                "page_processing",
                "The deployment accepted the publication and is still processing it.",
            )
            .with_data(encode(response)?),
            true,
        ),
        // Generated access is written only to command stdout, never local state or diagnostics.
        Ok(response) => return encode(response),
        Err(error) => {
            let resume = matches!(
                error,
                ClientError::UnknownCommit | ClientError::Transport | ClientError::Protocol
            ) || matches!(error, ClientError::HttpStatus(status) if status.is_server_error());
            (Failure::from(error), resume)
        }
    };
    let mut data = failure
        .data
        .take()
        .map_or_else(|| json!({}), |value| *value);
    data["request_key"] = json!(key);
    if let Some(source) = source {
        data["source_space_path"] = json!(source);
    }
    if resume {
        use std::fmt::Write as _;
        let command = resume_command(context, key);
        let _ = write!(
            failure.message,
            "\nRequest key: {key}\nResume with: {command}"
        );
        data["resume_command"] = json!(command);
    }
    Err(failure.with_data(data))
}

fn resume_command(context: &Context<'_>, key: &str) -> String {
    use std::fmt::Write as _;
    let mut command = format!(
        "owlspace --profile {} --workspace {}",
        context.scope.profile.as_deref().expect("selected profile"),
        context.scope.workspace_id.expect("selected Workspace")
    );
    if let Some(agent) = context.scope.agent_id {
        let _ = write!(command, " --agent {agent}");
        if let Some(name) = context.options.agent_secret_env.as_deref().filter(|name| {
            name.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        }) {
            let _ = write!(command, " --agent-secret-env {name}");
        } else if context.options.agent_secret_stdin || context.options.agent_secret_env.is_some() {
            command.push_str(" --agent-secret-stdin");
        }
    } else if let Some(pat) = context.scope.pat_id {
        let _ = write!(command, " --pat {pat}");
    }
    let _ = write!(command, " page resume {key}");
    command
}

fn publish_policy(
    settings: &Settings,
    limits: &PageLimits,
    prior: Option<&PageSummary>,
) -> std::result::Result<(PageVisibility, PageTtlPreset), Failure> {
    let visibility = settings.visibility.map_or_else(
        || prior.map_or(PageVisibility::Public, |page| page.visibility),
        Into::into,
    );
    let allowed = match visibility {
        PageVisibility::Public => limits.can_publish.public,
        PageVisibility::Private => limits.can_publish.private,
    };
    if !allowed && prior.is_none_or(|page| page.visibility != visibility) {
        return Err(Failure::new(
            1,
            "page_publish_unavailable",
            "This Workspace cannot publish with the selected visibility.",
        ));
    }
    let requested = settings
        .ttl
        .map(Into::into)
        .or_else(|| prior.map(|page| page.ttl_preset));
    let ttl = limits
        .ttl_options
        .iter()
        .find(|option| option.allowed && requested.is_none_or(|preset| option.preset == preset))
        .ok_or_else(|| {
            Failure::input(
                "page_ttl_unavailable",
                "No allowed page lifetime matches this request.",
            )
        })?;
    Ok((visibility, ttl.preset))
}

fn invalid_source() -> Failure {
    Failure::input(
        "invalid_page_source",
        "Specify a source in the selected Workspace or a local Markdown file or directory.",
    )
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

fn source_metadata(path: &Path) -> std::result::Result<Metadata, Failure> {
    let metadata = fs::symlink_metadata(path).map_err(ClientError::from)?;
    #[cfg(windows)]
    let reparse_point = {
        use std::os::windows::fs::MetadataExt as _;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse_point = false;
    if metadata.is_symlink() || reparse_point {
        return Err(Failure::input(
            "page_source_symlink",
            "Hosted Page sources must not contain symbolic links.",
        ));
    }
    Ok(metadata)
}

fn inspect_source(path: &Path) -> std::result::Result<Metadata, Failure> {
    for parent in path.ancestors().skip(1) {
        source_metadata(parent)?;
    }
    source_metadata(path)
}

fn staged_uri(root: &str, relative: &Path) -> std::result::Result<String, Failure> {
    const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    let mut result = root.to_owned();
    for component in relative.components() {
        let component = component.as_os_str().to_str().ok_or_else(invalid_source)?;
        let normalized: String = component.nfc().collect();
        result.push('/');
        result.extend(utf8_percent_encode(&normalized, SEGMENT));
    }
    Ok(result)
}

struct LocalSource {
    directory: bool,
    files: BTreeMap<String, PathBuf>,
}

impl LocalSource {
    fn read(path: &Path, root: &str, limits: &PageLimits) -> std::result::Result<Self, Failure> {
        let path = std::path::absolute(path).map_err(ClientError::from)?;
        let metadata = inspect_source(&path)?;
        let directory = metadata.is_dir();
        if !directory && (!metadata.is_file() || !is_markdown(&path)) {
            return Err(invalid_source());
        }
        let mut pending = vec![(path.clone(), metadata)];
        let mut files = BTreeMap::new();
        while let Some((entry, metadata)) = pending.pop() {
            if metadata.is_dir() {
                for child in fs::read_dir(entry).map_err(ClientError::from)? {
                    let child = child.map_err(ClientError::from)?.path();
                    let metadata = source_metadata(&child)?;
                    pending.push((child, metadata));
                }
                continue;
            }
            if !metadata.is_file() {
                return Err(invalid_source());
            }
            if files.len() >= limits.max_page_files.min(1000) as usize {
                return Err(Failure::input(
                    "page_source_file_limit",
                    "The local source exceeds the page file limit.",
                ));
            }
            if metadata.len() > limits.max_file_size_bytes.try_into().unwrap_or(0) {
                return Err(Failure::input(
                    "page_source_size_limit",
                    "A local source file exceeds the page file size limit.",
                ));
            }
            let relative = if directory {
                entry.strip_prefix(&path).map_err(|_| invalid_source())?
            } else {
                Path::new(entry.file_name().ok_or_else(invalid_source)?)
            };
            let uri = staged_uri(root, relative)?;
            if files.insert(uri, entry).is_some() {
                return Err(Failure::input(
                    "page_source_duplicate",
                    "Two local files normalize to the same Space File path.",
                ));
            }
        }
        if files.is_empty() {
            return Err(Failure::input(
                "page_source_empty",
                "The local directory contains no files.",
            ));
        }
        Ok(Self { directory, files })
    }

    async fn upload<C>(
        self,
        client: &WorkspaceClient<C>,
        root: &str,
    ) -> std::result::Result<(String, Option<Vec<String>>, PageKind), Failure> {
        for (uri, path) in &self.files {
            if !inspect_source(path)?.is_file() {
                return Err(invalid_source());
            }
            client
                .upload_space_file(
                    path,
                    &SpaceFileUpload {
                        path: uri,
                        expected_revision: 0,
                        operation_id: &Uuid::new_v4().to_string(),
                        content_type: mime_guess::from_path(path)
                            .first_raw()
                            .unwrap_or("application/octet-stream"),
                    },
                )
                .await?;
        }
        if self.directory {
            Ok((
                root.to_owned(),
                Some(self.files.into_keys().collect()),
                PageKind::Website,
            ))
        } else {
            Ok((
                self.files.into_keys().next().expect("single file source"),
                None,
                PageKind::Markdown,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        Json, Router,
        extract::OriginalUri,
        routing::{get, post},
    };
    use clap::Parser as _;
    use owlspace_client::{AgentCredential, OwlSpaceClient};
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn unpublish_posts_fifty_then_one_in_original_workspace_order() {
        let org = Uuid::new_v4();
        let workspace = Uuid::new_v4();
        let ids: Vec<_> = (0..51).map(|_| Uuid::new_v4()).collect();
        let workspace_arg = workspace.to_string();
        let cli = crate::Cli::try_parse_from(
            [
                "owlspace",
                "--workspace",
                &workspace_arg,
                "page",
                "unpublish",
            ]
            .into_iter()
            .map(str::to_owned)
            .chain(ids.iter().map(Uuid::to_string)),
        )
        .unwrap();
        let crate::Command::Page(command) = cli.command else {
            panic!("expected a Page command");
        };
        let selected_workspace = cli.options.workspace.as_deref().unwrap().parse().unwrap();
        let context = Context {
            options: &cli.options,
            scope: crate::Scope {
                organization_id: Some(org),
                workspace_id: Some(selected_workspace),
                ..crate::Scope::default()
            },
            installation_id: None,
            agent_name: None,
        };
        let calls = Arc::new(Mutex::new(Vec::new()));
        let requests = calls.clone();
        let router = Router::new()
            .route("/api/machine/capabilities", get(|| async {
                Json(json!({
                    "tenancy_mode":"single_organization", "auth_local_password":true,
                    "auth_owlauth":false,
                    "api_capabilities":[{"id":"hosted_pages","base_path":"/api/test/pages"}],
                }))
            }))
            .route("/api/test/pages/unpublish", post(move |OriginalUri(uri): OriginalUri, Json(body): Json<serde_json::Value>| async move {
                let response = Json(json!({
                    "unpublished_ids":body["page_ids"], "already_inactive_ids":[], "pending_projection_ids":[],
                }));
                requests.lock().unwrap().push((uri, body));
                response
            }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = OwlSpaceClient::new(&origin).unwrap().workspace_agent(
            org,
            selected_workspace,
            AgentCredential::new("owls_agent_fixture").unwrap(),
        );
        let result = execute(&context, &client, org, selected_workspace, command)
            .await
            .unwrap_or_else(|error| panic!("{}", error.message));
        assert_eq!(result["unpublished_ids"], json!(ids));
        server.abort();

        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        for ((uri, body), batch) in calls.iter().zip([&ids[..50], &ids[50..]]) {
            assert_eq!(uri.path(), "/api/test/pages/unpublish");
            assert_eq!(
                *body,
                json!({"organization_id":org, "workspace_id":workspace, "page_ids":batch})
            );
        }
    }
}
