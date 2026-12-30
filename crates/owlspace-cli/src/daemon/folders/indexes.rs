use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use reqwest::Url;
use serde::Deserialize;

use super::{Scan, plain, sqlite::Database, text};

pub(super) fn read(scan: &mut Scan, home: Option<&Path>, data: Option<&Path>) {
    if let Some(home) = home {
        scan.source();
        a13n(scan, home);
        scan.source();
        json_project_keys(scan, "claude", &home.join(".claude.json"));
        scan.source();
        codex(scan, home);
        antigravity(scan, home);
        scan.source();
        json_project_keys(scan, "gemini", &home.join(".gemini/projects.json"));
        scan.source();
        kimi(scan, home);
    }
    if let Some(data) = data {
        scan.source();
        opencode(scan, data);
    }
}

#[derive(Deserialize)]
struct PathKeys {
    #[serde(default)]
    #[expect(
        clippy::zero_sized_map_values,
        reason = "the local project index values are intentionally discarded"
    )]
    projects: BTreeMap<PathBuf, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct Root {
    path: PathBuf,
}

#[derive(Deserialize)]
struct HarnessProject {
    kind: String,
    schema_version: Option<String>,
    id: Option<String>,
    name: Option<String>,
    roots: Vec<Root>,
}

#[derive(Deserialize)]
struct OpenCodeProject {
    worktree: PathBuf,
}

#[derive(Deserialize)]
struct KimiOld {
    work_dirs: Vec<KimiRoot>,
}

#[derive(Deserialize)]
struct KimiRoot {
    path: PathBuf,
    kaos: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum KimiIndex {
    Keys {
        // The on-disk JSON object carries paths in its keys and private metadata in its values.
        #[allow(clippy::zero_sized_map_values)]
        projects: BTreeMap<PathBuf, serde::de::IgnoredAny>,
    },
    List {
        projects: Vec<Root>,
    },
}

fn a13n(scan: &mut Scan, home: &Path) {
    files(
        scan,
        &home.join(".a13n-harness-ui/projects"),
        |scan, path| {
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yaml" | "yml" | "json")
            ) {
                return;
            }
            let Some(doc) = text(path) else { return };
            let Ok(project) = yaml_serde::from_str::<HarnessProject>(&doc) else {
                return;
            };
            if project.kind != "project"
                || project.schema_version.as_deref().is_some_and(|v| v != "1")
            {
                return;
            }
            let derived = project
                .id
                .as_deref()
                .or_else(|| path.file_stem()?.to_str())
                .is_some_and(|id| id.starts_with("project-cwd-"));
            if derived {
                for root in project.roots {
                    scan.group("a13n-harness-ui", None, [root.path]);
                }
            } else {
                scan.group(
                    "a13n-harness-ui",
                    project.name.as_deref(),
                    project.roots.into_iter().map(|root| root.path),
                );
            }
        },
    );
}

fn json_project_keys(scan: &mut Scan, harness: &'static str, path: &Path) {
    if let Some(doc) = text(path)
        && let Ok(index) = serde_json::from_str::<PathKeys>(&doc)
    {
        single_roots(scan, harness, index.projects.into_keys());
    }
}

fn codex(scan: &mut Scan, home: &Path) {
    if let Some(doc) = text(&home.join(".codex/config.toml"))
        && let Ok(index) = toml::from_str::<PathKeys>(&doc)
    {
        // Reserve room for SQLite's named groups and working directories.
        single_roots(scan, "codex", index.projects.into_keys().take(64));
    }
    let _ = Database::Codex.read(home, |db| {
        let rows = db.rows(&["projects", "project_roots"],
            "SELECT CASE WHEN length(p.id) <= 256 THEN p.id END,
                CASE WHEN length(p.name) <= 128 THEN p.name END,
                CASE WHEN length(CAST(r.path AS BLOB)) <= 2048 THEN r.path END
            FROM main.projects p JOIN main.project_roots r ON p.id = r.project_id
            ORDER BY p.position, p.id, r.position LIMIT ?1",
            129.min(scan.root_budget + 1),
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?.map(PathBuf::from))),
        );
        let limit = 128.min(scan.root_budget);
        let incomplete = rows.get(limit).and_then(|(id, _, _)| id.as_ref());
        for group in rows[..rows.len().min(limit)].chunk_by(|a, b| a.0 == b.0) {
            let (id, name, _) = &group[0];
            if id.is_none() || id.as_ref() == incomplete || group.iter().any(|(_, _, root)| root.is_none()) {
                single_roots(scan, "codex", group.iter().filter_map(|(_, _, path)| path.clone()));
            } else {
                scan.group("codex", name.as_deref(), group.iter().filter_map(|(_, _, path)| path.clone()));
            }
        }
        let paths = db.rows(&["threads"],
            "SELECT DISTINCT CASE WHEN length(CAST(cwd AS BLOB)) <= 2048 THEN cwd END FROM main.threads LIMIT ?1",
            scan.root_budget, |row| row.get::<_, Option<String>>(0).map(|path| path.map(PathBuf::from)));
        single_roots(scan, "codex", paths.into_iter().flatten());
    });
}

