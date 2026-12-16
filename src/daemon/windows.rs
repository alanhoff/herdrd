use std::{
    env,
    ffi::OsString,
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::Command,
    ptr::{null, null_mut},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE64URL_NOPAD;
use tokio_util::sync::CancellationToken;
use windows_service::{
    define_windows_service,
    service::{
        Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl,
        ServiceControlAccept, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_LOGON_TYPE_NOT_GRANTED, ERROR_SERVICE_DOES_NOT_EXIST, WAIT_OBJECT_0},
        Security::{
            CheckTokenMembership, CreateWellKnownSid, Credentials::*, DACL_SECURITY_INFORMATION,
            DuplicateToken, LOGON32_LOGON_SERVICE, LOGON32_PROVIDER_DEFAULT, LogonUserW,
            SECURITY_MAX_SID_SIZE, SecurityIdentification, WinBuiltinAdministratorsSid,
        },
        System::{
            EventLog::{
                DeregisterEventSource, EVENTLOG_INFORMATION_TYPE, RegisterEventSourceW,
                ReportEventW,
            },
            Services::*,
            Threading::{CREATE_NO_WINDOW, GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::{
            Shell::{IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_HIDE},
        },
    },
    core::w,
};
use zeroize::Zeroizing;

use super::{Exit, Registration, SERVICE_LOG, environment};
use crate::windows::{Security, account, sid, wide};

fn log(message: &str) {
    unsafe {
        let log = RegisterEventSourceW(null(), w!("herdrd"));
        if !log.is_null() {
            let text = wide(message);
            ReportEventW(
                log,
                EVENTLOG_INFORMATION_TYPE,
                0,
                1,
                null_mut(),
                1,
                0,
                &text.as_ptr(),
                null(),
            );
            DeregisterEventSource(log);
        }
    }
}

fn name(user: &str) -> Result<String> {
    Ok(format!("herdrd-{}", sid(user)?))
}

fn image() -> Result<String> {
    let path = env::current_exe()?;
    Ok(format!(
        "\"{}\" daemon run",
        path.to_str().context("invalid executable path")?
    ))
}

fn open(user: &str, access: ServiceAccess) -> Result<Option<Service>> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = match manager.open_service(
        name(user)?,
        access | ServiceAccess::QUERY_CONFIG | ServiceAccess::QUERY_STATUS,
    ) {
        Ok(service) => service,
        Err(windows_service::Error::Winapi(error))
            if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    };
    let config = service.query_config()?;
    ensure!(
        config.service_type == ServiceType::OWN_PROCESS
            && config
                .account_name
                .as_deref()
                .is_some_and(|owner| owner.to_string_lossy().eq_ignore_ascii_case(user))
            && config
                .executable_path
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&image()?),
        "foreign SCM registration or different executable; use the installed herdrd.exe"
    );
    Ok(Some(service))
}

pub(super) fn inspect() -> Result<Registration> {
    let Some(service) = open(&account()?, ServiceAccess::empty())? else {
        return Ok(Registration::default());
    };
    let status = service.query_status()?;
    let boot = service.query_config()?.start_type == ServiceStartType::AutoStart;
    let recovery = service
        .get_failure_actions()?
        .actions
        .is_some_and(|actions| {
            !actions.is_empty()
                && actions
                    .iter()
                    .all(|a| a.action_type == ServiceActionType::Restart)
        });
    let issue = if !recovery {
        Some("SCM restart actions missing; rerun herdrd daemon setup".into())
    } else if status.current_state == ServiceState::Stopped
        && status.exit_code != ServiceExitCode::NO_ERROR
    {
        Some(format!(
            "SCM exit {:?}; check the herdrd Application event log and service logon rights",
            status.exit_code
        ))
    } else {
        None
    };
    Ok(Registration {
        installed: true,
        boot,
        issue,
        pid: status
            .process_id
            .filter(|_| status.current_state == ServiceState::Running),
    })
}

// UAC may use a different administrator. Only the original hc account and its
// launch environment cross that boundary. Windows prompts for the password later.
type Operation = (String, Option<Vec<(String, String)>>);

fn elevate(operation: Operation) -> Result<()> {
    let request = BASE64URL_NOPAD.encode(&serde_json::to_vec(&operation)?);
    let params = wide(format!("daemon manage {request}"));
    let exe = wide(env::current_exe()?);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: params.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(
            !info.hProcess.is_null(),
            "Windows did not start the service installer"
        );
        let child = OwnedHandle::from_raw_handle(info.hProcess);
        let mut code = 0;
        if WaitForSingleObject(child.as_raw_handle(), INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(child.as_raw_handle(), &mut code) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(
            code == 0,
            "Windows could not update the service; see the installer error"
        );
    }
    Ok(())
}

