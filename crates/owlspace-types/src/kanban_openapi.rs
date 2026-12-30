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
        // Both conflicts can match the generic RevisionConflict shape via its string code.
        AnyOfBuilder::new()
            .item(Ref::from_schema_name(
                crate::discussion::RevisionConflict::name(),
            ))
            .item(Ref::from_schema_name(SpaceFileConflict::name()))
            .into()
    }
}

impl ToSchema for KanbanAttachmentConflict {
    fn schemas(schemas: &mut Vec<(String, RefOr<Schema>)>) {
        schemas.push((
            crate::discussion::RevisionConflict::name().into(),
            crate::discussion::RevisionConflict::schema(),
        ));
        schemas.push((
            SpaceFileConflict::name().into(),
            SpaceFileConflict::schema(),
        ));
        crate::discussion::RevisionConflict::schemas(schemas);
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

macro_rules! read_cards {
    ($name:ident, $path:literal $(, $board:tt)?) => {
        read!($name, $path, ($($board,)?
            ("view_id" = Option<String>, Query, description = "default or a Saved View UUID; mutually exclusive with inline parameters"),
            ("categories" = Option<Vec<dto::ColumnCategory>>, Query, style = Form, explode = false),
            ("priorities" = Option<Vec<dto::Priority>>, Query, style = Form, explode = false),
            ("label_ids" = Option<Vec<Uuid>>, Query, style = Form, explode = false),
            ("milestone_mode" = Option<dto::MilestoneMode>, Query),
            ("milestone_ids" = Option<Vec<Uuid>>, Query, style = Form, explode = false),
            ("assignee_mode" = Option<dto::AssigneeMode>, Query),
            ("assignee_ids" = Option<Vec<Uuid>>, Query, style = Form, explode = false),
            ("has_open_gate" = Option<bool>, Query),
            ("dependency_state" = Option<dto::DependencyState>, Query),
            ("include_archived" = Option<bool>, Query),
            ("completed_within_days" = Option<i32>, Query, minimum = 1),
            ("layout" = Option<dto::ViewLayout>, Query),
            ("group_by" = Option<dto::ViewGroup>, Query),
            ("sort_by" = Option<dto::ViewSort>, Query),
            ("sub_cards_mode" = Option<dto::SubCardsMode>, Query)), [dto::Card]);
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
        macro_rules! write_route {
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, request_body $request:tt) => {
                write_route!(@body $name, $method $path, $params, $status, $body, request_body $request, crate::discussion::RevisionConflict);
            };
            ($name:ident, $method:ident $path:literal, $params:tt, $status:literal, $body:ty, request_body $request:tt, conflict $conflict:ty) => {
                write_route!(@body $name, $method $path, $params, $status, $body, request_body $request, $conflict);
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
                        (status = 409, description = "Revision or workflow fence conflict", body = crate::discussion::RevisionConflict),
                        (status = "default", body = AuthFailure)));
            };
        }

