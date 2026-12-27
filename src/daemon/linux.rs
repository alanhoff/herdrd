use std::{env, fs, os::unix::fs::MetadataExt, path::PathBuf, process::Command};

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
    account()?;
    // The user manager may have started with a different XDG_CONFIG_HOME than this shell.
    let paths = run(
        "busctl",
        &[
            "--user",
            "--json=short",
            "get-property",
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
            "UnitPath",
        ],
    )?;
    let paths: serde_json::Value = serde_json::from_str(&paths)?;
    let dir = paths["data"]
        .as_array()
        .context("systemd did not return its unit paths")?
        .iter()
        .filter_map(|p| p.as_str())
        .find(|p| p.ends_with("/systemd/user") && !p.starts_with("/etc/"))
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
            ensure!(
                meta.is_file() && meta.uid() == unsafe { libc::geteuid() },
                "refusing foreign unit {}",
                path.display()
            );
            let contents = fs::read_to_string(&path)?;
            let expected = exec_start()?;
            ensure!(
                contents.starts_with(OWNER)
                    && contents
                        .lines()
                        .filter(|line| line.starts_with("ExecStart="))
                        .eq([expected.as_str()]),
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
    let issue = (enabled && get("Restart=") != "always")
        .then(|| "automatic restart is disabled; rerun herdrd daemon setup".to_string());
    let pid = get("MainPID=")
        .parse()
        .ok()
        .filter(|&pid| pid != 0 && get("ActiveState=") == "active");
    Ok((
        path,
        contents,
        Registration {
            installed: true,
            boot: enabled,
            pid,
            issue,
        },
    ))
}

pub(super) fn inspect() -> Result<Registration> {
    let mut registration = unit()?.2;
    if registration.installed {
        let user = account()?;
        match linger(&user) {
            Ok(true) => (),
            result => {
                registration.boot = false;
                registration.issue = Some(match result {
                    Err(error) => error.to_string(),
                    _ => format!("lingering is disabled; run loginctl enable-linger {user}"),
                });
            }
        }
    }
    Ok(registration)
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

fn exec_start() -> Result<String> {
    let exe = env::current_exe()?;
    let executable =
        quoted(exe.to_str().context("executable path must be UTF-8")?).replace('$', "$$");
    Ok(format!("ExecStart={executable} daemon run"))
}

pub(super) fn setup() -> Result<()> {
    let (path, old, registration) = unit()?;
    let mut unit = format!(
        "{OWNER}[Unit]\nDescription=herdrd\nStartLimitIntervalSec=0\n\n[Service]\nType=exec\n{}\n",
        exec_start()?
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
