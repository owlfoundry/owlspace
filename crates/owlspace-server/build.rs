#[path = "src/pwa_integrity.rs"]
mod integrity;

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-env-changed=OWLSPACE_PWA_DIST_DIR");
    let dist = env::var_os("OWLSPACE_PWA_DIST_DIR").map_or_else(
        || PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("web/dist"),
        |value| {
            let path = PathBuf::from(value);
            assert!(path.is_absolute(), "OWLSPACE_PWA_DIST_DIR must be absolute");
            path
        },
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    install(&dist, &out).unwrap_or_else(|err| {
        panic!(
            "invalid PWA dist at {}: {err}; build it with `make web-build`",
            dist.display()
        );
    });
}

fn install(dist: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed={}", dist.display());
    if !fs::symlink_metadata(dist)?.is_dir() {
        return Err("dist must be a directory, not a symlink".into());
    }
    let mut files = Vec::new();
    collect(dist, "", &mut files)?;
    let sums = fs::read(dist.join(integrity::SUMS))?;
    let checksums = integrity::parse(&sums)?;
    files.retain(|file| file != integrity::SUMS);
    files.sort_unstable();
    if !files
        .iter()
        .map(String::as_str)
        .eq(checksums.keys().copied())
    {
        return Err("dist file set differs from SHA256SUMS".into());
    }
    let embedded = out.join("pwa");
    match fs::remove_dir_all(&embedded) {
        Ok(()) => (),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
        Err(err) => return Err(err.into()),
    }
    for (path, digest) in checksums {
        let bytes = fs::read(dist.join(path))?;
        integrity::verify(path, &bytes, digest)?;
        let target = embedded.join(path);
        fs::create_dir_all(target.parent().expect("file has parent"))?;
        fs::write(target, bytes)?;
    }
    fs::write(out.join("pwa-sha256sums.txt"), sums)?;
    Ok(())
}

fn collect(
    dist: &Path,
    prefix: &str,
    files: &mut Vec<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in fs::read_dir(dist.join(prefix))? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF-8 filename")?;
        let relative = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if relative != integrity::SUMS && !integrity::valid_path(&relative) {
            return Err(format!("invalid PWA path: {relative:?}").into());
        }
        println!("cargo:rerun-if-changed={}", entry.path().display());
        if kind.is_dir() && relative != integrity::SUMS {
            collect(dist, &format!("{relative}/"), files)?;
        } else if kind.is_file() {
            files.push(relative);
        } else {
            return Err(
                format!("PWA entry is not a regular file or directory: {relative:?}").into(),
            );
        }
    }
    Ok(())
}
