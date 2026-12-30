//! Filename rules shared across operating systems.

/// Whether a single path component names a Windows device, even with an extension.
#[must_use]
pub fn is_windows_reserved_device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(suffix.as_bytes(), [b'1'..=b'9']) || matches!(suffix, "¹" | "²" | "³")
        })
}

#[cfg(test)]
mod tests {
    use super::is_windows_reserved_device_name;

    #[test]
    fn windows_device_stems_ignore_case_trailing_spaces_and_extensions() {
        for name in [
            "Con",
            "prn.log",
            "NUL .txt",
            "CONIN$",
            "conout$.x",
            "com9",
            "lPt².tar.gz",
            "COM¹",
        ] {
            assert!(is_windows_reserved_device_name(name), "{name}");
        }
        for name in [
            "com0", "COM10", "com⁴", "con-in", "_con", "foo.NUL", ".con", "regular",
        ] {
            assert!(!is_windows_reserved_device_name(name), "{name}");
        }
    }
}
