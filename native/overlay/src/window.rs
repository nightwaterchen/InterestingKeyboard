use crate::{
    physics::{Ground, V, World},
    sprites::Pixels,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicBool, AtomicI32, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::{
        Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::*,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Shell::*,
        WindowsAndMessaging::*,
    },
};

pub const KEY: u32 = WM_APP + 1;
pub const MOUSE: u32 = WM_APP + 2;
pub const GAMEPADS: u32 = WM_APP + 3;
const TRAY: u32 = WM_APP + 4;
pub const DRAG_MOVE: u32 = WM_APP + 5;
pub const DRAG_STOP: u32 = WM_APP + 6;
pub const LOOK: u32 = WM_APP + 7;
pub static SEAT_X: AtomicI32 = AtomicI32::new(i32::MIN);
pub static TRAY_MENU: AtomicBool = AtomicBool::new(false);
pub static DRAGGING: AtomicBool = AtomicBool::new(false);
pub static TEACHING: AtomicBool = AtomicBool::new(false);
pub const RESTORE: usize = 101;
pub const OPEN: usize = 102;
pub const QUIT: usize = 103;
pub const OPEN_SETTINGS: usize = 104;
pub const RESET_HUD: usize = 105;
pub const SHOW_PET: usize = 106;
pub const HIDE_FLOAT: usize = 107;
pub const TRY_SPEECH: usize = 108;
pub const TUTORIAL: usize = 109;

