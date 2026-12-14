use crate::{
    auth::AuthFailure,
    auth_openapi::json_endpoint,
    memory::{MemoryFile, MemoryFileList, MemoryScope, PutMemoryFile},
};

json_endpoint!(list_memory_files, get "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/files", 200 "Memory file index ordered by path" => MemoryFileList,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = MemoryScope, Path)),
    security(("browser_session" = [])));
json_endpoint!(get_memory_file, get "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/file", 200 "Current Memory file" => MemoryFile,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = MemoryScope, Path), ("path" = String, Query)),
    security(("browser_session" = [])));

#[utoipa::path(put, path = "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/file",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = MemoryScope, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = PutMemoryFile),
    responses((status = 200, description = "Saved Memory file", body = MemoryFile),
        (status = 409, description = "Revision conflict or Memory quota exceeded", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn put_memory_file() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/workspaces/{workspace}/memories/{scope}/file",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = MemoryScope, Path),
        ("path" = String, Query), ("expected_revision" = Option<i64>, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Memory file deleted"),
        (status = 404, description = "Memory file not found", body = AuthFailure),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_memory_file() {}

json_endpoint!(list_memory_files_at_organization, get "/api/browser/organizations/{org}/memories/{scope}/files", 200 "Memory file index ordered by path" => MemoryFileList,
    params(("org" = Uuid, Path), ("scope" = MemoryScope, Path, description = "Organization or Personal")),
    security(("browser_session" = [])));
json_endpoint!(get_memory_file_at_organization, get "/api/browser/organizations/{org}/memories/{scope}/file", 200 "Current Memory file" => MemoryFile,
    params(("org" = Uuid, Path), ("scope" = MemoryScope, Path, description = "Organization or Personal"), ("path" = String, Query)),
    security(("browser_session" = [])));

#[utoipa::path(put, path = "/api/browser/organizations/{org}/memories/{scope}/file",
    params(("org" = Uuid, Path), ("scope" = MemoryScope, Path, description = "Organization or Personal")),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = PutMemoryFile),
    responses((status = 200, description = "Saved Memory file", body = MemoryFile),
        (status = 409, description = "Revision conflict or Memory quota exceeded", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn put_memory_file_at_organization() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/memories/{scope}/file",
    params(("org" = Uuid, Path), ("scope" = MemoryScope, Path, description = "Organization or Personal"),
        ("path" = String, Query), ("expected_revision" = Option<i64>, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Memory file deleted"),
        (status = 404, description = "Memory file not found", body = AuthFailure),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_memory_file_at_organization() {}
