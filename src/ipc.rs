#[cfg(unix)]
use anyhow::Result;
#[cfg(unix)]
use std::path::Path;

#[cfg(windows)]
pub use crate::windows::pipes::*;
#[cfg(unix)]
pub use tokio::net::{UnixListener as Listener, UnixStream as Stream};

#[cfg(unix)]
pub fn bind(dir: &Path, name: &str) -> Result<Listener> {
    use std::{fs, os::unix::fs::FileTypeExt};

    crate::config::private_dir(dir)?;
    let path = dir.join(name);
    if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
        fs::remove_file(&path)?;
    }
    Ok(Listener::bind(path)?)
}

#[cfg(unix)]
pub async fn accept(listener: &mut Listener) -> Result<Stream> {
    Ok(listener.accept().await?.0)
}

#[cfg(unix)]
pub async fn connect(dir: &Path, name: &str) -> Result<Stream> {
    Ok(Stream::connect(dir.join(name)).await?)
}