// A second launch must reopen the workbench belonging to the same edition.
const OVERLAY_TITLE: *const u16 = if keycap_profile::PORTABLE {
    windows_sys::w!("键帽模拟器、发布版 overlay")
} else {
    windows_sys::w!("键帽模拟器 overlay")
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Floating {
    Hidden = HIDE_FLOAT,
    Hud = RESTORE,
    Pet = SHOW_PET,
}

pub enum Event {
    Steam(usize, u32),
    Input {
        origin: Option<usize>,
        mouse: bool,
        key: usize,
        bits: isize,
    },
    Gamepads,
    Display,
    TrayReady,
    CheckOrder,
    Activated,
    Look(bool),
    DragStart(POINT),
    DragMove(POINT),
    DragEnd,
    Show(Floating),
    Speak,
    Tutorial,
    Workbench(keycap_workbench::Report),
    ResetHud,
    Open {
        settings: bool,
    },
    Quit,
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR: u32 = unsafe { RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")) };
}

pub fn next_event() -> Option<Event> {
    EVENTS.with(|queue| queue.borrow_mut().pop_front())
}

pub(crate) fn queue(event: Event) {
    EVENTS.with(|queue| {
        let mut queue = queue.borrow_mut();
        if matches!(event, Event::DragMove(_)) && matches!(queue.back(), Some(Event::DragMove(_))) {
            queue.pop_back();
        }
        queue.push_back(event);
    });
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) };
    point
}

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let event = match message {
            WM_INPUT => {
                crate::devices::raw::packet(lp);
                return DefWindowProcW(hwnd, message, wp, lp);
            }
            WM_INPUT_DEVICE_CHANGE => Event::Gamepads,
            KEY | MOUSE => Event::Input {
                origin: None,
                mouse: message == MOUSE,
                key: wp,
                bits: lp,
            },
            GAMEPADS => Event::Gamepads,
            keycap_workbench::WM_REPORT => Event::Workbench(keycap_workbench::Report::read(wp, lp)),
            LOOK => Event::Look(wp != 0),
            WM_ACTIVATEAPP if wp != 0 => {
                queue(Event::Activated);
                return DefWindowProcW(hwnd, message, wp, lp);
            }
            WM_WINDOWPOSCHANGED => {
                let result = DefWindowProcW(hwnd, message, wp, lp);
                // Windows can clear WS_EX_TOPMOST before the changing
                // notification. Inspect the resulting band after the change.
                if IsWindowVisible(hwnd) != 0
                    && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0
                {
                    queue(Event::CheckOrder);
                }
                return result;
            }
            WM_NCHITTEST
                if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0 =>
            {
                return HTTRANSPARENT as LRESULT;
            }
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_ERASEBKGND => return 1,
            WM_LBUTTONDOWN => {
                DRAGGING.store(true, Ordering::Relaxed);
                Event::DragStart(cursor())
            }
            DRAG_MOVE => Event::DragMove(POINT {
                x: wp as i32,
                y: lp as i32,
            }),
            DRAG_STOP | WM_LBUTTONUP | WM_CANCELMODE => {
                if !DRAGGING.swap(false, Ordering::Relaxed) {
                    return 0;
                }
                Event::DragEnd
            }
            WM_RBUTTONUP => Event::Open { settings: false },
            WM_COMMAND if wp == RESTORE => Event::Show(Floating::Hud),
            WM_COMMAND if wp == RESET_HUD => Event::ResetHud,
            WM_COMMAND if wp == TRY_SPEECH => Event::Speak,
            WM_COMMAND if wp == TUTORIAL => Event::Tutorial,
            WM_COMMAND if wp == SHOW_PET => Event::Show(Floating::Pet),
            WM_COMMAND if wp == HIDE_FLOAT => Event::Show(Floating::Hidden),
            WM_COMMAND if wp == OPEN => Event::Open { settings: false },
            WM_COMMAND if wp == OPEN_SETTINGS => Event::Open { settings: true },
            WM_COMMAND if wp == QUIT => Event::Quit,
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => Event::Display,
            WM_CLOSE | WM_ENDSESSION if message == WM_CLOSE || wp != 0 => Event::Quit,
            TRAY => match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => Event::Open { settings: false },
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let menu = CreatePopupMenu();
                    if menu.is_null() {
                        return 0;
                    }
                    AppendMenuW(menu, MF_STRING, OPEN, windows_sys::w!("打开工作台"));
                    AppendMenuW(menu, MF_STRING, OPEN_SETTINGS, windows_sys::w!("设置"));
                    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
                    let current = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize;
                    for (mode, label) in [
                        (HIDE_FLOAT, windows_sys::w!("仅托盘图标")),
                        (RESTORE, windows_sys::w!("组合键 HUD")),
                        (SHOW_PET, windows_sys::w!("键帽桌宠")),
                    ] {
                        let mark = if mode == current {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                        AppendMenuW(menu, MF_STRING | mark, mode, label);
                    }
                    let teaching = TEACHING.load(Ordering::Relaxed);
                    if current == SHOW_PET && !teaching {
                        AppendMenuW(menu, MF_STRING, TRY_SPEECH, windows_sys::w!("试说一句"));
                    }
                    let label = if teaching {
                        windows_sys::w!("跳过教程")
                    } else {
                        windows_sys::w!("重看教程")
                    };
                    AppendMenuW(menu, MF_STRING, TUTORIAL, label);
                    AppendMenuW(menu, MF_STRING, RESET_HUD, windows_sys::w!("重置出帽位置"));
                    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
                    AppendMenuW(menu, MF_STRING, QUIT, windows_sys::w!("退出键帽模拟器"));
                    let point = cursor();
                    // The shell menu needs a foreground owner after the user's tray click.
                    SetForegroundWindow(hwnd);
                    TRAY_MENU.store(true, Ordering::Relaxed);
                    let command = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                        point.x,
                        point.y,
                        0,
                        hwnd,
                        ptr::null(),
                    );
                    TRAY_MENU.store(false, Ordering::Relaxed);
                    DestroyMenu(menu);
                    PostMessageW(hwnd, WM_NULL, 0, 0);
                    if command != 0 {
                        PostMessageW(hwnd, WM_COMMAND, command as usize, 0);
                    }
                    return 0;
                }
                _ => return 0,
            },
            _ if TASKBAR.with(|id| *id != 0 && message == *id) => Event::TrayReady,
            _ => return DefWindowProcW(hwnd, message, wp, lp),
        };
        queue(event);
        0
    }
}

pub struct Window(pub HWND, Option<LayerBitmap>);

