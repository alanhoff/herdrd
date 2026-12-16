use std::{
    ffi::OsStr,
    fs, io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};

use anyhow::{Result, ensure};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authentication::Identity::{GetUserNameExW, NameSamCompatible},
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION, SE_FILE_OBJECT, SetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, LookupAccountNameW,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE,
        SidTypeUser,
    },
};

pub fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

pub fn account() -> Result<String> {
    let mut name = [0; 514];
    let mut size = name.len() as u32;
    if !unsafe { GetUserNameExW(NameSamCompatible, name.as_mut_ptr(), &mut size) } {
        return Err(io::Error::last_os_error().into());
    }
    Ok(String::from_utf16(&name[..size as usize])?)
}

fn sid_text(sid: PSID) -> Result<String> {
    let mut text = null_mut();
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let value = String::from_utf16(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(value?)
    }
}

pub fn sid(user: &str) -> Result<String> {
    let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
    let mut size = SECURITY_MAX_SID_SIZE;
    let mut domain = [0; 338];
    let mut len = domain.len() as u32;
    let mut kind = 0;
    let ok = unsafe {
        LookupAccountNameW(
            null(),
            wide(user).as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut size,
            domain.as_mut_ptr(),
            &mut len,
            &mut kind,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    ensure!(kind == SidTypeUser, "a regular hc user account is required");
    sid_text(sid.as_mut_ptr().cast())
}

pub struct Security(pub PSECURITY_DESCRIPTOR);

impl Security {
    pub fn new(sddl: &str) -> Result<Self> {
        let mut raw = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION,
                &mut raw,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self(raw))
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

pub fn private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    let user = sid(&account()?)?;
    let security = Security::new(&format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)"))?;
    let mut dacl = null_mut();
    unsafe {
        if GetSecurityDescriptorDacl(security.0, &mut 0, &mut dacl, &mut 0) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let result = SetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        );
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32).into());
        }
    }
    Ok(())
}

pub mod pipes {
    use std::{
        fs::File,
        io,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
        ptr::null_mut,
        time::Duration,
    };

    use super::{Security, account, sid, sid_text, wide};
    use anyhow::{Result, ensure};
    use tokio::{
        io::AsyncWriteExt,
        net::windows::named_pipe::{
            ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
        },
    };
    use windows_sys::Win32::{
        Foundation::ERROR_PIPE_BUSY,
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::SECURITY_IDENTIFICATION,
        System::Pipes::WaitNamedPipeW,
    };

    pub type Stream = NamedPipeServer;

    pub struct Listener {
        name: String,
        user: String,
        next: Stream,
    }

    fn address(dir: &Path, name: &str, user: &str) -> String {
        let scope = blake3::hash(dir.as_os_str().as_encoded_bytes());
        format!(r"\\.\pipe\herdrd-{user}-{scope}-{name}")
    }

    fn create(name: &str, user: &str, first: bool) -> Result<Stream> {
        let security = Security::new(&format!("D:P(A;;GA;;;{user})"))?;
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security.0,
            bInheritHandle: 0,
        };
        Ok(unsafe {
            ServerOptions::new()
                .reject_remote_clients(true)
                .first_pipe_instance(first)
                .create_with_security_attributes_raw(name, (&raw mut attrs).cast())?
        })
    }

    pub fn bind(dir: &Path, name: &str) -> Result<Listener> {
        crate::config::private_dir(dir)?;
        let user = sid(&account()?)?;
        let name = address(dir, name, &user);
        let next = create(&name, &user, true)?;
        Ok(Listener { name, user, next })
    }

    pub async fn accept(listener: &mut Listener) -> Result<Stream> {
        listener.next.connect().await?;
        let next = create(&listener.name, &listener.user, false)?;
        Ok(std::mem::replace(&mut listener.next, next))
    }

    // A guessed pipe name alone does not authenticate the server.
    fn verify_owner(pipe: &impl AsRawHandle, user: &str) -> Result<()> {
        let mut owner = null_mut();
        let mut descriptor = null_mut();
        let result = unsafe {
            GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            )
        };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32).into());
        }
        let _security = Security(descriptor);
        ensure!(sid_text(owner)? == user, "foreign herdrd pipe owner");
        Ok(())
    }

    pub async fn connect(dir: &Path, name: &str) -> Result<NamedPipeClient> {
        let user = sid(&account()?)?;
        let name = address(dir, name, &user);
        loop {
            match ClientOptions::new().open(&name) {
                Ok(pipe) => {
                    verify_owner(&pipe, &user)?;
                    return Ok(pipe);
                }
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub fn open(dir: &Path, name: &str) -> Result<File> {
        let user = sid(&account()?)?;
        let name = address(dir, name, &user);
        let open = || {
            File::options()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(&name)
        };
        let pipe = match open() {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                if unsafe { WaitNamedPipeW(wide(&name).as_ptr(), 10_000) } == 0 {
                    return Err(io::Error::last_os_error().into());
                }
                open()?
            }
            other => other?,
        };
        verify_owner(&pipe, &user)?;
        Ok(pipe)
    }

    pub async fn upload(socket: &mut Stream) -> Result<Stream> {
        let user = sid(&account()?)?;
        let nonce = rand::random::<[u8; 16]>();
        let name = address(
            &crate::config::session_dir()?,
            &data_encoding::HEXLOWER.encode(&nonce),
            &user,
        );
        let input = create(&name, &user, true)?;
        socket.write_all(&nonce).await?;
        input.connect().await?;
        Ok(input)
    }
}
