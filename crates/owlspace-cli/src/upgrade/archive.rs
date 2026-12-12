use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek as _},
    path::Path,
};

use super::Error;

pub(super) const EXECUTABLE: &str = if cfg!(windows) {
    "owlspace.exe"
} else {
    "owlspace"
};
const EXEC_LIMIT: u64 = 128 * 1024 * 1024;
const LICENSE_LIMIT: u64 = 16 * 1024;

#[expect(
    clippy::struct_excessive_bools,
    reason = "one bit per allowed archive entry and layout"
)]
struct Layout<'a> {
    wrapper: &'a str,
    binary: bool,
    directory: bool,
    license: bool,
    flat: bool,
}

impl Layout<'_> {
    fn entry(
        &mut self,
        path: &[u8],
        directory: bool,
        size: u64,
        input: &mut impl Read,
        output: &mut File,
    ) -> Result<(), Error> {
        if directory {
            if size != 0
                || self.flat
                || self.directory
                || path.strip_suffix(b"/").unwrap_or(path) != self.wrapper.as_bytes()
            {
                return Err(Error::Archive);
            }
            self.directory = true;
            return Ok(());
        }
        if path == EXECUTABLE.as_bytes() {
            if self.directory || self.license {
                return Err(Error::Archive);
            }
            self.flat = true;
            return self.binary(size, input, output);
        }
        if self.flat {
            return Err(Error::Archive);
        }
        let name = path
            .strip_prefix(self.wrapper.as_bytes())
            .and_then(|p| p.strip_prefix(b"/"))
            .ok_or(Error::Archive)?;
        if name == EXECUTABLE.as_bytes() {
            self.binary(size, input, output)
        } else if name == b"LICENSE" && !self.license {
            self.license = true;
            copy_exact(input, &mut io::sink(), size, LICENSE_LIMIT)
        } else {
            Err(Error::Archive)
        }
    }

    fn binary(&mut self, size: u64, input: &mut impl Read, output: &mut File) -> Result<(), Error> {
        if self.binary || size == 0 {
            return Err(Error::Archive);
        }
        self.binary = true;
        copy_exact(input, output, size, EXEC_LIMIT)
    }
}

fn copy_exact(
    input: &mut impl Read,
    output: &mut impl io::Write,
    size: u64,
    limit: u64,
) -> Result<(), Error> {
    if size > limit {
        return Err(Error::TooLarge);
    }
    let copied = io::copy(&mut input.take(size + 1), output).map_err(|_| Error::Archive)?;
    if copied != size {
        return Err(Error::Archive);
    }
    Ok(())
}

pub(super) fn extract(mut input: File, wrapper: &str, staged: &Path) -> Result<(), Error> {
    input.rewind()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o755);
    }
    let mut output = options.open(staged)?;
    let mut layout = Layout {
        wrapper,
        binary: false,
        directory: false,
        license: false,
        flat: false,
    };
    read_archive(input, &mut layout, &mut output)?;
    if !layout.binary {
        return Err(Error::Archive);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        output.set_permissions(std::fs::Permissions::from_mode(0o755))?;
    }
    output.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn read_archive(input: File, layout: &mut Layout<'_>, output: &mut File) -> Result<(), Error> {
    use std::io::{BufRead as _, BufReader};
    let mut archive = tar::Archive::new(flate2::bufread::GzDecoder::new(BufReader::new(input)));
    for entry in archive.entries().map_err(|_| Error::Archive)?.raw(true) {
        let mut entry = entry.map_err(|_| Error::Archive)?;
        let kind = entry.header().entry_type();
        if !kind.is_file() && !kind.is_dir() {
            return Err(Error::Archive);
        }
        let path = entry.path_bytes().into_owned();
        layout.entry(&path, kind.is_dir(), entry.size(), &mut entry, output)?;
    }
    // Exhaust the gzip member to verify its trailer. Only bounded tar block padding can follow EOF.
    let mut decoder = archive.into_inner();
    let mut padding = Vec::new();
    decoder
        .by_ref()
        .take(64 * 1024 + 1)
        .read_to_end(&mut padding)
        .map_err(|_| Error::Archive)?;
    if padding.len() > 64 * 1024
        || padding.iter().any(|byte| *byte != 0)
        || !decoder
            .into_inner()
            .fill_buf()
            .map_err(|_| Error::Archive)?
            .is_empty()
    {
        return Err(Error::Archive);
    }
    Ok(())
}

#[cfg(windows)]
fn read_archive(input: File, layout: &mut Layout<'_>, output: &mut File) -> Result<(), Error> {
    let mut archive = zip::ZipArchive::new(input).map_err(|_| Error::Archive)?;
    if archive.len() > 3 || archive.offset() != 0 {
        return Err(Error::Archive);
    }
    archive
        .validate_header_consistency()
        .map_err(|_| Error::Archive)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|_| Error::Archive)?;
        let directory = entry.is_dir();
        if (entry.is_symlink() || (!directory && !entry.is_file()))
            || entry.unix_mode().is_some_and(|mode| {
                !matches!(mode & 0o170_000, 0)
                    && (mode & 0o170_000) != if directory { 0o040_000 } else { 0o100_000 }
            })
        {
            return Err(Error::Archive);
        }
        let path = entry.name_raw().to_vec();
        layout.entry(&path, directory, entry.size(), &mut entry, output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
