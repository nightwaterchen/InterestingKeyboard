use crate::{
    BenchAction, PointerAction,
    bench::Bench,
    canvas::{Bitmap, GdiRuntime},
    frame_clock::{self, FrameClock},
    view::WorkbenchView,
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    cell::RefCell,
    io,
    mem::size_of,
    num::NonZeroIsize,
    ptr,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, GetMonitorInfoW,
            InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT,
            CreateRoundRectRgn, DeleteObject, SetDIBitsToDevice, SetWindowRgn, UpdateWindow,
        },
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalLock, GlobalUnlock},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::Ime::ImmGetVirtualKey,
            Input::KeyboardAndMouse::{
                GetKeyState, IsWindowEnabled, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, ReleaseCapture,
                SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_ESCAPE,
                VK_LWIN, VK_MENU, VK_PROCESSKEY, VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const WM_ANIMATE: u32 = WM_APP + 19;
/// Physical key delivered directly by the tray process, without text translation.
pub const WM_BIND_KEY: u32 = WM_APP + 20;
pub const WM_DEVICES_CHANGED: u32 = WM_APP + 21;
/// Posted to the tray process window whenever its `Report` changes.
pub const WM_REPORT: u32 = WM_APP + 22;
const CF_UNICODETEXT_ID: u32 = 13;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

#[derive(Clone, Copy, PartialEq)]
enum Refresh {
    Full,
    Board,
    Tool,
    Caps,
    Fonts,
}

/// What the pet needs to know while it explains the workbench.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Report {
    pub visible: bool,
    pub holding: bool,
    /// Caps lying in the left tray.
    pub tray: usize,
    /// Caps deliberately put into the copy or ready slots so far.
    pub placed: usize,
}

impl Report {
    pub fn read(wp: WPARAM, lp: LPARAM) -> Self {
        Self {
            visible: wp & 1 != 0,
            holding: wp & 2 != 0,
            tray: wp >> 2,
            placed: lp as usize,
        }
    }

    fn post(self, hwnd: HWND) {
        let flags = usize::from(self.visible) | usize::from(self.holding) << 1;
        unsafe { PostMessageW(hwnd, WM_REPORT, flags | self.tray << 2, self.placed as isize) };
    }
}

struct HostState {
    listener: HWND,
    reported: Report,
    view: WorkbenchView,
    runtime: GdiRuntime,
    frame: Bitmap,
    dirty: bool,
    refresh: Refresh,
    scale: f32,
    base_scale: f32,
    timer_running: bool,
    last_tick: Instant,
    next_tick: Instant,
    period: Duration,
    tracking_leave: bool,
    high_surrogate: Option<u16>,
    eat_chars: bool,
}

thread_local! {
    static HOST: RefCell<Option<HostState>> = const { RefCell::new(None) };
}

const WM_PICK_FILE: u32 = WM_APP + 18;

// The picker must belong to this workbench, including when the tray closes
// the editor from the other thread while the shell runs its modal loop.
struct PickerOwner(NonZeroIsize);

impl HasWindowHandle for PickerOwner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // Only constructed in this HWND's callback for synchronous pick_file.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(self.0).into()) })
    }
}

impl HasDisplayHandle for PickerOwner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

impl HostState {
    fn sync_window(&mut self, hwnd: HWND) {
        if std::mem::take(&mut self.view.quit_requested) {
            // DestroyWindow synchronously delivers focus/capture messages. Let
            // WM_CLOSE save and destroy after this HOST borrow has ended.
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            return;
        }
        if let Some(action) = self.view.pending_import.take() {
            unsafe {
                PostMessageW(
                    hwnd,
                    WM_PICK_FILE,
                    usize::from(matches!(action, BenchAction::ImportFont)),
                    0,
                );
            }
        }
        self.repaint(hwnd, Refresh::Full);
    }

    fn report(&mut self, visible: bool) {
        let (holding, tray, placed) = self.view.bench.whereabouts();
        let report = Report { visible, holding, tray, placed };
        if !self.listener.is_null() && report != self.reported {
            self.reported = report;
            report.post(self.listener);
        }
    }

