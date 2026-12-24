use std::{
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant},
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

#[test]
fn contended_state_lock_retries_after_holder_releases() {
    use std::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    let home = super::StateHome::open(dir.path().canonicalize().unwrap().join("state")).unwrap();
    let path = home.root().join(".state.lock");
    let held = lock(&path).unwrap();
    let contender = open_lock(&path).unwrap();
    let (blocked, observed) = mpsc::channel();
    let (released, retry) = mpsc::channel();
    thread::scope(|scope| {
        let path = &path;
        let waiter = scope.spawn(move || {
            acquire(path, contender, || {
                blocked.send(()).unwrap();
                retry.recv_timeout(Duration::from_secs(5)).unwrap();
                true
            })
            .unwrap()
        });
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(lock(path), Err(StateError::Locked)));
        drop(held);
        released.send(()).unwrap();
        let acquired = waiter.join().unwrap();
        assert!(matches!(lock(path), Err(StateError::Locked)));
        drop(acquired);
    });
}

#[test]
fn state_lock_reports_contention_at_the_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let home = super::StateHome::open(dir.path().canonicalize().unwrap().join("state")).unwrap();
    let path = home.root().join(".state.lock");
    let _held = lock(&path).unwrap();
    let contender = open_lock(&path).unwrap();
    let timeout = Duration::from_millis(20);
    let start = Instant::now();
    assert!(matches!(
        lock_state_for(&path, contender, timeout),
        Err(StateError::Locked)
    ));
    assert!(start.elapsed() >= timeout);
}

#[cfg(unix)]
#[test]
fn retried_lock_rejects_a_replaced_inode() {
    let dir = tempfile::tempdir().unwrap();
    let home = super::StateHome::open(dir.path().canonicalize().unwrap().join("state")).unwrap();
    let path = home.root().join(".state.lock");
    let mut held = Some(lock(&path).unwrap());
    let contender = open_lock(&path).unwrap();
    let mut replacement = None;
    let result = acquire(&path, contender, || {
        fs::remove_file(&path).unwrap();
        replacement = Some(lock(&path).unwrap());
        drop(held.take().unwrap());
        true
    });
    assert!(matches!(result, Err(StateError::UnsafePath)));
    assert!(matches!(lock(&path), Err(StateError::Locked)));
    drop(replacement.unwrap());
}

/// Acquire an operation lock without retrying contention.
pub(super) fn lock(path: &Path) -> StateResult<Lock> {
    acquire(path, open_lock(path)?, || false)
}

/// Serialize local state updates while bounding contention with another process.
pub(super) fn lock_state(path: &Path) -> StateResult<Lock> {
    lock_state_for(path, open_lock(path)?, Duration::from_secs(2))
}

fn lock_state_for(path: &Path, file: File, timeout: Duration) -> StateResult<Lock> {
    let deadline = Instant::now() + timeout;
    let mut delay = Duration::from_millis(5);
    acquire(path, file, || {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        thread::sleep(delay.min(remaining));
        delay = (delay * 2).min(Duration::from_millis(50));
        true
    })
}

fn open_lock(path: &Path) -> StateResult<File> {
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
    Ok(file)
}

fn acquire(path: &Path, file: File, mut retry: impl FnMut() -> bool) -> StateResult<Lock> {
    let mut retried = false;
    loop {
        match file.try_lock() {
            Ok(()) => {
                let lock = Lock { held: file };
                if retried {
                    verify_retried_lock(path, &lock.held)?;
                }
                return Ok(lock);
            }
            Err(TryLockError::WouldBlock) if retry() => retried = true,
            Err(TryLockError::WouldBlock) => return Err(StateError::Locked),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

fn verify_retried_lock(path: &Path, file: &File) -> StateResult<()> {
    // Cleanup or external changes may have removed the original lock file while
    // this handle was waiting. Never serialize writers on a detached file.
    check_parent(path)?;
    verify_file(path, &inspect(path)?.ok_or(StateError::UnsafePath)?, file)?;
    #[cfg(windows)]
    {
        use winapi_util::file::information;

        let current = options().read(true).open(path)?;
        let current = information(&current)?;
        let opened = information(file)?;
        if (current.volume_serial_number(), current.file_index())
            != (opened.volume_serial_number(), opened.file_index())
        {
            return Err(StateError::UnsafePath);
        }
    }
    Ok(())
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

fn decode<T: DeserializeOwned>(text: &str, format: Format, schema: u32) -> StateResult<T> {
    let version: Version = match format {
        Format::Json => serde_json::from_str(text).map_err(|_| StateError::InvalidState)?,
        Format::Toml => toml::from_str(text).map_err(|_| StateError::InvalidState)?,
    };
    let version = version.schema_version;
    if version > schema {
        return Err(StateError::FutureSchema { version });
    }
    if version < schema {
        return Err(StateError::InvalidState);
    }
    // Deserialize directly so attempt generation keys retain their JSON types.
    match format {
        Format::Json => serde_json::from_str(text).map_err(|_| StateError::InvalidState),
        Format::Toml => toml::from_str(text).map_err(|_| StateError::InvalidState),
    }
}

pub(super) fn load<T: DeserializeOwned>(path: &Path, format: Format) -> StateResult<Option<T>> {
    load_versioned(path, format, SCHEMA)
}

pub(super) fn load_versioned<T: DeserializeOwned>(
    path: &Path,
    format: Format,
    schema: u32,
) -> StateResult<Option<T>> {
    read(path)?
        .map(|data| decode(&data, format, schema))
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
