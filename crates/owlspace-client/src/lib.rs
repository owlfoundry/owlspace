//! Typed HTTP client decoupled from `owlspace-server` internals.

use owlspace_types::{HealthResponse, MachineCapabilitiesResponse};
use thiserror::Error;
use url::Url;

/// Errors returned by [`OwlSpaceClient`].
#[derive(Debug, Error)]
pub enum ClientError {
    /// Base URL could not be parsed.
    #[error("invalid base URL: {0}")]
    InvalidUrl(#[from] url::ParseError),
    /// HTTP transport or JSON decoding failure.
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
}

/// Typed HTTP client for an OwlSpace deployment.
#[derive(Debug, Clone)]
pub struct OwlSpaceClient {
    base_url: Url,
    http: reqwest::Client,
}

impl OwlSpaceClient {
    /// Create a new client targeting the given deployment origin.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::InvalidUrl`] if `base_url` is not a valid URL, or
    /// [`ClientError::Http`] if the underlying HTTP client fails to initialize.
    pub fn new(base_url: &str) -> Result<Self, ClientError> {
        let normalized = if base_url.ends_with('/') {
            base_url.to_owned()
        } else {
            format!("{base_url}/")
        };
        let parsed = Url::parse(&normalized)?;
        let http = reqwest::Client::builder().build()?;
        Ok(Self {
            base_url: parsed,
            http,
        })
    }

    /// Return the normalized base URL.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// Fetch `GET /healthz`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on URL join, transport, HTTP status, or decode failure.
    pub async fn health(&self) -> Result<HealthResponse, ClientError> {
        let url = self.base_url.join("healthz")?;
        let response = self.http.get(url).send().await?.error_for_status()?;
        Ok(response.json::<HealthResponse>().await?)
    }

    /// Fetch `GET /api/machine/v1/capabilities`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on URL join, transport, HTTP status, or decode failure.
    pub async fn capabilities(&self) -> Result<MachineCapabilitiesResponse, ClientError> {
        let url = self.base_url.join("api/machine/v1/capabilities")?;
        let response = self.http.get(url).send().await?.error_for_status()?;
        Ok(response.json::<MachineCapabilitiesResponse>().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::OwlSpaceClient;

    #[test]
    fn normalizes_trailing_slash_on_base_url() {
        let client = OwlSpaceClient::new("https://owlspace.app").expect("valid client");
        assert_eq!(client.base_url().as_str(), "https://owlspace.app/");
    }

    #[test]
    fn rejects_invalid_base_url() {
        let result = OwlSpaceClient::new("not a url");
        assert!(result.is_err());
    }
}