pub(super) fn setup() -> Result<()> {
    let user = account()?;
    let _ = open(&user, ServiceAccess::empty())?;
    elevate((user, Some(environment()?)))
}

pub(super) fn remove() -> Result<()> {
    let user = account()?;
    if open(&user, ServiceAccess::empty())?.is_some() {
        elevate((user, None))?;
    }
    Ok(())
}

pub(super) fn manage(request: &str) -> Result<()> {
    let (user, vars): Operation =
        serde_json::from_slice(&BASE64URL_NOPAD.decode(request.as_bytes())?)?;
    ensure!(
        unsafe { IsUserAnAdmin() } != 0,
        "Windows administrator approval is required"
    );
    if let Err(error) = configure(&user, vars) {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(format!("{error:#}")).as_ptr(),
                w!("herdrd service"),
                MB_ICONERROR,
            );
        }
        return Err(error);
    }
    Ok(())
}

fn create(user: &str) -> Result<()> {
    let service = wide(name(user)?);
    let (domain, login) = user
        .split_once('\\')
        .context("expected a domain-qualified Windows user")?;
    let prompt = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        pszCaptionText: w!("herdrd service logon"),
        pszMessageText: w!(
            "Enter the hc account password so Windows can start herdrd before login."
        ),
        ..Default::default()
    };
    let mut username = wide(user);
    username.resize(CREDUI_MAX_USERNAME_LENGTH as usize + 1, 0);
    let mut password = Zeroizing::new([0u16; 257]);
    let flags = CREDUI_FLAGS_KEEP_USERNAME
        | CREDUI_FLAGS_GENERIC_CREDENTIALS
        | CREDUI_FLAGS_ALWAYS_SHOW_UI
        | CREDUI_FLAGS_DO_NOT_PERSIST
        | CREDUI_FLAGS_EXCLUDE_CERTIFICATES;
    let result = unsafe {
        CredUIPromptForCredentialsW(
            &prompt,
            service.as_ptr(),
            null(),
            0,
            username.as_mut_ptr(),
            username.len() as u32,
            password.as_mut_ptr(),
            password.len() as u32,
            &mut 0,
            flags,
        )
    };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32).into());
    }

    let mut token = null_mut();
    unsafe {
        if LogonUserW(
            wide(login).as_ptr(),
            wide(domain).as_ptr(),
            password.as_ptr(),
            LOGON32_LOGON_SERVICE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        ) == 0
        {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_LOGON_TYPE_NOT_GRANTED as i32) {
                bail!("{user} needs 'Log on as a service' and must not be denied service logon");
            }
            return Err(e).context("Windows service logon failed");
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut impersonation = null_mut();
        if DuplicateToken(
            token.as_raw_handle(),
            SecurityIdentification,
            &mut impersonation,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let impersonation = OwnedHandle::from_raw_handle(impersonation);
        let mut admins = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut size = SECURITY_MAX_SID_SIZE;
        let mut member = 0;
        if CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            admins.as_mut_ptr().cast(),
            &mut size,
        ) == 0
            || CheckTokenMembership(
                impersonation.as_raw_handle(),
                admins.as_mut_ptr().cast(),
                &mut member,
            ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(
            member == 0,
            "use a non-administrator hc account; SCM would elevate the core"
        );

        let image = wide(image()?);
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CREATE_SERVICE);
        if manager.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let handle = CreateServiceW(
            manager,
            service.as_ptr(),
            wide(format!("herdrd ({user})")).as_ptr(),
            SERVICE_QUERY_CONFIG,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_DEMAND_START,
            SERVICE_ERROR_NORMAL,
            image.as_ptr(),
            null(),
            null_mut(),
            null(),
            wide(user).as_ptr(),
            password.as_ptr(),
        );
        let error = io::Error::last_os_error();
        CloseServiceHandle(manager);
        if handle.is_null() {
            return Err(error.into());
        }
        CloseServiceHandle(handle);
    }
    Ok(())
}

