use std::path::PathBuf;

use clap::Subcommand;
use uuid::Uuid;

use crate::{
    Result, encode, request_file,
    scope::{Authority, Context, with_workspace},
};

#[derive(Subcommand)]
pub(super) enum Board {
    List,
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        #[arg(long)]
        request: PathBuf,
    },
}

pub(super) async fn board(context: &mut Context<'_>, command: Board) -> Result {
    let write = !matches!(command, Board::List);
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        match command {
            Board::List => encode(client.list_boards().await?),
            Board::Create { request } => encode(client.create_board(&request_file(&request)?).await?),
            Board::Update { request } => encode(client.update_board(context.board(client, true).await?, &request_file(&request)?).await?),
        }
    })
}

#[derive(Subcommand)]
pub(super) enum Column {
    List,
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        id: Uuid,
        #[arg(long)]
        request: PathBuf,
    },
    Retire {
        id: Uuid,
        #[arg(long)]
        request: PathBuf,
    },
}

pub(super) async fn column(context: &mut Context<'_>, command: Column) -> Result {
    let write = !matches!(command, Column::List);
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        let board = context.board(client, write).await?;
        match command {
            Column::List => encode(client.list_columns(board).await?),
            Column::Create { request } => encode(client.create_column(board, &request_file(&request)?).await?),
            Column::Update { id, request } => encode(client.update_column(board, id, &request_file(&request)?).await?),
            Column::Retire { id, request } => encode(client.retire_column(board, id, &request_file(&request)?).await?),
        }
    })
}

#[derive(Subcommand)]
pub(super) enum Label {
    List,
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        id: Uuid,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        request: PathBuf,
    },
    Archive {
        id: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
}

pub(super) async fn label(context: &mut Context<'_>, command: Label) -> Result {
    let write = !matches!(command, Label::List);
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        match command {
            Label::List => encode(client.list_labels().await?),
            Label::Create { request } => encode(client.create_label(&request_file(&request)?).await?),
            Label::Update { id, expected_revision, request } => encode(client.update_label(id, expected_revision, &request_file(&request)?).await?),
            Label::Archive { id, expected_revision } => encode(client.archive_label(id, expected_revision).await?),
        }
    })
}

#[derive(Subcommand)]
pub(super) enum Milestone {
    List,
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        id: Uuid,
        #[arg(long)]
        expected_revision: i64,
        #[arg(long)]
        request: PathBuf,
    },
    Archive {
        id: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
}

pub(super) async fn milestone(context: &mut Context<'_>, command: Milestone) -> Result {
    let write = !matches!(command, Milestone::List);
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        match command {
            Milestone::List => encode(client.list_milestones().await?),
            Milestone::Create { request } => encode(client.create_milestone(&request_file(&request)?).await?),
            Milestone::Update { id, expected_revision, request } => encode(client.update_milestone(id, expected_revision, &request_file(&request)?).await?),
            Milestone::Archive { id, expected_revision } => encode(client.archive_milestone(id, expected_revision).await?),
        }
    })
}

#[derive(Subcommand)]
pub(super) enum View {
    List,
    Show {
        id: Uuid,
    },
    Create {
        #[arg(long)]
        request: PathBuf,
    },
    Update {
        id: Uuid,
        #[arg(long)]
        request: PathBuf,
    },
    Delete {
        id: Uuid,
        #[arg(long)]
        expected_revision: i64,
    },
}

pub(super) async fn view(context: &mut Context<'_>, command: View) -> Result {
    let write = !matches!(command, View::List | View::Show { .. });
    let workspace = context.workspace(write, Authority::Workspace).await?;
    with_workspace!(&workspace, client => {
        match command {
            View::List => encode(client.list_saved_views().await?),
            View::Show { id } => encode(client.get_saved_view(id).await?),
            View::Create { request } => encode(client.create_saved_view(&request_file(&request)?).await?),
            View::Update { id, request } => encode(client.update_saved_view(id, &request_file(&request)?).await?),
            View::Delete { id, expected_revision } => encode(client.delete_saved_view(id, expected_revision).await?),
        }
    })
}
