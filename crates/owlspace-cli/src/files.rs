use std::path::PathBuf;

use clap::Subcommand;
use owlspace_client::{AttachmentQuery, SpaceFileList, SpaceFileUpload, WorkspaceClient};
use owlspace_types::kanban::{AttachmentOwnerKind, PromoteAttachment};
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
        /// Workspace-relative path.
        path: String,
        #[arg(long)]
        version: Option<Uuid>,
    },
    Pull {
        /// Workspace-relative path.
        path: String,
        /// Local output file.
        output: PathBuf,
        #[arg(long)]
        version: Option<Uuid>,
        /// Replace an existing file with differing contents.
        #[arg(long)]
        force: bool,
    },
    Push {
        /// Local file to stream.
        input: PathBuf,
        /// Workspace-relative path to publish.
        path: String,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        operation_id: String,
        #[arg(long, default_value = "application/octet-stream")]
        content_type: String,
    },
    #[command(subcommand)]
    Chat(Chat),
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
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        operation_id: String,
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
        Command::Ls { prefix, after } => encode(
            client
                .list_space_files(&SpaceFileList {
                    prefix: prefix.as_deref(),
                    after: after.as_deref(),
                })
                .await?,
        ),
        Command::Stat { path, version } => {
            let details = client.get_space_file_by_path(&path).await?;
            if let Some(id) = version {
                encode(
                    client
                        .get_space_file_version(details.path.path_id, id)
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
        } => {
            let details = client.get_space_file_by_path(&path).await?;
            let version = if let Some(id) = version {
                client
                    .get_space_file_version(details.path.path_id, id)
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
            client.pull_space_file(&version, &output, force).await?;
            Ok(json!({"version": version, "output": output}))
        }
        Command::Push {
            input,
            path,
            expected_revision,
            operation_id,
            content_type,
        } => {
            context.announce("Push Space File");
            let upload = SpaceFileUpload {
                path: &path,
                expected_revision,
                operation_id: &operation_id,
                content_type: &content_type,
            };
            encode(client.upload_space_file(&input, &upload).await?)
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
            expected_revision,
            operation_id,
        }) => {
            context.announce("Promote Chat File");
            encode(
                client
                    .promote_attachment(
                        attachment,
                        &PromoteAttachment {
                            path,
                            expected_revision,
                            operation_id,
                        },
                    )
                    .await?,
            )
        }
    }
}
