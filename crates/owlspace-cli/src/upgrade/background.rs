use std::{path::Path, process::Stdio, time::Duration};

use owlspace_cli::state::StateHome;
use tokio::{process::Command, time};
use uuid::Uuid;

use super::{Error, Installation, Mode, Operation, attempt, classify, release};

const FIRST_CHECK: Duration = Duration::from_mins(1);
const CADENCE: Duration = Duration::from_hours(6);
const JITTER_SECS: u128 = 10 * 60;
const TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) async fn background(home: &StateHome, managed: bool) {
    let mut delay = FIRST_CHECK;
    loop {
        let jitter = u64::try_from(Uuid::new_v4().as_u128() % JITTER_SECS).unwrap_or(0);
        time::sleep(delay + Duration::from_secs(jitter)).await;
        delay = CADENCE;
        if let Err(failure) = cycle(home, managed).await {
            eprintln!("owlspace daemon: background upgrade {}", failure.reason);
        }
    }
}

async fn cycle(home: &StateHome, managed: bool) -> crate::Result<()> {
    let settings = home.config()?.upgrade;
    if settings.mode == Mode::Off
        || !release::should_check(settings.mode, !home.profiles()?.is_empty())
    {
        return Ok(());
    }
    if managed && settings.mode == Mode::Auto {
        let exe = crate::daemon_command::executable()?
            .canonicalize()
            .map_err(Error::from)?;
        if classify(&exe) == Installation::Standalone {
            // A service may kill its entire process group when the daemon exits.
            // Start the updater in a separate user-supervisor job before drain.
            let run = home.run_dir();
            let root = run.parent().ok_or(Error::Installation)?;
            schedule(&exe, root, Uuid::new_v4()).await?;
            return Ok(());
        }
    }
    attempt(home, &Operation::Background { apply: false }).await?;
    Ok(())
}

#[cfg(target_os = "macos")]
async fn schedule(exe: &Path, root: &Path, job: Uuid) -> Result<(), Error> {
    use crate::daemon_command::{manifest::launchd_upgrade_plist, service::launchd_domain};
    use std::io::Write as _;

    let domain = launchd_domain().map_err(|_| Error::Installation)?;
    let text =
        launchd_upgrade_plist(exe, root, job, &job_name(job)).map_err(|_| Error::Installation)?;
    let mut plist = tempfile::Builder::new()
        .prefix("upgrade-")
        .suffix(".plist")
        .tempfile_in(root.join("run"))?;
    plist.write_all(text.as_bytes())?;
    // launchd reads the definition at bootstrap. The private file is removed
    // by the parent even on failure; the worker owns deregistration by label.
    run_job(
        Command::new("launchctl")
            .args(["bootstrap", &domain])
            .arg(plist.path()),
    )
    .await
}

#[cfg(not(any(target_os = "macos", windows)))]
async fn schedule(exe: &Path, root: &Path, job: Uuid) -> Result<(), Error> {
    let mut command = Command::new("systemd-run");
    command
        .args([
            "--user",
            "--quiet",
            "--collect",
            "--unit",
            &job_name(job),
            "--",
        ])
        .arg(exe)
        .args(["upgrade", "--automatic", &job.to_string(), "--state-root"])
        .arg(root);
    run_job(&mut command).await
}

#[cfg(windows)]
async fn schedule(exe: &Path, root: &Path, job: Uuid) -> Result<(), Error> {
    // Values stay out of the script. Windows paths cannot contain quotation
    // marks, but quote the argument with the same OS rules as service manifests.
    const SCRIPT: &str = r"
$ErrorActionPreference = 'Stop'
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute $env:OWLSPACE_UPGRADE_EXE -Argument $env:OWLSPACE_UPGRADE_ARGS
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
$name = $env:OWLSPACE_UPGRADE_JOB
Register-ScheduledTask -TaskName $name -Action $action -Principal $principal -Settings $settings | Out-Null
try { Start-ScheduledTask -TaskName $name } catch { Unregister-ScheduledTask -TaskName $name -Confirm:$false; throw }
";
    let mut command = Command::new("powershell.exe");
    let root = root.to_str().ok_or(Error::Installation)?;
    let root = crate::daemon_command::manifest::windows_arg(root);
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("OWLSPACE_UPGRADE_EXE", exe)
        .env(
            "OWLSPACE_UPGRADE_ARGS",
            format!("upgrade --automatic {job} --state-root {root}"),
        )
        .env("OWLSPACE_UPGRADE_JOB", job_name(job));
    run_job(&mut command).await
}

fn job_name(job: Uuid) -> String {
    format!("app.owlspace.upgrade.{job}")
}

#[cfg_attr(
    not(any(target_os = "macos", windows)),
    expect(
        clippy::unused_async,
        reason = "systemd collects its own transient job"
    )
)]
pub(super) async fn remove_job(job: Uuid) {
    #[cfg(target_os = "macos")]
    if let Ok(domain) = crate::daemon_command::service::launchd_domain() {
        let target = format!("{domain}/{}", job_name(job));
        let _ = run_job(Command::new("launchctl").args(["bootout", &target])).await;
    }
    #[cfg(windows)]
    let _ =
        run_job(Command::new("schtasks.exe").args(["/Delete", "/TN", &job_name(job), "/F"])).await;
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = job; // systemd --collect owns the transient unit lifetime.
}

async fn run_job(command: &mut Command) -> Result<(), Error> {
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if time::timeout(TIMEOUT, command.status())
        .await
        .map_err(|_| Error::Request)??
        .success()
    {
        Ok(())
    } else {
        Err(Error::Request)
    }
}

#[cfg(test)]
mod tests;
