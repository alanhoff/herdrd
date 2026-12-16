use std::{
    collections::BTreeMap,
    env, fs,
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    process::{Command, Stdio},
    sync::OnceLock,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::{Registration, account, environment};

const LAUNCHCTL: &str = "/bin/launchctl";

pub(super) fn log(message: &str) {
    static LOG: OnceLock<oslog::OsLog> = OnceLock::new();
    LOG.get_or_init(|| oslog::OsLog::new("dev.herdr.herdrd", "daemon"))
        .default(message);
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Job {
    label: String,
    user_name: String,
    program_arguments: Vec<String>,
    environment_variables: BTreeMap<String, String>,
    keep_alive: bool,
    throttle_interval: u32,
    abandon_process_group: bool,
}

struct LaunchDaemon {
    label: String,
    target: String,
    path: String,
    installed: Option<Job>,
    loaded: bool,
    pid: Option<u32>,
}

fn sudo(args: &[&str]) -> Result<()> {
    let status = Command::new("/usr/bin/sudo").args(args).status()?;
    ensure!(status.success(), "sudo {}: {status}", args.join(" "));
    Ok(())
}

fn lookup() -> Result<LaunchDaemon> {
    let user = account()?;
    let label = format!("dev.herdr.herdrd.{}", unsafe { libc::geteuid() });
    let target = format!("system/{label}");
    let path = format!("/Library/LaunchDaemons/{label}.plist");
    let installed = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(
                meta.is_file() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
                "expected a protected root-owned file at {path}"
            );
            let job: Job = plist::from_file(&path).context("unrecognized herdrd LaunchDaemon")?;
            ensure!(
                job.label == label
                    && job.user_name == user
                    && job
                        .program_arguments
                        .get(1..)
                        .is_some_and(|args| args == ["daemon", "run"]),
                "refusing foreign LaunchDaemon at {path}"
            );
            Some(job)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let output = Command::new(LAUNCHCTL).args(["print", &target]).output()?;
    let loaded = output.status.success();
    let pid = if loaded {
        let state = String::from_utf8(output.stdout)?;
        let field = |prefix: &str| {
            state
                .lines()
                .find_map(|line| line.trim().strip_prefix(prefix))
        };
        ensure!(
            installed.is_some() && field("path = ") == Some(path.as_str()),
            "foreign launchd job at {target}"
        );
        field("pid = ")
            .and_then(|s| s.parse().ok())
            .filter(|_| field("state = ") == Some("running"))
    } else {
        ensure!(
            output.status.code() == Some(113)
                || String::from_utf8_lossy(&output.stderr).contains("Could not find service"),
            "launchctl could not inspect {target}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        None
    };
    Ok(LaunchDaemon {
        label,
        target,
        path,
        installed,
        loaded,
        pid,
    })
}

pub(super) fn inspect() -> Result<Registration> {
    let job = lookup()?;
    let Some(plist) = job.installed else {
        return Ok(Registration::default());
    };
    let output = Command::new(LAUNCHCTL)
        .args(["print-disabled", "system"])
        .output()?;
    ensure!(
        output.status.success(),
        "cannot inspect disabled system launchd jobs"
    );
    let disabled = String::from_utf8(output.stdout)?.lines().any(|line| {
        line.trim()
            .strip_prefix(&format!("\"{}\"", job.label))
            .is_some_and(|state| state.contains("disabled") || state.contains("true"))
    });
    Ok(Registration {
        installed: true,
        boot: plist.keep_alive && !disabled,
        pid: job.pid,
        issue: (!job.loaded).then(|| "LaunchDaemon not loaded; run herdrd daemon setup".into()),
    })
}

pub(super) fn setup() -> Result<()> {
    let service = lookup()?;
    let mut vars: BTreeMap<_, _> = environment()?.into_iter().collect();
    vars.insert(
        "HOME".into(),
        env::home_dir()
            .context("missing home directory")?
            .to_string_lossy()
            .into_owned(),
    );
    let job = Job {
        label: service.label,
        user_name: account()?,
        program_arguments: vec![
            env::current_exe()?
                .to_str()
                .context("invalid executable path")?
                .into(),
            "daemon".into(),
            "run".into(),
        ],
        environment_variables: vars,
        keep_alive: true,
        throttle_interval: 5,
        abandon_process_group: true,
    };
    let changed = service.installed.as_ref() != Some(&job);
    if changed {
        if service.loaded {
            sudo(&[LAUNCHCTL, "bootout", &service.target])?;
        }
        // Elevate only the fixed system operations, never the mesh or its config loader.
        let mut tee = Command::new("/usr/bin/sudo")
            .args(["/usr/bin/tee", &service.path])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        plist::to_writer_xml(tee.stdin.take().unwrap(), &job)?;
        ensure!(tee.wait()?.success(), "cannot install {}", service.path);
        sudo(&["/bin/chmod", "0644", &service.path])?;
    }
    sudo(&[LAUNCHCTL, "enable", &service.target])?;
    if !service.loaded || changed {
        sudo(&[LAUNCHCTL, "bootstrap", "system", &service.path])?;
    } else if service.pid.is_none() {
        sudo(&[LAUNCHCTL, "kickstart", &service.target])?;
    }
    Ok(())
}

pub(super) fn remove() -> Result<()> {
    let job = lookup()?;
    if job.installed.is_some() {
        sudo(&[LAUNCHCTL, "disable", &job.target])?;
        if job.loaded {
            sudo(&[LAUNCHCTL, "bootout", &job.target])?;
        }
        sudo(&["/bin/rm", &job.path])?;
    }
    Ok(())
}
