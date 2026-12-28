use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::HEXLOWER;
use reqwest::blocking::Client;
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config;

const HERDRD: &str = "https://api.github.com/repos/alanhoff/herdrd/releases/latest";
const CORE: &str = "https://releases.herdr.dev/core/latest.json";

pub fn bin_dir() -> Result<PathBuf> {
    #[cfg(unix)]
    return Ok(env::home_dir()
        .context("missing home directory")?
        .join(".local/bin"));
    #[cfg(windows)]
    return Ok(
        PathBuf::from(env::var_os("LOCALAPPDATA").context("missing LOCALAPPDATA")?)
            .join(r"Programs\herdr-core"),
    );
}

#[cfg(unix)]
fn login_path(bin: &Path) -> Result<()> {
    if env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|p| p == bin) {
        return Ok(());
    }
    let home = env::home_dir().context("missing home directory")?;
    let shell = PathBuf::from(env::var_os("SHELL").unwrap_or_default());
    let (file, line) = match shell.file_name().and_then(|s| s.to_str()) {
        Some("zsh") => (
            PathBuf::from(env::var_os("ZDOTDIR").unwrap_or_else(|| home.clone().into()))
                .join(".zprofile"),
            r#"export PATH="$PATH:$HOME/.local/bin""#,
        ),
        Some("fish") => {
            let dir = home.join(".config/fish/conf.d");
            fs::create_dir_all(&dir)?;
            (
                dir.join("herdrd.fish"),
                "fish_add_path --append $HOME/.local/bin",
            )
        }
        _ => {
            let profile = [".bash_profile", ".bash_login", ".profile"]
                .into_iter()
                .map(|p| home.join(p))
                .find(|p| p.is_file())
                .unwrap_or_else(|| home.join(".profile"));
            (profile, r#"export PATH="$PATH:$HOME/.local/bin""#)
        }
    };
    if !file.try_exists()? || !fs::read_to_string(&file)?.lines().any(|s| s == line) {
        writeln!(
            File::options().append(true).create(true).open(&file)?,
            "\n{line}"
        )?;
    }
    eprintln!(
        "Open a new login shell for {} or run: {}",
        bin.display(),
        line
    );
    Ok(())
}

#[cfg(windows)]
fn login_path(bin: &Path) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };

    let key = windows_registry::CURRENT_USER.create("Environment")?;
    let old = match key.get_string("Path") {
        Ok(path) => path,
        Err(e) if e.code().0 == 0x80070002u32 as i32 => String::new(),
        Err(e) => return Err(e.into()),
    };
    let dir = bin.to_str().context("invalid install directory")?;
    if !old.split(';').any(|s| s.eq_ignore_ascii_case(dir)) {
        key.set_expand_string(
            "Path",
            if old.is_empty() {
                dir.to_owned()
            } else {
                format!("{old};{dir}")
            },
        )?;
        let notified = unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                windows_sys::core::w!("Environment") as isize,
                SMTO_ABORTIFHUNG,
                2000,
                std::ptr::null_mut(),
            )
        };
        if notified == 0 {
            eprintln!(
                "hc is in {dir}. Windows did not confirm the PATH refresh. Sign out and back in if needed."
            );
        } else {
            eprintln!("hc is in {dir}. Reopen your shell to use the new user PATH.");
        }
    }
    Ok(())
}

fn version(path: &Path, program: &str) -> Result<Version> {
    let output = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("cannot run {}", path.display()))?;
    let text = std::str::from_utf8(&output.stdout)?.trim();
    let invalid = || {
        format!(
            "{} is not a working {program}; refusing to replace it",
            path.display()
        )
    };
    ensure!(output.status.success(), "{}", invalid());
    Ok(text
        .strip_prefix(&format!("{program} "))
        .with_context(invalid)?
        .parse()
        .with_context(invalid)?)
}

struct Release {
    version: Version,
    url: String,
    digest: String,
}

