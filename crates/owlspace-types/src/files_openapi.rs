use utoipa::ToSchema;

use crate::{
    auth::AuthFailure,
    files::{
        OrganizationUsageResponse, SetPersonalFileQuota, StorageUsage, WorkspaceUsageResponse,
    },
};

#[derive(ToSchema)]
#[schema(value_type = String, format = Binary)]
#[allow(dead_code)]
struct Payload(Vec<u8>);

macro_rules! endpoint {
    ($prefix:literal $name:ident, $method:ident $path:literal, $proof:tt, $params:tt,
        $responses:tt $(, $key:ident $value:tt)*) => {
        #[utoipa::path(
            $method, path = $path, operation_id = concat!($prefix, stringify!($name)), tag = "Space Files",
            security $proof, params $params, responses $responses, $($key $value,)*
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! space_paths {
    ($api:ident, $op:literal, [$($read:tt)*], [$($write:tt)*], [$($base:tt)*], [$($scope:tt)*], [$($extra:ident),*] $(, [$($list_headers:tt)*])?) => {
        use utoipa::OpenApi;
        use super::{AuthFailure, Payload};
        use crate::files::{CreateSpaceFileUpload, PromoteSpaceFile, SpaceFileConflict, SpaceFileDetails, SpaceFileDownload,
            SpaceFileDownloadBatch, SpaceFileDownloadBatchRequest, SpaceFileManifest, SpaceFileManifestRequest,
            SpaceFilePath, SpaceFileUploadIntent, SpaceFileVersion, SpaceFilesResponse};

        endpoint!($op list_space_files, get "/space-files", ($($read)*),
            ($($base)* $($scope)*
                ("prefix" = Option<String>, Query, description = "Canonical path prefix"),
                ("after" = Option<String>, Query, description = "Continue after this canonical path")),
            ((status = 200, body = SpaceFilesResponse $(, headers($($list_headers)*))?),
                (status = "default", body = AuthFailure)));
        endpoint!($op resolve_space_file_manifest, post "/space-files/manifest", ($($write)*),
            ($($base)* $($scope)*),
            ((status = 200, body = SpaceFileManifest), (status = "default", body = AuthFailure)),
            request_body (content = SpaceFileManifestRequest));
        endpoint!($op issue_space_file_download_batch, post "/space-files/download-batch", ($($write)*),
            ($($base)* $($scope)*),
            ((status = 200, body = SpaceFileDownloadBatch),
                (status = 429, body = AuthFailure, headers(("Retry-After" = u32, description = "Seconds until the actor's download budget resets"))),
                (status = "default", body = AuthFailure)),
            request_body (content = SpaceFileDownloadBatchRequest));
        endpoint!($op get_space_file_by_path, get "/space-files/by-path", ($($read)*),
            ($($base)* $($scope)*
                ("path" = String, Query, description = "Namespace-relative path encoded once as a query value")),
            ((status = 200, body = SpaceFileDetails), (status = "default", body = AuthFailure)));
        endpoint!($op get_space_file, get "/space-files/{path_id}", ($($read)*),
            ($($base)* $($scope)* ("path_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDetails), (status = "default", body = AuthFailure)));
        endpoint!($op delete_space_file, delete "/space-files/{path_id}", ($($write)*),
            ($($base)* $($scope)* ("path_id" = Uuid, Path),
                ("expected_revision" = i64, Query)),
            ((status = 200, description = "Tombstoned path", body = SpaceFilePath),
                (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        endpoint!($op delete_space_file_staging, delete "/space-files/{path_id}/staging", ($($write)*),
            ($($base)* $($scope)* ("path_id" = Uuid, Path), ("expected_revision" = i64, Query)),
            ((status = 200, description = "Tombstoned unreferenced Workspace staging path", body = SpaceFilePath),
                (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)));
        endpoint!($op get_space_file_version, get "/space-files/{path_id}/versions/{version_id}", ($($read)*),
            ($($base)* $($scope)*
                ("path_id" = Uuid, Path), ("version_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileVersion), (status = "default", body = AuthFailure)));
        endpoint!($op issue_space_file_download, post "/space-files/{path_id}/versions/{version_id}/download", ($($write)*),
            ($($base)* $($scope)*
                ("path_id" = Uuid, Path), ("version_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileDownload), (status = 429, body = AuthFailure),
                (status = "default", body = AuthFailure)));
        endpoint!($op promote_space_file, post "/space-files/{path_id}/versions/{version_id}/promote", ($($write)*),
            ($($base)* $($scope)* ("path_id" = Uuid, Path), ("version_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileVersion), (status = 409, body = SpaceFileConflict),
                (status = "default", body = AuthFailure)), request_body (content = PromoteSpaceFile));
        endpoint!($op create_space_file_upload, post "/space-files/upload-intents", ($($write)*),
            ($($base)* $($scope)*),
            ((status = 201, body = SpaceFileUploadIntent),
                (status = 409, body = SpaceFileConflict), (status = "default", body = AuthFailure)),
            request_body (content = CreateSpaceFileUpload));
        endpoint!($op cancel_space_file_upload, delete "/space-files/upload-intents/{intent_id}", ($($write)*),
            ($($base)* $($scope)* ("intent_id" = Uuid, Path)),
            ((status = 204, description = "Upload cancelled"), (status = "default", body = AuthFailure)));
        endpoint!($op publish_space_file_upload, post "/space-files/upload-intents/{intent_id}/publish", ($($write)*),
            ($($base)* $($scope)* ("intent_id" = Uuid, Path)),
            ((status = 200, body = SpaceFileVersion), (status = 409, body = SpaceFileConflict),
                (status = 422, description = "Payload length or digest failed verification", body = AuthFailure),
                (status = "default", body = AuthFailure)));
        endpoint!($op put_local_space_file_upload, put "/space-files/upload-intents/{intent_id}/content", ($($write)*),
            ($($base)* $($scope)* ("intent_id" = Uuid, Path)),
            ((status = 204, description = "Verified bytes staged on local storage"),
                (status = 404, description = "Intent not found or local storage disabled", body = AuthFailure),
                (status = 422, description = "Payload length or digest failed verification", body = AuthFailure),
                (status = "default", body = AuthFailure)),
            request_body (content = inline(Payload), content_type = "application/octet-stream"));
        #[derive(OpenApi)]
        #[openapi(paths(list_space_files, get_space_file_by_path, get_space_file, delete_space_file,
            get_space_file_version, delete_space_file_staging, issue_space_file_download, resolve_space_file_manifest, issue_space_file_download_batch, promote_space_file, create_space_file_upload,
            cancel_space_file_upload, publish_space_file_upload, put_local_space_file_upload,
            $($extra),*))]
        pub(crate) struct $api;
    };
}

macro_rules! workspace_paths {
    ([$($read:tt)*], [$($write:tt)*] $(, [$($list_headers:tt)*])?) => {
        use super::WorkspaceUsageResponse;
        use crate::files::SpaceFileScope;
        endpoint!("" get_workspace_usage, get "/usage", ($($read)*),
            (("org" = Uuid, Path), ("workspace" = Uuid, Path)),
            ((status = 200, body = WorkspaceUsageResponse), (status = "default", body = AuthFailure)));
        space_paths!(WorkspaceFiles, "", [$($read)*], [$($write)*],
            [("org" = Uuid, Path), ("workspace" = Uuid, Path),],
            [("scope" = Option<SpaceFileScope>, Query, description = "Defaults to workspace"),
             ("delivery_id" = Option<Uuid>, Query, description = "Live owner DM or Schedule claim for Personal Agent files"),],
            [get_workspace_usage] $(, [$($list_headers)*])?);
    };
}

pub(crate) mod browser {
    workspace_paths!(
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [(
            "x-owlspace-replay-cursor" = String,
            description = "Same-snapshot space_file replay cursor (Workspace scope only)"
        )]
    );
}

pub(crate) mod machine {
    workspace_paths!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])]
    );
}

pub(crate) mod organization {
    #[derive(super::ToSchema, serde::Serialize)]
    #[serde(rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OrganizationFileScope {
        Organization,
        Personal,
    }
    space_paths!(
        OrganizationFiles,
        "organization_",
        [("browser_session" = [])],
        [("browser_session" = [], "csrf" = [], "origin" = [])],
        [("org" = Uuid, Path),],
        [("scope" = inline(OrganizationFileScope), Query),],
        []
    );
}

endpoint!("" get_organization_usage, get "/api/browser/organizations/{org}/usage",
    (("browser_session" = [])), (("org" = Uuid, Path), ("workspace_after" = Option<Uuid>, Query),
        ("member_after" = Option<Uuid>, Query), ("detail_limit" = Option<u32>, Query)),
    ((status = 200, body = OrganizationUsageResponse), (status = "default", body = AuthFailure)));

endpoint!("" get_personal_file_usage, get "/api/browser/organizations/{org}/space-files/personal-usage",
    (("browser_session" = [])), (("org" = Uuid, Path)),
    ((status = 200, body = StorageUsage), (status = "default", body = AuthFailure)));

endpoint!("" set_default_personal_file_quota, put "/api/browser/organizations/{org}/file-quotas/default-personal",
    (("browser_session" = [], "csrf" = [], "origin" = [])), (("org" = Uuid, Path)),
    ((status = 204, description = "Updated the default Personal file quota"), (status = "default", body = AuthFailure)),
    request_body (content = SetPersonalFileQuota));

endpoint!("" set_member_personal_file_quota, put "/api/browser/organizations/{org}/members/{account}/personal-file-quota",
    (("browser_session" = [], "csrf" = [], "origin" = [])), (("org" = Uuid, Path), ("account" = Uuid, Path)),
    ((status = 204, description = "Updated the member's Personal file quota override"), (status = "default", body = AuthFailure)),
    request_body (content = SetPersonalFileQuota));

endpoint!("" get_local_space_file_download, get "/downloads/{token}", (()),
    (("token" = String, Path, description = "Short-lived GET capability issued by Core")),
    ((status = 200, description = "Cookieless attachment from local storage", body = inline(Payload),
        content_type = "application/octet-stream", headers(("Content-Disposition" = String),
            ("X-Content-Type-Options" = String, description = "nosniff"),
            ("Cache-Control" = String, description = "no-store"))),
        (status = 401, body = AuthFailure), (status = 404, body = AuthFailure)));
