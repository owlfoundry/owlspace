use std::time::Duration;

use owlspace_types::pages::{
    CAPABILITY, MAX_UNPUBLISH_BATCH, PageConfigureRequest, PageConfigureResponse,
    PagePublishRequest, PagePublishResponse, PagePublishResumeRequest, PagePublishStatus,
    PageSummary, PageUnpublishRequest, PageUnpublishResponse, PagesListResponse,
};
use reqwest::{Method, RequestBuilder, StatusCode};
use uuid::Uuid;

use crate::{
    ClientError, WorkspaceClient,
    error::Surface,
    transport::{decode_json, json, send},
};

/// The discovered Hosted Pages API, bound to one Workspace client and its deployment origin.
pub struct HostedPagesClient<'a, C> {
    workspace: &'a WorkspaceClient<C>,
    base_path: String,
}

impl<C> WorkspaceClient<C> {
    /// Discover the optional Hosted Pages API before using it, including before uploading sources.
    ///
    /// # Errors
    /// Rejects unavailable capabilities and unsafe extension paths.
    pub async fn hosted_pages(&self) -> Result<HostedPagesClient<'_, C>, ClientError> {
        let caps = self.base.capabilities().await?;
        let path = caps
            .deployment
            .api_capabilities
            .into_iter()
            .find(|cap| cap.id == CAPABILITY)
            .ok_or(ClientError::HostedPagesUnavailable)?
            .base_path;
        let base_path = extension_path(&path)
            .ok_or(ClientError::Protocol)?
            .to_owned();
        Ok(HostedPagesClient {
            workspace: self,
            base_path,
        })
    }
}

fn extension_path(value: &str) -> Option<&str> {
    let path = value.strip_prefix('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.split('/').any(|segment| {
        segment.is_empty()
            || matches!(segment, "." | "..")
            || !segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._~-".contains(&byte))
    }) {
        return None;
    }
    Some(&value[..=path.len()])
}

