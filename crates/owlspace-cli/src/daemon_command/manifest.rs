use std::{fmt::Write as _, path::Path};

use crate::{Failure, Result};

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
            "[Unit]\nDescription={owner}\n\n[Service]\nType=simple\nExecStart={} daemon --service-root {}\nRestart=on-failure\nTimeoutStopSec=7s\n\n[Install]\nWantedBy=default.target\n",
            systemd(exe),
            systemd(root),
        ),
        Platform::Launchd => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<!-- {owner} -->\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>app.owlspace.daemon</string>\n<key>ProgramArguments</key><array><string>{}</string><string>daemon</string><string>--service-root</string><string>{}</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
            xml(exe),
            xml(root),
        ),
        Platform::Scheduler => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n<RegistrationInfo><Description>{}</Description></RegistrationInfo>\n<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId></LogonTrigger></Triggers>\n<Principals><Principal id=\"User\"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>\n<Actions Context=\"User\"><Exec><Command>{}</Command><Arguments>daemon --service-root {}</Arguments></Exec></Actions>\n</Task>\n",
            xml(owner),
            xml(sid),
            xml(sid),
            xml(exe),
            xml(&windows_arg(root)),
        ),
    })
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
    let plist = manifest_for(
        Platform::Launchd,
        "/home/<a&b>/owlspace",
        "/home/a b's/state",
    );
    assert!(plist.contains("<string>/home/&lt;a&amp;b&gt;/owlspace</string>"));
    assert!(plist.contains("<string>/home/a b&apos;s/state</string>"));
    let task = manifest_for(
        Platform::Scheduler,
        r"C:\A & B\owlspace.exe",
        r"D:\Name & Space\",
    );
    assert!(task.contains(r"<Command>C:\A &amp; B\owlspace.exe</Command>"));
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
