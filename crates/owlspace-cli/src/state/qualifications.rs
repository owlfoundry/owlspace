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
    pub binary_fingerprint: BinaryFingerprint,
    // Older evidence loads for compatibility but cannot match a current launch.
    #[serde(default)]
    pub launch_digest: String,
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
