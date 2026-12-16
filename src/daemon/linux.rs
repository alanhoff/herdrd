use std::{env, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, ensure};

use super::{Registration, account, environment};

const UNIT: &str = "herdrd.service";
const OWNER: &str = "# Managed by herdrd daemon setup\n";

fn run(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("start {program}"))?;
    ensure!(
        output.status.success(),
        "{program} {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn linger(user: &str) -> Result<bool> {
    Ok(run(
        "loginctl",
        &["show-user", user, "--property=Linger", "--value"],
    )?
    .trim()
        == "yes")
}

fn unit() -> Result<(PathBuf, Option<String>, Registration)> {
    let user = account()?;
    // The user manager may have started with a different XDG_CONFIG_HOME than this shell.
    let paths = run(
        "systemctl",
        &["--user", "show", "--property=UnitPath", "--value"],
    )?;
    let dir = paths
        .split_whitespace()
        .find(|p| p.ends_with("/systemd/user"))
        .context("cannot find the systemd user unit directory")?;
    let path = PathBuf::from(dir).join(UNIT);
    let state = run(
        "systemctl",
        &[
            "--user",
            "show",
            UNIT,
            "--property=LoadState,FragmentPath,UnitFileState,ActiveState,MainPID,Restart",
        ],
    )?;
    let get = |key: &str| {
        state
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or("")
    };
    let fragment = get("FragmentPath=");
    ensure!(
        fragment.is_empty() || path == std::path::Path::new(fragment),
        "another unit provides {UNIT}: {fragment}"
    );
    let contents = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            ensure!(meta.is_file(), "refusing foreign unit {}", path.display());
            let contents = fs::read_to_string(&path)?;
            ensure!(
                contents.starts_with(OWNER),
                "refusing unmanaged unit {}",
                path.display()
            );
            Some(contents)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            ensure!(
                get("LoadState=") == "not-found",
                "unrecognized {UNIT} registration"
            );
            return Ok((path, None, Registration::default()));
        }
        Err(e) => return Err(e.into()),
    };
    let enabled = get("UnitFileState=") == "enabled" && get("LoadState=") == "loaded";
    let lingering = linger(&user)?;
    let issue = if !lingering {
        Some(format!(
            "lingering is disabled; run loginctl enable-linger {user}"
        ))
    } else if enabled && get("Restart=") != "always" {
        Some("automatic restart is disabled; rerun herdrd daemon setup".to_string())
    } else {
        None
    };
    let pid = get("MainPID=")
        .parse()
        .ok()
        .filter(|&pid| pid != 0 && get("ActiveState=") == "active");
    Ok((
        path,
        contents,
        Registration {
            installed: true,
            boot: enabled && lingering,
            pid,
            issue,
        },
    ))
}

pub(super) fn inspect() -> Result<Registration> {
    Ok(unit()?.2)
}

fn quoted(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
            .replace('%', "%%")
    )
}

pub(super) fn setup() -> Result<()> {
    let (path, old, registration) = unit()?;
    let exe = env::current_exe()?;
    let executable =
        quoted(exe.to_str().context("executable path must be UTF-8")?).replace('$', "$$");
    let mut unit = format!(
        "{OWNER}[Unit]\nDescription=herdrd\nStartLimitIntervalSec=0\n\n[Service]\nType=exec\nExecStart={executable} daemon run\n"
    );
    for (key, value) in environment()? {
        unit.push_str(&format!(
            "Environment={}\n",
            quoted(&format!("{key}={value}"))
        ));
    }
    // A core started by hc can outlive herdrd. Signal only the service process.
    unit.push_str(
        "Restart=always\nRestartSec=5\nKillMode=process\n\n[Install]\nWantedBy=default.target\n",
    );
    let user = account()?;
    if !linger(&user)? {
        run("loginctl", &["enable-linger", &user])?;
        ensure!(
            linger(&user)?,
            "loginctl did not enable lingering for {user}"
        );
    }
    let changed = old.as_ref() != Some(&unit);
    if changed {
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, unit)?;
    }
    run("systemctl", &["--user", "daemon-reload"])?;
    run("systemctl", &["--user", "enable", "--now", UNIT])?;
    if changed && registration.pid.is_some() {
        run("systemctl", &["--user", "restart", UNIT])?;
    }
    Ok(())
}

pub(super) fn remove() -> Result<()> {
    let (path, old, _) = unit()?;
    if old.is_some() {
        run("systemctl", &["--user", "disable", "--now", UNIT])?;
        fs::remove_file(path)?;
        run("systemctl", &["--user", "daemon-reload"])?;
    }
    Ok(())
}
