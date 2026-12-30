use crate::window;
use std::{fs, io, os::windows::ffi::OsStrExt, path::PathBuf, time::Instant};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
        FindFirstChangeNotificationW, FindNextChangeNotification,
    },
};

pub(crate) struct Watch(HANDLE);

impl Watch {
    pub(crate) fn start(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let dir: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
        let handle = unsafe {
            FindFirstChangeNotificationW(
                dir.as_ptr(),
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    pub(crate) fn rearm(&self) -> io::Result<()> {
        window::check(unsafe { FindNextChangeNotification(self.0) })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

pub(crate) struct Wait(keycap_workbench::frame_clock::FrameClock);
impl Wait {
    pub(crate) fn new() -> io::Result<Self> {
        keycap_workbench::frame_clock::FrameClock::new().map(Self)
    }
    pub(crate) fn event(&self, watch: &Watch, deadline: Option<Instant>) -> io::Result<bool> {
        self.0.event(Some(watch.0 as isize), deadline)
    }
}
