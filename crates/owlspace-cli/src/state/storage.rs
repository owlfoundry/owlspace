use std::{
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{StateError, StateResult};

const SCHEMA: u32 = 1;

pub(super) fn reject_link(metadata: &Metadata) -> StateResult<()> {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
    };
    #[cfg(not(windows))]
    let reparse = false;
    if metadata.file_type().is_symlink() || reparse {
        return Err(StateError::UnsafePath);
    }
    Ok(())
}

/// Verify every existing path component. The last component alone may be absent.
fn inspect(path: &Path) -> StateResult<Option<Metadata>> {
    if !path.is_absolute() {
        return Err(StateError::UnsafePath);
    }
    let mut visited = PathBuf::new();
    let mut components = path.components().peekable();
    let mut metadata = None;
    while let Some(component) = components.next() {
        match component {
            Component::Prefix(_) => {
                visited.push(component);
                continue;
            }
            Component::RootDir | Component::Normal(_) => visited.push(component),
            _ => return Err(StateError::UnsafePath),
        }
        match fs::symlink_metadata(&visited) {
            Ok(current) => {
                reject_link(&current)?;
                if components.peek().is_some() && !current.is_dir() {
                    return Err(StateError::UnsafePath);
                }
                metadata = Some(current);
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && components.peek().is_none() =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(metadata)
}

#[cfg(unix)]
fn verify_mode(metadata: &Metadata, mode: u32) -> StateResult<()> {
    use std::os::unix::fs::MetadataExt;
    if metadata.uid() != rustix::process::geteuid().as_raw() || metadata.mode() & 0o7777 != mode {
        return Err(StateError::PrivatePermissions);
    }
    Ok(())
}

fn verify_dir(path: &Path, metadata: &Metadata) -> StateResult<()> {
    if !metadata.is_dir() {
        return Err(StateError::UnsafePath);
    }
    #[cfg(unix)]
    {
        let _ = path;
        verify_mode(metadata, 0o700)?;
    }
    #[cfg(windows)]
    super::windows_acl::verify(path, true)?;
    Ok(())
}

fn verify_file(path: &Path, metadata: &Metadata, file: &File) -> StateResult<()> {
    let opened = file.metadata()?;
    reject_link(&opened)?;
    if !metadata.is_file() || !opened.is_file() {
        return Err(StateError::UnsafePath);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        if (metadata.dev(), metadata.ino()) != (opened.dev(), opened.ino()) || opened.nlink() != 1 {
            return Err(StateError::UnsafePath);
        }
        verify_mode(&opened, 0o600)?;
    }
    #[cfg(windows)]
    super::windows_acl::verify(path, false)?;
    Ok(())
}

fn create_dir(path: &Path) -> StateResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => sync_parent(path)?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error.into()),
        }
    }
    #[cfg(windows)]
    super::windows_acl::create(path)?;
    Ok(())
}

/// Create one private directory or validate an existing one. Parent components must exist.
pub(super) fn private_dir(path: &Path) -> StateResult<()> {
    if let Some(metadata) = inspect(path)? {
        return verify_dir(path, &metadata);
    }
    create_dir(path)?;
    verify_dir(path, &inspect(path)?.ok_or(StateError::UnsafePath)?)
}

fn check_parent(path: &Path) -> StateResult<()> {
    let dir = path.parent().ok_or(StateError::UnsafePath)?;
    verify_dir(dir, &inspect(dir)?.ok_or(StateError::UnsafePath)?)
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options
}

#[derive(Debug)]
pub(crate) struct Lock {
    held: File,
}

impl Drop for Lock {
    fn drop(&mut self) {
        // On Unix a concurrent fork can retain the open file description
        // until exec. Release the lock now, not on its last close.
        let _ = self.held.unlock();
    }
}

