//! Per-Agent cache of authorized Skill packages.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use owlspace_client::{ClientError, OwlSpaceClient};
use owlspace_types::{
    dispatch::DeliverySkillEntry,
    skills::{SkillDetail, SkillFileEncoding, SkillFilter, SkillList, SkillScope},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Secret, StateError, StateResult, integrations::AgentIntegration, storage};

const SCOPES: [SkillScope; 2] = [SkillScope::Workspace, SkillScope::Personal];
const MAX_FILES: usize = 64;
const MAX_BYTES: usize = 1024 * 1024;

/// Roots available to a particular launch, as authorized by that delivery.
#[derive(Clone, Debug, Default, Serialize)]
pub struct MaterializedSkills {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_dir: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub personal_dir: Option<PathBuf>,
    #[serde(skip)]
    pub(crate) cache_lock: Option<Arc<storage::Lock>>,
}

impl MaterializedSkills {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.workspace_dir.is_none() && self.personal_dir.is_none()
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = &Path> {
        self.workspace_dir
            .iter()
            .chain(&self.personal_dir)
            .map(PathBuf::as_path)
    }
}

/// Relative discovery path inside each harness-facing scope root.
pub(crate) const SKILL_DIR: &str = ".claude/skills";

#[derive(Default, Serialize)]
pub struct SyncReport {
    pub synced: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub workspace_dir: Option<PathBuf>,
    pub personal_dir: Option<PathBuf>,
}

/// Machine API read authority. A delivery fence is only needed for Agent fallback.
pub struct SkillSource {
    pub client: OwlSpaceClient,
    pub org: Uuid,
    pub workspace: Uuid,
    pub token: Secret,
    pub delivery_id: Option<Uuid>,
}

impl SkillSource {
    /// List visible packages without touching local state.
    /// # Errors
    /// Returns an error when the server request fails.
    pub async fn list(&self, scope: Option<SkillFilter>) -> StateResult<SkillList> {
        Ok(self
            .client
            .list_skills(
                self.org,
                self.workspace,
                self.token.expose(),
                scope,
                self.delivery_id,
            )
            .await?)
    }

    /// Read one package with this source's authorization.
    /// # Errors
    /// Returns an error when the server request fails.
    pub async fn get(&self, id: Uuid) -> StateResult<SkillDetail> {
        Ok(self
            .client
            .get_skill(
                self.org,
                self.workspace,
                id,
                self.token.expose(),
                self.delivery_id,
            )
            .await?)
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Manifest {
    workspace: BTreeMap<String, Entry>,
    personal: BTreeMap<String, Entry>,
}

#[derive(Deserialize, Serialize)]
struct Entry {
    id: Uuid,
    digest: String,
}

impl Manifest {
    fn entries(&mut self, scope: SkillScope) -> &mut BTreeMap<String, Entry> {
        match scope {
            SkillScope::Workspace => &mut self.workspace,
            SkillScope::Personal => &mut self.personal,
        }
    }
}

#[derive(Clone, Copy)]
struct Wanted<'a> {
    scope: SkillScope,
    slug: &'a str,
    digest: &'a str,
    id: Option<Uuid>,
}

#[derive(Default)]
struct Plan<'a> {
    manifest: Manifest,
    fetch: Vec<Wanted<'a>>,
    remove: Vec<PathBuf>,
    unchanged: usize,
    manifest_changed: bool,
}

impl Plan<'_> {
    fn changed(&self) -> bool {
        self.manifest_changed || !self.fetch.is_empty() || !self.remove.is_empty()
    }
}

