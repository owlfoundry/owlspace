use crate::{
    auth::AuthFailure,
    auth_openapi::json_endpoint,
    skills::{CreateSkill, SkillDetail, SkillFilter, SkillList, UpdateSkill},
};

json_endpoint!(list_browser_skills, get "/api/browser/organizations/{org}/workspaces/{workspace}/skills", 200 "Visible Skill packages" => SkillList,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = Option<SkillFilter>, Query)),
    security(("browser_session" = [])));
json_endpoint!(get_browser_skill, get "/api/browser/organizations/{org}/workspaces/{workspace}/skills/{skill}", 200 "Skill package and files" => SkillDetail,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("skill" = Uuid, Path)),
    security(("browser_session" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/skills",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = CreateSkill),
    responses((status = 201, description = "Created Skill package", body = SkillDetail),
        (status = 409, description = "Duplicate slug or Skill quota exceeded", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn create_browser_skill() {}

#[utoipa::path(put, path = "/api/browser/organizations/{org}/workspaces/{workspace}/skills/{skill}",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("skill" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = UpdateSkill),
    responses((status = 200, description = "Replaced Skill package", body = SkillDetail),
        (status = 404, description = "Skill not found", body = AuthFailure),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn update_browser_skill() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/workspaces/{workspace}/skills/{skill}",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("skill" = Uuid, Path), ("expected_revision" = Option<i64>, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Skill package deleted"),
        (status = 404, description = "Skill not found", body = AuthFailure),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_browser_skill() {}

json_endpoint!(list_machine_skills, get "/api/machine/organizations/{org}/workspaces/{workspace}/skills", 200 "Visible Skill packages" => SkillList,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = Option<SkillFilter>, Query), ("delivery_id" = Option<Uuid>, Query)),
    security(("machine_bearer" = []), ("agent_bearer" = []), ("scoped_pat" = [])));
json_endpoint!(get_machine_skill, get "/api/machine/organizations/{org}/workspaces/{workspace}/skills/{skill}", 200 "Skill package and files" => SkillDetail,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("skill" = Uuid, Path), ("delivery_id" = Option<Uuid>, Query)),
    security(("machine_bearer" = []), ("agent_bearer" = []), ("scoped_pat" = [])));

json_endpoint!(list_browser_skills_at_organization, get "/api/browser/organizations/{org}/skills", 200 "Visible Skill packages" => SkillList,
    params(("org" = Uuid, Path), ("scope" = Option<SkillFilter>, Query, description = "Organization, Personal, or All")),
    security(("browser_session" = [])));
json_endpoint!(get_browser_skill_at_organization, get "/api/browser/organizations/{org}/skills/{skill}", 200 "Skill package and files" => SkillDetail,
    params(("org" = Uuid, Path), ("skill" = Uuid, Path)),
    security(("browser_session" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/skills",
    params(("org" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = CreateSkill),
    responses((status = 201, description = "Created Skill package", body = SkillDetail),
        (status = 409, description = "Duplicate slug or Skill quota exceeded", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn create_browser_skill_at_organization() {}

#[utoipa::path(put, path = "/api/browser/organizations/{org}/skills/{skill}",
    params(("org" = Uuid, Path), ("skill" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = UpdateSkill),
    responses((status = 200, description = "Replaced Skill package", body = SkillDetail),
        (status = 404, description = "Skill not found", body = AuthFailure),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn update_browser_skill_at_organization() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/skills/{skill}",
    params(("org" = Uuid, Path), ("skill" = Uuid, Path), ("expected_revision" = Option<i64>, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Skill package deleted"),
        (status = 404, description = "Skill not found", body = AuthFailure),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_browser_skill_at_organization() {}
