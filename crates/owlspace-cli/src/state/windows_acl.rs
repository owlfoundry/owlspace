use std::{
    io::{self, BufRead, Read as _, Write},
    path::Path,
    process::{Command, Stdio},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};

#[cfg(windows)]
use std::{
    io::BufReader,
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout},
    sync::{Mutex, OnceLock},
};

const ACL_POLICY: &str = r"
$ErrorActionPreference = 'Stop'
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$sid = $identity.User
$tokenOwner = $identity.Owner
$full = [System.Security.AccessControl.FileSystemRights]::FullControl
$allow = [System.Security.AccessControl.AccessControlType]::Allow
$inherit = [System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit
$propagation = [System.Security.AccessControl.PropagationFlags]::None

function Test-PrivateAcl($path, $mode) {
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
    if ($owner -ne $sid -and $owner -ne $tokenOwner) { return $false }
    $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
    if ($rules.Count -ne 1) { return $false }
    $rule = $rules[0]
    if ($rule.IdentityReference -ne $sid -or $rule.AccessControlType -ne $allow -or $rule.FileSystemRights -ne $full) { return $false }
    if ($mode -ne 'file') {
        if (-not $acl.AreAccessRulesProtected -or $rule.InheritanceFlags -ne $inherit -or $rule.PropagationFlags -ne $propagation) { return $false }
    }
    return $true
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
    $reply = 'ERR'
    try {
        if ($line -cmatch '\A(create|directory|file) ([A-Za-z0-9+/=]+)\z') {
            $mode = $Matches[1]
            $bytes = [Convert]::FromBase64String($Matches[2])
            if ($bytes.Length -gt 0 -and ($bytes.Length % 2) -eq 0) {
                $chars = [char[]]::new($bytes.Length / 2)
                [Buffer]::BlockCopy($bytes, 0, $chars, 0, $bytes.Length)
                if (Test-PrivateAcl ([string]::new($chars)) $mode) { $reply = 'OK' }
            }
        }
    } catch {
        # An invalid path or any filesystem/ACL error denies this request.
    }
    [Console]::Out.WriteLine($reply)
    [Console]::Out.Flush()
}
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

#[derive(Clone, Copy)]
enum Action {
    Create,
    Directory,
    File,
}

impl Action {
    fn request(self, path: impl IntoIterator<Item = u16>) -> String {
        let action = match self {
            Self::Create => "create",
            Self::Directory => "directory",
            Self::File => "file",
        };
        // Send exact native UTF-16 code units, including any unpaired surrogates.
        // The ASCII record cannot introduce a second line or PowerShell syntax.
        let bytes: Vec<_> = path.into_iter().flat_map(u16::to_le_bytes).collect();
        format!("{action} {}\n", STANDARD.encode(bytes))
    }
}

fn command(root: &Path) -> Command {
    let mut command = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    command
        .current_dir(root)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            ACL_POLICY,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

fn exchange(input: &mut impl Write, output: &mut impl BufRead, request: &str) -> io::Result<bool> {
    input.write_all(request.as_bytes())?;
    input.flush()?;
    let mut reply = Vec::new();
    // Only these two newline-terminated tokens are valid. Bound even a broken peer's reply.
    output.take(5).read_until(b'\n', &mut reply)?;
    match reply.as_slice() {
        b"OK\n" | b"OK\r\n" => Ok(true),
        b"ERR\n" | b"ERR\r\n" => Ok(false),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid ACL helper reply",
        )),
    }
}

#[cfg(windows)]
struct Helper {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    child: Child,
}

#[cfg(windows)]
impl Helper {
    fn spawn(root: &Path) -> io::Result<Self> {
        let mut child = command(root).spawn()?;
        let input = child.stdin.take().expect("piped ACL helper stdin");
        let output = BufReader::new(child.stdout.take().expect("piped ACL helper stdout"));
        Ok(Self {
            input,
            output,
            child,
        })
    }

    fn exchange(&mut self, request: &str) -> io::Result<bool> {
        exchange(&mut self.input, &mut self.output, request)
    }
}

#[cfg(windows)]
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(windows)]
fn system_root() -> super::StateResult<PathBuf> {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or(super::StateError::PrivatePermissions)
}

