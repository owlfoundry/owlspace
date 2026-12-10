use utoipa::{
    PartialSchema, ToSchema,
    openapi::{
        Ref, RefOr,
        schema::{AnyOfBuilder, Schema},
    },
};

use crate::{auth::AuthFailure, files::SpaceFileConflict, kanban as dto};

struct KanbanAttachmentConflict;

impl PartialSchema for KanbanAttachmentConflict {
    fn schema() -> RefOr<Schema> {
        // Both conflicts can match the generic KanbanConflict shape via its string code.
        AnyOfBuilder::new()
            .item(Ref::from_schema_name(dto::KanbanConflict::name()))
            .item(Ref::from_schema_name(SpaceFileConflict::name()))
            .into()
    }
}

impl ToSchema for KanbanAttachmentConflict {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((
            dto::KanbanConflict::name().into(),
            dto::KanbanConflict::schema(),
        ));
        schemas.push((
            SpaceFileConflict::name().into(),
            SpaceFileConflict::schema(),
        ));
        dto::KanbanConflict::schemas(schemas);
        SpaceFileConflict::schemas(schemas);
    }
}

#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
#[allow(dead_code)]
struct Payload(Vec<u8>);

macro_rules! endpoint {
    ($name:ident, $method:ident $path:literal, $proof:tt, ($($param:tt),*), $responses:tt $(, $key:ident $value:tt)*) => {
        #[utoipa::path(
            $method, path = $path, operation_id = stringify!($name), tag = "Kanban",
            security $proof, params(("org" = Uuid, Path), ("workspace" = Uuid, Path) $(, $param)*),
            responses $responses, $($key $value,)*
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! workspace_paths {
    ([$($read:tt)*], [$($write:tt)*], [$($extra:ident),+] $(, [$($cursor:tt)*])?) => {
        use utoipa::OpenApi;
        use super::{AuthFailure, KanbanAttachmentConflict, Payload, SpaceFileConflict, dto};
        use crate::files::{SpaceFileDownload, SpaceFileUploadIntent, SpaceFileVersion};

        macro_rules! read {
            ($name:ident, $path:literal, $params:tt, $body:ty) => {
                endpoint!($name, get $path, ($($read)*), $params,
                    ((status = 200, body = $body $(, headers($($cursor)*))?), (status = "default", body = AuthFailure)));
            };
        }
        macro_rules! write {
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, request_body $request:tt) => {
                write!(@body $name, $method $path, $params, $status, $body, request_body $request, dto::KanbanConflict);
            };
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, request_body $request:tt, conflict $conflict:ty) => {
                write!(@body $name, $method $path, $params, $status, $body, request_body $request, $conflict);
            };
            (@body $name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, request_body $request:tt, $conflict:ty) => {
                endpoint!($name, $method $path, ($($write)*), $params,
                    ((status = $status, body = $body),
                        (status = 409, description = "Write conflict", body = $conflict),
                        (status = "default", body = AuthFailure)), request_body $request);
            };
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty) => {
                endpoint!($name, $method $path, ($($write)*), $params,
                    ((status = $status, body = $body),
                        (status = 409, description = "Revision or workflow fence conflict", body = dto::KanbanConflict),
                        (status = "default", body = AuthFailure)));
            };
        }

        read!(list_boards, "/boards", (), [dto::Board]);
        write!(create_board, post "/boards", (), 201, dto::ResourceRevision, request_body (content = dto::BoardFields));
        read!(get_board, "/boards/{board}", (("board" = Uuid, Path)), dto::Board);
        write!(update_board, patch "/boards/{board}", (("board" = Uuid, Path)), 200, dto::ResourceRevision, request_body (content = dto::UpdateBoard));
        read!(list_columns, "/boards/{board}/columns", (("board" = Uuid, Path)), [dto::Column]);
        write!(create_column, post "/boards/{board}/columns", (("board" = Uuid, Path)), 201, dto::ColumnMutation, request_body (content = dto::CreateColumn));
        write!(update_column, patch "/boards/{board}/columns/{column}", (("board" = Uuid, Path), ("column" = Uuid, Path)), 200, dto::ColumnMutation, request_body (content = dto::UpdateColumn));
        write!(retire_column, delete "/boards/{board}/columns/{column}", (("board" = Uuid, Path), ("column" = Uuid, Path)), 200, dto::ColumnMutation, request_body (content = dto::RetireColumn));
        read!(list_cards, "/boards/{board}/cards", (("board" = Uuid, Path)), [dto::Card]);
        write!(create_card, post "/boards/{board}/cards", (("board" = Uuid, Path)), 201, dto::CardMutation, request_body (content = dto::CreateCard));
        read!(get_card, "/cards/{card}", (("card" = String, Path, description = "Hyphenated Card UUID or positive decimal Card number")), dto::CardSnapshot);
        write!(update_card, patch "/cards/{card}", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::UpdateCard));
        write!(move_card, post "/cards/{card}/moves", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::MoveCard));
        write!(claim_card, post "/cards/{card}/claims", (("card" = String, Path)), 200, dto::CardClaim, request_body (content = dto::ClaimCard));
        write!(replace_card_assignees, put "/cards/{card}/assignees", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::ReplaceAssignees));
        write!(add_card_dependency, put "/cards/{card}/dependencies/{prerequisite}", (("card" = String, Path), ("prerequisite" = String, Path, description = "Hyphenated Card UUID or positive decimal Card number")), 200, dto::CardMutation, request_body (content = dto::ExpectedRevision));
        write!(remove_card_dependency, delete "/cards/{card}/dependencies/{prerequisite}", (("card" = String, Path), ("prerequisite" = String, Path), ("expected_revision" = i64, Query)), 200, dto::CardMutation);
        read!(list_card_artifacts, "/cards/{card}/artifacts", (("card" = String, Path)), [dto::Artifact]);
        write!(create_card_artifact, post "/cards/{card}/artifacts", (("card" = String, Path)), 201, dto::ArtifactMutation, request_body (content = dto::CreateArtifact));
        write!(remove_card_artifact, delete "/cards/{card}/artifacts/{artifact}", (("card" = String, Path), ("artifact" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::ArtifactMutation);
        read!(list_card_comments, "/cards/{card}/comments", (("card" = String, Path)), [dto::Comment]);
        write!(create_card_comment, post "/cards/{card}/comments", (("card" = String, Path), ("Idempotency-Key" = String, Header)), 201, dto::ResourceRevision, request_body (content = dto::WriteComment), conflict KanbanAttachmentConflict);
        write!(edit_card_comment, patch "/cards/{card}/comments/{comment}", (("card" = String, Path), ("comment" = Uuid, Path), ("Idempotency-Key" = String, Header)), 200, dto::ResourceRevision, request_body (content = dto::WriteComment), conflict KanbanAttachmentConflict);
        endpoint!(delete_card_comment, delete "/cards/{card}/comments/{comment}", ($($write)*), (("card" = String, Path), ("comment" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 204, description = "Comment deleted"), (status = 409, body = dto::KanbanConflict), (status = "default", body = AuthFailure)));
        read!(list_card_activity, "/cards/{card}/activity", (("card" = String, Path)), [dto::CardActivity]);
        write!(open_blocking_gate, post "/cards/{card}/blocking-gates", (("card" = String, Path)), 201, dto::OpenedBlockingGate, request_body (content = dto::OpenBlockingGate));
        write!(resolve_blocking_gate, post "/cards/{card}/blocking-gates/{gate}/resolve", (("card" = String, Path), ("gate" = Uuid, Path)), 200, dto::CardMutation, request_body (content = dto::ResolveBlockingGate));
        write!(create_comment_upload, post "/cards/{card}/comments/upload-intents", (("card" = String, Path), ("Idempotency-Key" = String, Header)), 201, SpaceFileUploadIntent, request_body (content = dto::CreateCommentUpload), conflict KanbanAttachmentConflict);
        endpoint!(put_local_comment_upload, put "/cards/{card}/comments/upload-intents/{intent}/content", ($($write)*), (("card" = String, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Verified bytes staged on local storage"), (status = 404, description = "Intent not found or local storage disabled", body = AuthFailure), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)),
            request_body (content = inline(Payload), content_type = "application/octet-stream"));
        endpoint!(cancel_comment_upload, delete "/cards/{card}/comments/upload-intents/{intent}", ($($write)*), (("card" = String, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Upload cancelled"), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        read!(list_comment_attachments, "/cards/{card}/comments/{comment}/attachments", (("card" = String, Path), ("comment" = Uuid, Path)), [dto::Attachment]);
        read!(get_attachment, "/attachments/{id}", (("id" = Uuid, Path)), dto::Attachment);
        endpoint!(remove_attachment, delete "/attachments/{id}", ($($write)*), (("id" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 204, description = "Attachment removed"), (status = 409, body = KanbanAttachmentConflict), (status = "default", body = AuthFailure)));
        endpoint!(download_attachment, post "/attachments/{id}/download", ($($write)*), (("id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 409, body = SpaceFileConflict), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)));
        endpoint!(preview_attachment, post "/attachments/{id}/preview", ($($write)*), (("id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 400, description = "Media type or backend does not support safe preview", body = AuthFailure),
                (status = 409, body = SpaceFileConflict), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)));
        write!(promote_attachment, post "/attachments/{id}/promote", (("id" = Uuid, Path)), 200, SpaceFileVersion, request_body (content = dto::PromoteAttachment), conflict KanbanAttachmentConflict);

        #[derive(OpenApi)]
        #[openapi(paths(list_boards, create_board, get_board, update_board, list_columns, create_column,
            update_column, retire_column, list_cards, create_card, get_card, update_card, move_card,
            claim_card, replace_card_assignees, add_card_dependency, remove_card_dependency,
            list_card_artifacts, create_card_artifact, remove_card_artifact, list_card_comments,
            create_card_comment, edit_card_comment, delete_card_comment, list_card_activity,
            open_blocking_gate, resolve_blocking_gate, create_comment_upload, put_local_comment_upload,
            cancel_comment_upload, list_comment_attachments, get_attachment, remove_attachment,
            download_attachment, preview_attachment, promote_attachment, $($extra),+))]
        pub(crate) struct WorkspaceKanban;
    };
}

pub(crate) mod browser {
    workspace_paths!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [get_card_follow, set_card_follow],
        [(
            "x-owlspace-replay-cursor" = String,
            description = "Unfiltered, same-snapshot Browser replay cursor"
        )]
    );

    read!(
        get_card_follow,
        "/cards/{card}/follow",
        (("card" = String, Path)),
        dto::CardFollow
    );
    endpoint!(set_card_follow, put "/cards/{card}/follow", (("browser_session" = [], "csrf" = [], "origin" = [])),
        (("card" = String, Path)), ((status = 200, body = dto::CardFollow), (status = "default", body = AuthFailure)), request_body (content = dto::CardFollow));
}

pub(crate) mod machine {
    workspace_paths!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [agent_notify]
    );

    endpoint!(agent_notify, post "/notify", (("agent_bearer" = [])), (("Idempotency-Key" = String, Header)),
        ((status = 200, body = dto::NotifyResponse), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)), request_body (content = dto::NotifyRequest));
}
