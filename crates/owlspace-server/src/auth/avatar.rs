use std::{net::IpAddr, time::Duration};

use axum::{
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use url::Url;
use uuid::Uuid;

use super::{AuthError, AuthService, Result, VerifiedSession};
use crate::{authority::workspace_authority_sql, config::ConfigError, outbound::OutboundUrl};

const LIMIT: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

pub(super) struct AvatarHosts(Vec<String>);

impl AvatarHosts {
    pub(super) const ENV: &str = "OWLSPACE_AVATAR_ALLOWED_HOSTS";

    pub(super) fn new(override_hosts: Option<&str>, origin: &Url) -> Result<Self> {
        let hosts = match override_hosts {
            Some(value) if value.trim().is_empty() => Vec::new(),
            Some(value) => value
                .split(',')
                .map(|raw| {
                    let host = raw.trim().to_ascii_lowercase();
                    let parsed = OutboundUrl::parse(&format!("https://{host}"))
                        .map_err(|_| ConfigError::InvalidEnv(Self::ENV))?;
                    if parsed
                        .as_str()
                        .strip_prefix("https://")
                        .and_then(|url| url.strip_suffix('/'))
                        != Some(host.as_str())
                    {
                        return Err(ConfigError::InvalidEnv(Self::ENV));
                    }
                    Ok(host)
                })
                .collect::<std::result::Result<Vec<_>, _>>()?,
            None => {
                let mut hosts = vec![
                    "avatars.githubusercontent.com".into(),
                    "lh3.googleusercontent.com".into(),
                ];
                if origin.scheme() == "https"
                    && let Some(host) = origin.domain()
                {
                    hosts.push(host.trim_end_matches('.').to_owned());
                }
                hosts
            }
        };
        Ok(Self(hosts))
    }

    fn allowed_url(&self, raw: &str) -> Option<Url> {
        let validated = OutboundUrl::parse(raw).ok()?;
        let url = Url::parse(validated.as_str()).ok()?;
        let host = url.domain()?;
        self.0.iter().any(|allowed| allowed == host).then_some(url)
    }

    pub(super) async fn snapshot(&self, picture_url: Option<&str>) -> AvatarUpdate {
        let Some(raw) = picture_url else {
            return AvatarUpdate::Clear;
        };
        let Some(url) = self.allowed_url(raw) else {
            return AvatarUpdate::Unavailable;
        };
        match tokio::time::timeout(TIMEOUT, download(&url)).await {
            Ok(Some((mime, bytes))) => AvatarUpdate::Image { mime, bytes },
            _ => AvatarUpdate::Unavailable,
        }
    }
}

async fn download(url: &Url) -> Option<(&'static str, Vec<u8>)> {
    let host = url.domain()?;
    let port = url.port_or_known_default()?;
    let addresses: Vec<_> = tokio::net::lookup_host((host, port)).await.ok()?.collect();
    if addresses.is_empty()
        || addresses
            .iter()
            .any(|address| !public_address(address.ip()))
    {
        return None;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .build()
        .ok()?;
    let mut response = client.get(url.clone()).send().await.ok()?;
    if response.status() != StatusCode::OK
        || response
            .content_length()
            .is_some_and(|len| len > LIMIT as u64)
    {
        return None;
    }
    let mut content_types = response.headers().get_all(header::CONTENT_TYPE).iter();
    let mime = match (content_types.next()?.as_bytes(), content_types.next()) {
        (b"image/png", None) => "image/png",
        (b"image/jpeg", None) => "image/jpeg",
        (b"image/webp", None) => "image/webp",
        _ => return None,
    };
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > LIMIT {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    matches_format(mime, &bytes).then_some((mime, bytes))
}

fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || matches!(
                    (a, b, c),
                    (0 | 224..=255, _, _) | (100, 64..=127, _) | (192, 0, 0) | (198, 18 | 19, _)
                ))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Only global unicast; exclude transition and special-purpose ranges within it.
            a & 0xe000 == 0x2000
                && !matches!((a, b), (0x2001, 0..=0x01ff | 0x0db8) | (0x2002 | 0x3fff, _))
        }
    }
}

fn matches_format(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    }
}

