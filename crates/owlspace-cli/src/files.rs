use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};
use owlspace_client::{
    AttachmentQuery, SpaceFileList, SpaceFileSelection, SpaceFileUpload, WorkspaceClient,
};
use owlspace_types::{
    discussion::{AttachmentOwnerKind, PromoteAttachment},
    files::{PromoteSpaceFile, SpaceFileScope},
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    Failure, Result, encode,
    scope::{Authority, Context, with_workspace},
};

#[derive(Subcommand)]
pub(super) enum Command {
    Ls {
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long)]
        after: Option<String>,
        #[command(flatten)]
        drive: ScopeArgs,
    },
    Attachments {
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        limit: Option<u16>,
        #[arg(long, value_enum)]
        owner_kind: Option<OwnerKind>,
    },
    Stat {
        /// Namespace-relative path or space:// URI.
        path: String,
        #[arg(long)]
        version: Option<Uuid>,
        #[command(flatten)]
        drive: ScopeArgs,
    },
    Pull {
        /// Namespace-relative path or space:// URI.
        path: String,
        /// Local output file.
        output: PathBuf,
        #[arg(long)]
        version: Option<Uuid>,
        #[command(flatten)]
        drive: ScopeArgs,
        /// Replace an existing file with differing contents.
        #[arg(long)]
        force: bool,
    },
    Push {
        /// Local file to stream.
        input: PathBuf,
        /// Namespace-relative path or space:// URI to publish.
        path: String,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        operation_id: String,
        #[arg(long, default_value = "application/octet-stream")]
        content_type: String,
        #[command(flatten)]
        drive: ScopeArgs,
    },
    /// Tombstone a remote path at the expected revision.
    Rm {
        path: String,
        #[arg(long)]
        expected_revision: i64,
        #[command(flatten)]
        drive: ScopeArgs,
    },
    /// Copy a Space File version to a new revision-fenced path.
    Promote {
        source: String,
        path: String,
        #[arg(long)]
        version: Option<Uuid>,
        #[command(flatten)]
        drive: ScopeArgs,
        #[command(flatten)]
        target: TargetArgs,
    },
    #[command(subcommand)]
    Chat(Chat),
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum DriveScope {
    Workspace,
    Organization,
    Personal,
}

impl From<DriveScope> for SpaceFileScope {
    fn from(scope: DriveScope) -> Self {
        match scope {
            DriveScope::Workspace => Self::Workspace,
            DriveScope::Organization => Self::Organization,
            DriveScope::Personal => Self::Personal,
        }
    }
}

#[derive(Args)]
pub(super) struct ScopeArgs {
    /// Select a drive. Defaults to Workspace for relative paths.
    #[arg(long, value_enum)]
    scope: Option<DriveScope>,
    /// A live owner DM or Schedule claim when an Agent uses Personal Space Files.
    #[arg(long)]
    delivery_id: Option<Uuid>,
}

impl ScopeArgs {
    fn selection(self, path: &str) -> SpaceFileSelection {
        SpaceFileSelection {
            scope: scope_from_path(self.scope, path),
            delivery_id: self.delivery_id,
        }
    }
}

fn scope_from_path(scope: Option<DriveScope>, path: &str) -> SpaceFileScope {
    scope.map_or_else(
        || {
            if path.starts_with("space://org/") {
                SpaceFileScope::Organization
            } else if path.starts_with("space://personal/") {
                SpaceFileScope::Personal
            } else {
                SpaceFileScope::Workspace
            }
        },
        Into::into,
    )
}

#[derive(Args)]
pub(super) struct TargetArgs {
    /// Destination drive. Defaults to Workspace for relative paths.
    #[arg(long, value_enum)]
    target_scope: Option<DriveScope>,
    #[arg(long)]
    target_workspace_id: Option<Uuid>,
    #[arg(long)]
    expected_revision: i64,
    #[arg(long)]
    operation_id: String,
}

impl TargetArgs {
    fn workspace(&self, path: &str) -> Option<Uuid> {
        self.target_workspace_id.or_else(|| {
            path.strip_prefix("space://")?
                .split_once('/')
                .and_then(|(id, _)| Uuid::parse_str(id).ok())
        })
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub(super) enum OwnerKind {
    CardComment,
    ChannelMessage,
}

impl From<OwnerKind> for AttachmentOwnerKind {
    fn from(value: OwnerKind) -> Self {
        match value {
            OwnerKind::CardComment => Self::CardComment,
            OwnerKind::ChannelMessage => Self::ChannelMessage,
        }
    }
}

#[derive(Subcommand)]
pub(super) enum Chat {
    Download {
        attachment: Uuid,
        output: PathBuf,
        /// Verify this SHA-256 in addition to the attachment's declared size.
        #[arg(long, value_parser = digest)]
        sha256: Option<String>,
        #[arg(long)]
        force: bool,
    },
    Promote {
        attachment: Uuid,
        path: String,
        #[command(flatten)]
        target: TargetArgs,
        #[arg(long)]
        delivery_id: Option<Uuid>,
    },
}

fn digest(value: &str) -> std::result::Result<String, &'static str> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(value.into())
    } else {
        Err("provide a 64-character hexadecimal SHA-256")
    }
}

