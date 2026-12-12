use super::*;
use std::{
    io::Read as _,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    task::JoinHandle,
    time,
};

fn filename(version: &str, target: &str) -> String {
    let ext = if target.ends_with("windows-msvc") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("owlspace-{version}-{target}.{ext}")
}

fn valid_metadata(archive: &[u8]) -> (String, Vec<u8>, Vec<u8>) {
    let target = release_target();
    let name = filename("1.2.3", &target);
    let hash = hex::encode(Sha256::digest(archive));
    let manifest = serde_json::to_vec(&serde_json::json!({"version":"1.2.3", "target":target, "archive_name":name, "sha256":hash, "min_from":"0.1.0", "breaking":false})).unwrap();
    let sums = format!("{hash}  {name}\n").into_bytes();
    (name, manifest, sums)
}

#[test]
fn manifest_binds_target_name_digest_and_upgrade_gates() {
    let (name, bytes, sums) = valid_metadata(b"archive");
    let target = release_target();
    let parsed = parse_manifest(&bytes, &target).unwrap();
    assert_eq!(parsed.archive, name);
    assert_eq!(parsed.update.min_from.unwrap(), Version::new(0, 1, 0));
    assert!(parse_manifest(&bytes, "not-a-release-target").is_err());
    assert_eq!(checksum(&sums, &name).unwrap(), parsed.sha);
    assert!(checksum(&[sums.clone(), sums].concat(), &name).is_err());
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (key, invalid) in [
        ("archive_name", "../malicious"),
        ("sha256", "not-sha256"),
        ("version", "1.2.3+invalid-tag-suffix"),
        ("min_from", "invalid-floor"),
    ] {
        let before = value[key].clone();
        value[key] = invalid.into();
        assert!(parse_manifest(&serde_json::to_vec(&value).unwrap(), &target).is_err());
        value[key] = before;
    }
    let multi = serde_json::json!({"version":"1.2.3", "breaking":true, "min_auto_upgrade_from":"0.1.0", "targets":[value.clone()]});
    assert!(
        parse_manifest(&serde_json::to_vec(&multi).unwrap(), &target)
            .unwrap()
            .update
            .breaking
    );
    let duplicate = serde_json::json!({"version":"1.2.3", "targets":[value.clone(), value]});
    assert!(parse_manifest(&serde_json::to_vec(&duplicate).unwrap(), &target).is_err());
}

#[test]
fn routing_pins_sources_prioritizes_override_and_rejects_unsafe_urls() {
    let auto = Settings::default();
    assert!(matches!(
        Endpoint::route(&auto, false).unwrap(),
        (Endpoint::GitHub, None)
    ));
    assert!(matches!(
        Endpoint::route(&auto, true).unwrap(),
        (
            Endpoint::Mirror(_, Some(Source::Cdn)),
            Some(Endpoint::GitHub)
        )
    ));
    let cdn = Settings {
        source: Source::Cdn,
        ..Settings::default()
    };
    assert!(matches!(
        Endpoint::route(&cdn, true).unwrap(),
        (Endpoint::Mirror(_, Some(Source::Cdn)), None)
    ));
    let github = Settings {
        source: Source::Github,
        ..Settings::default()
    };
    assert!(matches!(
        Endpoint::route(&github, true).unwrap(),
        (Endpoint::GitHub, None)
    ));
    let custom = Settings {
        base_url: Some("http://127.0.0.1:8081/fixture".into()),
        ..github
    };
    let (endpoint, fallback) = Endpoint::route(&custom, true).unwrap();
    assert!(fallback.is_none());
    assert_eq!(
        endpoint.url(MANIFEST, None).unwrap().as_str(),
        "http://127.0.0.1:8081/fixture/release-manifest.json"
    );
    assert!(valid_mirror("http://[::1]/mirror").is_ok());
    for rejected in [
        "http://elsewhere.invalid/",
        "https://user:secret@example.com/",
        "https://example.com/?query=secret",
        "file:///tmp/asset",
        "https://example.com/#fragment",
    ] {
        assert!(matches!(valid_mirror(rejected), Err(Error::MirrorUrl)));
    }
    for rejected in [
        "http://release-assets.githubusercontent.com/1",
        "https://release-assets.githubusercontent.com:1234/1",
        "https://evil.invalid/file",
        "https://github.com/untrusted/untrusted/releases/download/v1/file",
        "https://user@objects.githubusercontent.com/1",
    ] {
        assert!(
            !github_redirect(&Url::parse(rejected).unwrap()),
            "{rejected}"
        );
    }
    for allowed in [
        "https://release-assets.githubusercontent.com/asset?signature=value",
        "https://objects.githubusercontent.com/1",
        "https://github.com/owlfoundry/owlspace/releases/download/v1/file",
    ] {
        assert!(github_redirect(&Url::parse(allowed).unwrap()), "{allowed}");
    }
}

