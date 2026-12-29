use std::{
    collections::HashSet,
    env,
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf},
    sync::{LazyLock, RwLock},
};

#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt};

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Executable {
    pub(super) entry_dir: PathBuf,
    pub(super) canonical_exe: PathBuf,
    pub(super) child_path: OsString,
    pub(super) entry: PathBuf,
}

static SEARCH: LazyLock<RwLock<Search>> = LazyLock::new(|| RwLock::new(Search::local(Vec::new())));

pub(in crate::daemon) fn refresh(extra: Vec<PathBuf>) {
    let next = Search::local(extra);
    *SEARCH
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
}

pub(super) fn executable(program: impl AsRef<Path>) -> Option<Executable> {
    SEARCH
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve(program.as_ref())
}

pub(super) fn child_path(entry_dir: Option<&Path>) -> Option<OsString> {
    SEARCH
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .child_path(entry_dir)
}

struct Search {
    dirs: Vec<PathBuf>,
    own_bin: Option<PathBuf>,
}

impl Search {
    fn local(mut dirs: Vec<PathBuf>) -> Self {
        let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        if let Some(path) = env::var_os("PATH") {
            dirs.extend(env::split_paths(&path));
        }
        #[cfg(unix)]
        if let Some(home) = home {
            dirs.extend([".local/bin", ".cargo/bin", ".bun/bin"].map(|dir| home.join(dir)));
            if let Some(prefix) = env::var_os("NPM_CONFIG_PREFIX")
                .or_else(|| env::var_os("npm_config_prefix"))
                .map(PathBuf::from)
                .or_else(|| npm_prefix(&home))
                .filter(|path| path.is_absolute())
            {
                dirs.push(prefix.join("bin"));
            }
            dirs.extend([".npm-global/bin", ".npm-packages/bin"].map(|dir| home.join(dir)));
            if let Some(pnpm) = env::var_os("PNPM_HOME") {
                dirs.push(pnpm.into());
            }
            if let Some(data) = env::var_os("XDG_DATA_HOME") {
                dirs.push(PathBuf::from(data).join("pnpm"));
            }
            dirs.extend(
                [
                    ".local/share/pnpm",
                    "Library/pnpm",
                    ".volta/bin",
                    ".local/share/mise/shims",
                    ".asdf/shims",
                ]
                .map(|dir| home.join(dir)),
            );
            dirs.extend([
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/usr/local/bin"),
            ]);
            let nvm = configured_root("NVM_DIR").unwrap_or_else(|| home.join(".nvm"));
            dirs.extend(nvm_bins(&nvm));
            let fnm = configured_root("FNM_DIR");
            for root in fnm.into_iter().chain([
                home.join(".local/share/fnm"),
                home.join(".fnm"),
                home.join("Library/Application Support/fnm"),
            ]) {
                dirs.extend(
                    version_bins(&root.join("node-versions"), "installation/bin")
                        .into_iter()
                        .map(|(_, path)| path),
                );
            }
        }
        #[cfg(windows)]
        if let Some(home) = home {
            dirs.extend(
                [
                    ".cargo/bin",
                    ".bun/bin",
                    "AppData/Roaming/npm",
                    "AppData/Local/pnpm",
                    "AppData/Local/Volta/bin",
                ]
                .map(|dir| home.join(dir)),
            );
        }
        let temp_roots = temp_roots(env::temp_dir());
        let mut seen = HashSet::new();
        dirs.retain(|dir| allowed_dir(dir, &temp_roots) && seen.insert(dir.clone()));
        let own_bin = env::current_exe().ok().and_then(|exe| {
            exe.file_stem()
                .filter(|name| name.eq_ignore_ascii_case("owlspace"))?;
            Some(exe.parent()?.to_owned())
        });
        Self { dirs, own_bin }
    }

    fn child_path(&self, entry: Option<&Path>) -> Option<OsString> {
        let mut seen = HashSet::new();
        env::join_paths(
            entry
                .into_iter()
                .chain(self.dirs.iter().map(PathBuf::as_path))
                .chain(self.own_bin.as_deref())
                .filter(|dir| seen.insert(*dir)),
        )
        .ok()
    }

    fn resolve(&self, program: &Path) -> Option<Executable> {
        if program.is_absolute() {
            return self.at(program.parent()?, program.file_name()?);
        }
        if !matches!(
            (program.components().next(), program.components().nth(1)),
            (Some(Component::Normal(_)), None)
        ) {
            return None;
        }
        self.dirs
            .iter()
            .find_map(|dir| self.at(dir, program.as_os_str()))
    }

    fn at(&self, dir: &Path, name: &OsStr) -> Option<Executable> {
        let entry = dir.join(name);
        #[cfg(windows)]
        let entry = match entry.extension() {
            None => entry.with_extension("exe"),
            Some(ext) if ext.eq_ignore_ascii_case("exe") => entry,
            _ => return None,
        };
        let meta = entry.metadata().ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        Some(Executable {
            entry_dir: dir.to_owned(),
            canonical_exe: meta
                .is_file()
                .then(|| entry.canonicalize().ok())
                .flatten()?,
            child_path: self.child_path(Some(dir))?,
            entry,
        })
    }
}

fn temp_roots(temp: PathBuf) -> HashSet<PathBuf> {
    let roots = [temp];
    #[cfg(unix)]
    let roots = roots
        .into_iter()
        .chain([PathBuf::from("/tmp"), PathBuf::from("/var/tmp")]);
    roots
        .into_iter()
        .flat_map(|path| [path.canonicalize().ok(), Some(path)])
        .flatten()
        .collect()
}

