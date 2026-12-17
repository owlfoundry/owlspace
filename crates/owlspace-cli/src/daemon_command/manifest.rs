use std::{fmt::Write as _, path::Path};

use crate::{Failure, Result};

pub(super) const LAUNCHD_LABEL: &str = "app.owlspace.daemon";
const LAUNCHD_RESTART: &str = "<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n<key>ThrottleInterval</key><integer>5</integer>\n";

#[derive(Clone, Copy)]
pub(super) enum Platform {
    Systemd,
    Launchd,
    Scheduler,
}

impl Platform {
    pub(super) const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::Launchd
    } else if cfg!(windows) {
        Self::Scheduler
    } else {
        Self::Systemd
    };
}

pub(super) fn manifest(
    platform: Platform,
    exe: &Path,
    root: &Path,
    owner: &str,
    sid: &str,
) -> Result<String> {
    let exe = path_text(exe)?;
    let root = path_text(root)?;
    Ok(match platform {
        Platform::Systemd => format!(
            "[Unit]\nDescription={owner}\n\n[Service]\nType=simple\nExecStart={} daemon --service-root {}\nRestart=on-failure\nRestartSec=5s\nTimeoutStopSec=7s\n\n[Install]\nWantedBy=default.target\n",
            systemd(exe),
            systemd(root),
        ),
        Platform::Launchd => launchd_plist(
            LAUNCHD_LABEL,
            &[exe, "daemon", "--service-root", root],
            &format!("<!-- {owner} -->\n"),
            LAUNCHD_RESTART,
        ),
        Platform::Scheduler => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n<RegistrationInfo><Description>{}</Description></RegistrationInfo>\n<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId></LogonTrigger></Triggers>\n<Principals><Principal id=\"User\"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings>\n<Actions Context=\"User\"><Exec><Command>{}</Command><Arguments>daemon --service-root {}</Arguments></Exec></Actions>\n</Task>\n",
            xml(owner),
            xml(sid),
            xml(sid),
            xml(exe),
            xml(&windows_arg(root)),
        ),
    })
}

pub(super) fn scheduler_xml_bytes(text: &str) -> Vec<u8> {
    [0xff, 0xfe]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

fn launchd_plist(label: &str, arguments: &[&str], comment: &str, settings: &str) -> String {
    let mut args = String::new();
    for arg in arguments {
        let _ = write!(args, "<string>{}</string>", xml(arg));
    }
    let label = xml(label);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n{comment}<plist version=\"1.0\"><dict>\n<key>Label</key><string>{label}</string>\n<key>ProgramArguments</key><array>{args}</array>\n<key>RunAtLoad</key><true/>\n{settings}</dict></plist>\n"
    )
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn launchd_upgrade_plist(
    exe: &Path,
    root: &Path,
    job: uuid::Uuid,
    label: &str,
) -> Result<String> {
    Ok(launchd_plist(
        label,
        &[
            path_text(exe)?,
            "upgrade",
            "--automatic",
            &job.to_string(),
            "--state-root",
            path_text(root)?,
        ],
        "",
        "",
    ))
}

fn path_text(path: &Path) -> Result<&str> {
    // Also recognize drive-rooted paths for platform-independent manifest tests.
    path.to_str()
        .filter(|s| {
            (path.is_absolute()
                || s.as_bytes().get(1..3) == Some(b":\\")
                || (cfg!(test) && s.starts_with('/')))
                && !s.chars().any(char::is_control)
        })
        .ok_or_else(|| {
            Failure::input(
                "service_path_invalid",
                "Service paths must be absolute Unicode paths without control characters.",
            )
        })
}

fn systemd(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len() + 2);
    escaped.push('"');
    for c in path.chars() {
        match c {
            '\\' | '"' => escaped.push('\\'),
            '%' | '$' => escaped.push(c),
            _ => (),
        }
        escaped.push(c);
    }
    escaped.push('"');
    escaped
}

fn xml(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

pub(crate) fn windows_arg(path: &str) -> String {
    let mut escaped = String::from("\"");
    let mut slashes = 0;
    for c in path.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        for _ in 0..slashes {
            escaped.push('\\');
        }
        if c == '"' {
            for _ in 0..=slashes {
                escaped.push('\\');
            }
        }
        escaped.push(c);
        slashes = 0;
    }
    let _ = write!(escaped, "{}\"", "\\".repeat(slashes * 2));
    escaped
}

#[test]
fn manifests_quote_paths_without_adding_arguments_or_xml_elements() {
    let manifest_for = |os, exe, root| {
        manifest(
            os,
            Path::new(exe),
            Path::new(root),
            "OWLSPACE-USER-SERVICE abc123",
            "S-1-5-21-42",
        )
        .unwrap_or_else(|error| panic!("{}", error.message))
    };
    let unit = manifest_for(
        Platform::Systemd,
        "/home/a b/o%w$l\\\"space",
        "/home/a b/state",
    );
    assert!(unit.contains(
        r#"ExecStart="/home/a b/o%%w$$l\\\"space" daemon --service-root "/home/a b/state""#
    ));
    assert!(unit.contains("\nRestart=on-failure\nRestartSec=5s\n"));
    assert!(unit.contains("\n[Install]\nWantedBy=default.target\n"));
    let plist = manifest_for(
        Platform::Launchd,
        "/home/<a&b>/owlspace",
        "/home/a b's/state",
    );
    assert!(plist.contains("<string>/home/&lt;a&amp;b&gt;/owlspace</string>"));
    assert!(plist.contains("<string>/home/a b&apos;s/state</string>"));
    assert!(plist.contains("<key>RunAtLoad</key><true/>"));
    assert!(plist.contains(LAUNCHD_RESTART));
    let task = manifest_for(
        Platform::Scheduler,
        r"C:\A & B\owlspace.exe",
        r"D:\Name & Space\",
    );
    assert!(task.contains(r"<Command>C:\A &amp; B\owlspace.exe</Command>"));
    assert!(task.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings>"));
    assert!(task.contains("<LogonTrigger>"));
    assert!(task.contains(
        r"<Arguments>daemon --service-root &quot;D:\Name &amp; Space\\&quot;</Arguments>"
    ));
    assert!(
        task.contains("<LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel>")
    );
    assert!(
        manifest(
            Platform::Systemd,
            Path::new("/bad\npath"),
            Path::new("/root"),
            "owner",
            ""
        )
        .is_err()
    );
}

#[test]
fn scheduler_manifest_round_trips_as_utf16le() {
    let task = manifest(
        Platform::Scheduler,
        Path::new(r"C:\工具 & Twin 🦉\owlspace.exe"),
        Path::new(r"D:\資料 & État"),
        "OwlSpace <local>",
        "S-1-5-21-42",
    )
    .unwrap_or_else(|error| panic!("{}", error.message));
    assert!(task.starts_with("<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n"));
    assert!(task.contains(r"<Command>C:\工具 &amp; Twin 🦉\owlspace.exe</Command>"));
    assert!(task.contains(r"&quot;D:\資料 &amp; État&quot;"));
    assert!(task.contains("<Description>OwlSpace &lt;local&gt;</Description>"));

    let bytes = scheduler_xml_bytes(&task);
    let payload = bytes.strip_prefix(&[0xff, 0xfe]).expect("UTF-16LE BOM");
    let (units, remainder) = payload.as_chunks::<2>();
    assert_eq!(remainder, [] as [u8; 0]);
    let units: Vec<_> = units.iter().copied().map(u16::from_le_bytes).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), task);
}