fn select(metadata: &Value, core: bool, installed: Option<&Version>) -> Result<Option<Release>> {
    let os = env::consts::OS;
    let arch = env::consts::ARCH;
    let version: Version = if core {
        ensure!(
            metadata["generation"] == 1,
            "unsupported hc protocol generation"
        );
        metadata["version"].as_str()
    } else {
        metadata["tag_name"]
            .as_str()
            .and_then(|s| s.strip_prefix('v'))
    }
    .context("missing release version")?
    .parse()?;
    ensure!(version.pre.is_empty(), "expected a stable release");
    if installed.is_some_and(|v| v >= &version) {
        return Ok(None);
    }
    let (url, digest) = if core {
        let asset = &metadata["targets"][format!("{os}-{arch}")];
        (asset["url"].as_str(), asset["sha256"].as_str())
    } else {
        let cpu = match arch {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => bail!("unsupported architecture: {arch}"),
        };
        let suffix = match os {
            "linux" if cfg!(target_env = "musl") => "-musl.tar.gz",
            "linux" => "-gnu.tar.gz",
            "macos" => ".tar.gz",
            "windows" => ".zip",
            _ => bail!("unsupported system: {os}"),
        };
        let name = format!("herdrd-{os}-{cpu}{suffix}");
        let asset = metadata["assets"]
            .as_array()
            .context("missing assets")?
            .iter()
            .find(|a| a["name"] == name)
            .with_context(|| format!("no release asset: {name}"))?;
        (
            asset["browser_download_url"].as_str(),
            asset["digest"]
                .as_str()
                .and_then(|s| s.strip_prefix("sha256:")),
        )
    };
    Ok(Some(Release {
        version,
        url: url
            .with_context(|| format!("no download for {os}-{arch}"))?
            .to_owned(),
        digest: digest.context("missing SHA-256 checksum")?.to_owned(),
    }))
}

fn metadata(client: &Client, url: &str) -> Result<Value> {
    let response = client.get(url).send()?.error_for_status()?;
    Ok(serde_json::from_reader(response.take(2 * 1024 * 1024))?)
}

fn stage(client: &Client, release: &Release, dir: &Path, executable: &str) -> Result<PathBuf> {
    let archive = dir.join("archive");
    let mut file = File::create(&archive)?;
    let mut response = client.get(&release.url).send()?.error_for_status()?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = response.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n])?;
    }
    drop(file);
    ensure!(
        HEXLOWER.encode(&hash.finalize()) == release.digest,
        "{executable} SHA-256 mismatch"
    );
    #[cfg(unix)]
    ensure!(
        Command::new("tar")
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(dir)
            .arg(executable)
            .status()?
            .success(),
        "cannot unpack {executable}"
    );
    #[cfg(windows)]
    zip::ZipArchive::new(File::open(archive)?)?.extract(dir)?;
    let path = dir.join(format!("{executable}{}", env::consts::EXE_SUFFIX));
    let program = if executable == "herdr-core" {
        "hc"
    } else {
        executable
    };
    ensure!(
        version(&path, program)? == release.version,
        "unexpected {program} build"
    );
    Ok(path)
}

fn core(client: &Client, upgrade: bool) -> Result<Value> {
    let bin = bin_dir()?;
    let hc = format!("hc{}", env::consts::EXE_SUFFIX);
    let alias = bin.join(&hc);
    let found = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&hc))
        .find(|file| file.is_file());
    let path = found.as_ref().unwrap_or(&alias);
    let mut installed = false;
    if found.is_none() && !alias.try_exists()? {
        fs::create_dir_all(&bin)?;
        let exe = bin.join(format!("herdr-core{}", env::consts::EXE_SUFFIX));
        if exe.try_exists()? {
            version(&exe, "hc")?;
        } else {
            let release = select(&metadata(client, CORE)?, true, None)?.unwrap();
            let tmp = tempfile::tempdir_in(&bin)?;
            let staged = stage(client, &release, tmp.path(), "herdr-core")?;
            #[cfg(windows)]
            for name in ["conpty", "THIRD-PARTY-NOTICES"] {
                for entry in walkdir::WalkDir::new(tmp.path().join(name)) {
                    let entry = entry?;
                    let dest = bin.join(entry.path().strip_prefix(tmp.path())?);
                    if entry.file_type().is_dir() {
                        fs::create_dir_all(dest)?;
                    } else {
                        fs::copy(entry.path(), dest)?;
                    }
                }
            }
            fs::hard_link(staged, &exe)?;
            installed = true;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&exe, &alias)?;
        #[cfg(windows)]
        fs::hard_link(&exe, &alias)?;
    }
    let current = version(path, "hc")?;
    if found.is_none() || (cfg!(unix) && upgrade && env::current_exe()?.parent() == Some(&bin)) {
        login_path(&bin)?;
    }
    if upgrade {
        // hc also restarts a stale running core when the executable is current.
        let stable = if installed {
            current.clone()
        } else {
            select(&metadata(client, CORE)?, true, Some(&current))?
                .map_or_else(|| current.clone(), |release| release.version)
        };
        let output = Command::new(path)
            .args(["update", "--json", "--version", &stable.to_string()])
            .stdin(Stdio::null())
            .output()?;
        ensure!(
            output.status.success(),
            "hc update failed: {} {}",
            String::from_utf8_lossy(&output.stderr).trim(),
            String::from_utf8_lossy(&output.stdout).trim()
        );
        let now = version(path, "hc")?;
        ensure!(now >= stable, "hc did not adopt {stable}");
        let report: Value =
            serde_json::from_slice(&output.stdout).context("invalid hc update response")?;
        return Ok(
            json!({"version": now.to_string(), "changed": installed || now != current,
            "restarted":report["restarted"] == true}),
        );
    }
    Ok(json!({"version": current.to_string(), "changed": installed}))
}

