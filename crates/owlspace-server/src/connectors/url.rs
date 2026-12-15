use url::Url;

use crate::outbound::{OutboundUrl, RejectedUrl};

pub(super) fn parse(raw: &str, allow_private_http: bool) -> Result<String, RejectedUrl> {
    if !allow_private_http {
        return OutboundUrl::parse(raw).map(|url| url.as_str().to_owned());
    }
    if raw.len() > 2048
        || raw.contains('#')
        || raw
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(RejectedUrl);
    }
    let (_, rest) = raw.split_once("://").ok_or(RejectedUrl)?;
    let authority = rest.split(['/', '?']).next().ok_or(RejectedUrl)?;
    if authority.is_empty() || authority.contains('@') || authority.ends_with(':') {
        return Err(RejectedUrl);
    }
    let url = Url::parse(raw).map_err(|_| RejectedUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || url.port() == Some(0)
        || url.as_str().len() > 2048
    {
        return Err(RejectedUrl);
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn endpoint_policy() {
        for url in [
            "http://localhost:8423/mcp",
            "http://127.0.0.1/mcp",
            "https://[::1]/mcp",
            "https://custom.internal/mcp",
        ] {
            assert!(parse(url, true).is_ok(), "{url}");
            assert!(parse(url, false).is_err(), "{url}");
        }
        for url in [
            "https:///path",
            "https://x:0",
            "https://@x",
            "https://u:p@x",
            "https://x/#",
            "https://x/with space",
            "https://x/\t",
            "https://x\\path",
            "http://x:",
        ] {
            assert!(parse(url, true).is_err(), "{url}");
            assert!(parse(url, false).is_err(), "{url}");
        }
        assert!(parse("https://mcp.example.org/path", false).is_ok());
    }
}
