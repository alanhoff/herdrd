//! One-shot filesystem utility. hc supplies its account and carries stdin/stdout.
mod entries;

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufRead, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::UNIX_EPOCH,
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::HEXLOWER;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    core::{Fault, text},
    stream::valid_id,
};
#[cfg(windows)]
use crate::windows;

pub(super) const CHUNK: usize = 1024 * 1024;
pub(super) const CONFLICT: u8 = 3;

pub(super) fn hash(data: &[u8]) -> String {
    HEXLOWER.encode(&Sha256::digest(data))
}

fn path(value: &str) -> Result<PathBuf> {
    let p = Path::new(value);
    if p.is_absolute() {
        return Ok(p.to_owned());
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(std::env::home_dir)
        .context("No home directory")?;
    Ok(home.join(p.strip_prefix("~").unwrap_or(p)))
}

#[cfg(unix)]
fn identity(file: &File) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    let birth = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    Ok(format!(
        "{}:{}:{}",
        meta.dev(),
        meta.ino(),
        birth.unwrap_or_default().as_nanos()
    ))
}

#[cfg(windows)]
fn file_info(
    file: &File,
) -> Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle stays open for the call; info is writable and owned here.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(info)
}

#[cfg(windows)]
fn identity(file: &File) -> Result<String> {
    // ReplaceFile preserves the replacement's file ID but not its creation time.
    let info = file_info(file)?;
    Ok(format!(
        "{}:{}:{}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}

#[cfg(windows)]
fn create_stage(path: &Path) -> Result<File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Security::SECURITY_ATTRIBUTES,
        Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL},
    };
    let user = windows::sid(&windows::account()?)?;
    let security = windows::Security::new(&format!("D:P(A;;FA;;;{user})(A;;FA;;;SY)"))?;
    let attrs = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security.0,
        bInheritHandle: 0,
    };
    // Supply the ACL at creation, not after inheriting a shared folder's ACL.
    let handle = unsafe {
        CreateFileW(
            windows::wide(path).as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            &attrs,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    // CreateFileW returned a new handle; File now owns it.
    Ok(unsafe { File::from_raw_handle(handle) })
}

fn version(f: &File) -> Result<String> {
    let m = f.metadata()?;
    Ok(format!(
        "{}:{}:{}",
        identity(f)?,
        m.len(),
        m.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
    ))
}

#[cfg(unix)]
fn mode(meta: &Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}
#[cfg(windows)]
fn mode(_: &Metadata) -> u32 {
    0
}

fn open(path: &Path, write: bool) -> Result<File> {
    ensure!(fs::symlink_metadata(path)?.is_file(), "Not a regular file");
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    ensure!(file.metadata()?.is_file(), "Expected a regular file");
    Ok(file)
}

fn info(path: &Path, file: &File) -> Result<Value> {
    let m = file.metadata()?;
    Ok(
        json!({"path":path, "size":m.len(),"mode":mode(&m),"identity":identity(file)?,
        "version":version(file)?,"modified":m.modified()?.duration_since(UNIX_EPOCH)?.as_millis()}),
    )
}

fn list(folder: &Path, offset: usize) -> Result<Value> {
    ensure!(
        !folder.is_symlink(),
        "Open the real directory, not a symbolic link"
    );
    let dir = folder.canonicalize()?;
    let home = path("~").ok().and_then(|p| p.canonicalize().ok());
    let parents = dir.ancestors().take_while(|p| Some(*p) != home.as_deref());
    let mut entries = fs::read_dir(&dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_cached_key(|entry| {
        (
            entry.file_type().is_ok_and(|t| !t.is_dir()),
            entry.file_name().to_ascii_lowercase(),
        )
    });
    let total = entries.len();
    let rows: Vec<_> = entries.into_iter().skip(offset).take(250).map(|entry| {
        let meta = fs::symlink_metadata(entry.path()).ok();
        let kind = match &meta {
            Some(m) if m.is_file() => "file",
            Some(m) if m.is_dir() => "folder",
            Some(m) if m.is_symlink() => "link",
            _ => "other",
        };
        json!({"name":entry.file_name().to_string_lossy(),"path":entry.path().to_str(), "kind":kind,
            "stamp":meta.as_ref().map(entries::stamp),
            "size":meta.as_ref().map(Metadata::len),
            "modified":meta.and_then(|m|m.modified().ok()) .and_then(|v|v.duration_since(UNIX_EPOCH).ok()).map(|v|v.as_millis())})
    }).collect();
    Ok(
        json!({"path":dir,"parents":parents.collect::<Vec<_>>(),"entries":rows,
        "total":total,"separator":std::path::MAIN_SEPARATOR_STR}),
    )
}

fn metrics() -> Result<Value> {
    use sysinfo::{Disks, System};
    let mut system = System::new_all()?;
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    system.refresh_cpu_usage();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let disks = Disks::new_with_refreshed_list()?;
    let mut processes: Vec<_> = system.processes().values().collect();
    processes.sort_unstable_by_key(|p| std::cmp::Reverse(p.memory()));
    Ok(
        json!({"cpu":system.global_cpu_usage(),"total":system.total_memory(),"used":system.used_memory(),
        "os":System::long_os_version().ok(),"uptime":System::uptime().ok(),
        "disks":disks.iter().take(16).map(|d|json!({"path":d.mount_point(),"free":d.available_space(),"size":d.total_space()})).collect::<Vec<_>>(),
        "processes":processes.into_iter().take(20).map(|p|json!({"pid":p.pid().as_u32(),"name":p.name().to_string_lossy(),"memory":p.memory(),"cpu":p.cpu_usage()})).collect::<Vec<_>>()}),
    )
}

fn number(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().with_context(|| format!("Invalid {key}"))
}

fn stage_path(path: &Path, h: &Value) -> Result<PathBuf> {
    let id = text(h, "id")?;
    ensure!(
        valid_id(id) && path.file_name().is_some(),
        "Invalid staging destination"
    );
    let stage = path.with_file_name(format!(".herdrd-{id}.part"));
    ensure!(stage != path, "Invalid file name");
    let parent = path.parent().context("Missing destination folder")?;
    ensure!(
        parent.canonicalize()? == parent,
        "Use the real destination folder"
    );
    Ok(stage)
}

// Before the hub learns the file identity, the name alone is not proof of ownership.
fn claimed(stage: &Path, claim: &str) -> Result<File> {
    let mut f = open(stage, false)?;
    let mut marker = [0; 32];
    ensure!(
        f.metadata()?.len() == marker.len() as u64
            && f.read_exact(&mut marker).is_ok()
            && marker == claim.as_bytes(),
        Fault::Conflict("Staging file changed".into())
    );
    Ok(f)
}

fn range(f: &mut File, h: &Value) -> Result<Vec<u8>> {
    let length = number(h, "length")?;
    ensure!(length <= CHUNK as u64, "Invalid range length");
    f.seek(SeekFrom::Start(number(h, "offset")?))?;
    let mut bytes = vec![0; length as usize];
    f.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn operate(h: &Value, bytes: &[u8], out: &mut impl Write) -> Result<()> {
    let op = text(h, "op")?;
    if op == "metrics" {
        return Ok(serde_json::to_writer(out, &metrics()?)?);
    }
    let mut path = path(text(h, "path")?)?;
    if let Some(stamp) = h["stamp"].as_str() {
        entries::check(&path, stamp)?;
    }
    if op == "create" || op == "discard" && h["claim"].is_string() {
        let parent = path.parent().context("Missing destination folder")?;
        ensure!(!parent.is_symlink(), "Use the real destination folder");
        path = parent
            .canonicalize()?
            .join(path.file_name().context("Invalid file name")?);
    }
    let result = match op {
        "list" => list(&path, h["offset"].as_u64().unwrap_or(0) as usize)?,
        "file.rename" | "file.delete" => entries::change(&path, h)?,
        "file.mkdir" => entries::folder(&path)?,
        "file.create" => {
            let mut file = File::create_new(&path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            json!({"path":path,"size":bytes.len()})
        }
        "archive" | "archive.discard" => entries::archive(&path, h, bytes)?,
        "stat" => info(&path, &open(&path, false)?)?,
        "read" | "digest" => {
            let mut f = open(&path, false)?;
            let expected = text(h, "version")?;
            ensure!(
                version(&f)? == expected,
                Fault::Conflict("Source changed".into())
            );
            let data = range(&mut f, h)?;
            ensure!(
                version(&f)? == expected,
                Fault::Conflict("Source changed".into())
            );
            if op == "read" {
                return Ok(out.write_all(&data)?);
            }
            json!({"digest":hash(&data)})
        }
        "create" => {
            let stage = stage_path(&path, h)?;
            let claim = text(h, "claim")?;
            ensure!(valid_id(claim), "Invalid staging claim");
            if path.try_exists()? && !path.is_symlink() && h["source"].is_string() {
                ensure!(
                    identity(&open(&path, false)?)? != h["source"],
                    "Source equals destination"
                );
            }
            let mut destination = path.clone();
            match text(h, "policy")? {
                "cancel" => ensure!(
                    !path.try_exists()? && !path.is_symlink(),
                    Fault::Conflict("Destination already exists".into())
                ),
                "both" => {
                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .context("Invalid file name")?;
                    let ext = path
                        .extension()
                        .map(|e| format!(".{}", e.to_string_lossy()))
                        .unwrap_or_default();
                    let mut i = 1;
                    while destination.try_exists()? || destination.is_symlink() {
                        destination = path.with_file_name(format!("{stem} ({i}){ext}"));
                        i += 1;
                    }
                }
                "replace" => {
                    ensure!(
                        !path.is_symlink()
                            && (!path.try_exists()? || fs::symlink_metadata(&path)?.is_file()),
                        "Unsafe destination"
                    );
                }
                _ => bail!("Select a conflict policy"),
            }
            let f = if stage.try_exists()? {
                claimed(&stage, claim)?
            } else {
                #[cfg(unix)]
                let mut f = crate::config::private_file()
                    .read(true)
                    .create_new(true)
                    .open(&stage)?;
                #[cfg(windows)]
                let mut f = create_stage(&stage)?;
                if let Err(e) = f.write_all(claim.as_bytes()).and_then(|_| f.sync_all()) {
                    let id = identity(&f)?;
                    drop(f);
                    if identity(&open(&stage, false)?)? == id {
                        fs::remove_file(&stage)?;
                    }
                    return Err(e.into());
                }
                f
            };
            json!({"path":destination,"identity":identity(&f)?,"version":version(&f)?})
        }
        "check" | "truncate" | "write" | "verify" | "publish" | "discard" | "published" => {
            let stage = stage_path(&path, h)?;
            if op == "discard" {
                if stage.try_exists()? || stage.is_symlink() {
                    if let Some(claim) = h["claim"].as_str() {
                        claimed(&stage, claim)?;
                    } else {
                        ensure!(
                            identity(&open(&stage, false)?)? == text(h, "identity")?,
                            Fault::Conflict("Staging file changed".into())
                        );
                    }
                    fs::remove_file(stage)?;
                }
                return Ok(serde_json::to_writer(out, &Value::Null)?);
            }
            let expected = text(h, "identity")?;
            if op == "published" && path.try_exists()? && !path.is_symlink() {
                let dest = open(&path, false)?;
                if identity(&dest)? == expected {
                    ensure!(
                        version(&dest)? == text(h, "version")?,
                        Fault::Conflict("Published file changed".into())
                    );
                    if stage.try_exists()? && identity(&open(&stage, false)?)? == expected {
                        fs::remove_file(&stage)?;
                    }
                    return Ok(serde_json::to_writer(out, &info(&path, &dest)?)?);
                }
            }
            let mut f = open(&stage, matches!(op, "truncate" | "write" | "publish"))?;
            ensure!(
                identity(&f)? == expected,
                Fault::Conflict("Staging file changed".into())
            );
            #[cfg(windows)]
            ensure!(
                file_info(&f)?.nNumberOfLinks == 1,
                "Unexpected staging link"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                ensure!(f.metadata()?.nlink() == 1, "Unexpected staging link");
            }
            match op {
                "published" => Value::Null,
                "check" => info(&stage, &f)?,
                "truncate" => {
                    let len = number(h, "offset")?;
                    ensure!(
                        f.metadata()?.len() >= len,
                        Fault::Conflict("Missing staged data".into())
                    );
                    f.set_len(len)?;
                    f.sync_all()?;
                    info(&stage, &f)?
                }
                "write" | "verify" => {
                    let digest = text(h, "digest")?;
                    if op == "write" {
                        let offset = number(h, "offset")?;
                        ensure!(
                            number(h, "length")? == bytes.len() as u64 && hash(bytes) == digest,
                            "Range mismatch"
                        );
                        ensure!(
                            f.metadata()?.len() == offset,
                            Fault::Conflict("Staging offset changed".into())
                        );
                        f.seek(SeekFrom::Start(offset))?;
                        f.write_all(bytes)?;
                        f.sync_data()?;
                    }
                    ensure!(
                        hash(&range(&mut f, h)?) == digest,
                        Fault::Conflict("Staged bytes do not match".into())
                    );
                    json!({"version":version(&f)?})
                }
                "publish" => {
                    ensure!(
                        version(&f)? == text(h, "version")?
                            && f.metadata()?.len() == number(h, "size")?,
                        Fault::Conflict("Staged data changed".into())
                    );
                    let replace = h["policy"] == "replace";
                    ensure!(!path.is_symlink(), "Unsafe destination");
                    if replace && path.try_exists()? && h["source"].is_string() {
                        ensure!(
                            identity(&open(&path, false)?)? != h["source"],
                            "Source equals destination"
                        );
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mut permissions =
                            0o600 | (h["mode"].as_u64().unwrap_or_default() as u32 & 0o111);
                        if replace && path.try_exists()? {
                            let existing = open(&path, false)?;
                            permissions = mode(&existing.metadata()?);
                        }
                        f.set_permissions(fs::Permissions::from_mode(permissions))?;
                    }
                    f.sync_all()?;
                    drop(f);
                    ensure!(
                        identity(&open(&stage, false)?)? == expected,
                        Fault::Conflict("Staging file changed".into())
                    );
                    if replace && path.try_exists()? {
                        #[cfg(unix)]
                        fs::rename(&stage, &path)?;
                        #[cfg(windows)]
                        {
                            use std::ptr::null;
                            use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
                            // Both paths are NUL-terminated and remain live for the call.
                            if unsafe {
                                ReplaceFileW(
                                    windows::wide(&path).as_ptr(),
                                    windows::wide(&stage).as_ptr(),
                                    null(),
                                    0,
                                    null(),
                                    null(),
                                )
                            } == 0
                            {
                                return Err(io::Error::last_os_error().into());
                            }
                        }
                    } else {
                        if let Err(e) = fs::hard_link(&stage, &path) {
                            return Ok(serde_json::to_writer(
                                out,
                                &json!({
                                    "error": e.to_string(),
                                    "conflict": e.kind() == io::ErrorKind::AlreadyExists
                                }),
                            )?);
                        }
                        fs::remove_file(&stage)?;
                    }
                    #[cfg(unix)]
                    File::open(path.parent().context("No parent directory")?)?.sync_all()?;
                    info(&path, &open(&path, false)?)?
                }
                _ => unreachable!(),
            }
        }
        _ => bail!("Unsupported local file operation"),
    };
    Ok(serde_json::to_writer(out, &result)?)
}

pub fn local_file() -> Result<ExitCode> {
    let mut input = io::stdin().lock().take((CHUNK + 65538) as u64);
    let mut header = Vec::new();
    input.by_ref().take(65537).read_until(b'\n', &mut header)?;
    ensure!(header.last() == Some(&b'\n'), "Invalid file header");
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= CHUNK, "Excess file data");
    match operate(
        &serde_json::from_slice(&header)?,
        &bytes,
        &mut io::stdout().lock(),
    ) {
        Err(e) if matches!(e.downcast_ref::<Fault>(), Some(Fault::Conflict(_))) => {
            eprintln!("{e}");
            Ok(ExitCode::from(CONFLICT))
        }
        result => result.map(|()| ExitCode::SUCCESS),
    }
}