    fn repaint(&mut self, hwnd: HWND, requested: Refresh) {
        // Coalesce mouse and timer updates. A change outside the pending area wins.
        self.refresh = if self.dirty && requested != self.refresh {
            Refresh::Full
        } else {
            requested
        };
        self.dirty = true;
        publish_input_flags(hwnd, &self.view);
        let visible = unsafe { IsWindowVisible(hwnd) } != 0;
        self.report(visible);
        let want_timer = self.view.animating() && visible;
        if want_timer && !self.timer_running {
            self.last_tick = Instant::now();
            self.next_tick = self.last_tick + self.period;
            self.timer_running = true;
        } else if !want_timer && self.timer_running {
            self.timer_running = false;
        }
        let region = match self.refresh {
            Refresh::Full => None,
            Refresh::Board => Some(self.view.bench.board_rect_public()),
            Refresh::Tool => self.view.tool_region(),
            Refresh::Caps => self.view.cap_region(),
            Refresh::Fonts => Some(self.view.station_region()),
        };
        if let Some(r) = region {
            let rect = RECT {
                left: (r.x * self.scale).floor() as i32,
                top: (r.y * self.scale).floor() as i32,
                right: ((r.x + r.w) * self.scale).ceil() as i32,
                bottom: ((r.y + r.h) * self.scale).ceil() as i32,
            };
            unsafe { InvalidateRect(hwnd, &rect, 0) };
        } else {
            unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
        }
    }

    fn update_client_size(&mut self, client_w: u32, client_h: u32) {
        if client_w == 0 || client_h == 0 {
            return;
        }
        // Fit the fixed client area at this DPI.
        self.scale = self
            .base_scale
            .min(client_w as f32 / 985.)
            .min(client_h as f32 / 650.);
        let lw = (client_w as f32 / self.scale).max(985.0);
        let lh = (client_h as f32 / self.scale).max(650.0);
        self.view.resize(lw, lh);
        self.dirty = true;
    }
}

fn publish_input_flags(hwnd: HWND, view: &WorkbenchView) {
    let binding = view.bench.waiting_for_binding();
    for (name, enabled) in [
        (w!("KeycapWorkbenchWindow"), true),
        (w!("KeycapWorkbenchBinding"), binding && !view.settings_open),
    ] {
        unsafe {
            if enabled {
                SetPropW(hwnd, name, ptr::dangling_mut::<u8>().cast());
            } else {
                RemovePropW(hwnd, name);
            }
        }
    }
}

fn consume_open_settings_flag(hwnd: HWND, host: &mut HostState) -> bool {
    let requested = unsafe {
        let prop = GetPropW(hwnd, w!("KeycapWorkbenchOpenSettings"));
        if !prop.is_null() {
            RemovePropW(hwnd, w!("KeycapWorkbenchOpenSettings"));
            true
        } else {
            false
        }
    };
    if requested {
        host.view.open_settings();
        true
    } else {
        false
    }
}

fn modifiers() -> (bool, bool) {
    unsafe {
        let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
        let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
        (shift, ctrl)
    }
}

fn coords(lp: LPARAM, scale: f32) -> (f32, f32) {
    let px = (lp & 0xFFFF) as i16 as f32;
    let py = ((lp >> 16) & 0xFFFF) as i16 as f32;
    (px / scale, py / scale)
}

fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT_ID);
        if handle.is_null() {
            CloseClipboard();
            return None;
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            CloseClipboard();
            return None;
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < 4096 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let text = String::from_utf16_lossy(slice);
        GlobalUnlock(handle);
        CloseClipboard();
        Some(text)
    }
}