fn allowed_dir(path: &Path, temp_roots: &HashSet<PathBuf>) -> bool {
    if !path.is_absolute()
        || path.components().any(|part| {
            part == Component::ParentDir || part.as_os_str().eq_ignore_ascii_case("node_modules")
        })
        || env::join_paths([path]).is_err()
        || temp_roots.contains(path)
    {
        return false;
    }
    let Ok(canonical) = path.canonicalize() else {
        return false;
    };
    if temp_roots.contains(&canonical) {
        return false;
    }
    #[cfg(unix)]
    return fs::metadata(canonical)
        .is_ok_and(|meta| meta.is_dir() && meta.permissions().mode() & 0o002 == 0);
    #[cfg(not(unix))]
    canonical.is_dir()
}

#[cfg(unix)]
fn configured_root(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
}

#[cfg(unix)]
fn short_text(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(4097).read_to_string(&mut text).ok()?;
    (text.len() <= 4096).then_some(text)
}

#[cfg(unix)]
fn npm_prefix(home: &Path) -> Option<PathBuf> {
    let config = short_text(&home.join(".npmrc"))?;
    let value = config.lines().rev().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "prefix").then_some(value.trim().trim_matches(['\'', '"']))
    })?;
    ["~/", "${HOME}/"]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix).map(|rest| home.join(rest)))
        .or_else(|| Some(PathBuf::from(value)))
}

#[cfg(unix)]
fn version_bins(root: &Path, suffix: &str) -> Vec<(semver::Version, PathBuf)> {
    const LIMIT: usize = 128;
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut bins = Vec::new();
    for (i, entry) in entries.enumerate() {
        if i == LIMIT {
            return Vec::new();
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(version) = name
            .to_str()
            .and_then(|name| semver::Version::parse(name.trim_start_matches('v')).ok())
        else {
            continue;
        };
        let path = entry.path().join(suffix);
        if path.is_dir() {
            bins.push((version, path));
        }
    }
    bins.sort_unstable_by(|(a, path_a), (b, path_b)| b.cmp(a).then_with(|| path_a.cmp(path_b)));
    bins
}

#[cfg(unix)]
fn nvm_bins(root: &Path) -> Vec<PathBuf> {
    let versions = version_bins(&root.join("versions/node"), "bin");
    let current = root.join("current/bin");
    current
        .is_dir()
        .then_some(current)
        .into_iter()
        .chain(nvm_default(root, &versions))
        .chain(versions.into_iter().map(|(_, path)| path))
        .collect()
}

#[cfg(unix)]
fn nvm_default(root: &Path, versions: &[(semver::Version, PathBuf)]) -> Option<PathBuf> {
    let mut alias = "default".to_owned();
    for _ in 0..8 {
        if alias.is_empty()
            || !alias.split('/').all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_*".contains(&b))
            })
        {
            return None;
        }
        if matches!(alias.as_str(), "node" | "stable") {
            return versions
                .iter()
                .find(|(v, _)| v.pre.is_empty())
                .map(|(_, dir)| dir.clone());
        }
        let raw = alias.trim_start_matches('v');
        if raw.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            let req = semver::VersionReq::parse(&format!("={raw}")).ok()?;
            return versions
                .iter()
                .find(|(v, _)| req.matches(v))
                .map(|(_, dir)| dir.clone());
        }
        short_text(&root.join("alias").join(&alias))?
            .trim()
            .clone_into(&mut alias);
    }
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn search_accepts_private_temp_children_but_not_shared_roots_or_bins() {
        let temp = tempfile::tempdir().unwrap();
        let shared = temp.path().join("shared");
        let private = temp.path().join("private");
        let alias = temp.path().join("alias");
        for path in [&shared, &private] {
            fs::create_dir(path).unwrap();
        }
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(temp.path(), &alias).unwrap();
        let roots = temp_roots(temp.path().to_owned());
        assert!(allowed_dir(&private, &roots));
        for path in [
            temp.path(),
            &alias,
            &shared,
            Path::new("/tmp"),
            Path::new("/var/tmp"),
        ] {
            assert!(!allowed_dir(path, &roots), "accepted {path:?}");
        }
    }

    #[test]
    fn nvm_symlink_uses_the_matched_node_for_every_invocation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let newer = root.join("versions/node/v24.9.0/bin");
        let chosen = root.join("versions/node/v22.12.0/bin");
        let script = root.join("package/codex.js");
        for path in [&newer, &chosen, &root.join("alias"), &root.join("package")] {
            fs::create_dir_all(path).unwrap();
        }
        fs::write(root.join("alias/default"), "v22\n").unwrap();
        for (bin, version) in [(&newer, "wrong"), (&chosen, "2.12.0")] {
            let node = bin.join("node");
            fs::write(
                &node,
                format!("#!/bin/sh\nprintf '%s:%s' '{version}' \"$2\"\n"),
            )
            .unwrap();
            fs::set_permissions(node, fs::Permissions::from_mode(0o755)).unwrap();
            symlink(&script, bin.join("codex")).unwrap();
        }
        fs::write(&script, "#!/usr/bin/env node\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let dirs = nvm_bins(root);
        assert_eq!(dirs, [&chosen, &newer, &chosen].map(PathBuf::from));
        let search = Search {
            dirs,
            own_bin: None,
        };
        let resolved = search.resolve(Path::new("codex")).unwrap();
        assert_eq!(resolved.canonical_exe, script.canonicalize().unwrap());
        assert_eq!(resolved.entry_dir, chosen);
        assert_eq!(
            env::split_paths(&resolved.child_path).collect::<Vec<_>>(),
            [chosen, newer]
        );
        for arg in ["--version", "login", "app-server"] {
            let output = std::process::Command::new(&resolved.canonical_exe)
                .env_clear()
                .env("PATH", &resolved.child_path)
                .arg(arg)
                .output()
                .unwrap();
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                format!("2.12.0:{arg}")
            );
        }
    }
}
