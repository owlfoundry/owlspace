//! Per-Agent cache of authorized Skill packages.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use owlspace_client::{ClientError, OwlSpaceClient};
use owlspace_types::{
    dispatch::DeliverySkillEntry,
    skills::{
        MAX_SKILL_FILE_BYTES as MAX_FILE_BYTES, MAX_SKILL_FILES as MAX_FILES,
        MAX_SKILL_PACKAGE_BYTES as MAX_BYTES, SkillDetail, SkillFileEncoding, SkillFilter,
        SkillList, SkillScope,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Secret, StateError, StateResult, integrations::AgentIntegration, storage};

const SCOPES: [SkillScope; 3] = [
    SkillScope::Organization,
    SkillScope::Workspace,
    SkillScope::Personal,
];
const DOWNLOAD_CONCURRENCY: usize = 4;
const LEGACY_DELIVERY_LIMIT: usize = 100;

/// Roots available to a particular launch, as authorized by that delivery.
#[derive(Clone, Debug, Default, Serialize)]
pub struct MaterializedSkills {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization_dir: Option<PathBuf>,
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
        self.organization_dir.is_none()
            && self.workspace_dir.is_none()
            && self.personal_dir.is_none()
    }

    pub(crate) fn roots(&self) -> impl Iterator<Item = &Path> {
        self.personal_dir
            .iter()
            .chain(&self.workspace_dir)
            .chain(&self.organization_dir)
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
    pub organization_dir: Option<PathBuf>,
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

#[derive(Clone, Default, Deserialize, Serialize)]
struct Manifest {
    #[serde(default)]
    organization: BTreeMap<String, Entry>,
    workspace: BTreeMap<String, Entry>,
    personal: BTreeMap<String, Entry>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Entry {
    id: Uuid,
    digest: String,
}

impl Manifest {
    fn entries(&self, scope: SkillScope) -> &BTreeMap<String, Entry> {
        match scope {
            SkillScope::Organization => &self.organization,
            SkillScope::Workspace => &self.workspace,
            SkillScope::Personal => &self.personal,
        }
    }

    fn entries_mut(&mut self, scope: SkillScope) -> &mut BTreeMap<String, Entry> {
        match scope {
            SkillScope::Organization => &mut self.organization,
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
    previous: Manifest,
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
        shared_only: bool,
    ) -> StateResult<SyncReport> {
        let root = self.root(false)?.map(|path| path.join("synced-skills"));
        let before_list = {
            let _lock = cache_read_lock(root.as_deref())?;
            read_manifest(root.as_deref())?
        };
        let list = source.list(None).await?;
        let wanted: Vec<_> = list
            .items
            .iter()
            .filter(|item| !shared_only || item.scope != SkillScope::Personal)
            .map(|item| Wanted {
                scope: item.scope,
                slug: &item.slug,
                digest: &item.digest,
                id: Some(item.id),
            })
            .collect();
        let scopes = if shared_only { &SCOPES[..2] } else { &SCOPES };
        let (plan, dirs) = self
            .reconcile_skills(scopes, &wanted, false, Some(&before_list), || Ok(source))
            .await?;
        Ok(SyncReport {
            synced: plan.fetch.len(),
            unchanged: plan.unchanged,
            removed: plan.remove.len(),
            organization_dir: dirs.organization_dir,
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
        let represented = |scope| skills.iter().any(|skill| skill.scope == scope);
        // Older deployments cap mixed catalogs at 100 entries, ordered Workspace first.
        let partial_personal = skills.len() == LEGACY_DELIVERY_LIMIT
            && represented(SkillScope::Workspace)
            && represented(SkillScope::Personal);
        let mut effective = BTreeMap::<&str, &DeliverySkillEntry>::new();
        for skill in skills {
            let winner = effective.entry(&skill.slug).or_insert(skill);
            if skill.scope.precedence() > winner.scope.precedence() {
                *winner = skill;
            }
        }
        let wanted: Vec<_> = effective
            .into_values()
            .map(|skill| Wanted {
                scope: skill.scope,
                slug: &skill.slug,
                digest: &skill.digest,
                id: None,
            })
            .collect();
        let prune: Vec<_> = SCOPES
            .into_iter()
            .filter(|&scope| {
                wanted.iter().any(|skill| skill.scope == scope)
                    && !(partial_personal && scope == SkillScope::Personal)
            })
            .collect();
        let (_, dirs) = self
            .reconcile_skills(&prune, &wanted, true, None, source)
            .await?;
        Ok(dirs)
    }

    async fn reconcile_skills<'a>(
        &self,
        prune: &[SkillScope],
        wanted: &[Wanted<'a>],
        pin: bool,
        before_list: Option<&Manifest>,
        source: impl FnOnce() -> StateResult<SkillSource>,
    ) -> StateResult<(Plan<'a>, MaterializedSkills)> {
        let root = self.root(false)?.map(|path| path.join("synced-skills"));
        let lock = cache_read_lock(root.as_deref())?;
        let initial = plan_sync(root.as_deref(), prune, wanted)?;
        if !initial.changed() && (!pin || lock.is_some()) {
            return Ok((
                initial,
                materialized(
                    root.as_deref(),
                    prune,
                    wanted,
                    if pin { lock } else { None },
                )?,
            ));
        }
        drop(lock);
        let root = self
            .root(true)?
            .ok_or(StateError::UnsafePath)?
            .join("synced-skills");
        storage::private_dir(&root)?;
        let mut downloaded = download_packages(&root, &initial.fetch, source).await?;
        let lock_path = root.join("sync.lock");
        let lock = match storage::lock(&lock_path) {
            Ok(lock) => lock,
            Err(StateError::Locked) if pin => {
                // A matching launch can use packages another writer just published and pinned.
                let lock = storage::shared_lock(&lock_path)?.ok_or(StateError::Locked)?;
                let plan = plan_sync(Some(&root), prune, wanted)?;
                if plan.changed() {
                    return Err(StateError::Locked);
                }
                return Ok((plan, materialized(Some(&root), prune, wanted, Some(lock))?));
            }
            Err(error) => return Err(error),
        };
        let mut plan = plan_sync(Some(&root), prune, wanted)?;
        // Avoid publishing from a stale catalog or packages staged before another writer published.
        let previous = before_list.unwrap_or(&initial.previous);
        if plan.changed()
            && SCOPES.into_iter().any(|scope| {
                syncs_scope(scope, prune, wanted)
                    && previous.entries(scope) != plan.previous.entries(scope)
            })
        {
            return Err(StateError::Locked);
        }
        publish_packages(&root, &mut plan, &mut downloaded)?;
        drop(lock);
        let lock = if pin {
            let lock = storage::shared_lock(&lock_path)?.ok_or(StateError::UnsafePath)?;
            if plan_sync(Some(&root), prune, wanted)?.changed() {
                return Err(StateError::Locked);
            }
            Some(lock)
        } else {
            None
        };
        Ok((plan, materialized(Some(&root), prune, wanted, lock)?))
    }
}

fn cache_read_lock(root: Option<&Path>) -> StateResult<Option<storage::Lock>> {
    match root {
        Some(root) if storage::directory_exists(root)? => {
            storage::shared_lock(&root.join("sync.lock"))
        }
        _ => Ok(None),
    }
}

fn read_manifest(root: Option<&Path>) -> StateResult<Manifest> {
    if let Some(root) = root
        && storage::directory_exists(root)?
        && let Some(value) = storage::read(&root.join("manifest.json"))?
    {
        return serde_json::from_str(&value).map_err(|_| StateError::InvalidState);
    }
    Ok(Manifest::default())
}

fn materialized(
    root: Option<&Path>,
    prune: &[SkillScope],
    wanted: &[Wanted<'_>],
    lock: Option<storage::Lock>,
) -> StateResult<MaterializedSkills> {
    let scope_dir = |scope: SkillScope| -> StateResult<Option<PathBuf>> {
        let Some(root) = root.filter(|_| wanted.iter().any(|skill| skill.scope == scope)) else {
            return Ok(None);
        };
        let dir = root.join(scope.as_str());
        if !prune.contains(&scope) {
            // A partial catalog is additive, but mounting the root exposes every package.
            for child in dir.join(SKILL_DIR).read_dir()? {
                let name = child?.file_name();
                if !wanted
                    .iter()
                    .any(|skill| skill.scope == scope && name == skill.slug)
                {
                    return Ok(None);
                }
            }
        }
        Ok(Some(dir))
    };
    Ok(MaterializedSkills {
        organization_dir: scope_dir(SkillScope::Organization)?,
        workspace_dir: scope_dir(SkillScope::Workspace)?,
        personal_dir: scope_dir(SkillScope::Personal)?,
        cache_lock: lock.map(Arc::new),
    })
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

fn syncs_scope(scope: SkillScope, prune: &[SkillScope], wanted: &[Wanted<'_>]) -> bool {
    prune.contains(&scope) || wanted.iter().any(|skill| skill.scope == scope)
}

fn plan_sync<'a>(
    root: Option<&Path>,
    prune: &[SkillScope],
    wanted: &[Wanted<'a>],
) -> StateResult<Plan<'a>> {
    let root = match root {
        Some(path) if storage::directory_exists(path)? => Some(path),
        _ => None,
    };
    let previous = read_manifest(root)?;
    let mut plan = Plan {
        manifest: previous.clone(),
        previous,
        ..Plan::default()
    };
    for scope in SCOPES {
        if !syncs_scope(scope, prune, wanted) {
            continue;
        }
        let dir = root
            .map(|path| skill_dir(path, scope, false))
            .transpose()?
            .flatten();
        let mut slugs = BTreeSet::new();
        let entries = plan.manifest.entries_mut(scope);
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
        if !prune.contains(&scope) {
            continue;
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

struct Downloaded {
    id: Uuid,
    stage: tempfile::TempDir,
}

type Downloads<'a> = BTreeMap<(&'static str, &'a str), Downloaded>;

async fn download_packages<'a>(
    root: &Path,
    fetch: &[Wanted<'a>],
    source: impl FnOnce() -> StateResult<SkillSource>,
) -> StateResult<Downloads<'a>> {
    if fetch.is_empty() {
        return Ok(BTreeMap::new());
    }
    let source = source()?;
    let list = if fetch.iter().any(|skill| skill.id.is_none()) {
        Some(source.list(None).await?)
    } else {
        None
    };
    let requests: Vec<_> = fetch
        .iter()
        .copied()
        .map(|wanted| {
            let source = &source;
            let id = wanted.id.or_else(|| {
                list.as_ref()?
                    .items
                    .iter()
                    .find(|item| {
                        item.scope == wanted.scope
                            && item.slug == wanted.slug
                            && item.digest == wanted.digest
                    })
                    .map(|item| item.id)
            });
            async move {
                let id = id.ok_or(ClientError::Protocol)?;
                let detail = source.get(id).await?;
                let summary = &detail.summary;
                if summary.id != id
                    || summary.scope != wanted.scope
                    || summary.slug != wanted.slug
                    || summary.digest != wanted.digest
                {
                    return Err(ClientError::Protocol.into());
                }
                let root = root.to_path_buf();
                let digest = wanted.digest.to_owned();
                let stage = tokio::task::spawn_blocking(move || {
                    let files = decode_package(&digest, detail)?;
                    stage_package(&root, files)
                })
                .await
                .map_err(std::io::Error::other)??;
                Ok((
                    (wanted.scope.as_str(), wanted.slug),
                    Downloaded { id, stage },
                ))
            }
        })
        .collect();
    stream::iter(requests)
        .buffer_unordered(DOWNLOAD_CONCURRENCY)
        .try_collect()
        .await
}

fn publish_packages<'a>(
    root: &Path,
    plan: &mut Plan<'a>,
    downloaded: &mut Downloads<'a>,
) -> StateResult<()> {
    // Replanning under the lock may reveal a miss that was a hit before downloading.
    if plan
        .fetch
        .iter()
        .any(|wanted| !downloaded.contains_key(&(wanted.scope.as_str(), wanted.slug)))
    {
        return Err(StateError::Locked);
    }
    for wanted in &plan.fetch {
        let package = downloaded
            .get_mut(&(wanted.scope.as_str(), wanted.slug))
            .ok_or(StateError::Locked)?;
        let dir = skill_dir(root, wanted.scope, true)?.ok_or(StateError::UnsafePath)?;
        install(&dir.join(wanted.slug), &mut package.stage)?;
        plan.manifest.entries_mut(wanted.scope).insert(
            wanted.slug.into(),
            Entry {
                id: package.id,
                digest: wanted.digest.into(),
            },
        );
    }
    for path in &plan.remove {
        fs::remove_dir_all(path)?;
    }
    if plan.manifest_changed || !plan.fetch.is_empty() {
        write_manifest(&root.join("manifest.json"), &plan.manifest)?;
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
        } else if meta.is_file()
            && meta.len() <= (MAX_FILE_BYTES as u64).min(*budget)
            && files.len() < MAX_FILES
        {
            let Some(content) = storage::read_bytes(&child.path())? else {
                return Ok(false);
            };
            let Ok(bytes) = u64::try_from(content.len()) else {
                return Ok(false);
            };
            let Some(left) = budget
                .checked_sub(bytes)
                .filter(|_| bytes <= MAX_FILE_BYTES as u64)
            else {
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

fn decode_package(
    expected_digest: &str,
    detail: SkillDetail,
) -> StateResult<BTreeMap<String, Vec<u8>>> {
    if detail.files.len() > MAX_FILES {
        return Err(ClientError::Protocol.into());
    }
    let mut files = BTreeMap::new();
    let mut budget = MAX_BYTES;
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
        budget = budget
            .checked_sub(bytes.len())
            .filter(|_| bytes.len() <= MAX_FILE_BYTES)
            .ok_or(ClientError::Protocol)?;
        if files.insert(file.path, bytes).is_some() {
            return Err(ClientError::Protocol.into());
        }
    }
    if !files.contains_key("SKILL.md") || digest(&files)? != expected_digest {
        return Err(ClientError::Protocol.into());
    }
    Ok(files)
}

fn stage_package(root: &Path, files: BTreeMap<String, Vec<u8>>) -> StateResult<tempfile::TempDir> {
    // Keep staging outside the directory the harness scans, on the same filesystem.
    let stage = tempfile::tempdir_in(root)?;
    let package = stage.path().join("package");
    storage::private_dir(&package)?;
    for (path, bytes) in files {
        let target = package.join(path);
        storage::ensure_parents(target.parent().ok_or(StateError::UnsafePath)?)?;
        storage::write(&target, &bytes, false)?;
    }
    Ok(stage)
}

fn install(destination: &Path, stage: &mut tempfile::TempDir) -> StateResult<()> {
    let package = stage.path().join("package");
    if !storage::directory_exists(destination)? {
        fs::rename(package, destination)?;
        return Ok(());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, &package, CWD, destination, RenameFlags::EXCHANGE) {
            Ok(()) => return Ok(()),
            Err(Errno::NOSYS | Errno::OPNOTSUPP | Errno::INVAL) => (),
            Err(error) => return Err(std::io::Error::from(error).into()),
        }
    }
    // Platforms without directory exchange still publish only complete packages.
    let old = stage.path().join("old");
    fs::rename(destination, &old)?;
    if let Err(error) = fs::rename(package, destination) {
        if fs::rename(&old, destination).is_err() {
            // Keep the previous package recoverable after a failed rollback.
            stage.disable_cleanup(true);
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