#[cfg(unix)]
fn replace(staged: &Path, exe: &Path) -> Result<()> {
    fs::rename(staged, exe)?;
    Ok(())
}

#[cfg(windows)]
fn replace(staged: &Path, exe: &Path) -> Result<()> {
    let dir = exe.with_file_name(".herdrd-update");
    fs::create_dir_all(&dir)?;
    ensure!(
        dir.symlink_metadata()?.is_dir(),
        "invalid updater directory"
    );
    let old = dir.join("retired.exe");
    if old.try_exists()? {
        fs::remove_file(&old).context("previous update still in use")?;
    }
    fs::rename(exe, &old)?;
    if let Err(e) = fs::rename(staged, exe) {
        fs::rename(&old, exe).context("could not restore previous executable")?;
        return Err(e.into());
    }
    Ok(())
}

pub fn maintain(upgrade: bool) -> Result<Value> {
    let state = config::state()?;
    config::private_dir(&state)?;
    let lock = config::private_file()
        .create(true)
        .truncate(false)
        .open(state.join("update.lock"))?;
    lock.try_lock()
        .context("another installation or update is in progress")?;
    let client = Client::builder()
        .user_agent(concat!("herdrd/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()?;
    let exe = env::current_exe()?;
    let mut current: Version = env!("CARGO_PKG_VERSION").parse()?;
    let mut pending = None;
    if upgrade {
        current = version(&exe, "herdrd")
            .context("check installed herdrd; restart any old foreground process")?;
        if let Some(release) = select(&metadata(&client, HERDRD)?, false, Some(&current))? {
            let tmp = tempfile::tempdir_in(exe.parent().context("missing executable directory")?)
                .context("install directory is not writable; update through its owner")?;
            let staged = stage(&client, &release, tmp.path(), "herdrd")?;
            pending = Some((tmp, staged, release.version));
        }
    }
    let hc = core(&client, upgrade)?;
    let changed = pending.is_some();
    if let Some((_tmp, staged, version)) = pending {
        replace(&staged, &exe).with_context(|| format!("hc: {hc}; could not replace herdrd"))?;
        current = version;
    }
    Ok(
        json!({"hc":hc,"herdrd":{"version":current.to_string(),"changed":changed},
        "restart":if changed { "managed service will restart; restart foreground herdrd manually" } else { "not needed" }}),
    )
}

pub async fn update() -> Result<Value> {
    tokio::task::spawn_blocking(|| maintain(true))
        .await?
        .map_err(|e| anyhow::anyhow!("{e:#}"))
}

#[test]
fn stable_core_selection_never_forces_a_generation_or_downgrade() -> Result<()> {
    let target = format!("{}-{}", env::consts::OS, env::consts::ARCH);
    let mut meta = json!({"version":"0.1.23","generation":1,"targets":{target:{"url":"https://example.org/core","sha256":"abc"}}});
    let local = Version::parse("0.1.24")?;
    assert!(select(&meta, true, Some(&local))?.is_none());
    assert_eq!(
        select(&meta, true, None)?.unwrap().version.to_string(),
        "0.1.23"
    );
    meta["generation"] = json!(2);
    assert!(select(&meta, true, None).is_err());
    Ok(())
}