        read!(list_milestones, "/milestones", (), [dto::Milestone]);
        read!(get_milestone, "/milestones/{id}", (("id" = Uuid, Path)), dto::Milestone);
        write_route!(create_milestone, post "/milestones", (), 201, dto::DefinitionMutation<dto::Milestone>, request_body (content = dto::MilestoneFields));
        write_route!(update_milestone, patch "/milestones/{id}", (("id" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::DefinitionMutation<dto::Milestone>, request_body (content = dto::MilestoneFields));
        write_route!(archive_milestone, delete "/milestones/{id}", (("id" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::DefinitionMutation<dto::Milestone>);
        read!(list_labels, "/labels", (), [dto::Label]);
        read!(get_label, "/labels/{id}", (("id" = Uuid, Path)), dto::Label);
        write_route!(create_label, post "/labels", (), 201, dto::DefinitionMutation<dto::Label>, request_body (content = dto::LabelFields));
        write_route!(update_label, patch "/labels/{id}", (("id" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::DefinitionMutation<dto::Label>, request_body (content = dto::LabelFields));
        write_route!(archive_label, delete "/labels/{id}", (("id" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::DefinitionMutation<dto::Label>);
        read!(list_saved_views, "/saved-views", (), [dto::SavedView]);
        read!(get_saved_view, "/saved-views/{id}", (("id" = Uuid, Path)), dto::SavedView);
        write_route!(create_saved_view, post "/saved-views", (), 201, dto::DefinitionMutation<dto::SavedView>, request_body (content = dto::CreateSavedView));
        write_route!(update_saved_view, patch "/saved-views/{id}", (("id" = Uuid, Path)), 200, dto::DefinitionMutation<dto::SavedView>, request_body (content = dto::UpdateSavedView));
        write_route!(delete_saved_view, delete "/saved-views/{id}", (("id" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::DefinitionMutation<dto::SavedView>);
        read!(get_saved_view_default, "/saved-view-defaults", (("board_id" = Option<Uuid>, Query)), dto::SavedViewDefault);
        read!(get_auto_archive_policy, "/auto-archive-policy", (), dto::AutoArchivePolicy);

        read!(list_boards, "/boards", (), [dto::Board]);
        write_route!(create_board, post "/boards", (), 201, dto::ResourceRevision, request_body (content = dto::BoardFields));
        read!(get_board, "/boards/{board}", (("board" = Uuid, Path)), dto::Board);
        write_route!(update_board, patch "/boards/{board}", (("board" = Uuid, Path)), 200, dto::BoardMutation, request_body (content = dto::UpdateBoard));
        read!(list_columns, "/boards/{board}/columns", (("board" = Uuid, Path)), [dto::Column]);
        write_route!(create_column, post "/boards/{board}/columns", (("board" = Uuid, Path)), 201, dto::ColumnMutation, request_body (content = dto::CreateColumn));
        write_route!(update_column, patch "/boards/{board}/columns/{column}", (("board" = Uuid, Path), ("column" = Uuid, Path)), 200, dto::ColumnMutation, request_body (content = dto::UpdateColumn));
        write_route!(retire_column, delete "/boards/{board}/columns/{column}", (("board" = Uuid, Path), ("column" = Uuid, Path)), 200, dto::ColumnMutation, request_body (content = dto::RetireColumn));
        read_cards!(list_cards, "/boards/{board}/cards", ("board" = Uuid, Path));
        read_cards!(list_workspace_cards, "/cards");
        write_route!(create_card, post "/boards/{board}/cards", (("board" = Uuid, Path)), 201, dto::CardMutation, request_body (content = dto::CreateCard));
        read!(get_card, "/cards/{card}", (("card" = String, Path, description = "Hyphenated Card UUID or positive decimal Card number"), ("include_archived" = Option<bool>, Query)), dto::CardSnapshot);
        write_route!(update_card, patch "/cards/{card}", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::UpdateCard));
        write_route!(move_card, post "/cards/{card}/moves", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::MoveCard));
        write_route!(claim_card, post "/cards/{card}/claims", (("card" = String, Path)), 200, dto::CardClaim, request_body (content = dto::ClaimCard));
        write_route!(replace_card_assignees, put "/cards/{card}/assignees", (("card" = String, Path)), 200, dto::CardMutation, request_body (content = dto::ReplaceAssignees));
        write_route!(add_card_dependency, put "/cards/{card}/dependencies/{prerequisite}", (("card" = String, Path), ("prerequisite" = String, Path, description = "Hyphenated Card UUID or positive decimal Card number")), 200, dto::CardMutation, request_body (content = dto::ExpectedRevision));
        write_route!(remove_card_dependency, delete "/cards/{card}/dependencies/{prerequisite}", (("card" = String, Path), ("prerequisite" = String, Path), ("expected_revision" = i64, Query)), 200, dto::CardMutation);
        read!(list_card_artifacts, "/cards/{card}/artifacts", (("card" = String, Path)), [dto::Artifact]);
        write_route!(create_card_artifact, post "/cards/{card}/artifacts", (("card" = String, Path)), 201, dto::ArtifactMutation, request_body (content = dto::CreateArtifact));
        write_route!(remove_card_artifact, delete "/cards/{card}/artifacts/{artifact}", (("card" = String, Path), ("artifact" = Uuid, Path), ("expected_revision" = i64, Query)), 200, dto::ArtifactMutation);
        read!(list_card_comments, "/cards/{card}/comments", (("card" = String, Path),
            ("cursor" = Option<String>, Query), ("limit" = Option<i64>, Query, minimum = 1, maximum = 100)), dto::CommentPage);
        endpoint!(get_card_comment, get "/cards/{card}/comments/{comment}", ($($read)*),
            (("card" = String, Path), ("comment" = Uuid, Path), ("expected_revision" = Option<i64>, Query, minimum = 1)),
            ((status = 200, body = dto::Comment $(, headers($($cursor)*))?),
             (status = 409, body = crate::discussion::RevisionConflict), (status = "default", body = AuthFailure)));
        write_route!(create_card_comment, post "/cards/{card}/comments", (("card" = String, Path), ("Idempotency-Key" = String, Header)), 201, dto::ResourceRevision, request_body (content = dto::WriteComment), conflict KanbanAttachmentConflict);
        write_route!(edit_card_comment, patch "/cards/{card}/comments/{comment}", (("card" = String, Path), ("comment" = Uuid, Path), ("Idempotency-Key" = String, Header)), 200, dto::ResourceRevision, request_body (content = dto::WriteComment), conflict KanbanAttachmentConflict);
        endpoint!(delete_card_comment, delete "/cards/{card}/comments/{comment}", ($($write)*), (("card" = String, Path), ("comment" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 204, description = "Comment deleted"), (status = 409, body = crate::discussion::RevisionConflict), (status = "default", body = AuthFailure)));
        read!(list_card_activity, "/cards/{card}/activity", (("card" = String, Path)), [dto::CardActivity]);
        write_route!(open_blocking_gate, post "/cards/{card}/blocking-gates", (("card" = String, Path)), 201, dto::OpenedBlockingGate, request_body (content = dto::OpenBlockingGate));
        write_route!(resolve_blocking_gate, post "/cards/{card}/blocking-gates/{gate}/resolve", (("card" = String, Path), ("gate" = Uuid, Path)), 200, dto::CardMutation, request_body (content = dto::ResolveBlockingGate));
        write_route!(create_comment_upload, post "/cards/{card}/comments/upload-intents", (("card" = String, Path), ("Idempotency-Key" = String, Header)), 201, SpaceFileUploadIntent, request_body (content = dto::CreateCommentUpload), conflict KanbanAttachmentConflict);
        endpoint!(put_local_comment_upload, put "/cards/{card}/comments/upload-intents/{intent}/content", ($($write)*), (("card" = String, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Verified bytes staged on local storage"), (status = 404, description = "Intent not found or local storage disabled", body = AuthFailure), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)),
            request_body (content = inline(Payload), content_type = "application/octet-stream"));
        endpoint!(cancel_comment_upload, delete "/cards/{card}/comments/upload-intents/{intent}", ($($write)*), (("card" = String, Path), ("intent" = Uuid, Path)),
            ((status = 204, description = "Upload cancelled"), (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        read!(list_comment_attachments, "/cards/{card}/comments/{comment}/attachments", (("card" = String, Path), ("comment" = Uuid, Path)), [crate::discussion::Attachment]);
        read!(get_attachment, "/attachments/{id}", (("id" = Uuid, Path)), crate::discussion::Attachment);
        endpoint!(remove_attachment, delete "/attachments/{id}", ($($write)*), (("id" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 204, description = "Attachment removed"), (status = 409, body = KanbanAttachmentConflict), (status = "default", body = AuthFailure)));
        endpoint!(download_attachment, post "/attachments/{id}/download", ($($write)*), (("id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 409, body = SpaceFileConflict), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)));
        endpoint!(preview_attachment, post "/attachments/{id}/preview", ($($write)*), (("id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 400, description = "Media type or backend does not support safe preview", body = AuthFailure),
                (status = 409, body = SpaceFileConflict), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)));
        write_route!(promote_attachment, post "/attachments/{id}/promote", (("id" = Uuid, Path)), 200, SpaceFileVersion, request_body (content = crate::discussion::PromoteAttachment), conflict KanbanAttachmentConflict);

        #[derive(OpenApi)]
        #[openapi(paths(list_boards, create_board, get_board, update_board, list_columns, create_column,
            update_column, retire_column, list_cards, list_workspace_cards, create_card, get_card, update_card, move_card,
            list_milestones, get_milestone, create_milestone, update_milestone, archive_milestone,
            list_labels, get_label, create_label, update_label, archive_label,
            list_saved_views, get_saved_view, create_saved_view, update_saved_view, delete_saved_view,
            get_saved_view_default, get_auto_archive_policy,
            claim_card, replace_card_assignees, add_card_dependency, remove_card_dependency,
            list_card_artifacts, create_card_artifact, remove_card_artifact, list_card_comments, get_card_comment,
            create_card_comment, edit_card_comment, delete_card_comment, list_card_activity,
            open_blocking_gate, resolve_blocking_gate, create_comment_upload, put_local_comment_upload,
            cancel_comment_upload, list_comment_attachments, get_attachment, remove_attachment,
            download_attachment, preview_attachment, promote_attachment, $($extra),+))]
        pub(crate) struct WorkspaceKanban;
    };
}

macro_rules! personal_paths {
    ([$($read:tt)*], [$($write:tt)*] $(, [$($cursor:tt)*])?) => {
    endpoint!(get_card_follow, get "/cards/{card}/follow", ($($read)*),
        (("card" = String, Path)), ((status = 200, body = dto::CardFollow $(, headers($($cursor)*))?), (status = "default", body = AuthFailure)));
    endpoint!(set_card_follow, put "/cards/{card}/follow", ($($write)*),
        (("card" = String, Path)), ((status = 200, body = dto::CardFollow), (status = "default", body = AuthFailure)), request_body (content = dto::CardFollow));
    };
}

macro_rules! attachment_list {
    ([$($security:tt)*]) => {
    endpoint!(list_workspace_attachments, get "/attachments", ($($security)*),
        (("limit" = Option<u16>, Query, description = "Page size from 1 to 100; defaults to 50"),
         ("cursor" = Option<String>, Query), ("owner_kind" = Option<crate::discussion::AttachmentOwnerKind>, Query)),
        ((status = 200, body = crate::discussion::AttachmentPage, description = "Page of visible Card comment and Channel message attachment metadata"),
         (status = "default", body = AuthFailure)));
    };
}

pub(crate) mod browser {
    attachment_list!([("browser_session" = [])]);
    workspace_paths!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [
            get_card_follow,
            set_card_follow,
            set_personal_saved_view_default,
            clear_personal_saved_view_default,
            set_workspace_saved_view_default,
            clear_workspace_saved_view_default,
            set_auto_archive_policy,
            list_workspace_attachments
        ],
        [(
            "x-owlspace-replay-cursor" = String,
            description = "Unfiltered, same-snapshot Browser replay cursor"
        )]
    );

    macro_rules! default_routes {
        ($set:ident, $clear:ident, $path:literal) => {
            endpoint!($set, put $path, (("browser_session" = [], "csrf" = [], "origin" = [])),
                (("board_id" = Option<Uuid>, Query)),
                ((status = 204, description = "Default set"), (status = 409, body = dto::SavedViewDefaultConflict), (status = "default", body = AuthFailure)),
                request_body (content = dto::SetSavedViewDefault));
            endpoint!($clear, delete $path, (("browser_session" = [], "csrf" = [], "origin" = [])),
                (("board_id" = Option<Uuid>, Query), ("expected_view_id" = Option<Uuid>, Query)),
                ((status = 204, description = "Default cleared"), (status = 409, body = dto::SavedViewDefaultConflict), (status = "default", body = AuthFailure)));
        };
    }
    default_routes!(
        set_personal_saved_view_default,
        clear_personal_saved_view_default,
        "/saved-view-defaults/personal"
    );
    default_routes!(
        set_workspace_saved_view_default,
        clear_workspace_saved_view_default,
        "/saved-view-defaults/workspace"
    );
    write_route!(set_auto_archive_policy, put "/auto-archive-policy", (), 200, dto::AutoArchivePolicy,
        request_body (content = dto::SetAutoArchivePolicy), conflict dto::AutoArchivePolicyConflict);

    personal_paths!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [(
            "x-owlspace-replay-cursor" = String,
            description = "Unfiltered, same-snapshot Browser replay cursor"
        )]
    );
}

pub(crate) mod machine {
    workspace_paths!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [
            agent_notify,
            get_card_follow,
            set_card_follow,
            list_workspace_attachments
        ]
    );

    personal_paths!([("scoped_pat" = [])], [("scoped_pat" = [])]);
    attachment_list!([("scoped_pat" = []), ("agent_bearer" = [])]);

    endpoint!(agent_notify, post "/notify", (("agent_bearer" = [])), (("Idempotency-Key" = String, Header)),
        ((status = 200, body = dto::NotifyResponse), (status = 409, body = AuthFailure), (status = 429, body = AuthFailure), (status = "default", body = AuthFailure)), request_body (content = dto::NotifyRequest));
}
