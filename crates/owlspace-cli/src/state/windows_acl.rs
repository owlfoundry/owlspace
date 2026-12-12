use std::{
    path::Path,
    process::{Command, Stdio},
};

const ACL_POLICY: &str = r"
$ErrorActionPreference = 'Stop'
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$sid = $identity.User
$tokenOwner = $identity.Owner
$path = $env:OWLSPACE_PRIVATE_PATH
$mode = $env:OWLSPACE_PRIVATE_ACTION
$full = [System.Security.AccessControl.FileSystemRights]::FullControl
$allow = [System.Security.AccessControl.AccessControlType]::Allow
$inherit = [System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit
$propagation = [System.Security.AccessControl.PropagationFlags]::None
if ($mode -eq 'file') {
    $item = [System.IO.FileInfo]::new($path)
} else {
    $item = [System.IO.DirectoryInfo]::new($path)
}
if ($mode -eq 'create') {
    $acl = [System.Security.AccessControl.DirectorySecurity]::new()
    $acl.SetAccessRuleProtection($true, $false)
    $acl.SetOwner($sid)
    $acl.SetAccessRule([System.Security.AccessControl.FileSystemAccessRule]::new($sid, $full, $inherit, $propagation, $allow))
    $item.Create($acl)
}
$acl = $item.GetAccessControl()
$owner = $acl.GetOwner([System.Security.Principal.SecurityIdentifier])
if ($owner -ne $sid -and $owner -ne $tokenOwner) { exit 1 }
$rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
if ($rules.Count -ne 1) { exit 1 }
$rule = $rules[0]
if ($rule.IdentityReference -ne $sid -or $rule.AccessControlType -ne $allow -or $rule.FileSystemRights -ne $full) { exit 1 }
if ($mode -ne 'file') {
    if (-not $acl.AreAccessRulesProtected -or $rule.InheritanceFlags -ne $inherit -or $rule.PropagationFlags -ne $propagation) { exit 1 }
}
exit 0
";

/// Strip the Windows verbatim drive prefix (`\\?\C:\...` -> `C:\...`) that
/// `std::fs::canonicalize()` returns but .NET Framework `DirectoryInfo`/`FileInfo` rejects.
fn normalize_powershell_path(path: &Path) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    if let Some(raw) = path.to_str()
        && let Some(rest) = raw.strip_prefix(r"\\?\")
    {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            return std::borrow::Cow::Owned(std::ffi::OsString::from(rest));
        }
    }
    std::borrow::Cow::Borrowed(path.as_os_str())
}

fn command(executable: &Path, path: &Path, action: &'static str) -> Command {
    let mut command = Command::new(executable);
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            ACL_POLICY,
        ])
        .env("OWLSPACE_PRIVATE_PATH", normalize_powershell_path(path))
        .env("OWLSPACE_PRIVATE_ACTION", action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(windows)]
fn apply(path: &Path, action: &'static str) -> super::StateResult<()> {
    use super::StateError;

    let root = std::env::var_os("SystemRoot").ok_or(StateError::PrivatePermissions)?;
    let root = Path::new(&root);
    if !root.is_absolute() {
        return Err(StateError::PrivatePermissions);
    }
    let executable = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    match command(&executable, path, action).status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err(StateError::PrivatePermissions),
    }
}

#[cfg(windows)]
pub(super) fn create(path: &Path) -> super::StateResult<()> {
    apply(path, "create")
}

#[cfg(windows)]
pub(super) fn verify(path: &Path, dir: bool) -> super::StateResult<()> {
    apply(path, if dir { "directory" } else { "file" })
}

#[cfg(test)]
#[test]
fn fixed_policy_checks_owner_and_inheritable_dacl_without_interpolating_path() {
    use std::ffi::OsStr;

    let path = Path::new(r"C:\a path\$(invalid); 'quote'");
    let command = command(Path::new("powershell.exe"), path, "create");
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(
        args,
        [
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            ACL_POLICY
        ]
        .map(OsStr::new)
    );
    assert!(
        command
            .get_envs()
            .any(|(key, value)| key == "OWLSPACE_PRIVATE_PATH" && value == Some(path.as_os_str()))
    );
    assert!(ACL_POLICY.contains("SetAccessRuleProtection($true, $false)"));
    assert!(ACL_POLICY.contains("$item.Create($acl)"));
    assert!(ACL_POLICY.contains("$acl.GetOwner("));
    assert!(ACL_POLICY.contains("$rules.Count -ne 1"));
    assert!(ACL_POLICY.contains("$rule.IdentityReference -ne $sid"));
    assert!(ACL_POLICY.contains("ContainerInherit -bor"));
    assert_eq!(
        normalize_powershell_path(Path::new(r"\\?\C:\Users\runner\state")),
        OsStr::new(r"C:\Users\runner\state")
    );
    assert_eq!(
        normalize_powershell_path(Path::new(r"\\?\UNC\server\share")),
        OsStr::new(r"\\?\UNC\server\share")
    );
}

#[cfg(all(windows, test))]
#[test]
fn powershell_acl_creates_protected_directory_and_rejects_unowned_policy() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let private = base.join("private with spaces");
    create(&private).unwrap();
    verify(&private, true).unwrap();
    let file = private.join("inherits the protected dacl.txt");
    std::fs::write(&file, "private fixture").unwrap();
    verify(&file, false).unwrap();
    let inherited = base.join("unprotected");
    std::fs::create_dir(&inherited).unwrap();
    assert!(matches!(
        verify(&inherited, true),
        Err(super::StateError::PrivatePermissions)
    ));
}
