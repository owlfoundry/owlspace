use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde::{Deserialize, Serialize};

use super::{
    StateHome, StateResult,
    storage::{self, Format},
};

const FILE: &str = "qualifications.json";
const LOCK: &str = ".qualifications.lock";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct BinaryFingerprint {
    pub size: u64,
    pub mtime: SystemTime,
    pub version: String,
}

impl BinaryFingerprint {
    pub(crate) fn read(path: &Path, version: String) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            size: metadata.len(),
            mtime: metadata.modified().ok()?,
            version,
        })
    }

    pub(crate) fn matches_file(&self, path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|metadata| {
            self.size == metadata.len()
                && metadata.modified().is_ok_and(|mtime| self.mtime == mtime)
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent capability observations"
)]
pub(crate) struct Qualification {
    pub native_resume: bool,
    pub live_steer: bool,
    pub confirmed_stop: bool,
    pub qualified_for_unattended: bool,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Installation {
    pub harness: String,
    pub channel: String,
    pub binary_canonical_path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_dir: Option<PathBuf>,
    pub binary_fingerprint: BinaryFingerprint,
    // Records without a launch digest remain readable but cannot qualify a launch.
    #[serde(default)]
    pub launch_digest: String,
}

impl Installation {
    pub(crate) fn matches_executable(&self, canonical: &Path, entry: &Path) -> bool {
        canonical == self.binary_canonical_path
            && self.entry_dir.as_deref().or_else(|| canonical.parent()) == Some(entry)
            && self.binary_fingerprint.matches_file(canonical)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct QualificationRecord {
    pub installation: Installation,
    pub evidence: Qualification,
    pub qualified_at: SystemTime,
}

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Qualifications {
    records: Vec<QualificationRecord>,
}

impl Qualifications {
    pub(crate) fn lookup(&self, installation: &Installation) -> Option<&QualificationRecord> {
        self.records
            .iter()
            .find(|record| record.installation == *installation)
    }
}

impl StateHome {
    pub(crate) fn qualifications(&self) -> StateResult<Qualifications> {
        if !self.exists()? {
            return Ok(Qualifications::default());
        }
        Ok(storage::load(&self.root.join(FILE), Format::Json)?.unwrap_or_default())
    }

    pub(crate) fn record_qualification(&self, record: QualificationRecord) -> StateResult<()> {
        storage::private_dir(&self.root)?;
        let _guard = storage::lock(&self.root.join(LOCK))?;
        let mut qualifications = self.qualifications()?;
        // Keep only the current result for each native channel. Older/broken installations
        // cannot become qualified again just by changing the PATH back.
        qualifications.records.retain(|old| {
            old.installation.harness != record.installation.harness
                || old.installation.channel != record.installation.channel
        });
        qualifications.records.push(record);
        storage::save(&self.root.join(FILE), Format::Json, &qualifications, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_cache_without_launch_digest_remains_readable_but_cannot_qualify() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let home = StateHome::open(dir.join("state")).unwrap();
        let binary = dir.join("codex");
        fs::write(&binary, b"fixture binary").unwrap();
        let fingerprint = BinaryFingerprint::read(&binary, "9.8.7".into()).unwrap();
        let evidence = Qualification {
            native_resume: true,
            confirmed_stop: true,
            qualified_for_unattended: true,
            ..Qualification::default()
        };
        let legacy = serde_json::json!({"records": [{
            "installation": {
                "harness": "codex", "channel": "app-server",
                "binary_canonical_path": binary, "binary_fingerprint": fingerprint,
            },
            "evidence": evidence,
            "qualified_at": SystemTime::UNIX_EPOCH,
        }]});
        storage::private_dir(&home.root).unwrap();
        storage::save(&home.root.join(FILE), Format::Json, &legacy, true).unwrap();

        let cache = home.qualifications().unwrap();
        assert_eq!(cache.records.len(), 1);
        assert_eq!(cache.records[0].evidence, evidence);
        assert_eq!(cache.records[0].installation.launch_digest, "");
        let current = Installation {
            launch_digest: crate::harnesses::find("codex")
                .unwrap()
                .channel("app-server")
                .unwrap()
                .launch_digest(),
            ..cache.records[0].installation.clone()
        };
        assert!(current.binary_fingerprint.matches_file(&binary));
        assert!(cache.lookup(&current).is_none());
    }
}
