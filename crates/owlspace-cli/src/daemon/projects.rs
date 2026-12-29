use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use owlspace_types::fleet::{
    MAX_PROJECT_PATH_BYTES, MAX_PROJECT_SUGGESTION_ROOTS, MAX_PROJECT_SUGGESTIONS,
    ProjectDirectoriesV2, ProjectDirectory, ProjectSuggestion,
};

use crate::state::{LocalProject, MAX_PROJECT_DIRECTORIES};

const MAX_ENTRIES: usize = 16_384;
const MAX_DEPTH: usize = 8;
const MAX_FILE: u64 = 4 * 1024 * 1024;

mod indexes;
mod sqlite;

#[derive(Clone, Default)]
pub(super) struct DirectoryInventory {
    pub(super) content: ProjectDirectoriesV2,
    pub(super) generation: uuid::Uuid,
}

pub(super) async fn discover(
    manual: Vec<LocalProject>,
    scan_roots: Vec<PathBuf>,
    owlspace_workspaces: PathBuf,
) -> DirectoryInventory {
    let generation = uuid::Uuid::new_v4();
    let content = tokio::task::spawn_blocking(move || {
        let home =
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
        #[cfg(windows)]
        let data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        collect(
            &manual,
            &scan_roots,
            home.as_deref(),
            data.as_deref(),
            Some(&owlspace_workspaces),
        )
    })
    .await
    .unwrap_or_default();
    DirectoryInventory {
        content,
        generation,
    }
}

fn collect(
    manual: &[LocalProject],
    scan_roots: &[PathBuf],
    home: Option<&Path>,
    data: Option<&Path>,
    excluded: Option<&Path>,
) -> ProjectDirectoriesV2 {
    let mut scan = Scan {
        budget: MAX_ENTRIES,
        source_entries: MAX_ENTRIES,
        root_budget: MAX_ENTRIES,
        directories: BTreeMap::new(),
        suggestions: BTreeSet::new(),
        excluded: excluded.map(|path| path.canonicalize().unwrap_or_else(|_| path.to_owned())),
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
    indexes::read(&mut scan, home, data);
    scan.source_entries = scan.budget;
    for root in scan_roots {
        if !scan.take() {
            break;
        }
        scan.walk(root, 0);
    }
    scan.finish()
}

type Suggestion = (&'static str, Option<String>, Vec<PathBuf>);

struct Scan {
    budget: usize,
    source_entries: usize,
    root_budget: usize,
    directories: BTreeMap<PathBuf, ProjectDirectory>,
    suggestions: BTreeSet<Suggestion>,
    excluded: Option<PathBuf>,
}

impl Scan {
    fn source(&mut self) {
        self.source_entries = self.budget.min(MAX_ENTRIES / 8);
        self.root_budget = 256;
    }

    fn take(&mut self) -> bool {
        if self.budget == 0
            || self.source_entries == 0
            || self.directories.len() == MAX_PROJECT_DIRECTORIES
        {
            return false;
        }
        self.budget -= 1;
        self.source_entries -= 1;
        true
    }

    fn add(&mut self, path: &Path, name: Option<&str>) -> Option<PathBuf> {
        if path.as_os_str().len() > MAX_PROJECT_PATH_BYTES
            || !plain(path).is_some_and(|m| m.is_dir())
        {
            return None;
        }
        let name = name
            .or_else(|| path.file_name()?.to_str())
            .and_then(valid_name)?;
        let path = path.canonicalize().ok()?;
        if self
            .excluded
            .as_ref()
            .is_some_and(|excluded| path.starts_with(excluded))
        {
            return None;
        }
        let value = path.to_str()?;
        if value.len() > MAX_PROJECT_PATH_BYTES || value.chars().any(char::is_control) {
            return None;
        }
        if !self.directories.contains_key(&path) {
            if self.directories.len() >= MAX_PROJECT_DIRECTORIES {
                return None;
            }
            self.directories.insert(
                path.clone(),
                ProjectDirectory {
                    name: name.to_owned(),
                    path: value.to_owned(),
                },
            );
        }
        Some(path)
    }

    fn group(
        &mut self,
        harness: &'static str,
        name: Option<&str>,
        paths: impl IntoIterator<Item = PathBuf>,
    ) {
        let mut roots = Vec::new();
        let mut complete = true;
        for root in paths.into_iter().take(MAX_PROJECT_SUGGESTION_ROOTS + 1) {
            if self.root_budget == 0 || !self.take() || roots.len() == MAX_PROJECT_SUGGESTION_ROOTS
            {
                complete = false;
                break;
            }
            self.root_budget -= 1;
            match self.add(&root, None) {
                Some(root) if !roots.contains(&root) => roots.push(root),
                _ => complete = false,
            }
        }
        if complete && !roots.is_empty() {
            self.suggestions.insert((
                harness,
                name.and_then(valid_name).map(ToOwned::to_owned),
                roots,
            ));
        } else {
            // Keep valid directories without presenting a partial group as the project.
            self.suggestions
                .extend(roots.into_iter().map(|root| (harness, None, vec![root])));
        }
    }

    fn finish(self) -> ProjectDirectoriesV2 {
        let indices = self
            .directories
            .keys()
            .enumerate()
            .map(|(index, path)| (path, index))
            .collect::<BTreeMap<_, _>>();
        let suggestions = self
            .suggestions
            .into_iter()
            .take(MAX_PROJECT_SUGGESTIONS)
            .filter_map(|(harness, name, paths)| {
                let roots = paths
                    .iter()
                    .map(|path| indices.get(path).copied())
                    .collect::<Option<Vec<_>>>()?;
                Some(ProjectSuggestion {
                    harness: harness.into(),
                    name,
                    roots,
                })
            })
            .collect();
        ProjectDirectoriesV2 {
            directories: self.directories.into_values().collect(),
            suggestions,
        }
    }

    fn walk(&mut self, root: &Path, depth: usize) {
        if self
            .excluded
            .as_ref()
            .is_some_and(|excluded| root.starts_with(excluded))
            || !plain(root).is_some_and(|m| m.is_dir())
        {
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
}

fn valid_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= 128 && !name.chars().any(char::is_control))
        .then_some(name)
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
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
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

fn open_regular(path: &Path) -> Option<fs::File> {
    if !plain(path)?.is_file() {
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
    let metadata = file.metadata().ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    metadata.is_file().then_some(file)
}

fn text(path: &Path) -> Option<String> {
    let file = open_regular(path)?;
    if file.metadata().ok()?.len() > MAX_FILE {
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
        let projects = collect(&[manual], &[explicit], Some(&base), Some(&data), None).directories;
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
            source_entries: MAX_ENTRIES,
            root_budget: MAX_ENTRIES,
            suggestions: BTreeSet::new(),
            excluded: None,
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
        assert_eq!(collect(&[], &roots, None, None, None).directories.len(), 1);
        roots.insert(0, PathBuf::from("relative"));
        assert_eq!(collect(&[], &roots, None, None, None).directories, []);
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
