use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
};

use owlspace_types::skills::{SkillFileContent, SkillSummary};
use serde_json::{Value, json};

use super::*;
use crate::state::{ProfileAlias, ProfileState, StateHome, integrations::IntegrationSelection};

const ORG: Uuid = Uuid::from_u128(1);
const WORKSPACE: Uuid = Uuid::from_u128(2);
const AGENT: Uuid = Uuid::from_u128(3);
const SKILL: Uuid = Uuid::from_u128(4);
const PERSONAL: Uuid = Uuid::from_u128(5);

fn profile() -> (tempfile::TempDir, ProfileState, ProfileAlias, Uuid) {
    let temp = tempfile::tempdir().unwrap();
    let home = StateHome::open(temp.path().canonicalize().unwrap().join("state")).unwrap();
    let alias = "test".parse().unwrap();
    let profile = home
        .create_trial_profile(
            &alias,
            "http://127.0.0.1",
            ORG,
            WORKSPACE,
            AGENT,
            Secret::new("owls_agent_fixture".into()),
        )
        .unwrap();
    let state = home.profile(&alias).unwrap();
    (temp, state, alias, profile.installation_id)
}

fn package(id: Uuid, scope: SkillScope, text: &str, binary: bool) -> SkillDetail {
    let mut raw = BTreeMap::from([("SKILL.md".into(), text.as_bytes().to_vec())]);
    if binary {
        raw.insert("assets/data.bin".into(), vec![0, 255]);
    }
    SkillDetail {
        summary: SkillSummary {
            id,
            scope,
            slug: "same".into(),
            description: "test".into(),
            revision: 1,
            digest: digest(&raw).unwrap(),
            total_bytes: 0,
            file_count: i32::try_from(raw.len()).unwrap(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
        },
        files: raw
            .into_iter()
            .map(|(path, bytes)| {
                let (content, encoding) = match String::from_utf8(bytes) {
                    Ok(text) => (text, SkillFileEncoding::Utf8),
                    Err(error) => (
                        STANDARD.encode(error.into_bytes()),
                        SkillFileEncoding::Base64,
                    ),
                };
                SkillFileContent {
                    path,
                    content,
                    encoding,
                }
            })
            .collect(),
    }
}

fn mock(mut responses: Vec<(String, Value)>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        while !responses.is_empty() {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
            }
            let request = String::from_utf8(bytes).unwrap();
            let index = responses.iter().position(|(tail, _)| request.starts_with(&format!("GET /api/machine/organizations/{ORG}/workspaces/{WORKSPACE}/skills{tail} HTTP/1.1\r\n")))
                .unwrap_or_else(|| panic!("unexpected Skills request: {request}"));
            assert!(request.contains("authorization: Bearer owls_machine_fixture\r\n"));
            let (_, response) = responses.remove(index);
            let body = response.to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    (origin, server)
}

fn source(origin: &str) -> SkillSource {
    SkillSource {
        client: OwlSpaceClient::new(origin).unwrap(),
        org: ORG,
        workspace: WORKSPACE,
        token: Secret::new("owls_machine_fixture".into()),
        delivery_id: None,
    }
}

fn listed(details: &[&SkillDetail]) -> (String, Value) {
    (
        String::new(),
        json!({"items": details.iter().map(|detail| &detail.summary).collect::<Vec<_>>()}),
    )
}

fn detail(package: &SkillDetail) -> (String, Value) {
    (format!("/{}", package.summary.id), json!(package))
}

fn entry(skill: &SkillDetail) -> DeliverySkillEntry {
    DeliverySkillEntry {
        scope: skill.summary.scope,
        slug: skill.summary.slug.clone(),
        digest: skill.summary.digest.clone(),
        description: skill.summary.description.clone(),
    }
}

#[tokio::test]
async fn sync_skips_unchanged_packages_and_replaces_and_prunes_only_its_cache() {
    let (_temp, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    target
        .install(Some(&IntegrationSelection {
            harness: "claude".into(),
            channel: "headless-stream".into(),
            exec: None,
        }))
        .unwrap();
    let root = target.root(false).unwrap().unwrap();
    let builtin = root.join("skills/owlspace/SKILL.md");
    let embedded = fs::read(&builtin).unwrap();
    let workspace = package(SKILL, SkillScope::Workspace, "old", true);
    let personal = package(PERSONAL, SkillScope::Personal, "personal", false);
    let updated = package(SKILL, SkillScope::Workspace, "new", false);
    let (origin, server) = mock(vec![
        listed(&[&workspace, &personal]),
        detail(&workspace),
        detail(&personal),
        listed(&[&workspace, &personal]),
        listed(&[&updated]),
        detail(&updated),
    ]);
    let report = target.sync_skills(source(&origin), false).await.unwrap();
    assert_eq!((report.synced, report.unchanged, report.removed), (2, 0, 0));
    let ws_dir = report.workspace_dir.unwrap();
    let personal_dir = report.personal_dir.unwrap();
    let ws = ws_dir.join(SKILL_DIR).join("same");
    let personal_path = personal_dir.join(SKILL_DIR).join("same/SKILL.md");
    assert_eq!(fs::read(ws.join("assets/data.bin")).unwrap(), [0, 255]);
    assert_eq!(fs::read_to_string(&personal_path).unwrap(), "personal");
    let manifest_path = root.join("synced-skills/manifest.json");
    let before = [&manifest_path, &ws.join("SKILL.md"), &personal_path]
        .map(|path| path.metadata().unwrap().modified().unwrap());
    let hits = target
        .delivery_skills(&[entry(&workspace)], || {
            panic!("delivery cache hit performed HTTP")
        })
        .await
        .unwrap();
    assert_eq!(hits.workspace_dir, Some(ws_dir));
    assert!(hits.personal_dir.is_none());
    assert!(personal_path.exists());
    assert!(matches!(
        storage::lock(&root.join("synced-skills/sync.lock")),
        Err(StateError::Locked)
    ));
    drop(hits);
    assert!(
        target
            .delivery_skills(&[], || panic!("empty delivery performed HTTP"))
            .await
            .unwrap()
            .is_empty()
    );
    let unchanged = target.sync_skills(source(&origin), false).await.unwrap();
    assert_eq!(
        (unchanged.synced, unchanged.unchanged, unchanged.removed),
        (0, 2, 0)
    );
    assert_eq!(
        before,
        [&manifest_path, &ws.join("SKILL.md"), &personal_path].map(|path| path
            .metadata()
            .unwrap()
            .modified()
            .unwrap())
    );
    let report = target.sync_skills(source(&origin), false).await.unwrap();
    server.join().unwrap();
    assert_eq!((report.synced, report.unchanged, report.removed), (1, 0, 1));
    assert_eq!(fs::read_to_string(ws.join("SKILL.md")).unwrap(), "new");
    assert!(!ws.join("assets").exists());
    assert!(!personal_path.exists());
    let manifest: Manifest = serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    assert_eq!(manifest.workspace["same"].digest, updated.summary.digest);
    assert!(manifest.personal.is_empty());
    assert_eq!(fs::read(builtin).unwrap(), embedded);
    assert!(!target.inspect().unwrap().skill_drifted);
    assert!(
        state
            .integration(&alias, installation, WORKSPACE, Uuid::nil())
            .root(false)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn traversal_detail_is_rejected_before_any_package_is_published() {
    let (_temp, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    let mut bad = package(SKILL, SkillScope::Workspace, "test", false);
    bad.files.push(SkillFileContent {
        path: "../escape".into(),
        content: "bad".into(),
        encoding: SkillFileEncoding::Utf8,
    });
    let (origin, server) = mock(vec![listed(&[&bad]), detail(&bad)]);
    assert!(matches!(
        target.sync_skills(source(&origin), false).await,
        Err(StateError::UnsafePath)
    ));
    server.join().unwrap();
    let dir = target
        .root(false)
        .unwrap()
        .unwrap()
        .join("synced-skills/workspace")
        .join(SKILL_DIR);
    assert!(!dir.join("same").exists());
    assert!(!dir.join("escape").exists());
}

#[tokio::test]
async fn legacy_partial_personal_catalog_upserts_and_full_sync_prunes() {
    let (_temp, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    let workspace = package(SKILL, SkillScope::Workspace, "workspace", false);
    let mut removed_workspace = package(Uuid::new_v4(), SkillScope::Workspace, "old", false);
    removed_workspace.summary.slug = "removed".into();
    let personal: Vec<_> = (0..100)
        .map(|index| {
            let mut detail = package(Uuid::new_v4(), SkillScope::Personal, "personal", false);
            detail.summary.slug = format!("personal-{index:03}");
            detail
        })
        .collect();
    let all: Vec<_> = [&workspace, &removed_workspace]
        .into_iter()
        .chain(&personal)
        .collect();
    let (origin, server) = mock(
        std::iter::once(listed(&all))
            .chain(all.iter().map(|skill| detail(skill)))
            .collect(),
    );
    let initial = target.sync_skills(source(&origin), false).await.unwrap();
    server.join().unwrap();
    let removed_path = initial
        .workspace_dir
        .unwrap()
        .join(SKILL_DIR)
        .join("removed");
    let personal_dir = initial.personal_dir.unwrap().join(SKILL_DIR);
    let unlisted_path = personal_dir.join("personal-099");
    assert!(removed_path.exists() && unlisted_path.exists());

    let mut updated = package(
        personal[0].summary.id,
        SkillScope::Personal,
        "updated",
        false,
    );
    updated.summary.slug.clone_from(&personal[0].summary.slug);
    let full: Vec<_> = [&workspace, &updated]
        .into_iter()
        .chain(&personal[1..99])
        .collect();
    let projection: Vec<_> = full.iter().map(|skill| entry(skill)).collect();
    let (origin, server) = mock(vec![listed(&full), detail(&updated), listed(&full)]);
    let mounted = target
        .delivery_skills(&projection, || Ok(source(&origin)))
        .await
        .unwrap();
    assert!(mounted.workspace_dir.is_some());
    assert!(mounted.personal_dir.is_none());
    assert!(unlisted_path.exists());
    assert!(!removed_path.exists());
    let updated_path = personal_dir.join("personal-000/SKILL.md");
    assert_eq!(fs::read_to_string(updated_path).unwrap(), "updated");
    drop(mounted);

    let reconciled = target.sync_skills(source(&origin), false).await.unwrap();
    assert_eq!(reconciled.removed, 1);
    assert!(!unlisted_path.exists());
    server.join().unwrap();
    let exact = target
        .delivery_skills(&projection, || panic!("unexpected download"))
        .await
        .unwrap();
    assert!(exact.personal_dir.is_some());
}

#[tokio::test]
async fn cold_sync_downloads_concurrently_without_holding_the_cache_lock() {
    concurrent_cold_sync(false).await;
}

#[tokio::test]
async fn cold_sync_does_not_publish_over_a_newer_cache_snapshot() {
    concurrent_cold_sync(true).await;
}

async fn request(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, String) {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let (mut socket, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(&mut socket);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let path = line.split_whitespace().nth(1).unwrap().to_owned();
    line.clear();
    while reader.read_line(&mut line).await.unwrap() != 0 && line != "\r\n" {
        line.clear();
    }
    (socket, path)
}

async fn reply(mut socket: tokio::net::TcpStream, body: Value) {
    use tokio::io::AsyncWriteExt;

    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn full_sync_does_not_prune_skills_published_while_the_catalog_is_in_flight() {
    let (_temp, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    let root = target.root(true).unwrap().unwrap().join("synced-skills");
    storage::private_dir(&root).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = async {
        let (socket, path) = request(&listener).await;
        assert!(path.ends_with("/skills"));
        // A second writer publishes after the server has read the (empty) catalog.
        let lock = storage::lock(&root.join("sync.lock")).unwrap();
        seed_newer_snapshot(&root);
        drop(lock);
        reply(socket, json!({"items": []})).await;
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(target.sync_skills(source(&origin), false), server)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(StateError::Locked)));
    assert_eq!(
        fs::read_to_string(root.join("workspace").join(SKILL_DIR).join("new/SKILL.md")).unwrap(),
        "newer"
    );
}

async fn concurrent_cold_sync(publish_newer: bool) {
    use tokio::{
        net::TcpListener,
        time::{Duration, timeout},
    };

    let (_temp, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    let packages: Vec<_> = (0..DOWNLOAD_CONCURRENCY)
        .map(|index| {
            let mut skill = package(Uuid::new_v4(), SkillScope::Workspace, "content", false);
            skill.summary.slug = format!("skill-{index}");
            skill
        })
        .collect();
    let entries: Vec<_> = packages.iter().map(entry).collect();
    let root = target.root(true).unwrap().unwrap().join("synced-skills");
    let lock_path = root.join("sync.lock");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = async {
        let (catalog_request, path) = request(&listener).await;
        assert!(path.ends_with("/skills"));
        // Credential discovery/list and detail requests all happen without the lock.
        drop(storage::lock(&lock_path).unwrap());
        reply(
            catalog_request,
            listed(&packages.iter().collect::<Vec<_>>()).1,
        )
        .await;
        let mut pending = Vec::new();
        for _ in 0..DOWNLOAD_CONCURRENCY {
            pending.push(request(&listener).await);
        }
        let lock = storage::lock(&lock_path).unwrap();
        if publish_newer {
            seed_newer_snapshot(&root);
        }
        drop(lock);
        for (socket, path) in pending {
            let id = Uuid::parse_str(path.rsplit('/').next().unwrap()).unwrap();
            let detail = packages
                .iter()
                .find(|skill| skill.summary.id == id)
                .unwrap();
            reply(socket, json!(detail)).await;
        }
    };
    let (mounted, ()) = timeout(Duration::from_secs(10), async {
        tokio::join!(
            target.delivery_skills(&entries, || Ok(source(&origin))),
            server
        )
    })
    .await
    .unwrap();
    if publish_newer {
        assert!(matches!(mounted, Err(StateError::Locked)));
        let dir = root.join("workspace").join(SKILL_DIR);
        assert_eq!(
            fs::read_to_string(dir.join("new/SKILL.md")).unwrap(),
            "newer"
        );
        assert_eq!(dir.read_dir().unwrap().count(), 1);
        return;
    }
    let mounted = mounted.unwrap();
    assert_eq!(
        mounted
            .workspace_dir
            .as_ref()
            .unwrap()
            .join(SKILL_DIR)
            .read_dir()
            .unwrap()
            .count(),
        DOWNLOAD_CONCURRENCY
    );
    assert!(matches!(storage::lock(&lock_path), Err(StateError::Locked)));
}

fn seed_newer_snapshot(root: &Path) {
    let mut detail = package(Uuid::new_v4(), SkillScope::Workspace, "newer", false);
    detail.summary.slug = "new".into();
    let id = detail.summary.id;
    let expected = detail.summary.digest.clone();
    let files = decode_package(&expected, detail).unwrap();
    let mut stage = stage_package(root, files).unwrap();
    let dir = skill_dir(root, SkillScope::Workspace, true)
        .unwrap()
        .unwrap();
    install(&dir.join("new"), &mut stage).unwrap();
    let mut manifest = Manifest::default();
    manifest.workspace.insert(
        "new".into(),
        Entry {
            id,
            digest: expected,
        },
    );
    write_manifest(&root.join("manifest.json"), &manifest).unwrap();
}

#[test]
fn package_limits_apply_to_decoded_files_and_bytes() {
    fn decode(sizes: &[usize]) -> StateResult<BTreeMap<String, Vec<u8>>> {
        let mut detail = package(SKILL, SkillScope::Workspace, "", false);
        let files: BTreeMap<_, _> = sizes
            .iter()
            .enumerate()
            .map(|(index, &size)| {
                let path = if index == 0 {
                    "SKILL.md".into()
                } else {
                    format!("file-{index}")
                };
                (path, vec![0; size])
            })
            .collect();
        detail.summary.digest = digest(&files).unwrap();
        detail.files = files
            .into_iter()
            .map(|(path, bytes)| SkillFileContent {
                path,
                content: STANDARD.encode(bytes),
                encoding: SkillFileEncoding::Base64,
            })
            .collect();
        let expected = detail.summary.digest.clone();
        decode_package(&expected, detail)
    }

    let mut at_limit = [0; MAX_FILES];
    at_limit[..MAX_BYTES / MAX_FILE_BYTES].fill(MAX_FILE_BYTES);
    let files = decode(&at_limit).unwrap();
    assert_eq!(files.len(), 256);
    assert_eq!(files.values().map(Vec::len).sum::<usize>(), 4 * 1024 * 1024);
    at_limit[MAX_FILES - 1] = 1;
    for sizes in [&at_limit[..], &[MAX_FILE_BYTES + 1], &[0; MAX_FILES + 1]] {
        assert!(matches!(
            decode(sizes),
            Err(StateError::Client(ClientError::Protocol))
        ));
    }
}

#[tokio::test]
async fn delivery_materializes_one_package_per_slug_without_exposing_lower_priority_roots() {
    let (_dir, state, alias, installation) = profile();
    let target = state.integration(&alias, installation, WORKSPACE, AGENT);
    target
        .install(Some(&IntegrationSelection {
            harness: "claude".into(),
            channel: "headless-stream".into(),
            exec: None,
        }))
        .unwrap();
    let organization = package(
        Uuid::from_u128(30),
        SkillScope::Organization,
        "organization",
        false,
    );
    let workspace = package(SKILL, SkillScope::Workspace, "workspace", false);
    let personal = package(PERSONAL, SkillScope::Personal, "personal", false);
    let (origin, worker) = mock(vec![
        listed(&[&organization, &workspace, &personal]),
        detail(&organization),
        detail(&workspace),
        detail(&personal),
    ]);
    target.sync_skills(source(&origin), false).await.unwrap();
    worker.join().unwrap();
    let tiers = [entry(&organization), entry(&workspace), entry(&personal)];
    for (count, expected) in [(3, "personal"), (2, "workspace"), (1, "organization")] {
        let ready = target
            .delivery_skills(&tiers[..count], || panic!("all packages already cached"))
            .await
            .unwrap();
        let roots = ready.roots().collect::<Vec<_>>();
        assert_eq!(roots.len(), 1);
        assert_eq!(
            fs::read_to_string(roots[0].join(SKILL_DIR).join("same/SKILL.md")).unwrap(),
            expected
        );
    }
}
