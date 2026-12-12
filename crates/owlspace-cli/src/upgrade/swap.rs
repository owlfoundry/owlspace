use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use owlspace_cli::state::UpgradeTransaction;
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use super::{Error, archive::EXECUTABLE};

pub(super) fn stage_dir(executable: &Path, id: Uuid) -> Result<PathBuf, Error> {
    Ok(executable
        .parent()
        .ok_or(Error::Installation)?
        .join(format!(".owlspace-upgrade-{id}")))
}

pub(super) fn staged(tx: &UpgradeTransaction) -> Result<PathBuf, Error> {
    Ok(stage_dir(&tx.executable, tx.id)?.join(EXECUTABLE))
}

pub(super) fn backup(tx: &UpgradeTransaction) -> Result<PathBuf, Error> {
    if cfg!(windows) {
        let mut name = tx.executable.as_os_str().to_owned();
        name.push(".old");
        Ok(name.into())
    } else {
        Ok(stage_dir(&tx.executable, tx.id)?.join("previous"))
    }
}

pub(super) fn image_hash(path: &Path) -> Result<Option<[u8; 32]>, Error> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(Error::Installation);
        }
    }
    if !meta.is_file() {
        return Err(Error::Installation);
    }
    let mut sha = Sha256::new();
    let limit = 128 * 1024 * 1024;
    let mut input = File::open(path)?.take(limit + 1);
    let mut buffer = [0; 8192];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if input.limit() == 0 {
            return Err(Error::TooLarge);
        }
        sha.update(&buffer[..n]);
    }
    Ok(Some(sha.finalize().into()))
}

fn eq_image(path: &Path, hash: [u8; 32]) -> Result<bool, Error> {
    Ok(image_hash(path)? == Some(hash))
}

pub(super) fn sync_parent(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(path.parent().ok_or(Error::Installation)?)?.sync_all()?;
    #[cfg(windows)]
    let _ = path;
    Ok(())
}

/// Called with the durable journal already in `Swapping`. Reentry trusts the
/// observed image hashes, not the last step a crashed process said it reached.
pub(super) fn replace(tx: &UpgradeTransaction) -> Result<(), Error> {
    let installed = &tx.executable;
    let candidate = staged(tx)?;
    let old = backup(tx)?;
    let installed_hash = image_hash(installed)?;
    if installed_hash == Some(tx.new_sha256) {
        return sync_parent(installed);
    }
    if !eq_image(&candidate, tx.new_sha256)? {
        // The old image may already have been moved aside. Restore the known image first.
        if installed_hash.is_none() && cfg!(windows) && eq_image(&old, tx.old_sha256)? {
            fs::rename(&old, installed).map_err(|_| Error::Interrupted)?;
        }
        return if eq_image(installed, tx.old_sha256)? {
            Err(Error::Archive)
        } else {
            Err(Error::Interrupted)
        };
    }
    if installed_hash.is_some() && installed_hash != Some(tx.old_sha256) {
        return Err(Error::Interrupted);
    }
    fs::OpenOptions::new()
        .write(true)
        .open(&candidate)?
        .sync_all()?;
    sync_parent(&candidate)?;
    replace_platform(
        installed,
        &candidate,
        &old,
        tx.old_sha256,
        installed_hash.is_some(),
    )?;
    sync_parent(installed)
}

#[cfg(unix)]
fn replace_platform(
    installed: &Path,
    candidate: &Path,
    _old: &Path,
    _old_hash: [u8; 32],
    present: bool,
) -> Result<(), Error> {
    if !present {
        return Err(Error::Interrupted);
    }
    fs::rename(candidate, installed)?;
    Ok(())
}

#[cfg(windows)]
fn replace_platform(
    installed: &Path,
    candidate: &Path,
    old: &Path,
    old_hash: [u8; 32],
    present: bool,
) -> Result<(), Error> {
    if present {
        // A backup from a previously completed operation may remain while the
        // old CLI invocation exits. Never overwrite a preexisting backup.
        if image_hash(old)?.is_some() {
            return Err(Error::BackupBusy);
        }
        fs::rename(installed, old)?;
    } else if !eq_image(old, old_hash)? {
        return Err(Error::Interrupted);
    }
    promote_or_restore(installed, old, || fs::rename(candidate, installed))
}

#[cfg(windows)]
fn promote_or_restore(
    installed: &Path,
    old: &Path,
    promote: impl FnOnce() -> io::Result<()>,
) -> Result<(), Error> {
    if let Err(error) = promote() {
        if image_hash(installed)?.is_some() || fs::rename(old, installed).is_err() {
            return Err(Error::Interrupted);
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