pub(super) async fn run(context: &mut Context<'_>, command: Command) -> Result {
    let write = !matches!(
        command,
        Command::Ls { .. } | Command::Stat { .. } | Command::Attachments { .. }
    );
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => execute(context, client, command).await)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the Space and Chat transfer dispatch in one match"
)]
async fn execute<C>(
    context: &Context<'_>,
    client: &WorkspaceClient<C>,
    command: Command,
) -> Result {
    match command {
        Command::Attachments {
            cursor,
            limit,
            owner_kind,
        } => encode(
            client
                .list_attachments(&AttachmentQuery {
                    cursor: cursor.as_deref(),
                    limit,
                    owner_kind: owner_kind.map(Into::into),
                })
                .await?,
        ),
        Command::Ls {
            prefix,
            after,
            drive,
        } => encode(
            client
                .list_space_files_scoped(
                    drive.selection(""),
                    &SpaceFileList {
                        prefix: prefix.as_deref(),
                        after: after.as_deref(),
                    },
                )
                .await?,
        ),
        Command::Stat {
            path,
            version,
            drive,
        } => {
            let selection = drive.selection(&path);
            let details = client
                .get_space_file_by_path_scoped(selection, &path)
                .await?;
            if let Some(id) = version {
                encode(
                    client
                        .get_space_file_version_scoped(selection, details.path.path_id, id)
                        .await?,
                )
            } else {
                encode(details)
            }
        }
        Command::Pull {
            path,
            output,
            version,
            force,
            drive,
        } => {
            let selection = drive.selection(&path);
            let details = client
                .get_space_file_by_path_scoped(selection, &path)
                .await?;
            let version = if let Some(id) = version {
                client
                    .get_space_file_version_scoped(selection, details.path.path_id, id)
                    .await?
            } else {
                details.current_version.ok_or_else(|| {
                    Failure::new(
                        1,
                        "version_missing",
                        "The Space File has no current version.",
                    )
                })?
            };
            context.announce("Pull Space File");
            client
                .pull_space_file_scoped(selection, &version, &output, force)
                .await?;
            Ok(json!({"version": version, "output": output}))
        }
        Command::Push {
            input,
            path,
            expected_revision,
            operation_id,
            content_type,
            drive,
        } => {
            context.announce("Push Space File");
            let upload = SpaceFileUpload {
                path: &path,
                expected_revision,
                operation_id: &operation_id,
                content_type: &content_type,
            };
            encode(
                client
                    .upload_space_file_scoped(drive.selection(&path), &input, &upload)
                    .await?,
            )
        }
        Command::Rm {
            path,
            expected_revision,
            drive,
        } => {
            let selection = drive.selection(&path);
            let details = client
                .get_space_file_by_path_scoped(selection, &path)
                .await?;
            context.announce("Remove Space File");
            encode(
                client
                    .delete_space_file_scoped(selection, details.path.path_id, expected_revision)
                    .await?,
            )
        }
        Command::Promote {
            source,
            path,
            version,
            drive,
            target,
        } => {
            let selection = drive.selection(&source);
            let details = client
                .get_space_file_by_path_scoped(selection, &source)
                .await?;
            let version = version.or(details.path.current_version_id).ok_or_else(|| {
                Failure::new(
                    1,
                    "version_missing",
                    "The Space File has no current version.",
                )
            })?;
            context.announce("Promote Space File");
            encode(
                client
                    .promote_space_file(
                        selection,
                        details.path.path_id,
                        version,
                        &PromoteSpaceFile {
                            target_scope: scope_from_path(target.target_scope, &path),
                            target_workspace_id: target.workspace(&path),
                            path,
                            expected_revision: target.expected_revision,
                            operation_id: target.operation_id,
                        },
                    )
                    .await?,
            )
        }
        Command::Chat(Chat::Download {
            attachment,
            output,
            sha256,
            force,
        }) => {
            let metadata = client.get_attachment(attachment).await?;
            context.announce("Download Chat File");
            let capability = client.attachment_download(attachment).await?;
            client
                .pull_download_verified(
                    &capability,
                    metadata.size_bytes,
                    sha256.as_deref(),
                    &output,
                    force,
                )
                .await?;
            Ok(
                json!({"attachment": attachment, "size_bytes": metadata.size_bytes, "verified_sha256": sha256, "output": output}),
            )
        }
        Command::Chat(Chat::Promote {
            attachment,
            path,
            target,
            delivery_id,
        }) => {
            context.announce("Promote Chat File");
            encode(
                client
                    .promote_attachment(
                        attachment,
                        &PromoteAttachment {
                            target_scope: scope_from_path(target.target_scope, &path),
                            target_workspace_id: target.workspace(&path),
                            delivery_id,
                            path,
                            expected_revision: target.expected_revision,
                            operation_id: target.operation_id,
                        },
                    )
                    .await?,
            )
        }
    }
}