impl AgentIntegration<'_> {
    /// Materialize an authoritative list for the specified scopes.
    /// # Errors
    /// Returns an error when package validation, a server read, or local storage fails.
    pub async fn sync_skills(
        &self,
        source: SkillSource,
        workspace_only: bool,
    ) -> StateResult<SyncReport> {
        let list = source
            .list(workspace_only.then_some(SkillFilter::Workspace))
            .await?;
        let wanted: Vec<_> = list
            .items
            .iter()
            .map(|item| Wanted {
                scope: item.scope,
                slug: &item.slug,
                digest: &item.digest,
                id: Some(item.id),
            })
            .collect();
        let scopes = if workspace_only {
            &SCOPES[..1]
        } else {
            &SCOPES
        };
        let (plan, dirs) = self
            .reconcile_skills(scopes, &wanted, false, || Ok(source))
            .await?;
        Ok(SyncReport {
            synced: plan.fetch.len(),
            unchanged: plan.unchanged,
            removed: plan.remove.len(),
            workspace_dir: dirs.workspace_dir,
            personal_dir: dirs.personal_dir,
        })
    }

    /// Materialize only packages named by the delivery. Without a cache miss the
    /// source (including credential lookup and all HTTP) is never needed.
    pub(crate) async fn delivery_skills(
        &self,
        skills: &[DeliverySkillEntry],
        source: impl FnOnce() -> StateResult<SkillSource>,
    ) -> StateResult<MaterializedSkills> {
        if skills.is_empty() {
            return Ok(MaterializedSkills::default());
        }
        let scopes: Vec<_> = SCOPES
            .into_iter()
            .filter(|scope| skills.iter().any(|skill| skill.scope == *scope))
            .collect();
        let wanted: Vec<_> = skills
            .iter()
            .map(|skill| Wanted {
                scope: skill.scope,
                slug: &skill.slug,
                digest: &skill.digest,
                id: None,
            })
            .collect();
        let (_, dirs) = self
            .reconcile_skills(&scopes, &wanted, true, source)
            .await?;
        Ok(dirs)
    }

    async fn reconcile_skills<'a>(
        &self,
        scopes: &[SkillScope],
        wanted: &[Wanted<'a>],
        pin: bool,
        source: impl FnOnce() -> StateResult<SkillSource>,
    ) -> StateResult<(Plan<'a>, MaterializedSkills)> {
        let root = self.root(false)?.map(|path| path.join("synced-skills"));
        let lock = if let Some(root) = &root
            && storage::directory_exists(root)?
        {
            storage::shared_lock(&root.join("sync.lock"))?
        } else {
            None
        };
        let plan = plan_sync(root.as_deref(), scopes, wanted)?;
        if !plan.changed() && (!pin || lock.is_some()) {
            return Ok((
                plan,
                materialized(root.as_deref(), wanted, if pin { lock } else { None }),
            ));
        }
        drop(lock);
        let root = self
            .root(true)?
            .ok_or(StateError::UnsafePath)?
            .join("synced-skills");
        storage::private_dir(&root)?;
        let lock = storage::lock(&root.join("sync.lock"))?;
        // Another OwlSpace writer may have finished while we were planning.
        let mut plan = plan_sync(Some(&root), scopes, wanted)?;
        if plan.changed() {
            apply(&root, &mut plan, source).await?;
        }
        drop(lock);
        let lock = if pin {
            let lock =
                storage::shared_lock(&root.join("sync.lock"))?.ok_or(StateError::UnsafePath)?;
            if plan_sync(Some(&root), scopes, wanted)?.changed() {
                return Err(StateError::Locked);
            }
            Some(lock)
        } else {
            None
        };
        Ok((plan, materialized(Some(&root), wanted, lock)))
    }
}

