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

use crate::state::{MultiRootPin, RoutePin, ScopeKey, ThreadScope};

pub(super) fn multi_root(
    project: &BoundProject,
    directories: &[ProjectDirectory],
) -> Result<MultiRootPin, Uuid> {
    let mut roots = BTreeMap::new();
    let mut actual = HashSet::new();
    for root in resolve_project_roots(&project.roots, &project.mappings, directories) {
        let reported = Path::new(root.resolution.available_path().ok_or(root.root_id)?);
        let canonical = canonical_dir(reported)
            .filter(|path| path == reported && path.is_absolute())
            .ok_or(root.root_id)?;
        if !actual.insert(canonical.clone()) || roots.insert(root.root_id, canonical).is_some() {
            return Err(root.root_id);
        }
    }
    if roots.len() < 2 || !roots.contains_key(&project.primary_root_id) {
        return Err(project.primary_root_id);
    }
    Ok(MultiRootPin {
        project_id: project.project_id,
        primary_root_id: project.primary_root_id,
        roots,
    })
}

pub(super) fn expected_binding(offer: &WakeupOffer) -> Option<i64> {
    if let (
        2,
        WakeupRoute::Project {
            binding_version, ..
        },
    ) = (offer.wire_version, &offer.route)
    {
        *binding_version
    } else {
        None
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

fn project_path(
    directories: &[ProjectDirectory],
    name: &str,
    mapping: Option<&str>,
) -> Option<PathBuf> {
    let mut matches = directories
        .iter()
        .filter(|directory| mapping.map_or(directory.name == name, |path| directory.path == path));
    let path = Path::new(&matches.next()?.path);
    if matches.next().is_some() {
        return None;
    }
    canonical_dir(path)
}

pub(super) fn canonical_dir(path: &Path) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    canonical.is_dir().then_some(canonical)
}

pub(super) fn resolve(
    offer: &WakeupOffer,
    directories: &[ProjectDirectory],
    greenfield: Option<&Path>,
) -> Option<(RoutePin, PathBuf, bool)> {
    match &offer.route {
        WakeupRoute::Managed => return None,
        WakeupRoute::Project {
            project_id,
            name,
            mapping,
            ..
        } => {
            if offer.wire_version != 1 {
                return None;
            }
            if let Some(directory) = project_path(directories, name, mapping.as_deref()) {
                return Some((
                    RoutePin::Project {
                        project_id: *project_id,
                        directory: directory.clone(),
                    },
                    directory,
                    false,
                ));
            }
        }
        WakeupRoute::Greenfield => (),
    }
    let run_id = if offer.purpose == DeliveryPurpose::Automation
        && offer.card_id.is_none()
        && offer.board_id.is_none()
        && offer.channel_id.is_none()
    {
        Some(offer.automation_run_id?)
    } else {
        None
    };
    let root = greenfield?;
    fs::create_dir_all(root).ok()?;
    let root = canonical_dir(root)?;
    let mut cwd = greenfield_child(&root, &offer.workspace_id.to_string())?;
    if let Some(run_id) = run_id {
        cwd = greenfield_child(&cwd, "runs")?;
        cwd = greenfield_child(&cwd, &run_id.to_string())?;
    }
    Some((
        RoutePin::Greenfield,
        cwd,
        matches!(offer.route, WakeupRoute::Project { .. }),
    ))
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

pub(super) fn project_still_pinned(
    offer: &WakeupOffer,
    directories: &[ProjectDirectory],
    cwd: &Path,
    fallback: bool,
    current_mapping: Option<&str>,
) -> bool {
    if canonical_dir(cwd).as_deref() != Some(cwd) {
        return false;
    }
    match &offer.route {
        WakeupRoute::Managed => false,
        WakeupRoute::Greenfield => !fallback,
        WakeupRoute::Project { name, .. } => {
            let resolved = project_path(directories, name, current_mapping);
            if fallback {
                resolved.is_none()
            } else {
                resolved.as_deref() == Some(cwd)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owlspace_types::ws::WakeupOffer;
    use uuid::Uuid;

    fn offer(route: WakeupRoute) -> WakeupOffer {
        WakeupOffer {
            wire_version: 1,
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
        let mut project = BoundProject {
            project_id: Uuid::new_v4(),
            primary_root_id: primary,
            roots,
            mappings: std::collections::HashMap::new(),
        };
        let pinned = multi_root(&project, &directories).unwrap();
        assert_eq!(pinned.roots[&primary], Path::new(&directories[0].path));
        assert_eq!(
            pinned.additional_dirs().collect::<Vec<_>>(),
            [&PathBuf::from(&directories[1].path)]
        );
        project.roots.reverse();
        project.roots[0].logical_name = "Renamed".into();
        assert_eq!(multi_root(&project, &directories).unwrap(), pinned);
        fs::remove_dir(&directories[1].path).unwrap();
        assert_eq!(multi_root(&project, &directories), Err(additional));
    }

    #[test]
    fn automation_pin_requires_the_run_identity_only_when_unanchored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("greenfield");
        let mut offer = offer(WakeupRoute::Greenfield);
        let (_, cwd, fallback) = resolve(&offer, &[], Some(&root)).unwrap();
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
        assert!(!fallback);
        assert!(
            !workspace
                .join("runs")
                .join(offer.delivery_id.to_string())
                .exists()
        );

        offer.automation_run_id = None;
        assert!(resolve(&offer, &[], Some(&root)).is_none());
        offer.board_id = Some(Uuid::new_v4());
        assert_eq!(resolve(&offer, &[], Some(&root)).unwrap().1, workspace);
        offer.route = WakeupRoute::Managed;
        assert!(resolve(&offer, &[], Some(&root)).is_none());
    }

    #[test]
    fn explicit_mapping_wins_and_an_unusable_mapping_does_not_select_another_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("greenfield");
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        let dirs = [&a, &b].map(|path| ProjectDirectory {
            name: "same".into(),
            path: path.to_str().unwrap().into(),
        });
        let project_id = Uuid::new_v4();
        let mut offer = offer(WakeupRoute::Project {
            project_id,
            name: "same".into(),
            mapping: Some(dirs[1].path.clone()),
            primary_root_id: None,
            binding_version: None,
        });
        offer.purpose = DeliveryPurpose::Work;
        let (pin, cwd, fallback) = resolve(&offer, &dirs, Some(&root)).unwrap();
        assert_eq!(cwd, b.canonicalize().unwrap());
        assert_eq!(
            pin,
            RoutePin::Project {
                project_id,
                directory: cwd
            }
        );
        assert!(!fallback);
        assert!(resolve(&offer, &dirs[..1], Some(&root)).unwrap().2);
        offer.route = WakeupRoute::Project {
            project_id,
            name: "same".into(),
            mapping: None,
            primary_root_id: None,
            binding_version: None,
        };
        assert!(resolve(&offer, &dirs, Some(&root)).unwrap().2);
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
        assert!(resolve(&offer, &[], Some(&root)).is_none());
        assert!(!outside.join("runs").exists());
    }
}
