//! The Core's verified, relocatable embedded PWA.

use std::{
    future::{Ready, ready},
    sync::Arc,
};

use axum::{
    Json,
    body::Body,
    extract::Request,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;
use serde_json::json;
use url::Url;

use crate::{
    ServerConfig,
    config::{ConfigError, PayloadStorage, normalize_pwa_base_path},
    files::store::isolated_host,
    migrations::MigrationError,
    pwa_integrity as integrity,
};

#[derive(RustEmbed)]
#[folder = "$OUT_DIR/pwa"]
struct Asset;

const SUMS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pwa-sha256sums.txt"));
const RESERVED: &[&str] = &["api", ".well-known", "internal", "healthz", "readyz"];

pub(crate) struct Pwa {
    base: String,
    index: String,
    csp: HeaderValue,
}

impl Pwa {
    pub(crate) fn load(config: &ServerConfig) -> Result<Self, MigrationError> {
        Self::from_embedded(config, SUMS)
    }

    fn from_embedded(config: &ServerConfig, sums: &[u8]) -> Result<Self, MigrationError> {
        verify_embedded(sums).map_err(MigrationError::Pwa)?;
        let base = normalize_pwa_base_path(&config.pwa_base_path)?;
        let index = Asset::get("index.html")
            .ok_or_else(|| MigrationError::Pwa("missing index.html".into()))?;
        let mut index = String::from_utf8(index.data.into_owned())
            .map_err(|_| MigrationError::Pwa("index.html must be UTF-8".into()))?;
        let insertion = index
            .split_once("<head>")
            .and_then(|(before, tail)| {
                let head = tail.split_once("</head>")?.0;
                let relative = head.find("=\"./")?;
                let start = head[..relative].rfind('<')?;
                (!head.contains("<base")).then_some(before.len() + "<head>".len() + start)
            })
            .ok_or_else(|| {
                MigrationError::Pwa(
                    "index.html requires a relative URL in its head and no existing base element"
                        .into(),
                )
            })?;
        index.insert_str(insertion, &format!("<base href=\"{base}\">\n    "));
        Ok(Self {
            base,
            index,
            csp: content_security_policy(config)?,
        })
    }

    pub(crate) fn handler(self) -> impl Fn(Request) -> Ready<Response> + Clone {
        let app = Arc::new(self);
        move |request| ready(app.serve(&request))
    }

    fn serve(&self, request: &Request) -> Response {
        let path = request.uri().path();
        if !matches!(*request.method(), Method::GET | Method::HEAD)
            || RESERVED
                .iter()
                .any(|prefix| in_namespace(path.trim_start_matches('/'), prefix))
        {
            return StatusCode::NOT_FOUND.into_response();
        }
        if self.base != "/" && path == self.base.trim_end_matches('/') {
            let location = request.uri().query().map_or_else(
                || self.base.clone(),
                |query| format!("{}?{query}", self.base),
            );
            return (
                StatusCode::PERMANENT_REDIRECT,
                [(header::LOCATION, location)],
            )
                .into_response();
        }
        let Some(relative) = path.strip_prefix(&self.base) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok(relative) = percent_encoding::percent_decode_str(relative).decode_utf8() else {
            return StatusCode::NOT_FOUND.into_response();
        };
        if RESERVED
            .iter()
            .any(|prefix| in_namespace(&relative, prefix))
            || relative.rsplit('/').next() == Some(integrity::SUMS)
        {
            return StatusCode::NOT_FOUND.into_response();
        }
        let mut response = match relative.as_ref() {
            "index.html" => self.html(),
            "manifest.webmanifest" => self.manifest(),
            path => {
                if let Some(file) = integrity::valid_path(path)
                    .then(|| Asset::get(path))
                    .flatten()
                {
                    let kind = content_type(path);
                    let cache = if path == "sw.js" || kind == "text/html; charset=utf-8" {
                        "no-store"
                    } else if fingerprinted(path) {
                        "public, max-age=31536000, immutable"
                    } else {
                        "no-cache"
                    };
                    let mut response = (
                        [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache)],
                        file.data,
                    )
                        .into_response();
                    if path == "sw.js" {
                        response.headers_mut().insert(
                            "service-worker-allowed",
                            self.base
                                .parse()
                                .expect("normalized base is a header value"),
                        );
                    }
                    if kind == "text/html; charset=utf-8" {
                        response
                            .headers_mut()
                            .insert(header::CONTENT_SECURITY_POLICY, self.csp.clone());
                    }
                    response
                } else if in_namespace(path, "assets")
                    || looks_like_asset(path)
                    || !(path.is_empty() || integrity::valid_path(path.trim_end_matches('/')))
                    || !accepts_html(request.headers())
                {
                    return StatusCode::NOT_FOUND.into_response();
                } else {
                    self.html()
                }
            }
        };
        response.headers_mut().insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        response.headers_mut().insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        if response
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|value| value == "text/html; charset=utf-8")
        {
            response.headers_mut().insert(
                "x-robots-tag",
                HeaderValue::from_static("noindex, nofollow"),
            );
        }
        if request.method() == Method::HEAD {
            *response.body_mut() = Body::empty();
        }
        response
    }

    fn html(&self) -> Response {
        (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/html; charset=utf-8"),
                ),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                (header::CONTENT_SECURITY_POLICY, self.csp.clone()),
                (header::VARY, HeaderValue::from_static("Accept")),
            ],
            self.index.clone(),
        )
            .into_response()
    }

    fn manifest(&self) -> Response {
        let icon = |size, path: &str, purpose| {
            json!({
                "src": format!("{}{path}", self.base), "sizes": size, "type": "image/png", "purpose": purpose
            })
        };
        (
            [
                (header::CONTENT_TYPE, "application/manifest+json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            Json(json!({
                "id": self.base, "start_url": self.base, "scope": self.base,
                "name": "OwlSpace", "short_name": "OwlSpace", "display": "standalone",
                "display_override": ["window-controls-overlay"],
                "background_color": "#f4eee4", "theme_color": "#f4eee4",
                "icons": [
                    icon("192x192", "icon-192.png", "any"),
                    icon("512x512", "icon-512.png", "any"),
                    icon("512x512", "icon-maskable-512.png", "maskable")
                ]
            })),
        )
            .into_response()
    }
}