#[cfg(all(test, unix))]
#[test]
fn lock_releases_even_if_the_open_file_description_is_still_shared() {
    let dir = tempfile::tempdir().unwrap();
    let home = super::StateHome::open(dir.path().canonicalize().unwrap().join("state")).unwrap();
    let path = home.root().join("shared.lock");
    let held = lock(&path).unwrap();
    let inherited = held.held.try_clone().unwrap();
    assert!(matches!(lock(&path), Err(StateError::Locked)));
    drop(held);
    let reacquired = lock(&path).unwrap();
    drop(inherited);
    assert!(matches!(lock(&path), Err(StateError::Locked)));
    drop(reacquired);
}

pub(super) fn lock(path: &Path) -> StateResult<Lock> {
    check_parent(path)?;
    let previous = inspect(path)?;
    if previous
        .as_ref()
        .is_some_and(|metadata| !metadata.is_file())
    {
        return Err(StateError::UnsafePath);
    }
    let file = options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    verify_file(path, &inspect(path)?.ok_or(StateError::UnsafePath)?, &file)?;
    match file.try_lock() {
        Ok(()) => Ok(Lock { held: file }),
        Err(TryLockError::WouldBlock) => Err(StateError::Locked),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Read-only lock on an existing cache, held while a harness can read it.
pub(super) fn shared_lock(path: &Path) -> StateResult<Option<Lock>> {
    check_parent(path)?;
    let Some(metadata) = inspect(path)? else {
        return Ok(None);
    };
    if !metadata.is_file() {
        return Err(StateError::UnsafePath);
    }
    let file = options().read(true).open(path)?;
    verify_file(path, &metadata, &file)?;
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(Lock { held: file })),
        Err(TryLockError::WouldBlock) => Err(StateError::Locked),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

pub(super) fn read(path: &Path) -> StateResult<Option<String>> {
    read_bytes(path)?
        .map(|bytes| String::from_utf8(bytes).map_err(|_| StateError::InvalidState))
        .transpose()
}

pub(super) fn read_bytes(path: &Path) -> StateResult<Option<Vec<u8>>> {
    check_parent(path)?;
    let Some(metadata) = inspect(path)? else {
        return Ok(None);
    };
    if !metadata.is_file() {
        return Err(StateError::UnsafePath);
    }
    let mut file = options().read(true).open(path)?;
    verify_file(path, &metadata, &file)?;
    let mut value = Vec::new();
    file.read_to_end(&mut value)?;
    Ok(Some(value))
}

pub(super) fn write(path: &Path, bytes: &[u8], replace: bool) -> StateResult<()> {
    write_checked(path, bytes, replace, || Ok(true)).map(|_| ())
}

/// Stage and flush bytes before the owner's final check. The check and the rename
/// are serialized by the caller's lock with other OwlSpace writers.
pub(super) fn write_checked(
    path: &Path,
    bytes: &[u8],
    replace: bool,
    check: impl FnOnce() -> StateResult<bool>,
) -> StateResult<bool> {
    check_parent(path)?;
    if let Some(metadata) = inspect(path)? {
        if !replace {
            return Err(StateError::AlreadyExists);
        }
        if !metadata.is_file() {
            return Err(StateError::UnsafePath);
        }
        verify_file(path, &metadata, &options().read(true).open(path)?)?;
    }
    // NamedTempFile opens with create_new in this directory. Its Unix default is 0600.
    let mut file = tempfile::Builder::new()
        .prefix(".owlspace-")
        .tempfile_in(path.parent().ok_or(StateError::UnsafePath)?)?;
    verify_file(file.path(), &file.as_file().metadata()?, file.as_file())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if !check()? {
        return Ok(false);
    }
    let result = if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    };
    result.map_err(|error| match error.error.kind() {
        io::ErrorKind::AlreadyExists => StateError::AlreadyExists,
        _ => error.error.into(),
    })?;
    sync_parent(path)?;
    Ok(true)
}

pub(super) fn remove(path: &Path) -> StateResult<()> {
    remove_checked(path, || Ok(true)).map(|_| ())
}

pub(super) fn remove_checked(
    path: &Path,
    check: impl FnOnce() -> StateResult<bool>,
) -> StateResult<bool> {
    check_parent(path)?;
    let Some(metadata) = inspect(path)? else {
        return Ok(false);
    };
    if !metadata.is_file() {
        return Err(StateError::UnsafePath);
    }
    verify_file(path, &metadata, &options().read(true).open(path)?)?;
    if !check()? {
        return Ok(false);
    }
    fs::remove_file(path)?;
    sync_parent(path)?;
    Ok(true)
}

fn sync_parent(path: &Path) -> StateResult<()> {
    #[cfg(unix)]
    File::open(path.parent().ok_or(StateError::UnsafePath)?)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Format {
    Json,
    Toml,
}

#[derive(Deserialize)]
struct Version {
    schema_version: u32,
}

#[derive(Serialize)]
struct Document<T> {
    schema_version: u32,
    #[serde(flatten)]
    data: T,
}

fn decode<T: DeserializeOwned>(
    text: &str,
    format: Format,
    supported: u32,
) -> StateResult<(T, u32)> {
    let version: Version = match format {
        Format::Json => serde_json::from_str(text).map_err(|_| StateError::InvalidState)?,
        Format::Toml => toml::from_str(text).map_err(|_| StateError::InvalidState)?,
    };
    let version = version.schema_version;
    if version > supported {
        return Err(StateError::FutureSchema { version });
    }
    if version < SCHEMA {
        return Err(StateError::InvalidState);
    }
    // Read compatible fields directly so attempt generation keys retain their JSON types.
    let value = match format {
        Format::Json => serde_json::from_str(text).map_err(|_| StateError::InvalidState),
        Format::Toml => toml::from_str(text).map_err(|_| StateError::InvalidState),
    }?;
    Ok((value, version))
}

pub(super) fn load<T: DeserializeOwned>(path: &Path, format: Format) -> StateResult<Option<T>> {
    Ok(load_versioned(path, format, SCHEMA)?.map(|(value, _)| value))
}

pub(super) fn load_versioned<T: DeserializeOwned>(
    path: &Path,
    format: Format,
    supported: u32,
) -> StateResult<Option<(T, u32)>> {
    read(path)?
        .map(|data| decode(&data, format, supported))
        .transpose()
}

pub(super) fn save<T: Serialize>(
    path: &Path,
    format: Format,
    data: &T,
    replace: bool,
) -> StateResult<()> {
    save_versioned(path, format, data, replace, SCHEMA)
}

pub(super) fn save_versioned<T: Serialize>(
    path: &Path,
    format: Format,
    data: &T,
    replace: bool,
    schema_version: u32,
) -> StateResult<()> {
    let document = Document {
        schema_version,
        data,
    };
    let bytes = match format {
        Format::Json => {
            serde_json::to_vec_pretty(&document).map_err(|_| StateError::InvalidState)?
        }
        Format::Toml => toml::to_string_pretty(&document)
            .map_err(|_| StateError::InvalidState)?
            .into_bytes(),
    };
    write(path, &bytes, replace)
}

/// Create missing standard platform base directory components without following links.
pub(super) fn ensure_parents(path: &Path) -> StateResult<()> {
    match inspect(path) {
        Ok(Some(metadata)) if metadata.is_dir() => Ok(()),
        Ok(Some(_)) => Err(StateError::UnsafePath),
        Ok(None) => create_dir(path),
        Err(StateError::Io(io::ErrorKind::NotFound)) => {
            ensure_parents(path.parent().ok_or(StateError::UnsafePath)?)?;
            create_dir(path)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn directory_exists(path: &Path) -> StateResult<bool> {
    let Some(metadata) = inspect(path)? else {
        return Ok(false);
    };
    verify_dir(path, &metadata)?;
    Ok(true)
}
