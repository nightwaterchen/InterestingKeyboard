//! Both native UI threads sleep when idle. A one-shot timer wakes active
//! animations without changing the system-wide timer resolution.
use std::{
    io, ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, POINT, WAIT_FAILED, WAIT_OBJECT_0},
    Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromPoint,
    },
    System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
        TIMER_ALL_ACCESS,
    },
    UI::WindowsAndMessaging::{MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT},
};

pub fn refresh_hz(x: i32, y: i32) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info.monitorInfo) != 0
            && EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0
            && mode.dmDisplayFrequency >= 24
        {
            return mode.dmDisplayFrequency.min(240);
        }
    }
    60
}

// Keep phase through a late wakeup. Never replay a backlog of stale frames.
pub fn advance(scheduled: Instant, now: Instant, interval: Duration) -> Instant {
    let missed = now.saturating_duration_since(scheduled).as_nanos() / interval.as_nanos();
    scheduled + interval * (missed as u32 + 1)
}

pub struct FrameClock(HANDLE);

impl FrameClock {
    pub fn new() -> io::Result<Self> {
        let timer = unsafe {
            CreateWaitableTimerExW(
                ptr::null(),
                ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if timer.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(timer))
    }

    /// Returns true only when the optional file notification was signalled.
    pub fn event(&self, watch: Option<isize>, deadline: Option<Instant>) -> io::Result<bool> {
        let handles = [watch.unwrap_or_default() as HANDLE, self.0];
        let first = usize::from(watch.is_none());
        let count = if let Some(due) = deadline {
            let delay = due.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                return Ok(false);
            }
            let due = -(delay.as_nanos().div_ceil(100) as i64);
            if unsafe { SetWaitableTimer(self.0, &due, 0, None, ptr::null(), 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            2
        } else {
            1
        };
        match unsafe {
            MsgWaitForMultipleObjectsEx(
                count - first as u32,
                handles[first..].as_ptr(),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        } {
            WAIT_FAILED => Err(io::Error::last_os_error()),
            WAIT_OBJECT_0 => Ok(watch.is_some()),
            _ => Ok(false),
        }
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}