fn win32_vk_to_key_id(vk: u32, lp: LPARAM) -> Option<String> {
    let extended = ((lp >> 24) & 1) != 0;
    let scan = ((lp >> 16) & 0xFF) as u32;
    let resolved_vk = match vk {
        x if x == VK_SHIFT as u32 => {
            if scan == 0x36 {
                0xA1
            } else {
                0xA0
            }
        }
        x if x == VK_CONTROL as u32 => {
            if extended {
                0xA3
            } else {
                0xA2
            }
        }
        x if x == VK_MENU as u32 => {
            if extended {
                0xA5
            } else {
                0xA4
            }
        }
        other => other,
    };
    let id = match resolved_vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0C => "Num5",
        0x0D if extended => "NumEnter",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "Caps",
        0x20 => "Space",
        0x21 if extended => "PgUp",
        0x21 => "Num9",
        0x22 if extended => "PgDn",
        0x22 => "Num3",
        0x23 if extended => "End",
        0x23 => "Num1",
        0x24 if extended => "Home",
        0x24 => "Num7",
        0x25 if extended => "ArrowLeft",
        0x25 => "Num4",
        0x26 if extended => "ArrowUp",
        0x26 => "Num8",
        0x27 if extended => "ArrowRight",
        0x27 => "Num6",
        0x28 if extended => "ArrowDown",
        0x28 => "Num2",
        0x2C => "Prt",
        0x2D if extended => "Ins",
        0x2D => "Num0",
        0x2E if extended => "Del",
        0x2E | 0x6E => "NumDot",
        0x30..=0x39 | 0x41..=0x5A => return Some((resolved_vk as u8 as char).to_string()),
        x if x == VK_LWIN as u32 => "LeftWin",
        x if x == VK_RWIN as u32 => "RightWin",
        0x5D => "Menu",
        0x60..=0x69 => return Some(format!("Num{}", resolved_vk - 0x60)),
        0x6A => "NumStar",
        0x6B => "NumPlus",
        0x6D => "NumMinus",
        0x6F => "NumSlash",
        0x70..=0x87 => return Some(format!("F{}", resolved_vk - 0x6F)),
        0x90 => "NumLock",
        0x91 => "Scr",
        0xA0 => "LeftShift",
        0xA1 => "RightShift",
        0xA2 => "LeftCtrl",
        0xA3 => "RightCtrl",
        0xA4 => "LeftAlt",
        0xA5 => "RightAlt",
        0xA6 => "BrowserBack",
        0xA7 => "BrowserForward",
        0xA8 => "BrowserRefresh",
        0xA9 => "BrowserStop",
        0xAA => "BrowserSearch",
        0xAB => "BrowserFavorites",
        0xAC => "BrowserHome",
        0xAD => "VolumeMute",
        0xAE => "VolumeDown",
        0xAF => "VolumeUp",
        0xB0 => "MediaNext",
        0xB1 => "MediaPrevious",
        0xB2 => "MediaStop",
        0xB3 => "MediaPlayPause",
        0xBA => "Semicolon",
        0xBB => "Equal",
        0xBC => "Comma",
        0xBD => "Minus",
        0xBE => "Period",
        0xBF => "Slash",
        0xC0 => "Backquote",
        0xDB => "BracketLeft",
        0xDC | 0xE2 => "Backslash",
        0xDD => "BracketRight",
        0xDE => "Quote",
        _ => return None,
    };
    Some(id.into())
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PICK_FILE => {
            // The shell runs a nested message pump while the file picker is
            // open. Focus, cancel and paint callbacks need the host unborrowed.
            let font = wp != 0;
            let picker = if font {
                rfd::FileDialog::new()
                    .set_title("导入字体")
                    .add_filter("字体", &["ttf", "otf", "ttc"])
            } else {
                rfd::FileDialog::new()
                    .set_title("导入图案")
                    .add_filter("图片", &["png", "jpg", "jpeg", "webp", "bmp"])
            };
            let owner = PickerOwner(NonZeroIsize::new(hwnd as isize).unwrap());
            let picked = picker.set_parent(&owner).pick_file();
            if unsafe { IsWindow(hwnd) } == 0 {
                // The picker may have consumed WM_QUIT when its owner closed.
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            if let Some(path) = picked {
                HOST.with(|cell| {
                    if let Some(host) = cell.borrow_mut().as_mut() {
                        host.view.edit(false, |v| {
                            if font {
                                v.bench.remember_fonts();
                                v.bench.import_font(&path);
                            } else {
                                v.bench.import_pattern(&path);
                            }
                        });
                        host.view.finish_bench();
                        host.sync_window(hwnd);
                    }
                });
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_NCHITTEST => {
            let mut rc = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rc) };
            let x = (lp as i16 as i32 - rc.left) as f32;
            let y = ((lp >> 16) as i16 as i32 - rc.top) as f32;
            if HOST.with(|cell| {
                cell.try_borrow().is_ok_and(|slot| {
                    slot.as_ref()
                        .is_some_and(|h| h.view.can_drag_header(x / h.scale, y / h.scale))
                })
            }) {
                return HTCAPTION as LRESULT;
            }
        }
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONUP if wp == HTCAPTION as usize => return 0,
        WM_ACTIVATEAPP
            if wp == 0
                && unsafe {
                    GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
                        && IsWindowEnabled(hwnd) != 0
                        && IsWindowVisible(hwnd) != 0
                } =>
        {
            // Keep the live workbench, including unmounted caps. An owned file
            // picker disables its owner and must not dismiss the workbench.
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
            return 0;
        }
        WM_SYSCOMMAND if matches!((wp & 0xfff0) as u32, SC_SIZE | SC_MAXIMIZE) => return 0,
        WM_SIZE => {
            let cw = (lp & 0xFFFF) as u32;
            let ch = ((lp >> 16) & 0xFFFF) as u32;
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    host.update_client_size(cw, ch);
                    host.sync_window(hwnd);
                }
            });
            return 0;
        }
        WM_SYSCOMMAND
            if (wp & 0xfff0) as u32 == SC_MINIMIZE
                && unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 } & WS_EX_TOOLWINDOW
                    != 0 =>
        {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            return 0;
        }
        WM_DEVICES_CHANGED => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut()
                    && host.view.layout_menu_open
                {
                    host.sync_window(hwnd);
                }
            });
            return 0;
        }
        WM_SETFOCUS | WM_APP => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut()
                    && consume_open_settings_flag(hwnd, host)
                {
                    host.sync_window(hwnd);
                }
            });
            return 0;
        }
        WM_KILLFOCUS | WM_CANCELMODE => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    host.eat_chars = false;
                    if host.view.bench.spray_active()
                        || host.view.primary_down_at.is_some()
                        || host.view.eraser_active()
                        || host.view.selecting_lines()
                        || host.view.fonts_open()
                    {
                        host.view.on_pointer(
                            PointerAction::Cancel,
                            -1.0,
                            -1.0,
                            false,
                            false,
                        );
                        host.sync_window(hwnd);
                    }
                }
            });
            return 0;
        }
        WM_SETCURSOR => {
            if (lp & 0xFFFF) as u32 == HTCLIENT {
                let cursor = HOST.with(|cell| {
                    let state = cell.borrow();
                    let Some(host) = state.as_ref() else { return IDC_ARROW };
                    let view = &host.view;
                    if view.tool_cursor_active() {
                        ptr::null()
                    } else if view.selecting_lines() && view.bench.board_rect_public().contains(view.cursor.0, view.cursor.1) {
                        IDC_CROSS
                    } else {
                        IDC_ARROW
                    }
                });
                unsafe {
                    if cursor.is_null() {
                        SetCursor(ptr::null_mut());
                    } else {
                        SetCursor(LoadCursorW(ptr::null_mut(), cursor));
                    }
                }
                return 1;
            }
        }
        WM_MOUSEMOVE => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    if !host.tracking_leave {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe { TrackMouseEvent(&mut tme) };
                        host.tracking_leave = true;
                    }
                    let (x, y) = coords(lp, host.scale);
                    let (shift, ctrl) = modifiers();
                    let prev_hover = host.view.cursor;
                    let was_inside = host.view.cursor_inside;
                    let redraw = host.view.on_pointer(
                        PointerAction::Motion,
                        x,
                        y,
                        shift,
                        ctrl,
                    );
                    let tool_cursor = host.view.tool_cursor_active()
                        && (!was_inside || prev_hover != (x, y));
                    if redraw {
                        let update = if host.view.fonts_open() {
                            Refresh::Fonts
                        } else if host.view.panning() && host.view.camera_only() {
                            Refresh::Board
                        } else if host.view.only_caps_changed() {
                            Refresh::Caps
                        } else {
                            Refresh::Full
                        };
                        host.repaint(hwnd, update);
                    } else if tool_cursor {
                        let update = if host.view.tool_region().is_some() {
                            Refresh::Tool
                        } else {
                            Refresh::Full
                        };
                        host.repaint(hwnd, update);
                    }
                }
            });
            return 0;
        }
        WM_MOUSELEAVE_MSG => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    host.tracking_leave = false;
                    host.view.cursor_inside = false;
                    if host.view.selecting_lines() && host.view.primary_down_at.is_none()
                        && host.view.on_pointer(PointerAction::Motion, -1., -1., false, false)
                    {
                        host.repaint(hwnd, Refresh::Full);
                    } else if host.view.leave_font_list() {
                        host.repaint(hwnd, Refresh::Fonts);
                    } else if host.view.tool_cursor_active() {
                        host.repaint(hwnd, Refresh::Tool);
                    }
                }
            });
            return 0;
        }
        WM_LBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let (x, y) = coords(lp, host.scale);
                    let (shift, ctrl) = modifiers();
                    if host.view.on_pointer(
                        PointerAction::PrimaryDown,
                        x,
                        y,
                        shift,
                        ctrl,
                    ) {
                        // Capture starts before Windows sends another WM_SETCURSOR.
                        if host.view.tool_cursor_active() {
                            unsafe { SetCursor(ptr::null_mut()) };
                        }
                        host.sync_window(hwnd);
                    }
                }
            });
            return 0;
        }
        WM_LBUTTONUP => {
            unsafe { ReleaseCapture() };
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let (x, y) = coords(lp, host.scale);
                    let (shift, ctrl) = modifiers();
                    host.view.on_pointer(
                        PointerAction::PrimaryUp,
                        x,
                        y,
                        shift,
                        ctrl,
                    );
                    host.sync_window(hwnd);
                }
            });
            return 0;
        }
        WM_RBUTTONDOWN => {
            unsafe { SetCapture(hwnd) };
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let (x, y) = coords(lp, host.scale);
                    let (shift, ctrl) = modifiers();
                    if host.view.on_pointer(
                        PointerAction::SecondaryDown,
                        x,
                        y,
                        shift,
                        ctrl,
                    ) {
                        if host.view.only_caps_changed() {
                            host.repaint(hwnd, Refresh::Caps);
                        } else {
                            host.sync_window(hwnd);
                        }
                    }
                }
            });
            return 0;
        }
        WM_RBUTTONUP => {
            unsafe { ReleaseCapture() };
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let (x, y) = coords(lp, host.scale);
                    let (shift, ctrl) = modifiers();
                    if host.view.on_pointer(
                        PointerAction::SecondaryUp,
                        x,
                        y,
                        shift,
                        ctrl,
                    ) {
                        if host.view.only_caps_changed() {
                            host.repaint(hwnd, Refresh::Caps);
                        } else {
                            host.sync_window(hwnd);
                        }
                    }
                }
            });
            return 0;
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as f32 / 120.0 * 28.0;
            let mut pt = POINT {
                x: (lp & 0xFFFF) as i16 as i32,
                y: ((lp >> 16) & 0xFFFF) as i16 as i32,
            };
            unsafe { windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt) };
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let x = pt.x as f32 / host.scale;
                    let y = pt.y as f32 / host.scale;
                    if host.view.on_scroll(delta, x, y) {
                        host.repaint(
                            hwnd,
                            if host.view.camera_only()
                                && host.view.bench.board_rect_public().contains(x, y)
                            {
                                // Repeated wheel messages change the destination.
                                // The running frame clock applies the next position.
                                if host.timer_running {
                                    return;
                                }
                                Refresh::Board
                            } else if host.view.fonts_open() {
                                Refresh::Fonts
                            } else if host.view.can_zoom_tray_in_place(x, y) {
                                Refresh::Caps
                            } else {
                                Refresh::Full
                            },
                        );
                    }
                }
            });
            return 0;
        }
        WM_BIND_KEY | WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wp as u32;
            let repeat = (lp & (1 << 30)) != 0;
            let handled = HOST.with(|cell| {
                let mut borrow = cell.borrow_mut();
                let Some(host) = borrow.as_mut() else {
                    return false;
                };
                if !host.view.settings_open && host.view.bench.waiting_for_binding() {
                    host.eat_chars = true;
                    if !repeat {
                        if vk == VK_ESCAPE as u32 {
                            host.view.bench.cancel_waiting_key();
                            host.view.finish_bench();
                            host.sync_window(hwnd);
                        } else if let Some(id) = win32_vk_to_key_id(vk, lp)
                            && host.view.edit(false, |v| v.bench.bind_waiting_key(&id))
                        {
                            host.view.finish_bench();
                            host.sync_window(hwnd);
                        }
                    }
                    return true;
                }
                if msg == WM_BIND_KEY {
                    // The user may have cancelled before the posted key reached us.
                    return true;
                }
                host.eat_chars = false;
                if vk == VK_ESCAPE as u32 {
                    host.eat_chars = true;
                    if host.view.on_key("\u{1b}") {
                        host.sync_window(hwnd);
                    }
                    return true;
                }
                let (_, ctrl) = modifiers();
                if ctrl && vk == b'V' as u32 && host.view.active_field.is_some() {
                    host.eat_chars = true;
                    if let Some(clip) = read_clipboard_text(hwnd)
                        && host.view.on_paste(&clip)
                    {
                        host.sync_window(hwnd);
                    }
                    return true;
                }
                if host.view.active_field.is_none() {
                    let arrow = match vk {
                        0x26 => Some("\u{f700}"),
                        0x28 => Some("\u{f701}"),
                        0x25 => Some("\u{f702}"),
                        0x27 => Some("\u{f703}"),
                        0x2E => Some("\u{7f}"),
                        0x70..=0x7B => None,
                        _ => None,
                    };
                    if let Some(code) = arrow {
                        if host.view.on_key(code) {
                            host.sync_window(hwnd);
                        }
                        return true;
                    }
                }
                false
            });
            if handled {
                return 0;
            }
        }
        WM_CHAR => {
            let unit = wp as u16;
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    if host.eat_chars || host.view.bench.waiting_for_binding() {
                        return;
                    }
                    let ch = if (0xD800..=0xDBFF).contains(&unit) {
                        host.high_surrogate = Some(unit);
                        return;
                    } else if (0xDC00..=0xDFFF).contains(&unit) {
                        if let Some(hi) = host.high_surrogate.take() {
                            char::decode_utf16([hi, unit]).next().and_then(Result::ok)
                        } else {
                            None
                        }
                    } else {
                        host.high_surrogate = None;
                        char::from_u32(u32::from(unit))
                    };
                    let Some(ch) = ch else { return };
                    let changed = if host.view.active_field.is_some() {
                        host.view.on_char(ch)
                    } else {
                        let mut buf = [0u8; 4];
                        host.view.on_key(ch.encode_utf8(&mut buf))
                    };
                    if changed {
                        host.sync_window(hwnd);
                    }
                }
            });
            return 0;
        }
        WM_SHOWWINDOW | WM_EXITSIZEMOVE | WM_DISPLAYCHANGE => {
            let mut rect = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rect) };
            let hz =
                frame_clock::refresh_hz((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
            HOST.with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut()
                    && let Some(host) = slot.as_mut()
                {
                    host.period = Duration::from_secs_f64(1. / f64::from(hz));
                    if msg == WM_SHOWWINDOW {
                        host.timer_running = wp != 0 && host.view.animating();
                        host.last_tick = Instant::now();
                        host.next_tick = host.last_tick + host.period;
                        // The tray can change the floating mode while this drawer is hidden.
                        if wp != 0 && host.view.settings_open {
                            host.view.settings.refresh();
                            host.repaint(hwnd, Refresh::Full);
                        }
                        host.report(wp != 0);
                    }
                }
            });
        }
        WM_ANIMATE => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    let now = Instant::now();
                    let dt = now
                        .duration_since(host.last_tick)
                        .as_secs_f32()
                        .clamp(0.001, 0.1);
                    host.last_tick = now;
                    host.next_tick = frame_clock::advance(host.next_tick, now, host.period);
                    let settings = consume_open_settings_flag(hwnd, host);
                    let update = if host.view.camera_only() {
                        Refresh::Board
                    } else if host.view.bench.spray_active() && host.view.tool_region().is_some() {
                        Refresh::Tool
                    } else {
                        Refresh::Full
                    };
                    if host.view.tick(dt) || host.view.animating() || settings {
                        let update = if settings {
                            Refresh::Full
                        } else if host.view.only_caps_changed() {
                            Refresh::Caps
                        } else {
                            update
                        };
                        host.repaint(hwnd, update);
                    } else if host.timer_running {
                        host.timer_running = false;
                    }
                }
            });
            return 0;
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                let mut rc = RECT::default();
                unsafe { GetClientRect(hwnd, &mut rc) };
                let cw = (rc.right - rc.left).max(1) as u32;
                let ch = (rc.bottom - rc.top).max(1) as u32;
                HOST.with(|cell| {
                    if let Some(host) = cell.borrow_mut().as_mut() {
                        if host.frame.width != cw || host.frame.height != ch {
                            host.frame.width = cw;
                            host.frame.height = ch;
                            host.frame.data.resize((cw * ch) as usize, 0);
                            host.dirty = true;
                            host.refresh = Refresh::Full;
                        }
                        if host.dirty {
                            let rendered = match host.refresh {
                                Refresh::Full => false,
                                Refresh::Board => host.view.render_plate(
                                    &mut host.runtime,
                                    &mut host.frame,
                                    host.scale,
                                    false,
                                ),
                                Refresh::Tool => host.view.render_tool(
                                    &mut host.runtime,
                                    &mut host.frame,
                                    host.scale,
                                ),
                                Refresh::Fonts => host.view.render_font_preview(
                                    &mut host.runtime,
                                    &mut host.frame,
                                    host.scale,
                                ),
                                Refresh::Caps => host.view.render_caps(
                                    &mut host.runtime,
                                    &mut host.frame,
                                    host.scale,
                                ),
                            };
                            if !rendered {
                                host.view
                                    .render(&mut host.runtime, &mut host.frame, host.scale);
                            }
                            host.dirty = false;
                        }
                        let bmi = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: cw as i32,
                                biHeight: -(ch as i32),
                                biPlanes: 1,
                                biBitCount: 32,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        unsafe {
                            SetDIBitsToDevice(
                                hdc,
                                0,
                                0,
                                cw,
                                ch,
                                0,
                                0,
                                0,
                                ch,
                                host.frame.data.as_ptr().cast(),
                                &bmi,
                                DIB_RGB_COLORS,
                            );
                        }
                    }
                });
            }
            unsafe { EndPaint(hwnd, &ps) };
            return 0;
        }
        WM_CLOSE => {
            let allow_close = HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    if host.view.bench.close() {
                        true
                    } else {
                        host.view.finish_bench();
                        host.sync_window(hwnd);
                        false
                    }
                } else {
                    true
                }
            });
            if allow_close {
                unsafe { DestroyWindow(hwnd) };
            }
            return 0;
        }
        WM_DESTROY => {
            HOST.with(|cell| {
                if let Some(host) = cell.borrow_mut().as_mut() {
                    host.report(false);
                }
            });
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn preferred_window_rect() -> (i32, i32, i32, i32, f32) {
    let mut point = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        GetCursorPos(&mut point);
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info)
    };
    if ok == 0 {
        return (100, 100, 1440, 720, 1.0);
    }
    let work = info.rcWork;
    let width = (work.right - work.left - 28).clamp(1, 2600);
    let height = (work.bottom - work.top - 64)
        .min((width as f32 * 1080.0 / 2600.0).round().max(650.0) as i32)
        .max(1);
    let scale = std::env::var("KEYCAP_WORKBENCH_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or_else(|| {
            (width as f32 / 1440.0)
                .min(height as f32 / 680.0)
                .clamp(0.55, 2.5)
        });
    (
        work.left + (work.right - work.left - width) / 2,
        work.top + (work.bottom - work.top - height) / 2,
        width,
        height,
        scale,
    )
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    run_window(std::env::args().any(|arg| arg == "--settings"), None)
}

