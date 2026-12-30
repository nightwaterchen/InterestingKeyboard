//! Visible, per-user logon task. Only the settings switch can register it.
use std::{io, path::Path};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, RPC_E_CHANGED_MODE},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            TaskScheduler::{
                IExecAction, ILogonTrigger, ITaskDefinition, ITaskFolder, ITaskService,
                TASK_ACTION_EXEC, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
                TASK_RUNLEVEL_LUA, TASK_TRIGGER_LOGON, TaskScheduler,
            },
            Variant::VARIANT,
        },
    },
    core::{BSTR, HRESULT, Interface, Result},
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct LoginTask {
    service: ITaskService,
    folder: ITaskFolder,
    user: BSTR,
    name: BSTR,
    // Release the COM interfaces before balancing our own CoInitializeEx.
    _apartment: Option<Apartment>,
}

impl LoginTask {
    fn connect() -> Result<Self> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let apartment = if init == RPC_E_CHANGED_MODE {
                None // The calling thread already has a different apartment.
            } else {
                init.ok()?;
                Some(Apartment)
            };
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let folder = service.GetFolder(&BSTR::from(r"\"))?;
            let domain = service.ConnectedDomain()?;
            let user = service.ConnectedUser()?;
            let app = if keycap_profile::PORTABLE {
                "键帽模拟器便携版"
            } else {
                "键帽模拟器"
            };
            Ok(Self {
                service,
                folder,
                user: BSTR::from(format!(r"{domain}\{user}")),
                name: BSTR::from(format!("{app} - 登录启动 ({user}@{domain})")),
                _apartment: apartment,
            })
        }
    }

    fn enabled(&self) -> Result<bool> {
        unsafe {
            match self.folder.GetTask(&self.name) {
                Ok(task) => Ok(task.Enabled()?.as_bool()),
                Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Ok(false),
                Err(e) => Err(e),
            }
        }
    }

    fn definition(&self, exe: &Path) -> Result<ITaskDefinition> {
        unsafe {
            let task = self.service.NewTask(0)?;
            task.RegistrationInfo()?.SetDescription(&BSTR::from(
                "登录时启动键帽模拟器。可在工作台的「设置 → 常规 → 开机启动」中关闭。",
            ))?;
            let principal = task.Principal()?;
            principal.SetUserId(&self.user)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;
            let trigger: ILogonTrigger = task.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&self.user)?;
            let action: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(exe.to_string_lossy().as_ref()))?;
            let settings = task.Settings()?;
            settings.SetDisallowStartIfOnBatteries(false.into())?;
            settings.SetStopIfGoingOnBatteries(false.into())?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            Ok(task)
        }
    }
}

fn task_error(e: windows::core::Error) -> io::Error {
    io::Error::other(e.to_string())
}

pub(super) fn enabled() -> io::Result<bool> {
    LoginTask::connect()
        .and_then(|task| task.enabled())
        .map_err(task_error)
}

pub(super) fn set_enabled(enable: bool) -> io::Result<()> {
    let task = LoginTask::connect().map_err(task_error)?;
    if !enable {
        if task.enabled().map_err(task_error)? {
            unsafe { task.folder.DeleteTask(&task.name, 0) }.map_err(task_error)?;
        }
        return Ok(());
    }
    let exe = std::env::current_exe()?.with_file_name("keycap-overlay.exe");
    if !exe.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "当前目录中没有桌面键帽程序",
        ));
    }
    let definition = task.definition(&exe).map_err(task_error)?;
    let empty = VARIANT::default();
    unsafe {
        task.folder.RegisterTaskDefinition(
            &task.name,
            &definition,
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )
    }
    .map_err(task_error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_startup_task_is_off() -> Result<()> {
        let mut task = LoginTask::connect()?;
        task.name = BSTR::from(format!("KeycapMissingTaskTest-{}", std::process::id()));
        assert!(!task.enabled()?);
        Ok(())
    }

    #[test]
    fn startup_definition_is_visible_and_limited_to_the_current_user() -> Result<()> {
        let task = LoginTask::connect()?;
        let exe = Path::new(r"C:\用户\键帽 & 测试\keycap-overlay.exe");
        let definition = task.definition(exe)?;
        // Round-trip through Windows' task parser without registering a task.
        unsafe {
            let mut xml = BSTR::new();
            definition.XmlText(&mut xml)?;
            let parsed = task.service.NewTask(0)?;
            parsed.SetXmlText(&xml)?;
            let mut hidden = true.into();
            parsed.Settings()?.Hidden(&mut hidden)?;
            assert!(!hidden.as_bool());
            let mut level = Default::default();
            let mut logon = Default::default();
            parsed.Principal()?.RunLevel(&mut level)?;
            parsed.Principal()?.LogonType(&mut logon)?;
            assert_eq!(level, TASK_RUNLEVEL_LUA);
            assert_eq!(logon, TASK_LOGON_INTERACTIVE_TOKEN);
            let mut count = 0;
            parsed.Triggers()?.Count(&mut count)?;
            assert_eq!(count, 1);
            let trigger: ILogonTrigger = parsed.Triggers()?.get_Item(1)?.cast()?;
            let mut account = BSTR::new();
            trigger.UserId(&mut account)?;
            assert_eq!(account, task.user);
            parsed.Actions()?.Count(&mut count)?;
            assert_eq!(count, 1);
            let action: IExecAction = parsed.Actions()?.get_Item(1)?.cast()?;
            let mut path = BSTR::new();
            action.Path(&mut path)?;
            assert_eq!(path.to_string(), exe.to_string_lossy());
        }
        Ok(())
    }
}