fn antigravity(scan: &mut Scan, home: &Path) {
    let mut seen = HashSet::new();
    for database in [Database::AntigravityCli, Database::AntigravityDesktop] {
        scan.source();
        let _ = database.read(home, |db| {
            let rows = db.rows(&["conversation_summaries"],
                "SELECT DISTINCT CASE WHEN length(CAST(workspace_uris AS BLOB)) <= 65536 THEN workspace_uris END
                FROM main.conversation_summaries LIMIT ?1", scan.root_budget.min(128),
                |row| row.get::<_, Option<String>>(0));
            let paths = rows.into_iter().flatten().flat_map(|text| {
                if let Ok(uris) = serde_json::from_str::<Vec<String>>(&text) {
                    uris.iter().take(64).filter_map(|uri| local_uri(uri)).collect()
                } else {
                    local_uri(&text).into_iter().collect::<Vec<_>>()
                }
            });
            single_roots(scan, "antigravity", paths.filter(|path| seen.insert(path.clone())));
        });
    }
}

fn local_uri(raw: &str) -> Option<PathBuf> {
    if !raw.starts_with("file://") {
        return None;
    }
    let uri = Url::parse(raw).ok()?;
    if uri.host_str().is_some() || uri.query().is_some() || uri.fragment().is_some() {
        return None;
    }
    uri.to_file_path().ok()
}

fn opencode(scan: &mut Scan, data: &Path) {
    let _ = Database::OpenCode.read(data, |db| {
        let paths = db.rows(
            &["project"],
            "SELECT DISTINCT CASE WHEN length(CAST(worktree AS BLOB)) <= 2048 THEN worktree END
            FROM main.project WHERE id <> 'global' LIMIT ?1",
            scan.root_budget / 2,
            |row| {
                row.get::<_, Option<String>>(0)
                    .map(|path| path.map(PathBuf::from))
            },
        );
        single_roots(scan, "opencode", paths.into_iter().flatten());
    });
    files(
        scan,
        &data.join("opencode/storage/project"),
        |scan, path| {
            if path.extension().is_some_and(|ext| ext == "json")
                && let Some(doc) = text(path)
                && let Ok(project) = serde_json::from_str::<OpenCodeProject>(&doc)
            {
                single_roots(scan, "opencode", [project.worktree]);
            }
        },
    );
}

fn kimi(scan: &mut Scan, home: &Path) {
    if let Some(doc) = text(&home.join(".kimi-code/projects.json"))
        && let Ok(index) = serde_json::from_str::<KimiIndex>(&doc)
    {
        match index {
            KimiIndex::Keys { projects } => single_roots(scan, "kimi-code", projects.into_keys()),
            KimiIndex::List { projects } => single_roots(
                scan,
                "kimi-code",
                projects.into_iter().map(|root| root.path),
            ),
        }
    }
    if let Some(doc) = text(&home.join(".kimi/kimi.json"))
        && let Ok(index) = serde_json::from_str::<KimiOld>(&doc)
    {
        single_roots(
            scan,
            "kimi-code",
            index
                .work_dirs
                .into_iter()
                .filter(|root| root.kaos.as_deref().is_none_or(|kind| kind == "local"))
                .map(|root| root.path),
        );
    }
}

fn single_roots(scan: &mut Scan, harness: &'static str, paths: impl IntoIterator<Item = PathBuf>) {
    let mut seen = HashSet::new();
    for path in paths {
        if scan.root_budget == 0 || scan.source_entries == 0 {
            break;
        }
        if seen.insert(path.clone()) {
            scan.group(harness, None, [path]);
        }
    }
}

fn files(scan: &mut Scan, root: &Path, mut read: impl FnMut(&mut Scan, &Path)) {
    if !plain(root).is_some_and(|m| m.is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries {
        if scan.root_budget == 0 || !scan.take() {
            break;
        }
        if let Ok(entry) = entry {
            read(scan, &entry.path());
        }
    }
}