fn materialized(
    root: Option<&Path>,
    wanted: &[Wanted<'_>],
    lock: Option<storage::Lock>,
) -> MaterializedSkills {
    let scope_dir = |scope: SkillScope| {
        root.filter(|_| wanted.iter().any(|skill| skill.scope == scope))
            .map(|path| path.join(scope.as_str()))
    };
    MaterializedSkills {
        workspace_dir: scope_dir(SkillScope::Workspace),
        personal_dir: scope_dir(SkillScope::Personal),
        cache_lock: lock.map(Arc::new),
    }
}

fn skill_dir(root: &Path, scope: SkillScope, create: bool) -> StateResult<Option<PathBuf>> {
    let mut dir = root.join(scope.as_str());
    for part in ["", ".claude", "skills"] {
        if !part.is_empty() {
            dir.push(part);
        }
        if create {
            storage::private_dir(&dir)?;
        } else if !storage::directory_exists(&dir)? {
            return Ok(None);
        }
    }
    Ok(Some(dir))
}

fn plan_sync<'a>(
    root: Option<&Path>,
    scopes: &[SkillScope],
    wanted: &[Wanted<'a>],
) -> StateResult<Plan<'a>> {
    let root = match root {
        Some(path) if storage::directory_exists(path)? => Some(path),
        _ => None,
    };
    let mut plan = Plan::default();
    if let Some(root) = root
        && let Some(value) = storage::read(&root.join("manifest.json"))?
    {
        plan.manifest = serde_json::from_str(&value).map_err(|_| StateError::InvalidState)?;
    }
    for &scope in scopes {
        let dir = root
            .map(|path| skill_dir(path, scope, false))
            .transpose()?
            .flatten();
        let mut slugs = BTreeSet::new();
        let entries = plan.manifest.entries(scope);
        for skill in wanted.iter().filter(|skill| skill.scope == scope) {
            if !valid_slug(skill.slug) || !slugs.insert(skill.slug) {
                return Err(StateError::UnsafePath);
            }
            if let Some(entry) = entries.get_mut(skill.slug)
                && entry.digest == skill.digest
                && let Some(dir) = &dir
                && package_matches(&dir.join(skill.slug), skill.digest)?
            {
                plan.unchanged += 1;
                if let Some(id) = skill.id.filter(|id| *id != entry.id) {
                    entry.id = id;
                    plan.manifest_changed = true;
                }
            } else {
                plan.fetch.push(*skill);
            }
        }
        let len = entries.len();
        entries.retain(|slug, _| slugs.contains(slug.as_str()));
        plan.manifest_changed |= entries.len() != len;
        if let Some(dir) = dir {
            for child in dir.read_dir()? {
                let child = child?;
                if !child
                    .file_name()
                    .to_str()
                    .is_some_and(|name| slugs.contains(name))
                {
                    // This directory is exclusively managed by the cache.
                    if !storage::directory_exists(&child.path())? {
                        return Err(StateError::UnsafePath);
                    }
                    plan.remove.push(child.path());
                }
            }
        }
    }
    Ok(plan)
}

async fn apply(
    root: &Path,
    plan: &mut Plan<'_>,
    source: impl FnOnce() -> StateResult<SkillSource>,
) -> StateResult<()> {
    let manifest_path = root.join("manifest.json");
    if !plan.fetch.is_empty() {
        let source = source()?;
        let list = if plan.fetch.iter().any(|skill| skill.id.is_none()) {
            Some(source.list(None).await?)
        } else {
            None
        };
        for wanted in &plan.fetch {
            let id = wanted
                .id
                .or_else(|| {
                    list.as_ref()?
                        .items
                        .iter()
                        .find(|item| {
                            item.scope == wanted.scope
                                && item.slug == wanted.slug
                                && item.digest == wanted.digest
                        })
                        .map(|item| item.id)
                })
                .ok_or(ClientError::Protocol)?;
            let detail = source.get(id).await?;
            let summary = &detail.summary;
            if summary.id != id
                || summary.scope != wanted.scope
                || summary.slug != wanted.slug
                || summary.digest != wanted.digest
            {
                return Err(ClientError::Protocol.into());
            }
            let dir = skill_dir(root, wanted.scope, true)?.ok_or(StateError::UnsafePath)?;
            install(&dir, wanted, detail)?;
            plan.manifest.entries(wanted.scope).insert(
                wanted.slug.into(),
                Entry {
                    id,
                    digest: wanted.digest.into(),
                },
            );
            write_manifest(&manifest_path, &plan.manifest)?;
        }
    }
    for path in &plan.remove {
        fs::remove_dir_all(path)?;
    }
    if plan.manifest_changed && plan.fetch.is_empty() {
        write_manifest(&manifest_path, &plan.manifest)?;
    }
    Ok(())
}

fn write_manifest(path: &Path, manifest: &Manifest) -> StateResult<()> {
    let bytes = serde_json::to_vec_pretty(manifest).map_err(|_| StateError::InvalidState)?;
    storage::write(path, &bytes, true)
}

