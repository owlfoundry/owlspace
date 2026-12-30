use owlspace_types::{discussion::DetailQuery, files::SpaceFileVersion, kanban as dto};
use reqwest::StatusCode;
use serde::{Serialize, Serializer};
use uuid::Uuid;

use crate::{ClientError, DownloadCapability, UploadIntent, WorkspaceClient, transport::endpoint};

pub(crate) fn card_segment(value: &str) -> Result<&str, ClientError> {
    if (value.len() == 36 && Uuid::parse_str(value).is_ok())
        || (!value.is_empty()
            && value.bytes().all(|byte| byte.is_ascii_digit())
            && value.parse::<i64>().is_ok_and(|number| number > 0))
    {
        Ok(value)
    } else {
        Err(ClientError::Validation(StatusCode::BAD_REQUEST))
    }
}

/// Card filtering. List-valued parameters use the API's comma-delimited wire format.
#[derive(Clone, Debug, Default, Serialize)]
pub struct CardListQuery {
    pub view_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "csv")]
    pub categories: Vec<dto::ColumnCategory>,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "csv")]
    pub priorities: Vec<dto::Priority>,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "csv")]
    pub label_ids: Vec<Uuid>,
    pub milestone_mode: Option<dto::MilestoneMode>,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "csv")]
    pub milestone_ids: Vec<Uuid>,
    pub assignee_mode: Option<dto::AssigneeMode>,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "csv")]
    pub assignee_ids: Vec<Uuid>,
    pub has_open_gate: Option<bool>,
    pub dependency_state: Option<dto::DependencyState>,
    pub include_archived: Option<bool>,
    pub completed_within_days: Option<i32>,
    pub layout: Option<dto::ViewLayout>,
    pub group_by: Option<dto::ViewGroup>,
    pub sort_by: Option<dto::ViewSort>,
    pub sub_cards_mode: Option<dto::SubCardsMode>,
}

fn csv<T: Serialize, S: Serializer>(values: &[T], serializer: S) -> Result<S::Ok, S::Error> {
    let parts = values
        .iter()
        .map(|value| match serde_json::to_value(value) {
            Ok(serde_json::Value::String(value)) => Ok(value),
            _ => Err(serde::ser::Error::custom("expected a string filter")),
        })
        .collect::<Result<Vec<_>, S::Error>>()?;
    serializer.serialize_str(&parts.join(","))
}

#[derive(Serialize)]
struct IncludeArchived {
    include_archived: Option<bool>,
}

#[derive(Serialize)]
struct BoardFilter {
    board_id: Option<Uuid>,
}