fn start_type(service: &Service, start: u32) -> Result<()> {
    let ok = unsafe {
        ChangeServiceConfigW(
            service.raw_handle(),
            SERVICE_NO_CHANGE,
            start,
            SERVICE_NO_CHANGE,
            null(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
            null(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

fn wait_stopped(service: &Service) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(45);
    while service.query_status()?.current_state != ServiceState::Stopped {
        ensure!(
            Instant::now() < until,
            "timed out waiting for herdrd to stop"
        );
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn stop(service: &Service) -> Result<()> {
    match service.query_status()?.current_state {
        ServiceState::Stopped => return Ok(()),
        ServiceState::StopPending => (),
        _ => {
            service.stop()?;
        }
    }
    wait_stopped(service)
}

fn configure(user: &str, vars: Option<Vec<(String, String)>>) -> Result<()> {
    let access = ServiceAccess::ALL_ACCESS;
    let existing = open(user, access)?;
    let Some(vars) = vars else {
        if let Some(service) = existing {
            start_type(&service, SERVICE_DISABLED)?;
            stop(&service)?;
            service.delete()?;
        }
        return Ok(());
    };
    let service = match existing {
        Some(service) => service,
        None => {
            create(user)?;
            open(user, access)?.context("SCM registration missing")?
        }
    };
    // The service user can inspect and start this service, not change its image or account.
    let rights = Security::new(&format!(
        "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;CCLCRP;;;{})",
        sid(user)?
    ))?;
    if unsafe {
        SetServiceObjectSecurity(service.raw_handle(), DACL_SECURITY_INFORMATION, rights.0)
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let registry = windows_registry::LOCAL_MACHINE
        .options()
        .read()
        .write()
        .open(format!(
            r"SYSTEM\CurrentControlSet\Services\{}",
            name(user)?
        ))?;
    let vars: Vec<_> = vars
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    if registry.get_multi_string("Environment").ok().as_ref() != Some(&vars) {
        registry.set_multi_string("Environment".to_string(), &vars)?;
        stop(&service)?;
    }
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
        reboot_msg: None,
        command: None,
        actions: Some(
            [5, 15, 30]
                .into_iter()
                .map(|delay| ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(delay),
                })
                .collect(),
        ),
    })?;
    service.set_failure_actions_on_non_crash_failures(true)?;
    start_type(&service, SERVICE_AUTO_START)?;
    if service.query_status()?.current_state == ServiceState::Stopped {
        service
            .start::<&str>(&[])
            .context("cannot start herdrd; check service logon rights and password")?;
    }
    Ok(())
}

// SCM may terminate the process as soon as it reports STOPPED. A one-shot
// invocation requests the next start after that transition, never on STOP.
pub(super) fn restart() -> Result<()> {
    let Some(service) = open(&account()?, ServiceAccess::START)? else {
        return Ok(());
    };
    wait_stopped(&service)?;
    if service.query_config()?.start_type == ServiceStartType::AutoStart {
        service.start::<&str>(&[])?;
    }
    Ok(())
}

define_windows_service!(entry, service_main);

pub(super) fn dispatch() -> Result<()> {
    service_dispatcher::start(name(&account()?)?, entry)?;
    Ok(())
}

fn status(state: ServiceState, exit_code: ServiceExitCode) -> ServiceStatus {
    let pending = matches!(
        state,
        ServiceState::StartPending | ServiceState::StopPending
    );
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code,
        checkpoint: u32::from(pending),
        wait_hint: if pending {
            Duration::from_secs(30)
        } else {
            Duration::ZERO
        },
        process_id: None,
    }
}

fn service_main(args: Vec<OsString>) {
    let _ = SERVICE_LOG.set(log);
    let stop = CancellationToken::new();
    let signal = stop.clone();
    let channel = Arc::new(OnceLock::<ServiceStatusHandle>::new());
    let callback = channel.clone();
    let handler = service_control_handler::register(&args[0], move |event| match event {
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(handle) = callback.get() {
                let _ = handle.set_service_status(status(
                    ServiceState::StopPending,
                    ServiceExitCode::NO_ERROR,
                ));
            }
            signal.cancel();
            ServiceControlHandlerResult::NoError
        }
        _ => ServiceControlHandlerResult::NotImplemented,
    });
    let handle = match handler {
        Ok(handle) => handle,
        Err(e) => {
            log(&format!("cannot register SCM control handler: {e}"));
            return;
        }
    };
    let _ = channel.set(handle);
    let result = (|| -> Result<()> {
        handle.set_service_status(status(
            ServiceState::StartPending,
            ServiceExitCode::NO_ERROR,
        ))?;
        ensure!(
            unsafe { IsUserAnAdmin() } == 0,
            "refusing to run the mesh as an administrator"
        );
        ensure!(
            args[0] == name(&account()?)?.as_str(),
            "service account mismatch"
        );
        handle.set_service_status(status(ServiceState::Running, ServiceExitCode::NO_ERROR))?;
        if matches!(super::service(stop.clone())?, Exit::Restart) && !stop.is_cancelled() {
            handle
                .set_service_status(status(ServiceState::StopPending, ServiceExitCode::NO_ERROR))?;
            Command::new(env::current_exe()?)
                .args(["daemon", "restart"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()?;
        }
        Ok(())
    })();
    let code = if let Err(error) = result {
        log(&format!("service: {error}"));
        ServiceExitCode::ServiceSpecific(1)
    } else {
        ServiceExitCode::NO_ERROR
    };
    let _ = handle.set_service_status(status(ServiceState::Stopped, code));
}