impl Window {
    #[cfg(test)]
    pub fn test_instance() -> HINSTANCE {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        static REGISTER: std::sync::Once = std::sync::Once::new();
        let instance = unsafe { GetModuleHandleW(ptr::null()) } as HINSTANCE;
        REGISTER.call_once(|| Self::register(instance).unwrap());
        instance
    }
    // Query Explorer outside the input hook. Using our icon's own rectangle
    // leaves ordinary mouse caps elsewhere on the taskbar alone.
    pub fn tray_hit(&self, point: POINT) -> bool {
        let icon = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.0,
            uID: 1,
            ..Default::default()
        };
        let mut rect = RECT::default();
        unsafe {
            Shell_NotifyIconGetRect(&icon, &mut rect) >= 0
                && (rect.left..rect.right).contains(&point.x)
                && (rect.top..rect.bottom).contains(&point.y)
        }
    }

    pub fn check_mode(&self, mode: Floating) {
        unsafe {
            if GetWindowLongPtrW(self.0, GWLP_USERDATA) != mode as isize {
                SetWindowLongPtrW(self.0, GWLP_USERDATA, mode as isize);
            }
        }
    }

    pub fn hit(&self, point: POINT) -> bool {
        unsafe { WindowFromPoint(point) == self.0 }
    }

    pub fn register(instance: HINSTANCE) -> io::Result<()> {
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: windows_sys::w!("KeycapOverlayNative"),
            ..Default::default()
        };
        check(unsafe { RegisterClassW(&class) } as i32)
    }

    pub fn new(instance: HINSTANCE, bounds: RECT, canvas: bool) -> io::Result<Self> {
        unsafe {
            let flags = if canvas {
                WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP
            } else {
                0
            };
            let title = if canvas {
                OVERLAY_TITLE
            } else {
                windows_sys::w!("键帽模拟器 HUD")
            };
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | flags,
                windows_sys::w!("KeycapOverlayNative"),
                title,
                WS_POPUP,
                bounds.left,
                bounds.top,
                (bounds.right - bounds.left).max(1),
                (bounds.bottom - bounds.top).max(1),
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            let window = Self(hwnd, None);
            if canvas {
                // The host spans the virtual desktop, but it is never a fullscreen app.
                // Register this before first show so Explorer keeps its taskbar state.
                check(SetPropW(hwnd, windows_sys::w!("NonRudeHWND"), 1usize as _))?;
                check(SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA))?;
            }
            Ok(window)
        }
    }

    pub fn place(&self, rect: Option<RECT>, topmost: bool) -> io::Result<()> {
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let z = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        check(unsafe {
            match rect {
                Some(r) => SetWindowPos(
                    self.0,
                    z,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    flags,
                ),
                None => SetWindowPos(self.0, z, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE),
            }
        })?;
        // Showing a layered window can succeed while leaving it in the normal
        // band. Only retry on a real mismatch, without activating the window.
        if topmost && !self.is_topmost() {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
            for after in [HWND_NOTOPMOST, HWND_TOPMOST] {
                check(unsafe { SetWindowPos(self.0, after, 0, 0, 0, 0, flags) })?;
            }
        }
        Ok(())
    }

    pub fn is_topmost(&self) -> bool {
        unsafe { GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
    }

    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }

    pub fn resize_canvas(&self, rect: RECT) -> io::Result<()> {
        check(unsafe {
            SetWindowPos(
                self.0,
                ptr::null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
            )
        })
    }

    pub fn snapshot(&self) -> io::Result<(RECT, bool)> {
        let mut rect = RECT::default();
        unsafe {
            check(GetWindowRect(self.0, &mut rect))?;
            Ok((rect, IsWindowVisible(self.0) != 0))
        }
    }

    pub fn report(&self, name: &str, log: &mut dyn io::Write) -> io::Result<()> {
        let mut hwnd = RECT::default();
        let mut dwm = RECT::default();
        unsafe {
            check(GetWindowRect(self.0, &mut hwnd))?;
            let dwm_result = DwmGetWindowAttribute(
                self.0,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut dwm as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            );
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32;
            writeln!(
                log,
                "{name}_hwnd={:#x} rect={},{},{},{} size={}x{} dwm_rect={},{},{},{} dwm_hresult={dwm_result:#x} exstyle={style:#x} visible={}",
                self.0 as usize,
                hwnd.left,
                hwnd.top,
                hwnd.right,
                hwnd.bottom,
                hwnd.right - hwnd.left,
                hwnd.bottom - hwnd.top,
                dwm.left,
                dwm.top,
                dwm.right,
                dwm.bottom,
                IsWindowVisible(self.0) != 0
            )
        }
    }

    pub fn move_hud(&self, x: i32, y: i32) -> io::Result<()> {
        check(unsafe {
            SetWindowPos(
                self.0,
                ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        })
    }

    /// Reposition or re-clip the last presented layered bitmap without re-rendering.
    pub fn reposition_hud(
        &mut self,
        x: i32,
        y: i32,
        clip: Option<RECT>,
        expected: [u32; 2],
    ) -> io::Result<bool> {
        let Some(bitmap) = self.1.as_ref() else {
            return Ok(false);
        };
        let (width, height) = bitmap.size;
        if width != expected[0] as i32 || height != expected[1] as i32 {
            return Ok(false);
        }
        let mut source = POINT::default();
        let mut size = SIZE {
            cx: width,
            cy: height,
        };
        if let Some(edge) = clip {
            source.x = (edge.left - x).max(0);
            source.y = (edge.top - y).max(0);
            size.cx = width.min(edge.right - x) - source.x;
            size.cy = height.min(edge.bottom - y) - source.y;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            check(UpdateLayeredWindow(
                self.0,
                ptr::null_mut(),
                &POINT {
                    x: x + source.x,
                    y: y + source.y,
                },
                &size,
                bitmap.dc,
                &source,
                0,
                &blend,
                ULW_ALPHA,
            ))?;
        }
        Ok(true)
    }

    pub fn hud_pixels(
        &mut self,
        pixels: &Pixels,
        x: i32,
        y: i32,
        clip: Option<RECT>,
    ) -> io::Result<()> {
        let (width, height) = (pixels.width as i32, pixels.height as i32);
        if self.1.as_ref().is_none_or(|b| b.size != (width, height)) {
            self.1 = Some(LayerBitmap::new(width, height)?);
        }
        let bitmap = self.1.as_ref().unwrap();
        // Clip the source of the layered window, not the cached 3D frame.
        // The hidden half then neither draws nor takes clicks on a second monitor.
        let mut source = POINT::default();
        let mut size = SIZE {
            cx: width,
            cy: height,
        };
        if let Some(edge) = clip {
            source.x = (edge.left - x).max(0);
            source.y = (edge.top - y).max(0);
            size.cx = width.min(edge.right - x) - source.x;
            size.cy = height.min(edge.bottom - y) - source.y;
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            assert_eq!(
                pixels.data.len(),
                pixels.width as usize * pixels.height as usize
            );
            ptr::copy_nonoverlapping(pixels.data.as_ptr(), bitmap.data, pixels.data.len());
            check(UpdateLayeredWindow(
                self.0,
                ptr::null_mut(),
                &POINT {
                    x: x + source.x,
                    y: y + source.y,
                },
                &size,
                bitmap.dc,
                &source,
                0,
                &blend,
                ULW_ALPHA,
            ))
        }
    }
}

