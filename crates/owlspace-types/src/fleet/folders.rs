use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

/// Selection bounds, measured in exact UTF-8 bytes rather than Unicode characters.
pub const MAX_AGENT_FOLDERS: usize = 64;
pub const MAX_FOLDER_PATH_BYTES: usize = 2048;
pub const MAX_MACHINE_FOLDERS: usize = 2048;
pub const MAX_FOLDER_REPORT_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_FOLDER_TARGETS: usize = 2048;

/// A local inventory lookup key. Never treat it as authentication or as a usable path.
#[must_use]
pub fn folder_key(path: &str) -> String {
    hex::encode(Sha256::digest(path.as_bytes()))
}

#[must_use]
pub fn valid_folder_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// This verifies representation only. Inventory membership and canonicality have separate owners.
#[must_use]
pub fn valid_folder_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_FOLDER_PATH_BYTES && !path.contains('\0')
}

#[must_use]
pub fn valid_folder_selection(paths: &[String]) -> bool {
    let mut distinct = HashSet::new();
    paths.len() <= MAX_AGENT_FOLDERS
        && paths
            .iter()
            .all(|path| valid_folder_path(path) && distinct.insert(path))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
pub struct MultiFolderLane {
    pub harness: &'static str,
    pub channel: &'static str,
    /// A single-channel harness needs no explicit channel override.
    pub allow_unspecified_channel: bool,
}

pub const MULTI_FOLDER_LANES: &[MultiFolderLane] = &[
    MultiFolderLane {
        harness: "claude",
        channel: "headless-stream",
        allow_unspecified_channel: false,
    },
    MultiFolderLane {
        harness: "codex",
        channel: "app-server",
        allow_unspecified_channel: true,
    },
    MultiFolderLane {
        harness: "a13n-harness-ui",
        channel: "acp",
        allow_unspecified_channel: true,
    },
    MultiFolderLane {
        harness: "antigravity",
        channel: "acp",
        allow_unspecified_channel: true,
    },
    MultiFolderLane {
        harness: "opencode",
        channel: "acp",
        allow_unspecified_channel: true,
    },
    MultiFolderLane {
        harness: "kimi-code",
        channel: "acp",
        allow_unspecified_channel: true,
    },
];

#[must_use]
pub fn agent_folder_limit(harness: Option<&str>, channel: Option<&str>) -> usize {
    if MULTI_FOLDER_LANES.iter().any(|lane| {
        harness == Some(lane.harness)
            && channel.map_or(lane.allow_unspecified_channel, |channel| {
                lane.channel == channel
            })
    }) {
        MAX_AGENT_FOLDERS
    } else {
        1
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscoveredFolder {
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    #[schema(min_length = 1, max_length = 2048)]
    pub path: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderInventory {
    #[schema(max_items = 2048)]
    pub directories: Vec<DiscoveredFolder>,
    #[schema(max_items = 2048)]
    pub suggestions: Vec<FolderSuggestion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FolderSuggestion {
    #[schema(min_length = 1, max_length = 128)]
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(min_length = 1, max_length = 128)]
    pub name: Option<String>,
    /// Zero-based indices into the enclosing directory array, in source display order.
    #[schema(min_items = 1, max_items = 64)]
    pub roots: Vec<usize>,
}

/// Browser response visible only to the owner of this attached local Machine.
#[derive(Serialize, ToSchema)]
pub struct MachineAgentFolders {
    pub inventory: FolderInventory,
    pub agents: Vec<AgentFolders>,
    pub multi_folder_lanes: &'static [MultiFolderLane],
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AgentFolders {
    pub agent_id: Uuid,
    pub name: String,
    pub workspace_folders: Vec<String>,
    pub stale_folders: Vec<String>,
    pub folders_revision: i64,
    pub max_folders: usize,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetAgentFolders {
    #[schema(max_items = 64)]
    pub folders: Vec<String>,
    #[schema(min_items = 1, max_items = 2048)]
    pub targets: Vec<AgentFoldersTarget>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFoldersTarget {
    pub agent_id: Uuid,
    #[schema(minimum = 0)]
    pub expected_folders_revision: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentFoldersStatus {
    Changed,
    Unchanged,
    Conflict,
    Incompatible,
    Stale,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AgentFoldersResult {
    pub agent_id: Uuid,
    pub status: AgentFoldersStatus,
    pub applied: bool,
    pub folders_revision: i64,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct SetAgentFoldersResult {
    pub applied: bool,
    pub targets: Vec<AgentFoldersResult>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_use_the_exact_original_utf8() {
        assert_eq!(
            folder_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let key = folder_key("C:\\例\\repo");
        assert!(valid_folder_key(&key));
        assert!(!valid_folder_key(&key.to_uppercase()));
        assert_ne!(key, folder_key("c:\\例\\repo"));
        assert_ne!(folder_key("/é"), folder_key("/e\u{301}"));
    }

    #[test]
    fn folder_limits_are_lane_specific() {
        for lane in MULTI_FOLDER_LANES {
            assert_eq!(
                agent_folder_limit(Some(lane.harness), Some(lane.channel)),
                64
            );
            assert_eq!(agent_folder_limit(Some(lane.harness), Some("unknown")), 1);
            assert_eq!(
                agent_folder_limit(Some(lane.harness), None),
                if lane.allow_unspecified_channel {
                    64
                } else {
                    1
                }
            );
        }
        for harness in ["unknown", "pi", "openclaw", "claude"] {
            assert_eq!(
                agent_folder_limit(Some(harness), Some("interactive-pty")),
                1
            );
        }
    }
}