impl<C> HostedPagesClient<'_, C> {
    fn request(&self, method: Method, suffix: &str) -> RequestBuilder {
        self.workspace.authorize(
            self.workspace
                .base
                .request(method, &format!("{}{suffix}", self.base_path)),
        )
    }

    fn query_scope(&self, request: RequestBuilder) -> RequestBuilder {
        request.query(&[
            ("organization_id", self.workspace.org),
            ("workspace_id", self.workspace.workspace),
        ])
    }

    fn check_scope(&self, org: Uuid, workspace: Uuid) -> Result<(), ClientError> {
        if org == self.workspace.org && workspace == self.workspace.workspace {
            Ok(())
        } else {
            Err(ClientError::CredentialScope)
        }
    }

    /// List pages and current policy for this Workspace.
    ///
    /// # Errors
    /// Returns a transport, authorization, or response error.
    pub async fn list_pages(
        &self,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<PagesListResponse, ClientError> {
        let mut request = self.query_scope(self.request(Method::GET, ""));
        if let Some(cursor) = cursor {
            request = request.query(&[("cursor", cursor)]);
        }
        if let Some(limit) = limit {
            request = request.query(&[("limit", limit)]);
        }
        json(request, Surface::General).await
    }

    /// Read a page from this Workspace.
    ///
    /// # Errors
    /// Returns a transport, authorization, or response error.
    pub async fn get_page(&self, page_id: Uuid) -> Result<PageSummary, ClientError> {
        json(
            self.query_scope(self.request(Method::GET, &format!("/{page_id}"))),
            Surface::General,
        )
        .await
    }

    /// Publish once, then continue any accepted processing with the same request key.
    /// Stops on both `published` and `projecting` so one-time access is returned to the caller.
    /// Processing that exceeds the retry budget is returned with its progress and key.
    ///
    /// # Errors
    /// Returns a transport, authorization, or response error. An ambiguous mutation is not replayed.
    pub async fn publish_page(
        &self,
        request: &PagePublishRequest,
    ) -> Result<PagePublishResponse, ClientError> {
        self.check_scope(request.organization_id, request.workspace_id)?;
        let response = self
            .publish_response(
                self.request(Method::POST, "/publish").json(request),
                &request.request_key,
            )
            .await?;
        self.finish_publish(response).await
    }

    /// Continue a prior accepted publication without retransmitting its source manifest or password.
    ///
    /// # Errors
    /// Returns a transport, authorization, or response error.
    pub async fn resume_publish(
        &self,
        request_key: &str,
    ) -> Result<PagePublishResponse, ClientError> {
        let response = self.resume_once(request_key).await?;
        self.finish_publish(response).await
    }

    async fn publish_response(
        &self,
        request: RequestBuilder,
        key: &str,
    ) -> Result<PagePublishResponse, ClientError> {
        let response = send(request, Surface::General).await?;
        let status = response.0.status();
        let body: PagePublishResponse = decode_json(response).await?;
        let valid = match body.status {
            PagePublishStatus::Published => status == StatusCode::OK && body.page.is_some(),
            PagePublishStatus::Projecting => status == StatusCode::ACCEPTED && body.page.is_some(),
            PagePublishStatus::Processing => {
                status == StatusCode::ACCEPTED && body.generated_access.is_none()
            }
        };
        if body.request_key != key || !valid {
            return Err(ClientError::UnknownCommit);
        }
        Ok(body)
    }

    async fn resume_once(&self, key: &str) -> Result<PagePublishResponse, ClientError> {
        let request = PagePublishResumeRequest {
            organization_id: self.workspace.org,
            workspace_id: self.workspace.workspace,
            request_key: key.to_owned(),
        };
        self.publish_response(
            self.request(Method::POST, "/publish/resume").json(&request),
            key,
        )
        .await
    }

    async fn finish_publish(
        &self,
        mut response: PagePublishResponse,
    ) -> Result<PagePublishResponse, ClientError> {
        let mut delay = Duration::from_millis(125);
        for _ in 0..64 {
            if response.status != PagePublishStatus::Processing {
                break;
            }
            tokio::time::sleep(delay).await;
            response = self.resume_once(&response.request_key).await?;
            delay = (delay * 2).min(Duration::from_secs(1));
        }
        Ok(response)
    }

    /// Change a page's configuration and return any one-time access created by this response.
    ///
    /// # Errors
    /// Returns an error for scope mismatch, transport failure, or a rejected update.
    pub async fn configure_page(
        &self,
        page_id: Uuid,
        request: &PageConfigureRequest,
    ) -> Result<PageConfigureResponse, ClientError> {
        self.check_scope(request.organization_id, request.workspace_id)?;
        json(
            self.request(Method::PATCH, &format!("/{page_id}"))
                .json(request),
            Surface::General,
        )
        .await
    }

    /// Unpublish one batch of at most 50 pages from the bound Workspace.
    ///
    /// # Errors
    /// Returns an error for invalid batch size, transport failure, or a rejected update.
    pub async fn unpublish_pages(
        &self,
        page_ids: &[Uuid],
    ) -> Result<PageUnpublishResponse, ClientError> {
        if !(1..=MAX_UNPUBLISH_BATCH).contains(&page_ids.len()) {
            return Err(ClientError::Validation(StatusCode::BAD_REQUEST));
        }
        json(
            self.request(Method::POST, "/unpublish")
                .json(&PageUnpublishRequest {
                    organization_id: self.workspace.org,
                    workspace_id: self.workspace.workspace,
                    page_ids: page_ids.to_vec(),
                }),
            Surface::General,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::extension_path;

    #[test]
    fn hosted_pages_requires_a_literal_origin_relative_base_path() {
        assert_eq!(
            extension_path("/deploy/page-api/"),
            Some("/deploy/page-api")
        );
        for rejected in [
            "https://other.test/pages",
            "//other.test/pages",
            "/\\other.test/pages",
            "/api//pages",
            "/api/pages//",
            "/api/../pages",
            "/api/./pages",
            "/api/%2e%2E/pages",
            "/%2fother.test/pages",
            "/api/pages?target=other",
            "/api/pages#other",
            "/",
            "///",
        ] {
            assert_eq!(extension_path(rejected), None, "{rejected}");
        }
    }
}
