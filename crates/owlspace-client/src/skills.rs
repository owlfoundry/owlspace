use owlspace_types::skills::{SkillDetail, SkillFilter, SkillList};
use reqwest::{Method, header::AUTHORIZATION};
use uuid::Uuid;

use crate::{ClientError, OwlSpaceClient, auth::bearer, error::Surface, transport::json};

impl OwlSpaceClient {
    /// List Organization, Workspace, and eligible Personal Skills visible to the credential.
    /// An Agent uses `delivery_id` to read Personal Skills authorized for that delivery.
    ///
    /// # Errors
    /// Returns credential, transport, or API errors.
    pub async fn list_skills(
        &self,
        org: Uuid,
        workspace: Uuid,
        token: &str,
        scope: Option<SkillFilter>,
        delivery_id: Option<Uuid>,
    ) -> Result<SkillList, ClientError> {
        let mut request = self
            .request(Method::GET, &path(org, workspace))
            .header(AUTHORIZATION, bearer(token)?);
        if let Some(scope) = scope {
            request = request.query(&[("scope", scope)]);
        }
        if let Some(delivery_id) = delivery_id {
            request = request.query(&[("delivery_id", delivery_id)]);
        }
        json(request, Surface::General).await
    }

    /// Read one authorized Skill package, including its files.
    ///
    /// # Errors
    /// Returns credential, transport, or API errors.
    pub async fn get_skill(
        &self,
        org: Uuid,
        workspace: Uuid,
        skill_id: Uuid,
        token: &str,
        delivery_id: Option<Uuid>,
    ) -> Result<SkillDetail, ClientError> {
        let mut request = self
            .request(Method::GET, &format!("{}/{skill_id}", path(org, workspace)))
            .header(AUTHORIZATION, bearer(token)?);
        if let Some(delivery_id) = delivery_id {
            request = request.query(&[("delivery_id", delivery_id)]);
        }
        json(request, Surface::General).await
    }
}

fn path(org: Uuid, workspace: Uuid) -> String {
    format!("/api/machine/organizations/{org}/workspaces/{workspace}/skills")
}