#[cfg(windows)]
fn apply_with(helper: &mut Option<Helper>, path: &Path, action: Action) -> super::StateResult<()> {
    use std::os::windows::ffi::OsStrExt as _;

    use super::StateError::PrivatePermissions;

    // The helper always lives in SystemRoot, never in the caller's working directory.
    let path = std::path::absolute(path).map_err(|_| PrivatePermissions)?;
    let request = action.request(normalize_powershell_path(&path).encode_wide());
    if helper.is_none() {
        *helper = Some(Helper::spawn(&system_root()?).map_err(|_| PrivatePermissions)?);
    }
    match helper
        .as_mut()
        .expect("initialized ACL helper")
        .exchange(&request)
    {
        Ok(true) => Ok(()),
        Ok(false) => Err(PrivatePermissions),
        Err(_) => {
            // The command may already have reached the helper. Do not replay it.
            *helper = None;
            Err(PrivatePermissions)
        }
    }
}

#[cfg(windows)]
fn apply(path: &Path, action: Action) -> super::StateResult<()> {
    static HELPER: OnceLock<Mutex<Option<Helper>>> = OnceLock::new();
    let slot = HELPER.get_or_init(|| Mutex::new(None));
    match slot.lock() {
        Ok(mut helper) => apply_with(&mut helper, path, action),
        Err(poisoned) => {
            let mut helper = poisoned.into_inner();
            *helper = None;
            slot.clear_poison();
            Err(super::StateError::PrivatePermissions)
        }
    }
}

#[cfg(windows)]
pub(super) fn create(path: &Path) -> super::StateResult<()> {
    apply(path, Action::Create)
}

#[cfg(windows)]
pub(super) fn verify(path: &Path, dir: bool) -> super::StateResult<()> {
    apply(path, if dir { Action::Directory } else { Action::File })
}

#[cfg(test)]
#[test]
fn fixed_policy_checks_owner_and_inheritable_dacl_without_interpolating_path() {
    use std::ffi::OsStr;

    let root = Path::new(r"C:\Windows");
    let command = command(root);
    assert_eq!(command.get_current_dir(), Some(root));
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
    assert_eq!(command.get_envs().count(), 0);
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

#[cfg(test)]
#[test]
fn acl_frames_preserve_the_native_path_and_require_a_complete_reply() {
    let path: Vec<_> = "C:\\a path\\$(invalid); 'quote' 🚀\r\n"
        .encode_utf16()
        .chain([0xd800])
        .collect();
    for (action, name) in [
        (Action::Create, "create"),
        (Action::Directory, "directory"),
        (Action::File, "file"),
    ] {
        let request = action.request(path.iter().copied());
        let encoded = request
            .strip_prefix(name)
            .unwrap()
            .strip_prefix(' ')
            .unwrap()
            .strip_suffix('\n')
            .unwrap();
        assert_eq!(
            STANDARD.decode(encoded).unwrap(),
            path.iter()
                .copied()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        );
        for (reply, expected) in [
            ("OK\r\n", Some(true)),
            ("OK\n", Some(true)),
            ("ERR\r\n", Some(false)),
            ("", None),
            ("OK", None),
            ("OK\r", None),
            ("OKAY\r\n", None),
        ] {
            let mut input = Vec::new();
            assert_eq!(
                exchange(&mut input, &mut reply.as_bytes(), &request).ok(),
                expected
            );
            assert_eq!(input, request.as_bytes());
        }
    }
}

#[cfg(all(windows, test))]
#[test]
fn powershell_acl_creates_protected_directory_and_rejects_unowned_policy() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let private = base.join("private with spaces and $(literal); 'quotes' é");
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
    verify(&file, false).unwrap();
    scratch.close().unwrap();
}

#[cfg(all(windows, test))]
#[test]
fn dead_acl_helper_fails_closed_and_is_replaced_on_the_next_request() {
    let scratch = tempfile::tempdir().unwrap();
    let private = scratch.path().join("private");
    let mut helper = None;
    apply_with(&mut helper, &private, Action::Create).unwrap();
    let child = &mut helper.as_mut().unwrap().child;
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(matches!(
        apply_with(&mut helper, &private, Action::Directory),
        Err(super::StateError::PrivatePermissions)
    ));
    assert!(helper.is_none());
    apply_with(&mut helper, &private, Action::Directory).unwrap();
    scratch.close().unwrap();
}