/// `listener` is the tray process window that receives `WM_REPORT`.
pub fn run_embedded(settings: bool, listener: usize) -> Result<(), Box<dyn std::error::Error>> {
    run_window(settings, Some(listener as HWND))
}

// Standalone workbenches do not have the tray hook. Resolve IME-processed
// messages before TranslateMessage consumes the original virtual key.
fn dispatch_workbench_message(hwnd: HWND, msg: &mut MSG) {
    unsafe {
        if msg.hwnd == hwnd
            && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            && !GetPropW(hwnd, w!("KeycapWorkbenchBinding")).is_null()
        {
            if msg.wParam == VK_PROCESSKEY as usize {
                let vk = ImmGetVirtualKey(hwnd);
                let scan = ((msg.lParam >> 16) & 0xff) as u32;
                let prefix = if msg.lParam & (1 << 24) != 0 {
                    0xe000
                } else {
                    0
                };
                msg.wParam = if vk == 0 || vk == VK_PROCESSKEY as u32 {
                    MapVirtualKeyW(prefix | scan, MAPVK_VSC_TO_VK_EX) as usize
                } else {
                    vk as usize
                };
            }
        } else {
            TranslateMessage(msg);
        }
        DispatchMessageW(msg);
    }
}

fn init_host(view: WorkbenchView, runtime: GdiRuntime, base_scale: f32, listener: HWND) {
    HOST.with(|cell| {
        *cell.borrow_mut() = Some(HostState {
            listener,
            reported: Report::default(),
            view,
            runtime,
            frame: Bitmap::empty(),
            dirty: true,
            refresh: Refresh::Full,
            scale: base_scale,
            base_scale,
            timer_running: false,
            last_tick: Instant::now(),
            next_tick: Instant::now(),
            period: Duration::from_secs_f64(1. / 60.),
            tracking_leave: false,
            high_surrogate: None,
            eat_chars: false,
        });
    });
}

