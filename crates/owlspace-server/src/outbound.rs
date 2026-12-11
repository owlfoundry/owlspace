//! Shared HTTPS destination policy for remote client metadata and notifications.

use std::time::Duration;

use reqwest::{Client, ClientBuilder, StatusCode, header::HeaderMap};
use url::{Host, Url};

#[derive(Debug, thiserror::Error)]
#[error("outbound URL must be a public HTTPS DNS URL without credentials or a fragment")]
pub(crate) struct RejectedUrl;

#[derive(Clone)]
pub(crate) struct OutboundUrl(Url);

impl OutboundUrl {
    pub(crate) fn parse(raw: &str) -> Result<Self, RejectedUrl> {
        if raw.len() > 2048
            || raw
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        {
            return Err(RejectedUrl);
        }
        let (scheme, rest) = raw.split_once("://").ok_or(RejectedUrl)?;
        let authority = rest.split(['/', '?', '#']).next().ok_or(RejectedUrl)?;
        if !scheme.eq_ignore_ascii_case("https")
            || authority.is_empty()
            || authority.contains('@')
            || authority.ends_with(':')
            || raw.contains('#')
        {
            return Err(RejectedUrl);
        }
        let mut url = Url::parse(raw).map_err(|_| RejectedUrl)?;
        let Some(Host::Domain(host)) = url.host() else {
            return Err(RejectedUrl);
        };
        let normalized = host.strip_suffix('.').unwrap_or(host);
        if url.port() == Some(0)
            || normalized.len() > 253
            || normalized.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            || ["localhost", "local", "internal"].iter().any(|name| {
                normalized == *name
                    || normalized
                        .strip_suffix(name)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
        {
            return Err(RejectedUrl);
        }
        if normalized != host {
            let normalized = normalized.to_owned();
            url.set_host(Some(&normalized)).map_err(|_| RejectedUrl)?;
        }
        if !matches!(url.host(), Some(Host::Domain(_))) || url.as_str().len() > 2048 {
            return Err(RejectedUrl);
        }
        Ok(Self(url))
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn origin(&self) -> String {
        self.0.origin().unicode_serialization()
    }
}

#[derive(Clone)]
pub(crate) struct OutboundHttpClient(Client);

impl OutboundHttpClient {
    fn builder() -> ClientBuilder {
        Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
    }

    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        Self::builder().build().map(Self)
    }

    #[cfg(test)]
    pub(crate) fn with_test_root(
        root: reqwest::Certificate,
        hostname: &str,
        address: std::net::SocketAddr,
    ) -> Self {
        Self(
            Self::builder()
                .tls_certs_only([root])
                .resolve(hostname, address)
                .no_proxy()
                .build()
                .unwrap(),
        )
    }

    /// Fetch a small document without trusting a declared Content-Length.
    pub(crate) async fn get(&self, url: OutboundUrl, limit: usize) -> Option<(HeaderMap, Vec<u8>)> {
        let mut response = self.0.get(url.0).send().await.ok()?;
        if response.status() != StatusCode::OK
            || response
                .content_length()
                .is_some_and(|len| len > limit as u64)
        {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if chunk.len() > limit - bytes.len() {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
        Some((response.headers().clone(), bytes))
    }

    /// Downstream bodies and request errors never leave this boundary.
    pub(crate) async fn post(
        &self,
        url: OutboundUrl,
        headers: HeaderMap,
        body: Vec<u8>,
    ) -> Option<StatusCode> {
        self.0
            .post(url.0)
            .headers(headers)
            .body(body)
            .send()
            .await
            .ok()
            .map(|response| response.status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_normalized_https_dns_destinations() {
        let url = OutboundUrl::parse("https://BÜCHER.Example.:8443/a?q=1").unwrap();
        assert_eq!(url.as_str(), "https://xn--bcher-kva.example:8443/a?q=1");
        assert_eq!(url.origin(), "https://bücher.example:8443");
        for invalid in [
            "",
            "http://example.com",
            "https:///example.com",
            "https://@example.com",
            "https://u:p@example.com",
            "https://example.com#",
            "https://example.com:0",
            "https://example.com:",
            "https://example.com:65536",
            "https://example.com\\a",
            "https://127.0.0.1.",
            "https://2130706433",
            "https://[::1]",
            "https://LOCALHOST.",
            "https://a.localhost",
            "https://a.local.",
            "https://a.INTERNAL",
            "https://host.example..",
            "https://example.com/a b",
            "https://example.com/\u{0085}",
            "https://example.com/\n",
        ] {
            assert!(OutboundUrl::parse(invalid).is_err(), "{invalid:?}");
        }
    }
}
