use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};

use owlspace_types::{
    fleet::{
        BoundProject, DeliveryPurpose, ProjectDirectory, WorkspaceDirectoryMode,
        resolve_project_roots,
    },
    ws::{WakeupOffer, WakeupRoute},
};
use uuid::Uuid;

use crate::state::{ProfileState, ProjectPin, RoutePin, ScopeKey, ThreadScope};

pub(super) fn project(
    project: &BoundProject,
    directories: &[ProjectDirectory],
    strict: bool,
) -> Result<ProjectPin, Uuid> {
    if !project
        .roots
        .iter()
        .any(|root| root.root_id == project.primary_root_id)
    {
        return Err(project.primary_root_id);
    }
    let mut roots = BTreeMap::new();
    let mut actual = HashSet::new();
    for root in resolve_project_roots(&project.roots, &project.mappings, directories) {
        let canonical = root.resolution.available_path().and_then(|path| {
            let reported = Path::new(path);
            canonical_dir(reported).filter(|path| path == reported && path.is_absolute())
        });
        let Some(canonical) = canonical else {
            if !strict && project.roots.len() == 1 {
                break;
            }
            return Err(root.root_id);
        };
        if !actual.insert(canonical.clone()) || roots.insert(root.root_id, canonical).is_some() {
            return Err(root.root_id);
        }
    }
    Ok(ProjectPin {
        project_id: project.project_id,
        primary_root_id: project.primary_root_id,
        roots,
    })
}

pub(super) fn route(
    state: &ProfileState,
    offer: &WakeupOffer,
    project: Option<ProjectPin>,
    mode: WorkspaceDirectoryMode,
) -> Option<RoutePin> {
    let cwd = match mode {
        WorkspaceDirectoryMode::Direct => project
            .as_ref()
            .and_then(|pin| pin.roots.get(&pin.primary_root_id))
            .cloned()
            .or_else(|| greenfield(offer, &greenfield_root()?))?,
        WorkspaceDirectoryMode::Isolated => state
            .isolated_workspace(
                offer.machine_id,
                offer.workspace_id,
                offer.target_agent_id,
                true,
            )
            .ok()?,
    };
    Some(RoutePin { cwd, project, mode })
}

pub(super) fn expected_binding(offer: &WakeupOffer) -> Option<i64> {
    match offer.route {
        WakeupRoute::Project {
            binding_version, ..
        } => Some(binding_version),
        _ => None,
    }
}

pub(super) fn scope(offer: &WakeupOffer) -> Option<ThreadScope> {
    let scope = if let Some(channel_id) = offer.channel_id {
        ScopeKey::Channel {
            channel_id,
            thread_epoch: offer.thread_epoch?,
        }
    } else {
        ScopeKey::Card {
            card_id: offer.card_id?,
        }
    };
    Some(ThreadScope {
        workspace_id: offer.workspace_id,
        agent_id: offer.target_agent_id,
        scope,
    })
}

pub(super) fn greenfield_root() -> Option<PathBuf> {
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let home = PathBuf::from(home);
    home.is_absolute()
        .then(|| home.join("opt").join("owlspace"))
}

pub(super) fn canonical_dir(path: &Path) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    canonical.is_dir().then_some(canonical)
}

pub(super) fn greenfield(offer: &WakeupOffer, root: &Path) -> Option<PathBuf> {
    let run_id = if offer.purpose == DeliveryPurpose::Automation
        && offer.card_id.is_none()
        && offer.board_id.is_none()
        && offer.channel_id.is_none()
    {
        Some(offer.automation_run_id?)
    } else {
        None
    };
    fs::create_dir_all(root).ok()?;
    let root = canonical_dir(root)?;
    let mut cwd = greenfield_child(&root, &offer.workspace_id.to_string())?;
    if let Some(run_id) = run_id {
        cwd = greenfield_child(&cwd, "runs")?;
        cwd = greenfield_child(&cwd, &run_id.to_string())?;
    }
    Some(cwd)
}