fn run_window(settings: bool, listener: Option<HWND>) -> Result<(), Box<dyn std::error::Error>> {
    let (x, y, win_w, win_h, base_scale) = preferred_window_rect();
    let runtime = GdiRuntime::new()?;
    let bench = Bench::open()?;
    let mut view = WorkbenchView::new(bench);
    if settings {
        view.open_settings();
    }
    init_host(view, runtime, base_scale, listener.unwrap_or(ptr::null_mut()));

    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class_name = w!("KeycapWorkbenchNativeClass");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let style = WS_POPUP;
        let hwnd = CreateWindowExW(
            if listener.is_some() { WS_EX_TOOLWINDOW } else { 0 },
            class_name,
            w!("键帽工作台"),
            style,
            x,
            y,
            win_w,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null(),
        );
        if hwnd.is_null() {
            return Err(Box::new(io::Error::last_os_error()));
        }

        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc);
        let diameter = HOST.with(|cell| {
            let mut slot = cell.borrow_mut();
            let host = slot.as_mut().unwrap();
            host.update_client_size(
                (rc.right - rc.left).max(1) as u32,
                (rc.bottom - rc.top).max(1) as u32,
            );
            publish_input_flags(hwnd, &host.view);
            (36. * host.scale).round() as i32
        });
        // The popup has a fixed client size. Clip the actual HWND (and its hit
        // area), outside the HOST borrow because SetWindowRgn sends messages.
        let region = CreateRoundRectRgn(0, 0, win_w + 1, win_h + 1, diameter, diameter);
        if region.is_null() || SetWindowRgn(hwnd, region, 0) == 0 {
            let error = io::Error::last_os_error();
            if !region.is_null() {
                DeleteObject(region);
            }
            DestroyWindow(hwnd);
            return Err(Box::new(error));
        }

        ShowWindow(hwnd, SW_SHOW);
        if listener.is_some() {
            // STARTF_USESHOWWINDOW can override the process's first ShowWindow.
            // A hidden tray launch must not swallow a later explicit open.
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }

        let clock = FrameClock::new()?;
        let mut msg = MSG::default();
        loop {
            let deadline = HOST.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .filter(|h| h.timer_running && IsWindowVisible(hwnd) != 0)
                    .map(|h| h.next_tick)
            });
            if let Some(due) = deadline {
                if PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        break;
                    }
                    dispatch_workbench_message(hwnd, &mut msg);
                } else if Instant::now() < due {
                    clock.event(None, Some(due))?;
                    continue;
                }
                if Instant::now() >= due && IsWindowVisible(hwnd) != 0 {
                    SendMessageW(hwnd, WM_ANIMATE, 0, 0);
                    UpdateWindow(hwnd);
                }
            } else {
                if IsWindowVisible(hwnd) != 0
                    && PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE) == 0
                    && HOST.with(|cell| cell.borrow_mut().as_mut().is_some_and(|host| {
                        !host.timer_running && !host.dirty && host.view.warm_page(&mut host.runtime)
                    }))
                {
                    continue;
                }
                if GetMessageW(&mut msg, ptr::null_mut(), 0, 0) <= 0 {
                    break;
                }
                dispatch_workbench_message(hwnd, &mut msg);
            }
        }
    }

    HOST.with(|cell| {
        *cell.borrow_mut() = None;
    });
    keycap_appearance::gpu::release_studio();
    Ok(())
}

