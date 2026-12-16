use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use owlspace_types::fleet::{MAX_PROJECT_PATH_BYTES, ProjectDirectory};
use serde::Deserialize;

use crate::state::{LocalProject, MAX_PROJECT_DIRECTORIES};

const MAX_ENTRIES: usize = 16_384;
const MAX_DEPTH: usize = 8;
const MAX_FILE: u64 = 4 * 1024 * 1024;

pub(super) fn discover(manual: &[LocalProject], scan_roots: &[PathBuf]) -> Vec<ProjectDirectory> {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    #[cfg(windows)]
    let data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let data = home.as_ref().map(|home| home.join(".local/share"));
    collect(manual, scan_roots, home.as_deref(), data.as_deref())
}

fn collect(
    manual: &[LocalProject],
    scan_roots: &[PathBuf],
    home: Option<&Path>,
    data: Option<&Path>,
) -> Vec<ProjectDirectory> {
    let mut scan = Scan {
        budget: MAX_ENTRIES,
        directories: BTreeMap::new(),
    };
    for entry in manual {
        if !scan.take() {
            break;
        }
        scan.add(
            Path::new(&entry.directory.path),
            Some(&entry.directory.name),
        );
    }
    for root in scan_roots {
        if !scan.take() {
            break;
        }
        scan.walk(root, 0);
    }
    if let Some(home) = home {
        if let Some(doc) = text(&home.join(".codex/config.toml"))
            && let Ok(config) = toml::from_str::<CodexProjects>(&doc)
        {
            for path in config.projects.keys() {
                if !scan.take() {
                    break;
                }
                scan.add(Path::new(path), None);
            }
        }
        scan.files(&home.join(".a13n-harness-ui/projects"), Source::Harness);
    }
    if let Some(data) = data {
        scan.files(&data.join("opencode/storage/project"), Source::OpenCode);
    }
    // Claude Code's encoded directory names are ambiguous; its indexes contain prompts.
    scan.directories.into_values().collect()
}

#[derive(Deserialize)]
struct CodexProjects {
    #[serde(default)]
    #[expect(
        clippy::zero_sized_map_values,
        reason = "deserialize TOML table keys without retaining values"
    )]
    projects: BTreeMap<String, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct OpenCodeProject {
    worktree: PathBuf,
}

#[derive(Deserialize)]
struct HarnessProject {
    kind: String,
    roots: Vec<Root>,
}

#[derive(Deserialize)]
struct Root {
    path: PathBuf,
}

#[derive(Clone, Copy)]
enum Source {
    Harness,
    OpenCode,
}

struct Scan {
    budget: usize,
    directories: BTreeMap<PathBuf, ProjectDirectory>,
}

impl Scan {
    fn take(&mut self) -> bool {
        if self.budget == 0 || self.directories.len() >= MAX_PROJECT_DIRECTORIES {
            return false;
        }
        self.budget -= 1;
        true
    }

    fn add(&mut self, path: &Path, name: Option<&str>) {
        if self.directories.len() >= MAX_PROJECT_DIRECTORIES
            || !plain(path).is_some_and(|m| m.is_dir())
        {
            return;
        }
        let Some(name) = name.or_else(|| path.file_name()?.to_str()) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
            return;
        }
        let Ok(path) = path.canonicalize() else {
            return;
        };
        let Some(value) = path.to_str() else {
            return;
        };
        if value.len() > MAX_PROJECT_PATH_BYTES || value.chars().any(char::is_control) {
            return;
        }
        self.directories
            .entry(path.clone())
            .or_insert_with(|| ProjectDirectory {
                name: name.to_owned(),
                path: value.to_owned(),
            });
    }

    fn walk(&mut self, root: &Path, depth: usize) {
        if !plain(root).is_some_and(|m| m.is_dir()) {
            return;
        }
        if plain(&root.join(".git")).is_some_and(|m| m.is_dir() || m.is_file()) {
            self.add(root, None);
        }
        if depth == MAX_DEPTH {
            return;
        }
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries {
            if !self.take() {
                break;
            }
            if let Ok(entry) = entry
                && !entry.file_name().to_string_lossy().starts_with('.')
                && entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
            {
                self.walk(&entry.path(), depth + 1);
            }
        }
    }

    fn files(&mut self, root: &Path, source: Source) {
        if !plain(root).is_some_and(|m| m.is_dir()) {
            return;
        }
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries {
            if !self.take() {
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            match (source, path.extension().and_then(|s| s.to_str())) {
                (Source::OpenCode, Some("json")) => {
                    if let Some(project) =
                        text(&path).and_then(|s| serde_json::from_str::<OpenCodeProject>(&s).ok())
                    {
                        self.add(&project.worktree, None);
                    }
                }
                (Source::Harness, Some("json" | "yaml" | "yml")) => {
                    let Some(doc) = text(&path) else {
                        continue;
                    };
                    let paths = if path.extension().is_some_and(|ext| ext == "json") {
                        let Ok(project) = serde_json::from_str::<HarnessProject>(&doc) else {
                            continue;
                        };
                        if project.kind != "project" {
                            continue;
                        }
                        project.roots.into_iter().map(|root| root.path).collect()
                    } else {
                        harness_yaml(&doc)
                    };
                    for project in paths {
                        if !self.take() {
                            break;
                        }
                        self.add(&project, None);
                    }
                }
                _ => (),
            }
        }
    }
}