fn verify_embedded(sums: &[u8]) -> Result<(), String> {
    let checksums = integrity::parse(sums)?;
    let mut paths: Vec<_> = Asset::iter().collect();
    paths.sort_unstable();
    if !paths
        .iter()
        .map(AsRef::as_ref)
        .eq(checksums.keys().copied())
    {
        return Err("embedded file set differs from SHA256SUMS".into());
    }
    for (path, digest) in checksums {
        let file = Asset::get(path).ok_or_else(|| format!("missing embedded file: {path}"))?;
        integrity::verify(path, &file.data, digest)?;
    }
    Ok(())
}

fn looks_like_asset(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    // The existing reset contract uses a UUID and base64url token separated by a dot.
    if path
        .strip_prefix("reset-password/")
        .is_some_and(crate::auth::is_password_reset_token)
    {
        return false;
    }
    path.rsplit('/')
        .next()
        .is_some_and(|last| last.contains('.'))
}

fn in_namespace(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn accepts_html(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| {
            value.split(',').any(|range| {
                let mut parameters = range.split(';').map(str::trim);
                let Some(media) = parameters.next() else {
                    return false;
                };
                (media.eq_ignore_ascii_case("text/html") || media == "*/*")
                    && !parameters.any(|parameter| {
                        parameter.split_once('=').is_some_and(|(name, value)| {
                            name.trim().eq_ignore_ascii_case("q")
                                && value.trim().parse::<f32>().ok() == Some(0.0)
                        })
                    })
            })
        })
}

fn fingerprinted(path: &str) -> bool {
    let Some((stem, _)) = path
        .strip_prefix("assets/")
        .and_then(|file| file.rsplit_once('.'))
    else {
        return false;
    };
    let stem = stem.as_bytes();
    stem.len() > 9
        && stem[stem.len() - 9] == b'-'
        && stem[stem.len() - 8..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(byte))
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn content_security_policy(config: &ServerConfig) -> Result<HeaderValue, ConfigError> {
    let mut connect = String::new();
    let mut media = "";
    if let Some(PayloadStorage::S3(s3)) = &config.storage {
        let app_origin = Url::parse(&config.public_origin)
            .map_err(|_| ConfigError::InvalidEnv("OWLSPACE_PUBLIC_ORIGIN"))?;
        if !matches!(s3.endpoint.scheme(), "http" | "https") || s3.endpoint.host_str().is_none() {
            return Err(ConfigError::InvalidEnv("OWLSPACE_STORAGE_S3_ENDPOINT"));
        }
        connect = format!(" {}", s3.endpoint.origin().ascii_serialization());
        if s3
            .endpoint
            .host_str()
            .zip(app_origin.host_str())
            .is_some_and(|(s3, app)| isolated_host(s3, app))
        {
            media = &connect;
        }
    }
    format!("default-src 'none'; base-uri 'self'; script-src 'self'; style-src 'self'; font-src 'self'; worker-src 'self'; manifest-src 'self'; connect-src 'self'{connect}; img-src 'self'{media}; media-src 'self'{media}; object-src 'none'; frame-ancestors 'none'; form-action 'self'")
        .parse().map_err(|_| ConfigError::InvalidEnv("OWLSPACE_STORAGE_S3_ENDPOINT"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_rejects_an_embedded_hash_mismatch() {
        let config = ServerConfig::default();
        assert!(Pwa::load(&config).is_ok());
        let mut tampered = SUMS.to_vec();
        tampered[0] = if tampered[0] == b'0' { b'1' } else { b'0' };
        assert!(
            matches!(Pwa::from_embedded(&config, &tampered), Err(MigrationError::Pwa(message)) if message.contains("SHA-256 mismatch"))
        );
    }
}
