use super::*;
use crate::config;
use walkdir::WalkDir;
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) fn stamp(meta: &Metadata) -> String {
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        format!(
            "{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.ctime(),
            meta.ctime_nsec()
        )
    };
    #[cfg(windows)]
    let id = {
        use std::os::windows::fs::MetadataExt;
        meta.creation_time().to_string()
    };
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    format!(
        "{}:{id}:{}:{}",
        meta.is_dir(),
        meta.len(),
        changed.unwrap_or_default().as_nanos()
    )
}

pub(super) fn check(path: &Path, expected: &str) -> Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        (meta.is_dir() || meta.is_file()) && stamp(&meta) == expected,
        Fault::Conflict("Entry changed. Refresh the folder and select it again.".into())
    );
    Ok(meta)
}

fn name(value: &str) -> Result<&str> {
    ensure!(
        !value.contains(['/', '\\', '\0']) && Path::new(value).file_name() == Some(value.as_ref()),
        "Enter one file or folder name"
    );
    Ok(value)
}

fn selected(dir: &Path, entry: &Value) -> Result<(PathBuf, Metadata)> {
    let path = dir.join(name(text(entry, "name")?)?);
    let meta = check(&path, text(entry, "stamp")?)?;
    Ok((path, meta))
}

pub(super) fn change(dir: &Path, h: &Value) -> Result<Value> {
    ensure!(
        dir.canonicalize()? == dir,
        "Folder changed. Refresh before continuing."
    );
    let (old, meta) = selected(dir, &h["entry"])?;
    if h["op"] == "file.rename" {
        let new = dir.join(name(text(h, "name")?)?);
        #[cfg(unix)]
        {
            use rustix::fs::{CWD, RenameFlags, renameat_with};
            renameat_with(CWD, &old, CWD, &new, RenameFlags::NOREPLACE).map_err(io::Error::from)?;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::MoveFileW;
            // These NUL-terminated names stay alive through MoveFileW, which refuses replacement.
            if unsafe { MoveFileW(windows::wide(&old).as_ptr(), windows::wide(&new).as_ptr()) } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
    } else if meta.is_dir() {
        fs::remove_dir_all(old)?;
    } else {
        fs::remove_file(old)?;
    }
    Ok(Value::Null)
}

pub(super) fn folder(path: &Path) -> Result<Value> {
    ensure!(
        !path.ancestors().any(Path::is_symlink),
        "Use a real destination folder"
    );
    if let Err(e) = fs::create_dir(path) {
        ensure!(
            e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(path)?.is_dir(),
            e
        );
    }
    Ok(json!({"path":path.canonicalize()?,"separator":std::path::MAIN_SEPARATOR_STR}))
}

fn pack(file: File, dir: &Path, items: &[Value], private: &Path) -> Result<File> {
    ensure!(
        dir.canonicalize()? == dir && !items.is_empty(),
        "Select files in the current folder"
    );
    let mut zip = ZipWriter::new(file);
    for item in items {
        let (root, _) = selected(dir, item)?;
        for row in WalkDir::new(root).follow_root_links(false) {
            let row = row?;
            let path = row.path();
            ensure!(
                path != private,
                "Cannot include the temporary archive folder"
            );
            let relative = path.strip_prefix(dir)?;
            for component in relative {
                let part = component.to_str().context("A ZIP entry is not UTF-8")?;
                ensure!(!name(part)?.contains(':'), "Unsafe ZIP entry name: {part}");
            }
            let opts = SimpleFileOptions::default();
            if row.file_type().is_dir() {
                zip.add_directory_from_path(relative, opts)?;
                continue;
            }
            ensure!(
                row.file_type().is_file(),
                "Cannot archive a link or special file: {}",
                relative.display()
            );
            let mut input = open(path, false)?;
            let before = version(&input)?;
            let size = input.metadata()?.len();
            zip.start_file_from_path(relative, opts.large_file(size >= u32::MAX as u64))?;
            ensure!(
                io::copy(&mut (&mut input).take(size), &mut zip)? == size
                    && version(&input)? == before,
                Fault::Conflict("A file changed while preparing the ZIP.".into())
            );
        }
    }
    let file = zip.finish()?;
    file.sync_all()?;
    Ok(file)
}

pub(super) fn archive(dir: &Path, h: &Value, bytes: &[u8]) -> Result<Value> {
    let token = text(h, "archive")?;
    ensure!(valid_id(token), "Invalid archive ID");
    let private = config::session_dir()?.join("archives");
    let path = private.join(format!("{token}.zip"));
    if h["op"] == "archive.discard" {
        if path.try_exists()? {
            if let Some(id) = h["identity"].as_str() {
                ensure!(identity(&open(&path, false)?)? == id, "Archive changed");
            }
            fs::remove_file(path)?;
        }
        return Ok(Value::Null);
    }
    let items: Vec<Value> = serde_json::from_slice(bytes)?;
    config::private_dir(&private)?;
    #[cfg(windows)]
    let file = create_stage(&path)?;
    #[cfg(unix)]
    let file = config::private_file().create_new(true).open(&path)?;
    let result = pack(file, dir, &items, &private).and_then(|file| info(&path, &file));
    if result.is_err() {
        fs::remove_file(&path)?;
    }
    result
}