// Recognize a simple project resource only. This is not a general-purpose YAML reader.
fn harness_yaml(doc: &str) -> Vec<PathBuf> {
    let mut kind = None;
    let mut roots = false;
    let mut roots_seen = false;
    let mut paths = Vec::new();
    for line in doc.lines() {
        let value = line.trim();
        if value.is_empty() || value.starts_with('#') {
            continue;
        }
        if value == "---" && kind.is_none() && !roots_seen {
            continue;
        }
        if matches!(value, "---" | "...") {
            return Vec::new();
        }
        if line == value && !value.starts_with("- ") {
            roots = line == "roots:";
            if roots {
                if roots_seen {
                    return Vec::new();
                }
                roots_seen = true;
            }
            if let Some(value) = line.strip_prefix("kind:")
                && kind.replace(value.trim()).is_some()
            {
                return Vec::new();
            }
        }
        if roots && let Some(path) = value.strip_prefix("- path:") {
            let path = path.trim();
            let parsed = if path.starts_with('"') {
                serde_json::from_str::<String>(path).ok()
            } else if let Some(quoted) = path.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
            {
                (!quoted.contains('\'')).then(|| quoted.to_owned())
            } else {
                (!path.contains(['#', '[', ']', '{', '}', '|', '>', '\t'])).then(|| path.to_owned())
            };
            paths.extend(parsed.map(PathBuf::from));
        }
    }
    if kind == Some("project") {
        paths
    } else {
        Vec::new()
    }
}

fn plain(path: &Path) -> Option<fs::Metadata> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let mut last = None;
    for part in path.ancestors().filter(|p| p.file_name().is_some()) {
        let meta = fs::symlink_metadata(part).ok()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return None;
            }
        }
        if meta.file_type().is_symlink() {
            return None;
        }
        if last.is_none() {
            last = Some(meta);
        }
    }
    last
}

fn text(path: &Path) -> Option<String> {
    let meta = plain(path)?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK)
                .bits()
                .cast_signed(),
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut out = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut out).ok()?;
    (out.len() as u64 <= MAX_FILE).then_some(out)
}

#[cfg(all(unix, test))]
mod tests {
    use std::os::unix::fs::symlink;

    use serde_json::json;

    use super::*;

    fn create_project(root: &Path, relative: &str) -> PathBuf {
        let path = root.join(relative);
        fs::create_dir_all(path.join(".git")).unwrap();
        path
    }