fn valid_slug(slug: &str) -> bool {
    (1..=64).contains(&slug.len())
        && valid_segment(slug)
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn valid_segment(segment: &str) -> bool {
    let portable = !matches!(segment, "" | "." | "..")
        && !segment
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\\' | ':'));
    #[cfg(not(windows))]
    return portable;
    #[cfg(windows)]
    {
        let name = segment
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_lowercase();
        portable
            && !(segment.ends_with(['.', ' '])
                || segment.contains(['<', '>', '"', '|', '?', '*'])
                || matches!(
                    name.as_str(),
                    "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
                )
                || name
                    .strip_prefix("com")
                    .or_else(|| name.strip_prefix("lpt"))
                    .is_some_and(|s| {
                        matches!(
                            s,
                            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                        )
                    }))
    }
}

fn valid_path(path: &str) -> bool {
    path.len() <= 256 && path.split('/').all(valid_segment)
}

fn digest(files: &BTreeMap<String, Vec<u8>>) -> StateResult<String> {
    // Core hashes sorted UTF-8 paths and raw file bytes, each length-prefixed.
    let mut hash = Sha256::new();
    for (path, content) in files {
        for bytes in [path.as_bytes(), content] {
            let len = u32::try_from(bytes.len()).map_err(|_| StateError::InvalidState)?;
            hash.update(len.to_be_bytes());
            hash.update(bytes);
        }
    }
    Ok(hex::encode(hash.finalize()))
}

fn package_matches(dir: &Path, expected: &str) -> StateResult<bool> {
    if !storage::directory_exists(dir)? {
        return Ok(false);
    }
    let mut files = BTreeMap::new();
    let mut budget = MAX_BYTES as u64;
    Ok(read_package(dir, "", &mut files, &mut budget)?
        && files.contains_key("SKILL.md")
        && digest(&files)? == expected)
}

fn read_package(
    dir: &Path,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    budget: &mut u64,
) -> StateResult<bool> {
    for child in dir.read_dir()? {
        let child = child?;
        let name = child.file_name();
        let Some(name) = name.to_str() else {
            return Ok(false);
        };
        let key = format!("{prefix}{name}");
        if !valid_path(&key) {
            return Ok(false);
        }
        let meta = child.path().symlink_metadata()?;
        storage::reject_link(&meta)?;
        if meta.is_dir() {
            if !read_package(&child.path(), &format!("{key}/"), files, budget)? {
                return Ok(false);
            }
        } else if meta.is_file() && meta.len() <= *budget && files.len() < MAX_FILES {
            let Some(content) = storage::read_bytes(&child.path())? else {
                return Ok(false);
            };
            let Ok(bytes) = u64::try_from(content.len()) else {
                return Ok(false);
            };
            let Some(left) = budget.checked_sub(bytes) else {
                return Ok(false);
            };
            *budget = left;
            files.insert(key, content);
        } else {
            return Ok(false);
        }
    }
    Ok(true)
}

fn install(dir: &Path, wanted: &Wanted<'_>, detail: SkillDetail) -> StateResult<()> {
    let mut files = BTreeMap::new();
    for file in detail.files {
        if !valid_path(&file.path) {
            return Err(StateError::UnsafePath);
        }
        let bytes = match file.encoding {
            SkillFileEncoding::Utf8 => file.content.into_bytes(),
            SkillFileEncoding::Base64 => STANDARD
                .decode(file.content)
                .map_err(|_| ClientError::Protocol)?,
        };
        if files.insert(file.path, bytes).is_some() {
            return Err(ClientError::Protocol.into());
        }
    }
    if !files.contains_key("SKILL.md") || digest(&files)? != wanted.digest {
        return Err(ClientError::Protocol.into());
    }
    // Keep staging outside the directory the harness scans.
    let stage = tempfile::tempdir_in(dir.parent().ok_or(StateError::UnsafePath)?)?;
    let package = stage.path().join("package");
    storage::private_dir(&package)?;
    for (path, bytes) in files {
        let target = package.join(path);
        storage::ensure_parents(target.parent().ok_or(StateError::UnsafePath)?)?;
        storage::write(&target, &bytes, false)?;
    }
    let destination = dir.join(wanted.slug);
    if !storage::directory_exists(&destination)? {
        fs::rename(package, destination)?;
        return Ok(());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, &package, CWD, &destination, RenameFlags::EXCHANGE) {
            Ok(()) => return Ok(()),
            Err(Errno::NOSYS | Errno::OPNOTSUPP | Errno::INVAL) => (),
            Err(error) => return Err(std::io::Error::from(error).into()),
        }
    }
    // Platforms without directory exchange still publish only complete packages.
    let old = stage.path().join("old");
    fs::rename(&destination, &old)?;
    if let Err(error) = fs::rename(package, &destination) {
        if fs::rename(old, destination).is_err() {
            let _ = stage.keep();
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
