use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};

use owlspace_types::{
    fleet::{BoundProject, DeliveryPurpose, ProjectDirectory, resolve_project_roots},
    ws::{WakeupOffer, WakeupRoute},
};
use uuid::Uuid;

use crate::state::{ProjectPin, ScopeKey, ThreadScope};

pub(super) fn project(
    project: &BoundProject,
    directories: &[ProjectDirectory],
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
            if project.roots.len() == 1 {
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
        let pinned = project(&definition, &directories).unwrap();
        assert_eq!(pinned.roots[&primary], Path::new(&directories[0].path));
        assert_eq!(
            pinned.additional_dirs().collect::<Vec<_>>(),
            [&PathBuf::from(&directories[1].path)]
        );
        definition.roots.reverse();
        definition.roots[0].logical_name = "Renamed".into();
        assert_eq!(project(&definition, &directories).unwrap(), pinned);
        fs::remove_dir(&directories[1].path).unwrap();
        assert_eq!(project(&definition, &directories), Err(additional));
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
        let pinned = project(&definition, &dirs).unwrap();
        assert_eq!(pinned.roots[&root], Path::new(&dirs[1].path));
        assert!(pinned.additional_dirs().next().is_none());
        let fallback = project(&definition, &dirs[..1]).unwrap();
        assert!(fallback.roots.is_empty());
        assert_eq!(
            (fallback.project_id, fallback.primary_root_id),
            (definition.project_id, root)
        );
        assert_ne!(fallback, pinned);
        definition.mappings.clear();
        assert_eq!(project(&definition, &dirs).unwrap(), fallback);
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