// Validate each level before creating anything beneath it. A symlink or
// reparse point cannot redirect a Workspace or automation run to another cwd.
fn greenfield_child(parent: &Path, component: &str) -> Option<PathBuf> {
    let child = parent.join(component);
    match fs::create_dir(&child) {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => return None,
    }
    (canonical_dir(&child).as_deref() == Some(child.as_path())).then_some(child)
}

#[cfg(test)]
mod tests {
    use super::*;
    use owlspace_types::ws::WakeupOffer;
    use uuid::Uuid;

    fn offer(route: WakeupRoute) -> WakeupOffer {
        WakeupOffer {
            wire_version: owlspace_types::ws::WAKEUP_WIRE_VERSION,
            delivery_id: Uuid::new_v4(),
            attempt_generation: 1,
            workspace_id: Uuid::new_v4(),
            machine_id: Uuid::new_v4(),
            target_agent_id: Uuid::new_v4(),
            purpose: DeliveryPurpose::Automation,
            claim_by: time::OffsetDateTime::now_utc(),
            card_id: None,
            board_id: None,
            channel_id: None,
            thread_epoch: None,
            require_project_root: None,
            automation_run_id: Some(Uuid::new_v4()),
            route,
        }
    }

    #[test]
    fn multi_root_pin_revalidates_every_directory_without_using_display_order() {
        let temp = tempfile::tempdir().unwrap();
        let mut directories = Vec::new();
        let mut roots = Vec::new();
        for name in ["frontend", "backend", "unrelated"] {
            let path = temp.path().join(name);
            fs::create_dir(&path).unwrap();
            let canonical = path.canonicalize().unwrap();
            directories.push(ProjectDirectory {
                name: name.into(),
                path: canonical.to_str().unwrap().to_owned(),
            });
            if name != "unrelated" {
                roots.push(owlspace_types::fleet::ProjectRoot {
                    root_id: Uuid::new_v4(),
                    logical_name: name.into(),
                    match_name: name.into(),
                });
            }
        }
        let primary = roots[0].root_id;
        let additional = roots[1].root_id;
        let mut definition = BoundProject {
            project_id: Uuid::new_v4(),
            primary_root_id: primary,
            roots,
            mappings: std::collections::HashMap::new(),
        };
        let pinned = project(&definition, &directories, false).unwrap();
        assert_eq!(pinned.roots[&primary], Path::new(&directories[0].path));
        assert_eq!(
            pinned.additional_dirs().collect::<Vec<_>>(),
            [&PathBuf::from(&directories[1].path)]
        );
        definition.roots.reverse();
        definition.roots[0].logical_name = "Renamed".into();
        assert_eq!(project(&definition, &directories, false).unwrap(), pinned);
        fs::remove_dir(&directories[1].path).unwrap();
        assert_eq!(project(&definition, &directories, false), Err(additional));
    }

    #[test]
    fn automation_pin_requires_the_run_identity_only_when_unanchored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("greenfield");
        let mut offer = offer(WakeupRoute::Greenfield);
        let cwd = greenfield(&offer, &root).unwrap();
        let workspace = root
            .canonicalize()
            .unwrap()
            .join(offer.workspace_id.to_string());
        assert_eq!(
            cwd,
            workspace
                .join("runs")
                .join(offer.automation_run_id.unwrap().to_string())
        );
        assert!(
            !workspace
                .join("runs")
                .join(offer.delivery_id.to_string())
                .exists()
        );