// The switch moves in a fixed-size transparent window. Retain the DIB across
// poses so a wave does not create and destroy a GDI context every 33 ms.
struct LayerBitmap {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    data: *mut u32,
    size: (i32, i32),
}

impl LayerBitmap {
    fn new(width: i32, height: i32) -> io::Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return Err(io::Error::last_os_error());
            }
            let mut data = ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, ptr::null_mut(), 0);
            if bitmap.is_null() {
                let error = io::Error::last_os_error();
                DeleteDC(dc);
                return Err(error);
            }
            let old = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                old,
                data: data.cast(),
                size: (width, height),
            })
        }
    }
}

impl Drop for LayerBitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

fn tray_icon() -> io::Result<HICON> {
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 128);
    let pixels = keycap_workbench::tray_icon_pixels(side as u32)?;
    let color = LayerBitmap::new(side, side)?;
    unsafe {
        ptr::copy_nonoverlapping(pixels.as_ptr(), color.data, pixels.len());
        SelectObject(color.dc, color.old);
        let mask = CreateBitmap(side, side, 1, 1, ptr::null());
        if mask.is_null() {
            return Err(io::Error::last_os_error());
        }
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: color.bitmap,
            ..Default::default()
        });
        DeleteObject(mask);
        if icon.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(icon)
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    added: bool,
    owned_icon: bool,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        let icon = tray_icon().ok();
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: icon.unwrap_or_else(|| unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }),
            ..Default::default()
        };
        let name = if keycap_profile::PORTABLE {
            "键帽模拟器、发布版"
        } else {
            "键帽模拟器"
        };
        for (dest, ch) in data.szTip.iter_mut().zip(name.encode_utf16()) {
            *dest = ch;
        }
        Self {
            data,
            added: false,
            owned_icon: icon.is_some(),
        }
    }

    pub fn is_added(&self) -> bool {
        self.added
    }

    pub fn add(&mut self) -> io::Result<()> {
        check(unsafe { Shell_NotifyIconW(NIM_ADD, &self.data) })?;
        self.added = true;
        Ok(())
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.added {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data) };
        }
        if self.owned_icon {
            unsafe { DestroyIcon(self.data.hIcon) };
        }
    }
}

