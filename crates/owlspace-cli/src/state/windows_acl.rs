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
    process::Child,
    sync::{Mutex, OnceLock, mpsc},
    thread,
    time::Duration,
};

const ACL_POLICY: &str = r"
$ErrorActionPreference = 'Stop'
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$sid = $identity.User
$system = [System.Security.Principal.SecurityIdentifier]::new('S-1-5-18')
$administrators = [System.Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
$full = [System.Security.AccessControl.FileSystemRights]::FullControl
[int]$fullMask = [int]$full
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
    # Ordinary file creation may use the elevated token's Administrators default owner.
    $defaultAdminOwner = $owner -eq $administrators -and $identity.Owner -eq $administrators
    if ($owner -ne $sid -and -not $defaultAdminOwner) { return $false }
    $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
    if ($rules.Count -eq 0) { return $false }
    $selfRights = 0
    $directoryRights = 0
    $fileRights = 0
    foreach ($rule in $rules) {
        if ($rule.AccessControlType -ne $allow) { return $false }
        if ($rule.IdentityReference -eq $system) { continue }
        if ($rule.IdentityReference -ne $sid) { return $false }
        [int]$rights = [int]$rule.FileSystemRights
        if (-not ($rule.PropagationFlags -band [System.Security.AccessControl.PropagationFlags]::InheritOnly)) {
            $selfRights = $selfRights -bor $rights
        }
        if (-not ($rule.PropagationFlags -band [System.Security.AccessControl.PropagationFlags]::NoPropagateInherit)) {
            if ($rule.InheritanceFlags -band [System.Security.AccessControl.InheritanceFlags]::ContainerInherit) {
                $directoryRights = $directoryRights -bor $rights
            }
            if ($rule.InheritanceFlags -band [System.Security.AccessControl.InheritanceFlags]::ObjectInherit) {
                $fileRights = $fileRights -bor $rights
            }
        }
    }
    if (($selfRights -band $fullMask) -ne $fullMask) { return $false }
    if ($mode -eq 'file') { return $true }
    return ($acl.AreAccessRulesProtected -and ($directoryRights -band $fullMask) -eq $fullMask -and ($fileRights -band $fullMask) -eq $fullMask)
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

fn command(root: &Path, policy: &str) -> Command {
    let mut command = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    command
        .current_dir(root)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            policy,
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
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(windows)]
struct Request {
    frame: String,
    reply: mpsc::Sender<io::Result<bool>>,
}

#[cfg(windows)]
struct Helper {
    requests: mpsc::Sender<Request>,
    child: Child,
}

#[cfg(windows)]
impl Helper {
    fn spawn(mut command: Command) -> io::Result<Self> {
        let mut child = command.spawn()?;
        let mut input = child.stdin.take().expect("piped ACL helper stdin");
        let mut output = BufReader::new(child.stdout.take().expect("piped ACL helper stdout"));
        let (requests, incoming) = mpsc::channel::<Request>();
        let helper = Self { requests, child };
        // Keep both blocking pipe operations off the thread holding the helper slot.
        thread::Builder::new()
            .name("owlspace-acl-io".into())
            .spawn(move || {
                for request in incoming {
                    if request
                        .reply
                        .send(exchange(&mut input, &mut output, &request.frame))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(helper)
    }

    fn exchange(&self, frame: String, deadline: Duration) -> io::Result<bool> {
        let (reply, response) = mpsc::channel();
        self.requests
            .send(Request { frame, reply })
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        response
            .recv_timeout(deadline)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut,
                mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
            })?
    }
}

#[cfg(windows)]
impl Drop for Helper {
    fn drop(&mut self) {
        // Reap the terminated helper without joining the thread doing pipe I/O.
        if self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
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
pub(super) fn user_profile() -> super::StateResult<PathBuf> {
    special_folder("UserProfile")
}

#[cfg(windows)]
pub(super) fn local_app_data() -> super::StateResult<PathBuf> {
    special_folder("LocalApplicationData")
}

#[cfg(windows)]
fn special_folder(folder: &str) -> super::StateResult<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    let script = format!(
        "[Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes([Environment]::GetFolderPath('{folder}', 'DoNotVerify')))"
    );
    let mut child = command(&system_root()?, &script)
        .stdin(Stdio::null())
        .spawn()?;
    let (reply, received) = mpsc::channel();
    let mut stdout = child.stdout.take().expect("piped profile path").take(4096);
    let reader = thread::Builder::new().spawn(move || {
        let mut response = String::new();
        let _ = reply.send(stdout.read_to_string(&mut response).map(|_| response));
    });
    let response = if reader.is_ok() {
        received
            .recv_timeout(HELPER_TIMEOUT)
            .ok()
            .and_then(Result::ok)
    } else {
        None
    };
    let Some(response) = response else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(super::StateError::HomeUnavailable);
    };
    // stdout closes on exit of the fixed, non-interactive command.
    if !child.wait()?.success() {
        return Err(super::StateError::HomeUnavailable);
    }
    let bytes = STANDARD
        .decode(response.trim())
        .map_err(|_| super::StateError::HomeUnavailable)?;
    if bytes.is_empty() || bytes.len() % 2 != 0 {
        return Err(super::StateError::HomeUnavailable);
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(
        &bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>(),
    ));
    if !path.is_absolute() {
        return Err(super::StateError::HomeUnavailable);
    }
    Ok(path)
}

#[cfg(windows)]
fn apply_with(
    helper: &mut Option<Helper>,
    path: &Path,
    action: Action,
    deadline: Duration,
) -> super::StateResult<()> {
    use std::os::windows::ffi::OsStrExt as _;

    use super::StateError::PrivatePermissions;

    // The helper always lives in SystemRoot, never in the caller's working directory.
    let path = std::path::absolute(path).map_err(|_| PrivatePermissions)?;
    let request = action.request(normalize_powershell_path(&path).encode_wide());
    if helper.is_none() {
        *helper = Some(
            Helper::spawn(command(&system_root()?, ACL_POLICY)).map_err(|_| PrivatePermissions)?,
        );
    }
    match helper
        .as_mut()
        .expect("initialized ACL helper")
        .exchange(request, deadline)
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
        Ok(mut helper) => apply_with(&mut helper, path, action, HELPER_TIMEOUT),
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
    let command = command(root, ACL_POLICY);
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
    assert!(ACL_POLICY.contains("$acl.GetOwner([System.Security.Principal.SecurityIdentifier])"));
    assert!(ACL_POLICY.contains(
        "$acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])"
    ));
    assert!(ACL_POLICY.contains("$rule.IdentityReference -ne $sid"));
    assert!(ACL_POLICY.contains("[int]$rule.FileSystemRights"));
    assert!(ACL_POLICY.contains("$selfRights -bor $rights"));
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
fn equivalent_split_user_rules_and_system_access_are_private() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let root = system_root().unwrap();
    let user_and_system =
        "(A;;FA;;;${sid})(A;CIIO;FA;;;${sid})(A;OIIO;FA;;;${sid})(A;OICI;FA;;;SY)";
    for (extra, accepted) in [("", true), ("(A;;FR;;;BU)", false)] {
        let policy = ACL_POLICY.replace(
            "        $item.Create($acl)",
            &format!("        $acl.SetSecurityDescriptorSddlForm(\"O:${{sid}}D:P{user_and_system}{extra}\")\n        $item.Create($acl)"),
        );
        let path = base.join(if accepted { "private" } else { "shared" });
        let mut helper = Some(Helper::spawn(command(&root, &policy)).unwrap());
        assert_eq!(
            apply_with(&mut helper, &path, Action::Create, HELPER_TIMEOUT).is_ok(),
            accepted
        );
        assert_eq!(verify(&path, true).is_ok(), accepted);
    }
}

#[cfg(all(windows, test))]
#[test]
fn dead_acl_helper_fails_closed_and_is_replaced_on_the_next_request() {
    let scratch = tempfile::tempdir().unwrap();
    let private = scratch.path().join("private");
    let mut helper = None;
    apply_with(&mut helper, &private, Action::Create, HELPER_TIMEOUT).unwrap();
    let child = &mut helper.as_mut().unwrap().child;
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(matches!(
        apply_with(&mut helper, &private, Action::Directory, HELPER_TIMEOUT),
        Err(super::StateError::PrivatePermissions)
    ));
    assert!(helper.is_none());
    apply_with(&mut helper, &private, Action::Directory, HELPER_TIMEOUT).unwrap();
    scratch.close().unwrap();
}

#[cfg(all(windows, test))]
#[test]
fn hung_acl_helper_times_out_and_is_replaced_on_the_next_request() {
    let scratch = tempfile::tempdir().unwrap();
    let private = scratch.path().join("private");
    let fixture = command(
        &system_root().unwrap(),
        "[void][Console]::In.ReadLine(); [void][Console]::In.ReadLine()",
    );
    let mut helper = Some(Helper::spawn(fixture).unwrap());
    let started = std::time::Instant::now();
    assert!(matches!(
        apply_with(
            &mut helper,
            &private,
            Action::Create,
            Duration::from_millis(100)
        ),
        Err(super::StateError::PrivatePermissions)
    ));
    assert!(started.elapsed() < HELPER_TIMEOUT);
    assert!(helper.is_none());
    apply_with(&mut helper, &private, Action::Create, HELPER_TIMEOUT).unwrap();
}
