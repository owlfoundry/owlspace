//! Shared artifact format used by the build script and the serving binary.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

pub const SUMS: &str = "SHA256SUMS";

pub fn valid_path(path: &str) -> bool {
    !matches!(path, SUMS | "manifest.webmanifest")
        && !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub fn parse(bytes: &[u8]) -> Result<BTreeMap<&str, &str>, String> {
    let text = std::str::from_utf8(bytes).map_err(|err| err.to_string())?;
    let mut checksums = BTreeMap::new();
    let mut previous = "";
    for line in text.split_terminator('\n') {
        let (digest, path) = line.split_once("  ").ok_or("invalid SHA256SUMS line")?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || !valid_path(path)
            || path <= previous
        {
            return Err(format!(
                "invalid, unsorted or duplicate checksum entry: {path:?}"
            ));
        }
        checksums.insert(path, digest);
        previous = path;
    }
    for required in [
        "index.html",
        "favicon.svg",
        "apple-touch-icon.png",
        "sw.js",
        "theme-init.js",
        "icon-192.png",
        "icon-512.png",
        "icon-maskable-512.png",
    ] {
        if !checksums.contains_key(required) {
            return Err(format!("missing required file: {required}"));
        }
    }
    Ok(checksums)
}

pub fn verify(path: &str, bytes: &[u8], digest: &str) -> Result<(), String> {
    if hex::encode(Sha256::digest(bytes)) != digest {
        return Err(format!("SHA-256 mismatch: {path}"));
    }
    Ok(())
}