    #[test]
    fn discovery_is_bounded_canonical_and_never_reads_history() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let explicit = base.join("scan");
        let manual = create_project(&explicit, "a/b/manual");
        create_project(&explicit, "a/b/manual/d/e/f/g/last-level");
        create_project(&explicit, "a/b/manual/d/e/f/g/last-level/too-deep");
        let hidden = create_project(&base, "not-a-project-source");
        symlink(&hidden, explicit.join("os-link")).unwrap();
        let codex = create_project(&base, "codex-source");
        let opencode = create_project(&base, "opencode-source");
        let harness = create_project(&base, "harness-source");
        let yaml = create_project(&base, "yaml-source");
        fs::create_dir_all(base.join(".codex/sessions")).unwrap();
        let codex_key = serde_json::to_string(codex.to_str().unwrap()).unwrap();
        fs::write(
            base.join(".codex/config.toml"),
            format!("[projects.{codex_key}]\ntrust_level = \"trusted\"\n"),
        )
        .unwrap();
        fs::write(
            base.join(".codex/sessions/history.jsonl"),
            json!({"worktree":hidden, "message":"private"}).to_string(),
        )
        .unwrap();
        let data = base.join("data");
        let opencode_store = data.join("opencode/storage");
        fs::create_dir_all(opencode_store.join("project")).unwrap();
        fs::create_dir_all(opencode_store.join("session")).unwrap();
        fs::write(
            opencode_store.join("project/unique.json"),
            json!({"worktree":opencode}).to_string(),
        )
        .unwrap();
        fs::write(
            opencode_store.join("session/secret.json"),
            json!({"worktree":hidden}).to_string(),
        )
        .unwrap();
        symlink(
            opencode_store.join("session/secret.json"),
            opencode_store.join("project/linked.json"),
        )
        .unwrap();
        let harness_store = base.join(".a13n-harness-ui/projects");
        fs::create_dir_all(&harness_store).unwrap();
        fs::write(
            harness_store.join("project.json"),
            json!({"kind":"project","roots":[{"path":harness}]}).to_string(),
        )
        .unwrap();
        fs::write(
            harness_store.join("project.yaml"),
            format!("kind: project\nroots:\n- path: {}\n", yaml.display()),
        )
        .unwrap();
        fs::write(
            harness_store.join("model.yaml"),
            format!("kind: model\nroots:\n  - path: {}\n", hidden.display()),
        )
        .unwrap();
        fs::create_dir_all(base.join(".claude/projects")).unwrap();
        fs::write(
            base.join(".claude/projects/sessions-index.json"),
            json!({"worktree":hidden}).to_string(),
        )
        .unwrap();
        let manual = LocalProject {
            workspace_id: None,
            directory: ProjectDirectory {
                name: "Manual label".into(),
                path: manual.to_str().unwrap().into(),
            },
        };
        let projects = collect(&[manual], &[explicit], Some(&base), Some(&data));
        let names: Vec<_> = projects.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "codex-source",
                "harness-source",
                "opencode-source",
                "Manual label",
                "last-level",
                "yaml-source"
            ]
        );
    }

    #[test]
    fn scan_caps_the_project_directory_inventory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        // Seed the index so the boundary check needs only two real project directories.
        let mut scan = Scan {
            budget: MAX_ENTRIES,
            directories: (0..MAX_PROJECT_DIRECTORIES - 1)
                .map(|index| {
                    let name = format!("existing-{index}");
                    let path = root.join(&name);
                    let entry = ProjectDirectory {
                        name,
                        path: path.to_str().unwrap().into(),
                    };
                    (path, entry)
                })
                .collect(),
        };
        let last = create_project(&root, "last");
        scan.add(&last, None);
        assert!(scan.directories.contains_key(&last));
        assert_eq!(scan.directories.len(), MAX_PROJECT_DIRECTORIES);
        assert!(!scan.take());
        let excess = create_project(&root, "excess");
        scan.add(&excess, None);
        assert!(!scan.directories.contains_key(&excess));
    }

    #[test]
    fn discovery_stops_after_the_entry_budget() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let project = create_project(&base, "project");
        let mut roots = vec![PathBuf::from("relative"); MAX_ENTRIES - 1];
        roots.push(project.clone());
        assert_eq!(collect(&[], &roots, None, None).len(), 1);
        roots.insert(0, PathBuf::from("relative"));
        assert_eq!(collect(&[], &roots, None, None), []);
    }

    #[test]
    fn project_metadata_file_size_limit_is_inclusive() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().canonicalize().unwrap().join("metadata");
        let writer = fs::File::create(&file).unwrap();
        writer.set_len(MAX_FILE).unwrap();
        assert_eq!(text(&file).unwrap().len() as u64, MAX_FILE);
        writer.set_len(MAX_FILE + 1).unwrap();
        assert!(text(&file).is_none());
    }
}