impl<C> WorkspaceClient<C> {
    endpoint!(
        list_cards(board: Uuid, filters: &CardListQuery) -> Vec<dto::Card>,
        Kanban,
        json,
        GET,
        format!("/boards/{board}/cards"),
        query(filters)
    );
    endpoint!(
        list_workspace_cards(filters: &CardListQuery) -> Vec<dto::Card>,
        Kanban,
        json,
        GET,
        "/cards",
        query(filters)
    );
    endpoint!(list_milestones() -> Vec<dto::Milestone>, Kanban, json, GET, "/milestones");
    endpoint!(
        get_milestone(id: Uuid) -> dto::Milestone,
        Kanban,
        json,
        GET,
        format!("/milestones/{id}")
    );
    endpoint!(
        create_milestone(request: &dto::MilestoneFields) -> dto::DefinitionMutation<dto::Milestone>,
        Kanban,
        json,
        POST,
        "/milestones",
        json(request)
    );
    endpoint!(
        update_milestone(
            id: Uuid,
            expected_revision: i64,
            request: &dto::MilestoneFields,
        ) -> dto::DefinitionMutation<dto::Milestone>,
        Kanban,
        json,
        PATCH,
        format!("/milestones/{id}"),
        query(&[("expected_revision", expected_revision)]),
        json(request)
    );
    endpoint!(
        archive_milestone(
            id: Uuid,
            expected_revision: i64,
        ) -> dto::DefinitionMutation<dto::Milestone>,
        Kanban,
        json,
        DELETE,
        format!("/milestones/{id}"),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(list_labels() -> Vec<dto::Label>, Kanban, json, GET, "/labels");
    endpoint!(
        get_label(id: Uuid) -> dto::Label,
        Kanban,
        json,
        GET,
        format!("/labels/{id}")
    );
    endpoint!(
        create_label(request: &dto::LabelFields) -> dto::DefinitionMutation<dto::Label>,
        Kanban,
        json,
        POST,
        "/labels",
        json(request)
    );
    endpoint!(
        update_label(
            id: Uuid,
            expected_revision: i64,
            request: &dto::LabelFields,
        ) -> dto::DefinitionMutation<dto::Label>,
        Kanban,
        json,
        PATCH,
        format!("/labels/{id}"),
        query(&[("expected_revision", expected_revision)]),
        json(request)
    );
    endpoint!(
        archive_label(id: Uuid, expected_revision: i64) -> dto::DefinitionMutation<dto::Label>,
        Kanban,
        json,
        DELETE,
        format!("/labels/{id}"),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(list_saved_views() -> Vec<dto::SavedView>, Kanban, json, GET, "/saved-views");
    endpoint!(
        get_saved_view(id: Uuid) -> dto::SavedView,
        Kanban,
        json,
        GET,
        format!("/saved-views/{id}")
    );
    endpoint!(
        create_saved_view(
            request: &dto::CreateSavedView,
        ) -> dto::DefinitionMutation<dto::SavedView>,
        Kanban,
        json,
        POST,
        "/saved-views",
        json(request)
    );
    endpoint!(
        update_saved_view(
            id: Uuid,
            request: &dto::UpdateSavedView,
        ) -> dto::DefinitionMutation<dto::SavedView>,
        Kanban,
        json,
        PATCH,
        format!("/saved-views/{id}"),
        json(request)
    );
    endpoint!(
        delete_saved_view(
            id: Uuid,
            expected_revision: i64,
        ) -> dto::DefinitionMutation<dto::SavedView>,
        Kanban,
        json,
        DELETE,
        format!("/saved-views/{id}"),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        get_saved_view_default(board_id: Option<Uuid>) -> dto::SavedViewDefault,
        Kanban,
        json,
        GET,
        "/saved-view-defaults",
        query(&BoardFilter { board_id })
    );
    endpoint!(get_auto_archive_policy() -> dto::AutoArchivePolicy, Kanban, json, GET, "/auto-archive-policy");
    endpoint!(list_boards() -> Vec<dto::Board>, Kanban, json, GET, "/boards");
    endpoint!(
        create_board(request: &dto::BoardFields) -> dto::ResourceRevision,
        Kanban,
        json,
        POST,
        "/boards",
        json(request)
    );
    endpoint!(
        get_board(board: Uuid) -> dto::Board,
        Kanban,
        json,
        GET,
        format!("/boards/{board}")
    );
    endpoint!(
        update_board(board: Uuid, request: &dto::UpdateBoard) -> dto::BoardMutation,
        Kanban,
        json,
        PATCH,
        format!("/boards/{board}"),
        json(request)
    );
    endpoint!(
        list_columns(board: Uuid) -> Vec<dto::Column>,
        Kanban,
        json,
        GET,
        format!("/boards/{board}/columns")
    );
    endpoint!(
        create_column(board: Uuid, request: &dto::CreateColumn) -> dto::ColumnMutation,
        Kanban,
        json,
        POST,
        format!("/boards/{board}/columns"),
        json(request)
    );
    endpoint!(
        update_column(
            board: Uuid,
            column: Uuid,
            request: &dto::UpdateColumn,
        ) -> dto::ColumnMutation,
        Kanban,
        json,
        PATCH,
        format!("/boards/{board}/columns/{column}"),
        json(request)
    );
    endpoint!(
        retire_column(
            board: Uuid,
            column: Uuid,
            request: &dto::RetireColumn,
        ) -> dto::ColumnMutation,
        Kanban,
        json,
        DELETE,
        format!("/boards/{board}/columns/{column}"),
        json(request)
    );
    endpoint!(
        create_card(board: Uuid, request: &dto::CreateCard) -> dto::CardMutation,
        Kanban,
        json,
        POST,
        format!("/boards/{board}/cards"),
        json(request)
    );
    endpoint!(
        get_card(card: &str, include_archived: Option<bool>) -> dto::CardSnapshot,
        Kanban,
        json,
        GET,
        format!("/cards/{}", card_segment(card)?),
        query(&IncludeArchived { include_archived })
    );
    endpoint!(
        update_card(card: &str, request: &dto::UpdateCard) -> dto::CardMutation,
        Kanban,
        json,
        PATCH,
        format!("/cards/{}", card_segment(card)?),
        json(request)
    );
    endpoint!(
        move_card(card: &str, request: &dto::MoveCard) -> dto::CardMutation,
        Kanban,
        json,
        POST,
        format!("/cards/{}/moves", card_segment(card)?),
        json(request)
    );
    endpoint!(
        claim_card(card: &str, request: &dto::ClaimCard) -> dto::CardClaim,
        Kanban,
        json,
        POST,
        format!("/cards/{}/claims", card_segment(card)?),
        json(request)
    );
    endpoint!(
        replace_card_assignees(card: &str, request: &dto::ReplaceAssignees) -> dto::CardMutation,
        Kanban,
        json,
        PUT,
        format!("/cards/{}/assignees", card_segment(card)?),
        json(request)
    );
    endpoint!(
        add_card_dependency(
            card: &str,
            prerequisite: &str,
            request: &dto::ExpectedRevision,
        ) -> dto::CardMutation,
        Kanban,
        json,
        PUT,
        format!(
            "/cards/{}/dependencies/{}",
            card_segment(card)?,
            card_segment(prerequisite)?
        ),
        json(request)
    );
    endpoint!(
        remove_card_dependency(
            card: &str,
            prerequisite: &str,
            expected_revision: i64,
        ) -> dto::CardMutation,
        Kanban,
        json,
        DELETE,
        format!(
            "/cards/{}/dependencies/{}",
            card_segment(card)?,
            card_segment(prerequisite)?
        ),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        list_card_artifacts(card: &str) -> Vec<dto::Artifact>,
        Kanban,
        json,
        GET,
        format!("/cards/{}/artifacts", card_segment(card)?)
    );
    endpoint!(
        create_card_artifact(card: &str, request: &dto::CreateArtifact) -> dto::ArtifactMutation,
        Kanban,
        json,
        POST,
        format!("/cards/{}/artifacts", card_segment(card)?),
        json(request)
    );
    endpoint!(
        remove_card_artifact(
            card: &str,
            artifact: Uuid,
            expected_revision: i64,
        ) -> dto::ArtifactMutation,
        Kanban,
        json,
        DELETE,
        format!("/cards/{}/artifacts/{artifact}", card_segment(card)?),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        list_card_comments(card: &str, page: &dto::CommentListQuery) -> dto::CommentPage,
        Kanban,
        json,
        GET,
        format!("/cards/{}/comments", card_segment(card)?),
        query(page)
    );
    endpoint!(
        get_card_comment(card: &str, comment: Uuid, query: &DetailQuery) -> dto::Comment,
        Kanban,
        json,
        GET,
        format!("/cards/{}/comments/{comment}", card_segment(card)?),
        query(query)
    );
    endpoint!(
        create_card_comment(
            card: &str,
            key: &str,
            request: &dto::WriteComment,
        ) -> dto::ResourceRevision,
        Kanban,
        json,
        POST,
        format!("/cards/{}/comments", card_segment(card)?),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        edit_card_comment(
            card: &str,
            comment: Uuid,
            key: &str,
            request: &dto::WriteComment,
        ) -> dto::ResourceRevision,
        Kanban,
        json,
        PATCH,
        format!("/cards/{}/comments/{comment}", card_segment(card)?),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        list_card_activity(card: &str) -> Vec<dto::CardActivity>,
        Kanban,
        json,
        GET,
        format!("/cards/{}/activity", card_segment(card)?)
    );
    endpoint!(
        open_blocking_gate(card: &str, request: &dto::OpenBlockingGate) -> dto::OpenedBlockingGate,
        Kanban,
        json,
        POST,
        format!("/cards/{}/blocking-gates", card_segment(card)?),
        json(request)
    );
    endpoint!(
        resolve_blocking_gate(
            card: &str,
            gate: Uuid,
            request: &dto::ResolveBlockingGate,
        ) -> dto::CardMutation,
        Kanban,
        json,
        POST,
        format!(
            "/cards/{}/blocking-gates/{gate}/resolve",
            card_segment(card)?
        ),
        json(request)
    );
    endpoint!(
        create_comment_upload(
            card: &str,
            key: &str,
            request: &dto::CreateCommentUpload,
        ) -> UploadIntent,
        Kanban,
        json,
        POST,
        format!("/cards/{}/comments/upload-intents", card_segment(card)?),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        list_comment_attachments(
            card: &str,
            comment: Uuid,
        ) -> Vec<owlspace_types::discussion::Attachment>,
        Kanban,
        json,
        GET,
        format!(
            "/cards/{}/comments/{comment}/attachments",
            card_segment(card)?
        )
    );
    endpoint!(
        get_attachment(id: Uuid) -> owlspace_types::discussion::Attachment,
        Kanban,
        json,
        GET,
        format!("/attachments/{id}")
    );
    endpoint!(
        promote_attachment(
            id: Uuid,
            request: &owlspace_types::discussion::PromoteAttachment,
        ) -> SpaceFileVersion,
        Kanban,
        json,
        POST,
        format!("/attachments/{id}/promote"),
        json(request)
    );
    endpoint!(
        delete_card_comment(card: &str, comment: Uuid, expected_revision: i64) -> (),
        Kanban,
        empty,
        DELETE,
        format!("/cards/{}/comments/{comment}", card_segment(card)?),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        remove_attachment(id: Uuid, expected_revision: i64) -> (),
        Kanban,
        empty,
        DELETE,
        format!("/attachments/{id}"),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        attachment_download(id: Uuid) -> DownloadCapability,
        General,
        json,
        POST,
        format!("/attachments/{id}/download")
    );
    endpoint!(
        attachment_preview(id: Uuid) -> DownloadCapability,
        General,
        json,
        POST,
        format!("/attachments/{id}/preview")
    );
}