#[test]
fn binding_takes_physical_keys_before_pinyin_and_returns_to_text() {
    let dir = std::env::temp_dir().join(crate::storage::new_id("keycap-ime"));
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    init_host(view, GdiRuntime::new().unwrap(), 1., ptr::null_mut());
    let hwnd = unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: w!("KeycapBindingTestWindow"),
            hInstance: GetModuleHandleW(ptr::null()),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            0,
            class.lpszClassName,
            w!(""),
            WS_POPUP,
            0,
            0,
            1440,
            680,
            ptr::null_mut(),
            ptr::null_mut(),
            class.hInstance,
            ptr::null(),
        )
    };
    assert!(!hwnd.is_null());
    let waiting = || unsafe { !GetPropW(hwnd, w!("KeycapWorkbenchBinding")).is_null() };
    let add = || {
        HOST.with(|cell| {
            let mut host = cell.borrow_mut();
            let h = host.as_mut().unwrap();
            let mut pixels = Bitmap {
                width: 1440,
                height: 680,
                data: vec![0; 1440 * 680],
            };
            h.view.render(&mut h.runtime, &mut pixels, 1.);
            for action in [PointerAction::PrimaryDown, PointerAction::PrimaryUp] {
                h.view
                    .on_pointer(action, 1290., 91., false, false);
            }
            h.sync_window(hwnd);
        });
        assert!(waiting());
    };
    let send = |message, w_param, l_param| {
        dispatch_workbench_message(
            hwnd,
            &mut MSG {
                hwnd,
                message,
                wParam: w_param,
                lParam: l_param,
                ..Default::default()
            },
        );
    };
    add();
    send(WM_CHAR, '中' as usize, 1);
    assert!(waiting());
    send(WM_BIND_KEY, b'Q' as usize, 0x0010_0001);
    assert!(!waiting());
    add();
    send(WM_KEYDOWN, VK_PROCESSKEY as usize, 0x001e_0001);
    assert!(!waiting());
    add();
    send(WM_BIND_KEY, VK_ESCAPE as usize, 0x0001_0001);
    assert!(!waiting());
    HOST.with(|cell| {
        let mut host = cell.borrow_mut();
        let view = &mut host.as_mut().unwrap().view;
        let library = &view.bench.files.library;
        let keys = library["extra_keys"]["full_104"].as_array().unwrap();
        let bindings = &library["bindings"]["full_104"];
        assert_eq!(bindings[keys[0].as_str().unwrap()], "Q");
        assert_eq!(bindings[keys[1].as_str().unwrap()], "A");
        assert_eq!(bindings.as_object().unwrap().len(), 2);
        view.active_field = Some(crate::view::FieldId::PresetName);
    });
    send(WM_KEYDOWN, VK_PROCESSKEY as usize, 0x002c_0001);
    send(WM_CHAR, '中' as usize, 1);
    HOST.with(|cell| assert_eq!(cell.borrow_mut().take().unwrap().view.preset_name, "中"));
    unsafe { DestroyWindow(hwnd) };
}