struct Fixture {
    endpoint: Endpoint,
    requests: Arc<Mutex<Vec<String>>>,
    server: JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Fixture {
    async fn start(replies: Vec<(u16, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Endpoint::Mirror(
            mirror_url(&format!("http://{}", listener.local_addr().unwrap())).unwrap(),
            None,
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        let server = tokio::spawn(async move {
            for (status, body) in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut headers = Vec::new();
                loop {
                    headers.push(stream.read_u8().await.unwrap());
                    if headers.ends_with(b"\r\n\r\n") {
                        break;
                    }
                    assert!(headers.len() < 8192);
                }
                log.lock()
                    .unwrap()
                    .push(String::from_utf8(headers).unwrap());
                stream.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
                stream.write_all(&body).await.unwrap();
            }
        });
        Self {
            endpoint,
            requests,
            server,
        }
    }
}

#[tokio::test]
async fn fixture_requires_dual_verification_and_sends_no_credentials() {
    let bytes = b"archive bytes";
    let (name, manifest, sums) = valid_metadata(bytes);
    let fixture = Fixture::start(vec![
        (200, manifest.clone()),
        (200, sums.clone()),
        (200, bytes.to_vec()),
    ])
    .await;
    let mut archive = fetch_from(&fixture.endpoint, &|_| true)
        .await
        .unwrap()
        .archive
        .unwrap();
    std::io::Seek::rewind(&mut archive).unwrap();
    let mut actual = Vec::new();
    archive.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, bytes);
    let headers = fixture.requests.lock().unwrap().clone();
    for (request, path) in headers.iter().zip([MANIFEST, SUMS, &name]) {
        assert!(
            request.starts_with(&format!("GET /{path} HTTP/1.1\r\n")),
            "{request}"
        );
        let lower = request.to_ascii_lowercase();
        assert!(!lower.contains("authorization:"));
        assert!(!lower.contains("cookie:"));
    }
    let bad = Fixture::start(vec![
        (200, manifest),
        (200, sums),
        (200, b"tampered".to_vec()),
    ])
    .await;
    assert!(
        matches!(fetch_from(&bad.endpoint, &|_| true).await, Err(Error::ReleaseVersion { error, .. }) if matches!(*error, Error::Checksum))
    );
}

#[tokio::test]
async fn fallback_only_restarts_after_transport_failure() {
    let (_, manifest, sums) = valid_metadata(b"archive");
    let fallback = Fixture::start(vec![(200, manifest.clone()), (200, sums)]).await;
    let unavailable = Fixture::start(vec![(503, vec![])]).await;
    time::timeout(
        Duration::from_secs(5),
        fetch_with_fallback(&unavailable.endpoint, Some(&fallback.endpoint), &|_| false),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fallback.requests.lock().unwrap().len(), 2);
    for replies in [
        vec![(200, b"invalid manifest".to_vec())],
        vec![(200, manifest), (200, b"bad checksum".to_vec())],
        vec![(404, vec![])],
        vec![(302, vec![])],
    ] {
        let broken = Fixture::start(replies).await;
        let fallback = Fixture::start(Vec::new()).await;
        assert!(
            time::timeout(
                Duration::from_secs(5),
                fetch_with_fallback(&broken.endpoint, Some(&fallback.endpoint), &|_| true)
            )
            .await
            .unwrap()
            .is_err()
        );
        assert!(fallback.requests.lock().unwrap().is_empty());
    }
}