pub struct Monitor {
    pub work: RECT,
    pub real: RECT,
    pub scale: f32,
}

pub struct Desktop {
    pub rect: RECT,
    pub screens: Vec<Monitor>,
}

unsafe extern "system" fn monitor_cb(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows_sys::core::BOOL {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(handle, &mut info) != 0 {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let monitor = Monitor {
                real: info.rcMonitor,
                work: info.rcWork,
                scale: x as f32 / 96.0,
            };
            let monitors = &mut *(data as *mut Vec<Monitor>);
            if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
                monitors.insert(0, monitor);
            } else {
                monitors.push(monitor);
            }
        }
    }
    1
}

impl Desktop {
    pub fn read() -> io::Result<Self> {
        let mut screens: Vec<Monitor> = Vec::new();
        check(unsafe {
            EnumDisplayMonitors(
                ptr::null_mut(),
                ptr::null(),
                Some(monitor_cb),
                &mut screens as *mut _ as LPARAM,
            )
        })?;
        let mut rect = screens
            .first()
            .ok_or_else(|| io::Error::other("Windows 未返回显示器"))?
            .real;
        for screen in &screens[1..] {
            rect.left = rect.left.min(screen.real.left);
            rect.top = rect.top.min(screen.real.top);
            rect.right = rect.right.max(screen.real.right);
            rect.bottom = rect.bottom.max(screen.real.bottom);
        }
        Ok(Self { rect, screens })
    }

    pub fn local(&self, x: i32, y: i32) -> V {
        V::new((x - self.rect.left) as f32, (y - self.rect.top) as f32)
    }

    pub fn nearest(&self, x: i32, y: i32) -> usize {
        self.screens
            .iter()
            .enumerate()
            .min_by_key(|(_, monitor)| {
                let r = monitor.real;
                let dx = i64::from(x - x.clamp(r.left, r.right - 1));
                let dy = i64::from(y - y.clamp(r.top, r.bottom - 1));
                dx * dx + dy * dy
            })
            .unwrap()
            .0
    }

    pub fn apply_boundaries(&self, world: &mut World, settings: keycap_profile::Boundaries) {
        let screens = if settings.taskbar && settings.fall_off {
            self.grounds(false)
        } else {
            Vec::new()
        };
        world.set_boundaries(self.grounds(settings.taskbar), !settings.fall_off, screens);
    }

