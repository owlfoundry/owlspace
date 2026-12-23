use super::*;
use std::{io, path::PathBuf};

struct Folders {
    _root: tempfile::TempDir,
    frontend: PathBuf,
    backend: PathBuf,
    unrelated: PathBuf,
}

impl Folders {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let [frontend, backend, unrelated] = ["frontend", "backend", "unrelated"].map(|name| {
            let path = root.path().join(name);
            fs::create_dir(&path).unwrap();
            path.canonicalize().unwrap()
        });
        Self {
            _root: root,
            frontend,
            backend,
            unrelated,
        }
    }

    fn turn(&self, adapter: &impl RuntimeAdapter, thread: Option<String>) -> PinnedTurn {
        let mut pinned = turn(adapter, &self.frontend, thread);
        pinned.additional_dirs = vec![self.backend.clone()];
        pinned
    }
}

#[tokio::test]
async fn codex_projects_verify_the_entire_workspace_root_echo_before_input() {
    let dirs = Folders::new();
    let adapter = Codex(launch("codex-roots", "app-server"));
    let mut new = adapter.start(dirs.turn(&adapter, None)).unwrap();
    let thread = adopted(&mut new, true).await;
    settled(&mut new, DeliveryOutcome::Succeeded).await;
    let mut resumed = adapter
        .start(dirs.turn(&adapter, Some(thread.clone())))
        .unwrap();
    assert_eq!(adopted(&mut resumed, true).await, thread);
    settled(&mut resumed, DeliveryOutcome::Succeeded).await;

    for mode in ["codex-roots-missing", "codex-roots-extra"] {
        let adapter = Codex(launch(mode, "app-server"));
        let mut denied = adapter.start(dirs.turn(&adapter, None)).unwrap();
        settled(&mut denied, DeliveryOutcome::MultiRootUnsupported).await;
        assert!(
            dirs.frontend
                .join(format!("{mode}-roots-checked"))
                .is_file()
        );
    }
    assert_eq!(fs::read_dir(&dirs.unrelated).unwrap().count(), 0);
}

#[tokio::test]
async fn claude_stream_merges_additional_folders_and_skills_while_pty_refuses() {
    let dirs = Folders::new();
    let adapter = Claude(launch("claude-skills", "headless-stream"));
    let mut pin = dirs.turn(&adapter, None);
    let skills = dirs.frontend.join("skills");
    fs::create_dir(&skills).unwrap();
    pin.input.skills.organization_dir = Some(skills.clone());
    pin.input.skills.workspace_dir = Some(dirs.backend.clone());
    let mut active = adapter.start(pin).unwrap();
    adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let actual = fs::read_to_string(dirs.frontend.join("skill-launch")).unwrap();
    assert_eq!(
        actual.lines().next().unwrap(),
        format!("{}|{}", dirs.backend.display(), skills.display())
    );
    assert!(!actual.contains("unrelated"));
    let pty = Claude(launch("claude-pty", "interactive-pty"));
    match pty.start(dirs.turn(&pty, None)) {
        Err(error) => assert_eq!(error.kind(), io::ErrorKind::Unsupported),
        Ok(_) => panic!("PTY must reject additional folders before launch"),
    }
}

#[tokio::test]
async fn acp_requires_the_directory_capability_and_uses_kimi_new_sessions_only() {
    for mode in ["acp-roots-resume", "acp-roots-load"] {
        let dirs = Folders::new();
        let adapter = acp("opencode", mode);
        let mut new = adapter.start(dirs.turn(&adapter, None)).unwrap();
        let thread = adopted(&mut new, false).await;
        settled(&mut new, DeliveryOutcome::Succeeded).await;
        let mut reopened = adapter
            .start(dirs.turn(&adapter, Some(thread.clone())))
            .unwrap();
        assert_eq!(adopted(&mut reopened, false).await, thread);
        settled(&mut reopened, DeliveryOutcome::Succeeded).await;
        assert_eq!(fs::read_dir(&dirs.unrelated).unwrap().count(), 0);
    }
    let dirs = Folders::new();
    let adapter = acp("opencode", "acp-roots-unadvertised");
    let mut denied = adapter.start(dirs.turn(&adapter, None)).unwrap();
    settled(&mut denied, DeliveryOutcome::MultiRootUnsupported).await;
    assert!(dirs.frontend.join("acp-capabilities-sent").is_file());

    let dirs = Folders::new();
    let mut kimi = acp("kimi-code", "acp-roots-kimi");
    kimi.0.harness = "kimi-code";
    let mut new = kimi.start(dirs.turn(&kimi, None)).unwrap();
    let thread = adopted(&mut new, false).await;
    settled(&mut new, DeliveryOutcome::Succeeded).await;
    let mut next = kimi.start(dirs.turn(&kimi, Some(thread.clone()))).unwrap();
    assert_ne!(adopted(&mut next, false).await, thread);
    settled(&mut next, DeliveryOutcome::Succeeded).await;

    fs::remove_file(dirs.frontend.join("acp-capabilities-sent")).unwrap();
    let generic = acp("opencode", "acp-roots-kimi");
    let mut denied = generic.start(dirs.turn(&generic, Some(thread))).unwrap();
    settled(&mut denied, DeliveryOutcome::MultiRootUnsupported).await;
    assert!(dirs.frontend.join("acp-capabilities-sent").is_file());
}
