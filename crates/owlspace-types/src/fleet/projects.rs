use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::ProjectDirectory;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateWorkspaceProject {
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    pub machine_id: Option<Uuid>,
    #[schema(min_items = 1, max_items = 2048)]
    pub roots: Option<Vec<CreateProjectRoot>>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProjectRoot {
    #[schema(min_length = 1, max_length = 2048)]
    pub path: String,
    #[schema(min_length = 1, max_length = 128)]
    pub logical_name: Option<String>,
    pub primary: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateWorkspaceProject {
    pub expected_revision: i64,
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    #[schema(min_items = 1, max_items = 2048)]
    pub roots: Vec<UpdateProjectRoot>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateProjectRoot {
    /// An existing root, exclusive with `machine_id` and `path`.
    pub root_id: Option<Uuid>,
    /// A source Machine for a new root.
    pub machine_id: Option<Uuid>,
    #[schema(min_length = 1, max_length = 2048)]
    pub path: Option<String>,
    #[schema(min_length = 1, max_length = 128)]
    pub logical_name: Option<String>,
    pub primary: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ProjectRoot {
    pub root_id: Uuid,
    pub logical_name: String,
    pub match_name: String,
}

/// Runtime projection delivered only to the authenticated Machine itself.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct BoundProject {
    pub project_id: Uuid,
    pub primary_root_id: Uuid,
    pub roots: Vec<ProjectRoot>,
    pub mappings: HashMap<Uuid, String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineProjectStatus {
    pub project_id: Uuid,
    pub roots: Vec<ResolvedProjectRoot>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ResolvedProjectRoot {
    pub root_id: Uuid,
    pub resolution: ProjectRootResolution,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ProjectRootResolution {
    Mapped { path: String },
    Matched { path: String },
    Stale { path: String },
    Ambiguous,
    Missing,
    Duplicate { path: String },
}

impl ProjectRootResolution {
    #[must_use]
    pub fn available_path(&self) -> Option<&str> {
        match self {
            Self::Mapped { path } | Self::Matched { path } => Some(path),
            _ => None,
        }
    }
}

/// Resolve against exact canonical paths from the Machine's reported inventory.
/// An explicit mapping is authoritative even when its recorded path is no longer reported.
#[must_use]
pub fn resolve_project_roots<S: std::hash::BuildHasher>(
    roots: &[ProjectRoot],
    mappings: &HashMap<Uuid, String, S>,
    directories: &[ProjectDirectory],
) -> Vec<ResolvedProjectRoot> {
    let mut paths = HashSet::new();
    // A name needs only its sole path, or a marker that it has multiple paths.
    let mut by_name: HashMap<&str, Option<&str>> = HashMap::new();
    for directory in directories {
        paths.insert(directory.path.as_str());
        by_name
            .entry(&directory.name)
            .and_modify(|path| *path = None)
            .or_insert(Some(&directory.path));
    }
    let mut resolved: Vec<_> = roots
        .iter()
        .map(|root| {
            let resolution = if let Some(path) = mappings.get(&root.root_id) {
                if paths.contains(path.as_str()) {
                    ProjectRootResolution::Mapped { path: path.clone() }
                } else {
                    ProjectRootResolution::Stale { path: path.clone() }
                }
            } else {
                match by_name.get(root.match_name.as_str()).copied() {
                    None => ProjectRootResolution::Missing,
                    Some(None) => ProjectRootResolution::Ambiguous,
                    Some(Some(path)) => ProjectRootResolution::Matched { path: path.into() },
                }
            };
            ResolvedProjectRoot {
                root_id: root.root_id,
                resolution,
            }
        })
        .collect();
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    for path in resolved
        .iter()
        .filter_map(|root| root.resolution.available_path())
    {
        if !seen.insert(path) {
            duplicates.insert(path.to_owned());
        }
    }
    for root in &mut resolved {
        if let Some(path) = root
            .resolution
            .available_path()
            .filter(|path| duplicates.contains(*path))
        {
            root.resolution = ProjectRootResolution::Duplicate {
                path: path.to_owned(),
            };
        }
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_roots_do_not_repeat_inventory_paths_on_the_wire() {
        fn response(size: usize) -> serde_json::Value {
            let roots: Vec<_> = (0..size)
                .map(|i| ProjectRoot {
                    root_id: Uuid::from_u128(i as u128),
                    logical_name: format!("root-{i}"),
                    match_name: "shared".into(),
                })
                .collect();
            let directories: Vec<_> = (0..size)
                .map(|i| ProjectDirectory {
                    name: "shared".into(),
                    path: format!("/checkout/{i:04}/shared"),
                })
                .collect();
            let resolved = resolve_project_roots(&roots, &HashMap::new(), &directories);
            assert_eq!(resolved.len(), size);
            assert!(
                resolved
                    .iter()
                    .all(|root| root.resolution == ProjectRootResolution::Ambiguous)
            );
            serde_json::json!({"directories": directories, "projects": [MachineProjectStatus {
                project_id: Uuid::nil(), roots: resolved,
            }]})
        }
        let medium = response(512);
        let large = response(2048);
        assert_eq!(
            large["projects"][0]["roots"][2047]["resolution"],
            serde_json::json!({"status": "ambiguous"})
        );
        assert!(large.to_string().len() < 4 * medium.to_string().len());
    }

    #[test]
    fn resolves_opaque_paths_without_falling_back_from_stale_mappings() {
        let roots: Vec<_> = ["src", "src", "backend", "missing"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| ProjectRoot {
                root_id: Uuid::from_u128(i as u128),
                logical_name: format!("root-{i}"),
                match_name: name.into(),
            })
            .collect();
        let inventory: Vec<_> = [
            ("src", r"C:\frontend\src"),
            ("src", "/backend/src"),
            ("backend", "/backend"),
        ]
        .into_iter()
        .map(|(name, path)| ProjectDirectory {
            name: name.into(),
            path: path.into(),
        })
        .collect();
        let mappings = HashMap::from([
            (roots[0].root_id, "/backend/src".into()),
            (roots[2].root_id, "/old/backend".into()),
        ]);
        let result: Vec<_> = resolve_project_roots(&roots, &mappings, &inventory)
            .into_iter()
            .map(|root| root.resolution)
            .collect();
        assert_eq!(
            result,
            [
                ProjectRootResolution::Mapped {
                    path: "/backend/src".into()
                },
                ProjectRootResolution::Ambiguous,
                ProjectRootResolution::Stale {
                    path: "/old/backend".into()
                },
                ProjectRootResolution::Missing,
            ]
        );
        let result = resolve_project_roots(&roots[..2], &mappings, &inventory[1..]);
        assert!(result.iter().all(|root| root.resolution
            == ProjectRootResolution::Duplicate {
                path: "/backend/src".into()
            }));
        assert_eq!(
            resolve_project_roots(&roots[2..3], &HashMap::new(), &inventory)[0]
                .resolution
                .available_path(),
            Some("/backend")
        );
    }
}