    pub fn grounds(&self, taskbar: bool) -> Vec<Ground> {
        self.screens
            .iter()
            .map(|m| {
                let r = if taskbar { m.work } else { m.real };
                Ground {
                    left: (r.left - self.rect.left) as f32,
                    right: (r.right - self.rect.left) as f32,
                    top: (r.top - self.rect.top) as f32,
                    floor: (r.bottom - self.rect.top) as f32,
                }
            })
            .collect()
    }

    pub fn active_canvas<'a>(
        &self,
        bodies: impl IntoIterator<Item = (&'a crate::physics::Body, V)>,
    ) -> Option<RECT> {
        const CELL: i32 = 128;
        const MARGIN: i32 = 64;
        let mut visible = None;
        for (body, ext) in bodies {
            let body_rect = RECT {
                left: (body.position.x - ext.x).floor() as i32 + self.rect.left,
                top: (body.position.y - ext.y).floor() as i32 + self.rect.top,
                right: (body.position.x + ext.x).ceil() as i32 + self.rect.left,
                bottom: (body.position.y + ext.y).ceil() as i32 + self.rect.top,
            };
            for monitor in &self.screens {
                let clipped = RECT {
                    left: body_rect.left.max(monitor.real.left),
                    top: body_rect.top.max(monitor.real.top),
                    right: body_rect.right.min(monitor.real.right),
                    bottom: body_rect.bottom.min(monitor.real.bottom),
                };
                if area(clipped) > 0 {
                    visible = Some(visible.map_or(clipped, |r: RECT| RECT {
                        left: r.left.min(clipped.left),
                        top: r.top.min(clipped.top),
                        right: r.right.max(clipped.right),
                        bottom: r.bottom.max(clipped.bottom),
                    }));
                }
            }
        }
        let r = visible?;
        let lower =
            |value: i32, origin: i32| origin + (value - origin - MARGIN).div_euclid(CELL) * CELL;
        let upper = |value: i32, origin: i32| {
            origin + (value - origin + MARGIN + CELL - 1).div_euclid(CELL) * CELL
        };
        Some(RECT {
            left: lower(r.left, self.rect.left).max(self.rect.left),
            top: lower(r.top, self.rect.top).max(self.rect.top),
            right: upper(r.right, self.rect.left).min(self.rect.right),
            bottom: upper(r.bottom, self.rect.top).min(self.rect.bottom),
        })
    }

    pub fn dimensions(&self) -> (i32, i32) {
        (
            self.rect.right - self.rect.left,
            self.rect.bottom - self.rect.top,
        )
    }
}

pub fn area(rect: RECT) -> i64 {
    i64::from((rect.right - rect.left).max(0)) * i64::from((rect.bottom - rect.top).max(0))
}

pub fn contains(outer: RECT, inner: RECT) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.right >= inner.right
        && outer.bottom >= inner.bottom
}

// WS_EX_NOACTIVATE windows (notably the pet) do not send WM_ACTIVATEAPP.
pub fn dismiss_outside(point: POINT) {
    unsafe {
        let active = GetForegroundWindow();
        if active.is_null() || GetPropW(active, windows_sys::w!("KeycapWorkbenchWindow")).is_null()
        {
            return;
        }
        let clicked = GetAncestor(WindowFromPoint(point), GA_ROOTOWNER);
        if clicked != active
            && windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(active) != 0
        {
            ShowWindowAsync(active, SW_HIDE);
        }
    }
}

pub fn workbench() -> HWND {
    unsafe extern "system" fn find(hwnd: HWND, arg: LPARAM) -> windows_sys::core::BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == std::process::id()
                && !GetPropW(hwnd, windows_sys::w!("KeycapWorkbenchWindow")).is_null()
            {
                *(arg as *mut HWND) = hwnd;
                return 0;
            }
            1
        }
    }
    let mut hwnd: HWND = ptr::null_mut();
    unsafe { EnumWindows(Some(find), (&mut hwnd as *mut HWND) as LPARAM) };
    hwnd
}

