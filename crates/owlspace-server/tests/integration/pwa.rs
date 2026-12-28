use std::time::Duration;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use owlspace_server::{
    ServerBuilder, ServerConfig, ServerMode,
    config::{ConfigError, PayloadStorage, S3Storage, SecretSource, SecretValue},
    files::store::{DownloadOptions, DownloadTarget, ObjectStore, Preview},
    migrations::MigrationError,
};
use serde_json::Value;
use tower::ServiceExt;
use url::Url;

use super::common::postgres_migrated;

fn inline(value: &str) -> SecretSource {
    SecretSource::Inline(SecretValue::new(value.to_owned()))
}

async fn request(app: &Router, method: Method, path: &str, accept: &str) -> Response {
    app.clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::ACCEPT, accept)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn get(app: &Router, path: &str) -> Response {
    request(app, Method::GET, path, "text/html").await
}

async fn body(response: Response) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 256_000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn core_routes_verified_pwa_under_both_bases_without_shadowing_non_pwa_routes() {
    let Some((_db, url, _pool)) = postgres_migrated().await else {
        return;
    };
    for base in ["/", "/app/"] {
        let app = ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Core,
            database_url: Some(inline(&url)),
            pwa_base_path: base.into(),
            auth_local_signup_enabled: base == "/app/",
            ..ServerConfig::default()
        })
        .with_extension_routes(|_| Router::new().route("/ext/status", get_extension()))
        .build()
        .await
        .unwrap();
        let html = get(&app, &format!("{base}workspace/settings")).await;
        assert_eq!(html.status(), StatusCode::OK);
        assert_eq!(html.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(html.headers()[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(html.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let csp = html.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(csp.starts_with(
            "default-src 'none'; base-uri 'self'; script-src 'self'; style-src 'self'"
        ));
        assert!(csp.contains("connect-src 'self'; img-src 'self'; media-src 'self'"));
        assert!(csp.ends_with("frame-ancestors 'none'; form-action 'self'"));
        assert!(!csp.contains("unsafe-inline"));
        assert_eq!(html.headers()["x-robots-tag"], "noindex, nofollow");
        let login_path = format!("{base}login");
        let login = request(&app, Method::HEAD, &login_path, "text/html").await;
        assert_eq!(login.status(), StatusCode::OK);
        assert_eq!(login.headers()["x-robots-tag"], "noindex, nofollow");
        let index = body(html).await;
        assert!(index.contains(r#"name="robots" content="noindex, nofollow""#));
        assert_eq!(index.matches("<base ").count(), 1);
        assert!(index.contains(&format!("<base href=\"{base}\">\n    <script")));
        let src = index
            .split_once("src=\"./assets/")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0;
        let asset = get(&app, &format!("{base}assets/{src}")).await;
        assert_eq!(
            asset.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(asset.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(!asset.headers().contains_key("x-robots-tag"));
        let head = request(&app, Method::HEAD, &format!("{base}index.html"), "*/*").await;
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(body(head).await, "");
        let favicon = get(&app, &format!("{base}favicon.svg")).await;
        assert_eq!(favicon.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(favicon.headers()[header::CONTENT_TYPE], "image/svg+xml");
        let apple_icon = get(&app, &format!("{base}apple-touch-icon.png")).await;
        assert_eq!(apple_icon.status(), StatusCode::OK);
        assert_eq!(apple_icon.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(apple_icon.headers()[header::CONTENT_TYPE], "image/png");
        let bytes = to_bytes(apple_icon.into_body(), 100_000).await.unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let manifest = get(&app, &format!("{base}manifest.webmanifest")).await;
        assert_eq!(
            manifest.headers()[header::CONTENT_TYPE],
            "application/manifest+json"
        );
        assert_eq!(manifest.headers()[header::CACHE_CONTROL], "no-store");
        let manifest: Value = serde_json::from_str(&body(manifest).await).unwrap();
        for field in ["id", "start_url", "scope"] {
            assert_eq!(manifest[field], base);
        }
        assert_eq!(manifest["display"], "standalone");
        assert_eq!(
            manifest["display_override"],
            serde_json::json!(["window-controls-overlay"])
        );
        for field in ["background_color", "theme_color"] {
            assert_eq!(manifest[field], "#f4eee4");
        }
        assert_eq!(manifest["icons"][2]["purpose"], "maskable");
        for icon in manifest["icons"].as_array().unwrap() {
            let response = get(&app, icon["src"].as_str().unwrap()).await;
            assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
            let bytes = to_bytes(response.into_body(), 100_000).await.unwrap();
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        }
        let sw = get(&app, &format!("{base}sw.js")).await;
        assert_eq!(sw.headers()["service-worker-allowed"], base);
        assert_eq!(sw.headers()[header::CONTENT_TYPE], "application/javascript");
        assert_eq!(sw.headers()[header::CACHE_CONTROL], "no-store");
        assert!(
            !body(sw).await.contains("setAppBadge"),
            "only the authenticated app may update the badge count"
        );
        for relative in [
            "SHA256SUMS",
            "assets/missing",
            "missing.css",
            "api/missing",
            ".well-known/missing",
            "internal/missing",
            "healthz/no",
            "readyz/no",
            "reset-password/file.css",
        ] {
            assert_eq!(
                get(&app, &format!("{base}{relative}")).await.status(),
                StatusCode::NOT_FOUND,
                "{relative}"
            );
        }
        assert_eq!(
            get(
                &app,
                &format!(
                    "{base}reset-password/owls_reset_00000000-0000-0000-0000-000000000000.{}",
                    "A".repeat(43)
                )
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            request(
                &app,
                Method::GET,
                &format!("{base}workspace"),
                "application/json"
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&app, Method::POST, &format!("{base}workspace"), "*/*")
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        let extension = get(&app, "/ext/status").await;
        assert!(
            !extension
                .headers()
                .contains_key(header::CONTENT_SECURITY_POLICY)
        );
        assert_eq!(body(extension).await, "extension response");
        let capabilities: Value =
            serde_json::from_str(&body(get(&app, "/api/browser/capabilities").await).await)
                .unwrap();
        assert_eq!(capabilities["auth_local_signup"], base == "/app/");
        let machine: Value =
            serde_json::from_str(&body(get(&app, "/api/machine/capabilities").await).await)
                .unwrap();
        assert!(machine.get("auth_local_signup").is_none());
        if base == "/app/" {
            let redirect = get(&app, "/app?tab=one%20two").await;
            assert_eq!(redirect.status(), StatusCode::PERMANENT_REDIRECT);
            assert_eq!(redirect.headers()[header::LOCATION], "/app/?tab=one%20two");
            assert_eq!(get(&app, "/login").await.status(), StatusCode::NOT_FOUND);
        }
    }
}

fn get_extension() -> axum::routing::MethodRouter {
    axum::routing::get(|| async { "extension response" })
}

#[tokio::test]
async fn split_gateway_passes_pwa_responses_from_the_core() {
    let Some((_db, url, _pool)) = postgres_migrated().await else {
        return;
    };
    let secret = inline("pwa-gateway-test-only");
    let core = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Core,
        database_url: Some(inline(&url)),
        internal_shared_secret: Some(secret.clone()),
        pwa_base_path: "/app/".into(),
        ..ServerConfig::default()
    })
    .build()
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let core_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, core).await.unwrap() });
    let gateway = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Gateway,
        core_url: Some(core_url),
        internal_shared_secret: Some(secret),
        pwa_base_path: "/unused/".into(),
        ..ServerConfig::default()
    })
    .build()
    .await
    .unwrap();
    let redirect = get(&gateway, "/app?source=gateway").await;
    assert_eq!(redirect.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(redirect.headers()[header::LOCATION], "/app/?source=gateway");
    let html = get(&gateway, "/app/settings").await;
    assert!(html.headers().contains_key(header::CONTENT_SECURITY_POLICY));
    assert!(body(html).await.contains("<base href=\"/app/\">"));
    let sw = get(&gateway, "/app/sw.js").await;
    assert_eq!(sw.headers()["service-worker-allowed"], "/app/");
    assert_eq!(
        get(&gateway, "/unused/").await.status(),
        StatusCode::NOT_FOUND
    );
    server.abort();
}

#[tokio::test]
async fn pwa_csp_uses_the_download_host_boundary_and_presigned_get_disables_caching() {
    let Some((_db, url, _pool)) = postgres_migrated().await else {
        return;
    };
    let origin = Url::parse("https://app.example.test").unwrap();
    for (endpoint, rejected) in [
        ("https://APP.example.test.:9443/prefix", true),
        ("https://assets.example.test:8443", false),
        ("http://127.0.0.1:7070", false),
    ] {
        let endpoint = Url::parse(endpoint).unwrap();
        let output_origin = endpoint.origin().ascii_serialization();
        let app = ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Core,
            public_origin: origin.to_string(),
            database_url: Some(inline(&url)),
            storage: Some(PayloadStorage::S3(S3Storage {
                endpoint: endpoint.clone(),
                bucket: "space-files".into(),
                region: "us-east-1".into(),
                access_key: inline("test-key"),
                secret_key: inline("test-secret"),
            })),
            ..ServerConfig::default()
        })
        .build()
        .await;
        if rejected {
            assert!(matches!(
                app,
                Err(MigrationError::Config(
                    ConfigError::UnsafeStorageDownloadOrigin
                ))
            ));
        } else {
            let html = get(&app.unwrap(), "/").await;
            let csp = html.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap();
            assert!(csp.contains(&format!("connect-src 'self' {output_origin};")));
            assert!(csp.contains(&format!(
                "img-src 'self' {output_origin}; media-src 'self' {output_origin};"
            )));
        }
        let storage = ObjectStore::s3(
            endpoint,
            "space-files".into(),
            "us-east-1".into(),
            "test-key".into(),
            "test-secret".into(),
        )
        .unwrap();
        for preview in [
            None,
            Some(Preview {
                app_origin: &origin,
                content_type: "image/png",
            }),
        ] {
            let DownloadTarget::S3(signed) = storage
                .issue_download(
                    "00000000-0000-0000-0000-000000000001",
                    DownloadOptions {
                        ttl: Duration::from_secs(30),
                        content_disposition: "attachment",
                        preview,
                    },
                )
                .unwrap()
            else {
                panic!("expected a presigned S3 GET");
            };
            let query: std::collections::HashMap<_, _> = signed.query_pairs().collect();
            assert_eq!(query.get("response-cache-control").unwrap(), "no-store");
            assert_eq!(
                query.get("response-content-disposition").unwrap(),
                if preview.is_some() && !rejected {
                    "inline"
                } else {
                    "attachment"
                }
            );
        }
    }
}
