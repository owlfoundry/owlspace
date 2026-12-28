use std::{
    collections::{BTreeMap, BTreeSet},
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
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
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
    /// A space:// URI, local HTML or Markdown file, or local directory.
    source: String,
    /// Override kind detection for a committed space:// source.
    #[arg(long, value_enum)]
    kind: Option<KindArg>,
    /// Check the source and effective settings without uploading or publishing.
    #[arg(long)]
    dry_run: bool,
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
enum KindArg {
    Website,
    Markdown,
}

impl From<KindArg> for PageKind {
    fn from(value: KindArg) -> Self {
        match value {
            KindArg::Website => Self::Website,
            KindArg::Markdown => Self::Markdown,
        }
    }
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
    let request_key = Uuid::new_v4().to_string();
    let root = format!("space://{workspace_id}/pages/{request_key}");
    let password;
    let (source_space_path, source_space_paths, kind) = if let Some(uri) =
        args.source.strip_prefix("space://")
    {
        let (namespace, path) = uri.split_once('/').ok_or_else(invalid_source)?;
        if namespace.parse::<Uuid>().ok() != Some(workspace_id) || path.is_empty() {
            return Err(invalid_source());
        }
        let relative = decode_path(path.trim_end_matches('/'))?;
        let kind = args.kind.map_or_else(
            || {
                if !path.ends_with('/') && is_markdown(Path::new(&relative)) {
                    PageKind::Markdown
                } else {
                    PageKind::Website
                }
            },
            Into::into,
        );
        let mut source = staged_uri(&format!("space://{workspace_id}"), Path::new(&relative))?;
        if path.ends_with('/') {
            source.push('/');
        }
        let manifest =
            if kind == PageKind::Website && !path.ends_with('/') && is_html(Path::new(&relative)) {
                Some(vec![source.clone()])
            } else {
                None
            };
        if args.dry_run {
            return encode(
                json!({"source_space_path": source, "kind": kind, "visibility": visibility, "ttl_preset": ttl_preset}),
            );
        }
        password = page_password(args.settings.password_stdin)?;
        (source, manifest, kind)
    } else {
        if args.kind.is_some() {
            return Err(Failure::input(
                "invalid_page_source",
                "--kind applies to committed space:// sources.",
            ));
        }
        let source = LocalSource::read(Path::new(&args.source), &root, &limits)?;
        let (source_path, manifest) = source.paths(&root);
        if args.dry_run {
            return encode(json!({
                "kind": source.kind, "visibility": visibility, "ttl_preset": ttl_preset,
                "file_count": source.files.len(), "total_bytes": source.total_bytes, "skipped": source.skipped,
            }));
        }
        password = page_password(args.settings.password_stdin)?;
        source.upload(client).await?;
        (source_path, manifest, source.kind)
    };
    let request = PagePublishRequest {
        organization_id,
        workspace_id,
        request_key,
        source_space_path,
        source_space_paths,
        expected_manifest_digest: None,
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
        || prior.map_or(PageVisibility::Private, |page| page.visibility),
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
            if settings.visibility.is_none()
                && prior.is_none()
                && visibility == PageVisibility::Private
            {
                "This Workspace cannot publish privately. To publish publicly, pass --visibility public explicitly."
            } else {
                "This Workspace cannot publish with the selected visibility."
            },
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
        "Specify a source in the selected Workspace or a local HTML or Markdown file, or directory.",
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

fn is_html(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

fn sensitive(part: &str) -> bool {
    let name = part.to_ascii_lowercase();
    name.starts_with(".env")
        || matches!(
            name.as_str(),
            ".git"
                | ".aws"
                | ".ssh"
                | ".gnupg"
                | ".kube"
                | ".docker"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
                | "kubeconfig"
                | "id_rsa"
                | "id_dsa"
                | "id_ecdsa"
                | "id_ed25519"
                | "credentials"
                | "credentials.json"
                | "credentials.yml"
                | "credentials.yaml"
                | "secrets.json"
                | "secrets.yml"
                | "secrets.yaml"
        )
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext,
                "pem"
                    | "key"
                    | "pkcs8"
                    | "p12"
                    | "pfx"
                    | "crt"
                    | "cer"
                    | "der"
                    | "jks"
                    | "keystore"
                    | "kdbx"
            )
        })
}

fn ignored(part: &str) -> bool {
    let name = part.to_ascii_lowercase();
    name.starts_with('.')
        || matches!(name.as_str(), "node_modules" | "thumbs.db")
        || [
            ".map", "~", ".bak", ".backup", ".orig", ".swp", ".swo", ".tmp",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

fn checked_part(part: &str) -> std::result::Result<String, Failure> {
    let part: String = part.nfc().collect();
    let alias = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        alias.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || alias
        .strip_prefix("COM")
        .or_else(|| alias.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if part.is_empty()
        || part.len() > 255
        || part.ends_with(['.', ' '])
        || reserved
        || part
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return Err(invalid_source());
    }
    if sensitive(&part) {
        return Err(Failure::input(
            "page_source_sensitive",
            format!("Sensitive paths cannot be published: {part}"),
        ));
    }
    Ok(part)
}

fn decode_path(path: &str) -> std::result::Result<String, Failure> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        let decoded = percent_decode_str(part)
            .decode_utf8()
            .map_err(|_| invalid_source())?;
        parts.push(checked_part(&decoded)?);
    }
    let relative = parts.join("/");
    if relative.len() > 1024 {
        return Err(invalid_source());
    }
    Ok(relative)
}

fn staged_uri(root: &str, relative: &Path) -> std::result::Result<String, Failure> {
    const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');
    let mut result = root.to_owned();
    let mut length = root.splitn(4, '/').nth(3).map_or(0, |path| path.len() + 1);
    for component in relative.components() {
        let part = checked_part(component.as_os_str().to_str().ok_or_else(invalid_source)?)?;
        length += part.len() + 1;
        if length > 1025 {
            return Err(invalid_source());
        }
        result.push('/');
        result.extend(utf8_percent_encode(&part, SEGMENT));
    }
    Ok(result)
}

const MARKDOWN_LIMIT: u64 = 8 * 1024 * 1024;

struct LocalSource {
    directory: bool,
    kind: PageKind,
    files: BTreeMap<String, PathBuf>,
    skipped: Vec<String>,
    total_bytes: u64,
}

impl LocalSource {
    fn read(path: &Path, root: &str, limits: &PageLimits) -> std::result::Result<Self, Failure> {
        let path = std::path::absolute(path).map_err(ClientError::from)?;
        let metadata = inspect_source(&path)?;
        let directory = metadata.is_dir();
        if let Some(name) = path.file_name() {
            checked_part(name.to_str().ok_or_else(invalid_source)?)?;
        }
        let kind = if directory || metadata.is_file() && is_html(&path) {
            PageKind::Website
        } else if metadata.is_file() && is_markdown(&path) {
            PageKind::Markdown
        } else {
            return Err(invalid_source());
        };
        let mut pending = vec![path.clone()];
        let mut files = BTreeMap::new();
        let mut aliases = BTreeSet::new();
        let mut skipped = Vec::new();
        let mut total_bytes = 0u64;
        while let Some(entry) = pending.pop() {
            let metadata = source_metadata(&entry)?;
            let name = entry.file_name().and_then(|name| name.to_str());
            if entry != path && name.is_some_and(sensitive) {
                return Err(Failure::input(
                    "page_source_sensitive",
                    "A directory entry has a sensitive name.",
                ));
            }
            if entry != path && name.is_some_and(ignored) {
                skipped.push(
                    entry
                        .strip_prefix(&path)
                        .map_err(|_| invalid_source())?
                        .iter()
                        .map(|part| part.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                );
                continue;
            }
            let relative = if directory {
                entry.strip_prefix(&path).map_err(|_| invalid_source())?
            } else {
                Path::new(entry.file_name().ok_or_else(invalid_source)?)
            };
            let uri = staged_uri(root, relative)?;
            let alias = decode_path(uri.splitn(4, '/').nth(3).ok_or_else(invalid_source)?)?
                .to_lowercase()
                .to_uppercase()
                .nfc()
                .collect::<String>();
            if !aliases.insert(alias) {
                return Err(Failure::input(
                    "page_source_duplicate",
                    "Two entries conflict after path normalization or case folding.",
                ));
            }
            if metadata.is_dir() {
                for child in fs::read_dir(entry).map_err(ClientError::from)? {
                    pending.push(child.map_err(ClientError::from)?.path());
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
            let limit = u64::try_from(limits.max_file_size_bytes).unwrap_or(0);
            if metadata.len() > limit
                || kind == PageKind::Markdown && metadata.len() > MARKDOWN_LIMIT
            {
                return Err(Failure::input(
                    "page_source_size_limit",
                    "A local source file exceeds the page file size limit.",
                ));
            }
            total_bytes = total_bytes.saturating_add(metadata.len());
            files.insert(uri, entry);
        }
        if directory && !files.contains_key(&format!("{root}/index.html")) {
            return Err(Failure::input(
                "page_source_entrypoint",
                "The directory must contain index.html at its root.",
            ));
        }
        skipped.sort_unstable();
        Ok(Self {
            directory,
            kind,
            files,
            skipped,
            total_bytes,
        })
    }

    fn paths(&self, root: &str) -> (String, Option<Vec<String>>) {
        let source = if self.directory {
            root.to_owned()
        } else {
            self.files
                .keys()
                .next()
                .expect("single file source")
                .clone()
        };
        let manifest =
            (self.kind == PageKind::Website).then(|| self.files.keys().cloned().collect());
        (source, manifest)
    }

    async fn upload<C>(&self, client: &WorkspaceClient<C>) -> std::result::Result<(), Failure> {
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
        Ok(())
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

    fn page_limits(private: bool) -> PageLimits {
        serde_json::from_value(json!({
            "ttl_options": [{"preset":"7d", "seconds":604_800, "allowed":true, "badge":null}],
            "counts": {"public":{"current":0,"limit":1},"private":{"current":0,"limit":1},"publishes_last_hour":{"current":0,"limit":2}},
            "max_page_files": 3, "max_file_size_bytes": 16 * 1024 * 1024,
            "can_publish": {"public":true,"private":private}, "manage_url":null,
        })).unwrap()
    }

    #[test]
    fn directory_and_single_html_preflight_build_exact_manifests() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().canonicalize().unwrap();
        fs::write(path.join("main.htm"), "<p>hello</p>").unwrap();
        fs::write(path.join("style.css.map"), "ignored").unwrap();
        let limits = page_limits(true);
        let root = "space://workspace/pages/request";
        let single = LocalSource::read(&path.join("main.htm"), root, &limits)
            .unwrap_or_else(|err| panic!("{}", err.message));
        assert_eq!(single.kind, PageKind::Website);
        let (source, paths) = single.paths(root);
        assert_eq!(source, format!("{root}/main.htm"));
        assert_eq!(paths.unwrap(), [source]);
        assert!(LocalSource::read(&path, root, &limits).is_err());
        fs::write(path.join("index.html"), "<title>Index</title>").unwrap();
        let site =
            LocalSource::read(&path, root, &limits).unwrap_or_else(|err| panic!("{}", err.message));
        assert_eq!(site.skipped, ["style.css.map"]);
        assert_eq!(site.files.len(), 2);
        fs::create_dir_all(path.join("app/node_modules/dependency")).unwrap();
        fs::write(
            path.join("app/node_modules/dependency/private.pem"),
            "ignored",
        )
        .unwrap();
        let site =
            LocalSource::read(&path, root, &limits).unwrap_or_else(|err| panic!("{}", err.message));
        assert_eq!(site.skipped, ["app/node_modules", "style.css.map"]);
        assert_eq!(site.files.len(), 2);
        fs::write(path.join(".env.local"), "private fixture").unwrap();
        assert!(
            matches!(LocalSource::read(&path, root, &limits), Err(error) if error.reason == "page_source_sensitive")
        );
    }

    #[test]
    fn new_publication_requires_explicit_public_visibility() {
        let mut settings = Settings {
            visibility: None,
            password_stdin: false,
            rotate_password: None,
            ttl: None,
            spa_fallback: None,
        };
        assert_eq!(
            publish_policy(&settings, &page_limits(true), None)
                .map(|result| result.0)
                .ok(),
            Some(PageVisibility::Private)
        );
        assert!(
            matches!(publish_policy(&settings, &page_limits(false), None), Err(error) if error.message.contains("--visibility public"))
        );
        settings.visibility = Some(VisibilityArg::Public);
        assert_eq!(
            publish_policy(&settings, &page_limits(false), None)
                .map(|result| result.0)
                .ok(),
            Some(PageVisibility::Public)
        );
    }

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