pub(super) enum AvatarUpdate {
    Unavailable,
    Clear,
    Image { mime: &'static str, bytes: Vec<u8> },
}

impl AvatarUpdate {
    /// The caller holds the subject and account fences for this accepted projection.
    pub(super) async fn apply(
        &self,
        db: &mut PgConnection,
        account: Uuid,
        fill_only: bool,
    ) -> Result<()> {
        let (mime, bytes, hash) = match self {
            Self::Unavailable => return Ok(()),
            Self::Clear if fill_only => return Ok(()),
            Self::Clear => (None, None, None),
            Self::Image { mime, bytes } => (
                Some(*mime),
                Some(bytes.as_slice()),
                Some(Sha256::digest(bytes)),
            ),
        };
        sqlx::query(
            "UPDATE accounts SET avatar_mime = $2, avatar_bytes = $3, avatar_sha256 = $4
            WHERE id = $1 AND (NOT $5 OR avatar_sha256 IS NULL)",
        )
        .bind(account)
        .bind(mime)
        .bind(bytes)
        .bind(hash.as_ref().map(AsRef::<[u8]>::as_ref))
        .bind(fill_only)
        .execute(db)
        .await?;
        Ok(())
    }
}

pub(crate) fn url(account: Uuid, hash: Option<&[u8]>) -> Option<String> {
    let tag = hex(hash?.get(..8)?);
    Some(format!("/api/browser/accounts/{account}/avatar?v={tag}"))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

/// Marks the only authenticated response that can be stored and revalidated privately.
#[derive(Clone)]
pub(super) struct PrivateAvatar;

pub(super) async fn get(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(account): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Response> {
    let mut tx = service.begin_read().await?;
    let actor = service.recheck_caller(&mut tx, &session).await?.account_id;
    let (bytes, mime, hash): (Vec<u8>, String, Vec<u8>) = sqlx::query_as(sqlx::AssertSqlSafe(format!(concat!(
        "SELECT target.avatar_bytes, target.avatar_mime, target.avatar_sha256 FROM accounts target
        WHERE target.id = $1 AND target.status = 'active' AND target.avatar_sha256 IS NOT NULL
          AND (target.id = $2 OR EXISTS (SELECT 1 FROM organization_members reader
              JOIN organization_members subject USING (organization_id)
              JOIN organizations org ON org.id = reader.organization_id
              WHERE reader.account_id = $2 AND subject.account_id = $1 AND reader.active AND subject.active
                AND (org.kind = 'fixed') = $3 AND reader.role IN ('owner', 'admin'))
            OR EXISTS (SELECT 1 FROM (",
        workspace_authority_sql!(@select "$2", "$3", ", w.organization_id, w.id", ""),
        ") access JOIN organization_members subject ON subject.organization_id = access.organization_id
              WHERE subject.account_id = $1 AND subject.active AND ({}) IS NOT NULL
                AND (subject.role IN ('owner', 'admin') OR EXISTS (SELECT 1 FROM members target_member
                  WHERE (target_member.organization_id, target_member.workspace_id, target_member.account_id)
                    = (access.organization_id, access.id, $1) AND target_member.active))))"
    ), crate::authority::human_reader_sql("access"))))
        .bind(account).bind(actor).bind(service.state.tenancy == owlspace_types::TenancyMode::SingleOrganization)
        .fetch_optional(&mut *tx).await?.ok_or(AuthError::NotFound)?;
    tx.commit().await?;

    let tag = format!("\"{}\"", hex(&hash));
    let unchanged = headers.get_all(header::IF_NONE_MATCH).iter().any(|value| {
        value.to_str().is_ok_and(|value| {
            value.split(',').map(str::trim).any(|candidate| {
                candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == tag
            })
        })
    });
    let mut builder = Response::builder()
        .header(header::ETAG, tag)
        .header(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        )
        .header(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        )
        .extension(PrivateAvatar);
    let body = if unchanged {
        builder = builder.status(StatusCode::NOT_MODIFIED);
        Body::empty()
    } else {
        builder = builder.header(header::CONTENT_TYPE, mime);
        Body::from(bytes)
    };
    builder.body(body).map_err(|_| AuthError::Internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_allowlist_and_public_address_policy() {
        let origin = Url::parse("https://auth.example.com").unwrap();
        let defaults = AvatarHosts::new(None, &origin).unwrap();
        for allowed in [
            "https://avatars.githubusercontent.com/a",
            "https://lh3.googleusercontent.com/p",
            "https://auth.example.com/a",
        ] {
            assert!(defaults.allowed_url(allowed).is_some());
        }
        for denied in [
            "http://auth.example.com/a",
            "https://user@auth.example.com/a",
            "https://auth.example.com.evil.com/a",
            "https://127.0.0.1/",
        ] {
            assert!(defaults.allowed_url(denied).is_none());
        }
        assert!(
            AvatarHosts::new(Some(""), &origin)
                .unwrap()
                .allowed_url("https://auth.example.com/a")
                .is_none()
        );
        let custom =
            AvatarHosts::new(Some("images.example.net, PROFILE.EXAMPLE.NET"), &origin).unwrap();
        assert!(
            custom
                .allowed_url("https://profile.example.net/a")
                .is_some()
        );
        assert!(custom.allowed_url("https://auth.example.com/a").is_none());
        assert!(AvatarHosts::new(Some("*.example.net"), &origin).is_err());
        for ip in [
            "0.0.0.0",
            "127.0.0.1",
            "169.254.169.254",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "100.64.0.1",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fc00::1",
        ] {
            assert!(!public_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2606:4700:4700::1111"] {
            assert!(public_address(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn avatar_formats_require_matching_magic() {
        assert!(matches_format("image/png", b"\x89PNG\r\n\x1a\n"));
        assert!(matches_format("image/jpeg", b"\xff\xd8\xff\xee"));
        assert!(matches_format("image/webp", b"RIFF\0\0\0\0WEBP"));
        assert!(!matches_format("image/png", b"<html>"));
        assert!(!matches_format("image/svg+xml", b"<svg/>"));
        assert!(!matches_format("image/webp", b"\xff\xd8\xff\xee"));
    }
}