pub fn show_workbench(hwnd: HWND, settings: bool) {
    unsafe {
        let popup = GetWindow(hwnd, GW_ENABLEDPOPUP);
        if !popup.is_null() && popup != hwnd {
            SetForegroundWindow(popup);
            return;
        }
        if settings {
            SetPropW(
                hwnd,
                windows_sys::w!("KeycapWorkbenchOpenSettings"),
                ptr::dangling_mut::<u8>().cast(),
            );
            PostMessageW(hwnd, WM_APP, 0, 0);
        }
        ShowWindowAsync(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

pub fn activate_existing(settings: bool) -> bool {
    unsafe {
        let hwnd = FindWindowW(windows_sys::w!("KeycapOverlayNative"), OVERLAY_TITLE);
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        AllowSetForegroundWindow(pid);
        PostMessageW(
            hwnd,
            WM_COMMAND,
            if settings { OPEN_SETTINGS } else { OPEN },
            0,
        ) != 0
    }
}

pub fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_and_upper_monitor_coordinates_remain_physical() {
        let primary = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let left = RECT {
            left: -1600,
            top: -360,
            right: 0,
            bottom: 840,
        };
        let desktop = Desktop {
            rect: RECT {
                left: -1600,
                top: -360,
                right: 1920,
                bottom: 1080,
            },
            screens: vec![
                Monitor {
                    real: primary,
                    work: RECT {
                        bottom: 1032,
                        ..primary
                    },
                    scale: 1.25,
                },
                Monitor {
                    real: left,
                    work: RECT {
                        bottom: 800,
                        ..left
                    },
                    scale: 1.0,
                },
            ],
        };

        assert_eq!(desktop.dimensions(), (3520, 1440));
        assert_eq!(desktop.nearest(-200, -100), 1);
        assert_eq!(desktop.nearest(10, 300), 0);
        let local = desktop.local(-200, -100);
        assert_eq!((local.x, local.y), (1400.0, 260.0));
        let grounds = desktop.grounds(true);
        assert_eq!(
            (
                grounds[1].left,
                grounds[1].right,
                grounds[1].top,
                grounds[1].floor
            ),
            (0.0, 1600.0, 0.0, 1160.0)
        );
        assert_eq!(
            (grounds[0].left, grounds[0].top, grounds[0].floor),
            (1600.0, 360.0, 1392.0)
        );
        let full_grounds = desktop.grounds(false);
        assert_eq!(
            (
                full_grounds[0].top,
                full_grounds[0].floor,
                full_grounds[1].floor
            ),
            (360.0, 1440.0, 1200.0)
        );
    }

    #[test]
    fn canvas_bounds_cover_a_key_crossing_a_negative_origin_seam() {
        let left = RECT {
            left: -1600,
            top: -360,
            right: 0,
            bottom: 840,
        };
        let right = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let desktop = Desktop {
            rect: RECT {
                left: -1600,
                top: -360,
                right: 1920,
                bottom: 1080,
            },
            screens: vec![
                Monitor {
                    real: right,
                    work: right,
                    scale: 1.25,
                },
                Monitor {
                    real: left,
                    work: left,
                    scale: 1.0,
                },
            ],
        };
        let mut world = World::new(3520, 1440, desktop.local(0, 300), desktop.grounds(true));
        assert!(
            desktop
                .active_canvas(world.bodies.iter().map(|body| (body, body.extent())))
                .is_none()
        );
        world.spawn(
            0,
            (108, 108),
            keycap_physics::Direction::Right,
            1.0,
            1.0,
            Default::default(),
            std::time::Instant::now(),
        );
        let bounds = desktop
            .active_canvas(world.bodies.iter().map(|body| (body, body.extent())))
            .unwrap();
        assert!(bounds.left < 0 && bounds.right > 0);
        assert!(area(bounds) < area(desktop.rect) / 10);
        let body = &world.bodies[0];
        let offset = desktop.local(bounds.left, bounds.top);
        assert_eq!(
            bounds.left as f32 + (body.position.x - offset.x),
            desktop.rect.left as f32 + body.position.x
        );
        assert_eq!(
            bounds.top as f32 + (body.position.y - offset.y),
            desktop.rect.top as f32 + body.position.y
        );
    }
}
