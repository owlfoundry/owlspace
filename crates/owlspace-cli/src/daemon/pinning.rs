use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use owlspace_types::{
    fleet::{DiscoveredFolder, MAX_AGENT_FOLDERS, folder_key, valid_folder_key},
    ws::WakeupOffer,
};

use crate::state::{ProfileState, ScopeKey, ThreadScope, WorkspacePin};

pub(super) fn resolve(
    state: &ProfileState,
    offer: &WakeupOffer,
    inventory: &[DiscoveredFolder],
) -> Option<WorkspacePin> {
    let root = state.state_root()?.canonicalize().ok()?.join("workspaces");
    let mut selected = selected(&offer.folder_keys, inventory, &root)?;
    let cwd = if selected.len() == 1 {
        selected.pop()?
    } else {
        state
            .builtin_workspace(
                offer.machine_id,
                offer.workspace_id,
                offer.target_agent_id,
                true,
            )
            .ok()?
    };
    Some(WorkspacePin {
        cwd,
        additional_dirs: selected,
    })
}

fn selected(
    keys: &[String],
    inventory: &[DiscoveredFolder],
    workspaces: &Path,
) -> Option<Vec<PathBuf>> {
    if keys.len() > MAX_AGENT_FOLDERS {
        return None;
    }
    if keys.is_empty() {
        return Some(Vec::new());
    }
    let mut paths = HashMap::new();
    // A repeated key is ambiguous, even if an inventory producer accidentally repeats a path.
    for entry in inventory {
        paths
            .entry(folder_key(&entry.path))
            .and_modify(|path| *path = None)
            .or_insert(Some(entry.path.as_str()));
    }
    let mut canonical = HashSet::new();
    for key in keys {
        if !valid_folder_key(key) {
            return None;
        }
        let path = Path::new(paths.get(key).copied().flatten()?);
        let stored = exact_directory(path)?;
        if stored.starts_with(workspaces) || !canonical.insert(stored) {
            return None;
        }
    }
    let mut selected = canonical.into_iter().collect::<Vec<_>>();
    selected.sort_unstable();
    Some(selected)
}

fn exact_directory(path: &Path) -> Option<PathBuf> {
    let actual = canonical_dir(path)?;
    (path.is_absolute() && actual.as_os_str() == path.as_os_str()).then_some(actual)
}

/// A held claim owns this pin even when the configured selection changes on Core.
pub(super) fn still_available(
    state: &ProfileState,
    offer: &WakeupOffer,
    pin: &WorkspacePin,
) -> bool {
    if exact_directory(&pin.cwd).is_none()
        || pin
            .additional_dirs
            .iter()
            .any(|dir| exact_directory(dir).is_none())
    {
        return false;
    }
    if offer.folder_keys.len() == 1 {
        return true;
    }
    state
        .builtin_workspace(
            offer.machine_id,
            offer.workspace_id,
            offer.target_agent_id,
            false,
        )
        .is_ok_and(|cwd| cwd == pin.cwd)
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

pub(super) fn canonical_dir(path: &Path) -> Option<PathBuf> {
    let canonical = path.canonicalize().ok()?;
    canonical.is_dir().then_some(canonical)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn folder(root: &Path, relative: &str) -> DiscoveredFolder {
        let path = root.join(relative);
        fs::create_dir_all(&path).unwrap();
        DiscoveredFolder {
            name: "same".into(),
            path: path.canonicalize().unwrap().to_str().unwrap().into(),
        }
    }

    #[test]
    fn resolves_exact_keys_and_canonical_order_independently_of_display_names() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let workspaces = root.join("workspaces");
        let first = folder(&root, "a/repo");
        let second = folder(&root, "b/repo");
        let private = folder(&workspaces, "m/w/a/work");
        let a = folder_key(&first.path);
        let b = folder_key(&second.path);
        let internal = folder_key(&private.path);
        let inventory = [first.clone(), second.clone(), private];
        assert_eq!(selected(&[], &inventory, &workspaces), Some(vec![]));
        assert_eq!(
            selected(std::slice::from_ref(&b), &inventory, &workspaces),
            Some(vec![PathBuf::from(&second.path)])
        );
        let both = Some(vec![
            PathBuf::from(&first.path),
            PathBuf::from(&second.path),
        ]);
        assert_eq!(
            selected(&[a.clone(), b.clone()], &inventory, &workspaces),
            both
        );
        assert_eq!(
            selected(&[b.clone(), a.clone()], &inventory, &workspaces),
            both
        );
        assert_eq!(
            selected(&[a.clone(), a.clone()], &inventory, &workspaces),
            None
        );
        assert_eq!(
            selected(&[a.clone(), internal], &inventory, &workspaces),
            None
        );
        assert_eq!(
            selected(
                std::slice::from_ref(&a),
                &[first.clone(), first.clone()],
                &workspaces
            ),
            None
        );
        fs::remove_dir(&first.path).unwrap();
        assert_eq!(selected(&[a.clone(), b], &inventory, &workspaces), None);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&second.path, &first.path).unwrap();
            assert_eq!(selected(&[a], &inventory, &workspaces), None);
        }
    }
}