        offer.automation_run_id = None;
        assert!(greenfield(&offer, &root).is_none());
        offer.board_id = Some(Uuid::new_v4());
        assert_eq!(greenfield(&offer, &root).unwrap(), workspace);
    }

    #[test]
    fn single_root_pin_keeps_project_identity_when_its_folder_is_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = ["a", "b"].map(|name| {
            let path = dir.path().join(name);
            fs::create_dir(&path).unwrap();
            ProjectDirectory {
                name: "same".into(),
                path: path.canonicalize().unwrap().to_str().unwrap().into(),
            }
        });
        let root = Uuid::new_v4();
        let mut definition = BoundProject {
            project_id: Uuid::new_v4(),
            primary_root_id: root,
            roots: vec![owlspace_types::fleet::ProjectRoot {
                root_id: root,
                logical_name: "same".into(),
                match_name: "same".into(),
            }],
            mappings: std::collections::HashMap::from([(root, dirs[1].path.clone())]),
        };
        let pinned = project(&definition, &dirs, false).unwrap();
        assert_eq!(pinned.roots[&root], Path::new(&dirs[1].path));
        assert!(pinned.additional_dirs().next().is_none());
        let fallback = project(&definition, &dirs[..1], false).unwrap();
        assert!(fallback.roots.is_empty());
        assert_eq!(
            (fallback.project_id, fallback.primary_root_id),
            (definition.project_id, root)
        );
        assert_ne!(fallback, pinned);
        definition.mappings.clear();
        assert_eq!(project(&definition, &dirs, false).unwrap(), fallback);
    }

    #[test]
    fn strict_single_and_multi_root_pins_keep_mode_and_effective_directories_separate() {
        use crate::state::{Secret, StateHome};
        use owlspace_types::fleet::ProjectRoot;

        let temp = tempfile::tempdir().unwrap();
        let state = StateHome::open(temp.path().canonicalize().unwrap().join("state")).unwrap();
        let alias = "test".parse().unwrap();
        let offer = offer(WakeupRoute::Greenfield);
        state
            .create_trial_profile(
                &alias,
                "http://127.0.0.1:8080",
                Uuid::new_v4(),
                offer.workspace_id,
                offer.target_agent_id,
                Secret::new("owls_agent_fixture".to_owned()),
            )
            .unwrap();
        let state = state.profile(&alias).unwrap();
        let mut bound = BoundProject {
            project_id: Uuid::new_v4(),
            primary_root_id: Uuid::new_v4(),
            roots: Vec::new(),
            mappings: std::collections::HashMap::new(),
        };
        let mut directories = Vec::new();
        for name in ["primary", "additional"] {
            let path = temp.path().join(name);
            fs::create_dir(&path).unwrap();
            let path = path.canonicalize().unwrap();
            let root_id = if bound.roots.is_empty() {
                bound.primary_root_id
            } else {
                Uuid::new_v4()
            };
            bound.roots.push(ProjectRoot {
                root_id,
                logical_name: name.into(),
                match_name: name.into(),
            });
            directories.push(ProjectDirectory {
                name: name.into(),
                path: path.to_str().unwrap().into(),
            });
        }
        for count in [1, 2] {
            let mut selected = bound.clone();
            selected.roots.truncate(count);
            assert_eq!(
                project(&selected, &directories[..(count - 1)], true),
                Err(selected.roots[count - 1].root_id)
            );
            let pin = project(&selected, &directories, true).unwrap();
            let direct = route(
                &state,
                &offer,
                Some(pin.clone()),
                WorkspaceDirectoryMode::Direct,
            )
            .unwrap();
            assert_eq!(direct.cwd, Path::new(&directories[0].path));
            assert_eq!(direct.additional_dirs().count(), count - 1);
            assert_eq!(direct.is_multi_root(), count > 1);
            let isolated =
                route(&state, &offer, Some(pin), WorkspaceDirectoryMode::Isolated).unwrap();
            assert_ne!(isolated.cwd, direct.cwd);
            assert_eq!(isolated.project, direct.project);
            assert_eq!(isolated.additional_dirs().count(), count);
            assert!(isolated.is_multi_root());
            assert_eq!(isolated.additional_dirs().next(), Some(&direct.cwd));
            let mut legacy = serde_json::to_value(&direct).unwrap();
            legacy.as_object_mut().unwrap().remove("mode");
            assert_eq!(serde_json::from_value::<RoutePin>(legacy).unwrap(), direct);
        }
    }

    #[cfg(unix)]
    #[test]
    fn workspace_symlink_cannot_create_a_run_outside_greenfield() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("greenfield");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        let offer = offer(WakeupRoute::Greenfield);
        std::os::unix::fs::symlink(&outside, root.join(offer.workspace_id.to_string())).unwrap();
        assert!(greenfield(&offer, &root).is_none());
        assert!(!outside.join("runs").exists());
    }
}
