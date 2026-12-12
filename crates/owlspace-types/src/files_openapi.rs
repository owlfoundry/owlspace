use utoipa::ToSchema;

use crate::{
    auth::AuthFailure,
    files::{OrganizationUsageResponse, WorkspaceUsageResponse},
};

#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
#[allow(dead_code)]
struct Payload(Vec<u8>);

macro_rules! endpoint {
    ($name:ident, $method:ident $path:literal, $proof:tt, $params:tt,
        $responses:tt $(, $key:ident $value:tt)*) => {
        #[utoipa::path(
            $method, path = $path, operation_id = stringify!($name), tag = "Space Files",
            security $proof, params $params, responses $responses, $($key $value,)*
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! workspace_paths {
    ([$($read:tt)*], [$($write:tt)*] $(, [$($list_headers:tt)*])?) => {
        use utoipa::OpenApi;
        use super::{AuthFailure, WorkspaceUsageResponse, Payload};
        use crate::files::{CreateSpaceFileUpload, SpaceFileConflict, SpaceFileDetails, SpaceFileDownload,
            SpaceFilePath, SpaceFileUploadIntent, SpaceFileVersion, SpaceFilesResponse};

        endpoint!(list_space_files, get "/space-files", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path),
                ("prefix" = Option<String>, Query, description = "Canonical path prefix"),
                ("after" = Option<String>, Query, description = "Continue after this canonical path")),
            ((status = 200, body = SpaceFilesResponse $(, headers($($list_headers)*))?),
                (status = "default", body = AuthFailure)));
        endpoint!(get_space_file_by_path, get "/space-files/by-path", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path),
                ("path" = String, Query, description = "Workspace-relative path encoded once as a query value")),
            ((status = 200, body = SpaceFileDetails), (status = "default", body = AuthFailure)));
        endpoint!(get_space_file, get "/space-files/{path_id}", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path), ("path_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDetails), (status = "default", body = AuthFailure)));
        endpoint!(delete_space_file, delete "/space-files/{path_id}", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path), ("path_id" = Uuid, Path),
                ("expected_revision" = i64, Query)),
            ((status = 200, description = "Tombstoned path", body = SpaceFilePath),
                (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        endpoint!(get_space_file_version, get "/space-files/{path_id}/versions/{version_id}", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path),
                ("path_id" = Uuid, Path), ("version_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileVersion), (status = "default", body = AuthFailure)));
        endpoint!(issue_space_file_download, post "/space-files/{path_id}/versions/{version_id}/download", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path),
                ("path_id" = Uuid, Path), ("version_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 429, body = AuthFailure),
                (status = "default", body = AuthFailure)));
        endpoint!(create_space_file_upload, post "/space-files/upload-intents", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path)),
            ((status = 201, body = SpaceFileUploadIntent),
                (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)),
            request_body (content = CreateSpaceFileUpload));
        endpoint!(cancel_space_file_upload, delete "/space-files/upload-intents/{intent_id}", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path), ("intent_id" = Uuid, Path)),
            ((status = 204, description = "Upload cancelled"), (status = "default", body = AuthFailure)));
        endpoint!(publish_space_file_upload, post "/space-files/upload-intents/{intent_id}/publish", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path), ("intent_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileVersion), (status = 409, body = SpaceFileConflict),
                (status = 422, description = "Payload length or digest failed verification", body = AuthFailure),
                (status = "default", body = AuthFailure)));
        endpoint!(put_local_space_file_upload, put "/space-files/upload-intents/{intent_id}/content", ($($write)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path), ("intent_id" = Uuid, Path)),
            ((status = 204, description = "Verified bytes staged on local storage"),
                (status = 404, description = "Intent not found or local storage disabled", body = AuthFailure),
                (status = 422, description = "Payload length or digest failed verification", body = AuthFailure),
                (status = "default", body = AuthFailure)),
            request_body (content = inline(Payload), content_type = "application/octet-stream"));
        endpoint!(get_workspace_usage, get "/usage", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path)),
            ((status = 200, body = WorkspaceUsageResponse), (status = "default", body = AuthFailure)));

        #[derive(OpenApi)]
        #[openapi(paths(list_space_files, get_space_file_by_path, get_space_file, delete_space_file,
            get_space_file_version, issue_space_file_download, create_space_file_upload,
            cancel_space_file_upload, publish_space_file_upload, put_local_space_file_upload,
            get_workspace_usage))]
        pub(crate) struct WorkspaceFiles;
    };
}

pub(crate) mod browser {
    workspace_paths!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [(
            "x-owlspace-replay-cursor" = String,
            description = "Same-snapshot cursor for Browser replay filtered to space_file"
        )]
    );
}

pub(crate) mod machine {
    workspace_paths!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])]
    );
}

endpoint!(get_organization_usage, get "/api/browser/v1/organizations/{org}/usage",
    (("browser_session" = [])), (("org" = Uuid, Path)),
    ((status = 200, body = OrganizationUsageResponse), (status = "default", body = AuthFailure)));

endpoint!(get_local_space_file_download, get "/downloads/{token}", (()),
    (("token" = String, Path, description = "Short-lived GET capability issued by Core")),
    ((status = 200, description = "Cookieless attachment from local storage", body = inline(Payload),
        content_type = "application/octet-stream", headers(("Content-Disposition" = String),
            ("X-Content-Type-Options" = String, description = "nosniff"),
            ("Cache-Control" = String, description = "no-store"))),
        (status = 401, body = AuthFailure), (status = 404, body = AuthFailure)));
