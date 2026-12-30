use crate::{
    input::Key,
    window::{DRAG_MOVE, DRAG_STOP, DRAGGING, GAMEPADS, KEY, LOOK, MOUSE, SEAT_X, TRAY_MENU},
};
use keycap_profile::{Device, DeviceKind};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
mod controller;
pub(crate) mod raw;
use std::{
    cell::Cell,
    io, ptr,
    sync::{atomic::Ordering, mpsc},
    thread::{self, JoinHandle},
};
use windows::{
    Foundation::EventHandler,
    Gaming::Input::{Gamepad, GamepadReading, RawGameController},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};

const KEY_DOWN: isize = 1 << 17;
const KEY_EXTENDED: isize = 1 << 16;
const KEY_IN_BINDING: isize = 1 << 18;
pub const MOUSE_DOWN: usize = 1 << 8;

thread_local! {
    static LAST_SIDE: Cell<i32> = const { Cell::new(0) };
    static TARGET: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
    static BINDING_PRESS: Cell<Option<(HWND, Key)>> = const { Cell::new(None) };
}

// Only take a press for our own foreground workbench. Its waiting flag
// clears on key-down, so keep the repeat and release with the same press.
fn route_binding_key(hwnd: HWND, waiting: bool, event: &KBDLLHOOKSTRUCT, down: bool) -> bool {
    let extended = event.flags & LLKHF_EXTENDED != 0;
    let key = Key::new(event.vkCode, event.scanCode, extended);
    if let Some((owner, held)) = BINDING_PRESS.get()
        && held == key
    {
        if !down || hwnd != owner {
            BINDING_PRESS.set(None);
        }
        return hwnd == owner;
    }
    if !waiting || !down {
        return false;
    }
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() {
            return false;
        }
        let lp = 1 | ((event.scanCode as isize & 0xff) << 16) | ((extended as isize) << 24);
        if PostMessageW(
            hwnd,
            keycap_workbench::WM_BIND_KEY,
            event.vkCode as usize,
            lp,
        ) == 0
        {
            return false;
        }
    }
    BINDING_PRESS.set(Some((hwnd, key)));
    true
}

unsafe extern "system" fn keyboard(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        unsafe {
            let event = &*(data as *const KBDLLHOOKSTRUCT);
            let down = match message as u32 {
                WM_KEYDOWN | WM_SYSKEYDOWN => Some(KEY_DOWN),
                WM_KEYUP | WM_SYSKEYUP => Some(0),
                _ => None,
            };
            if let Some(down) = down {
                let extended = if event.flags & LLKHF_EXTENDED != 0 {
                    KEY_EXTENDED
                } else {
                    0
                };
                let foreground = GetForegroundWindow();
                let menu = TRAY_MENU.load(Ordering::Relaxed);
                let waiting = !menu
                    && !foreground.is_null()
                    && !GetPropW(foreground, windows_sys::w!("KeycapWorkbenchBinding")).is_null();
                if route_binding_key(foreground, waiting, event, down != 0) {
                    return 1;
                }
                let binding = if menu || waiting { KEY_IN_BINDING } else { 0 };
                let bits = (event.scanCode & 0xffff) as isize | extended | down | binding;
                TARGET.with(|target| PostMessageW(target.get(), KEY, event.vkCode as usize, bits));
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, message, data) }
}

pub fn keyboard_event(vk: usize, bits: isize) -> (Key, bool, bool) {
    (
        Key::new(vk as u32, (bits & 0xffff) as u32, bits & KEY_EXTENDED != 0),
        bits & KEY_DOWN != 0,
        bits & KEY_IN_BINDING != 0,
    )
}

unsafe extern "system" fn mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        unsafe {
            let event = &*(data as *const MSLLHOOKSTRUCT);
            if DRAGGING.load(Ordering::Relaxed) {
                match message as u32 {
                    WM_MOUSEMOVE => TARGET.with(|target| {
                        PostMessageW(
                            target.get(),
                            DRAG_MOVE,
                            event.pt.x as usize,
                            event.pt.y as isize,
                        )
                    }),
                    WM_LBUTTONUP => {
                        TARGET.with(|target| PostMessageW(target.get(), DRAG_STOP, 0, 0))
                    }
                    _ => 0,
                };
            } else if message as u32 == WM_MOUSEMOVE {
                let center = SEAT_X.load(Ordering::Relaxed);
                if center != i32::MIN {
                    let x = event.pt.x - center;
                    if x.abs() > 48 && LAST_SIDE.with(|side| side.replace(x.signum())) != x.signum()
                    {
                        TARGET.with(|target| PostMessageW(target.get(), LOOK, (x > 0) as usize, 0));
                    }
                }
            }
            let high = (event.mouseData >> 16) as i16;
            let button = match message as u32 {
                WM_LBUTTONDOWN => Some(MOUSE_DOWN),
                WM_LBUTTONUP => Some(0),
                WM_RBUTTONDOWN => Some(1 | MOUSE_DOWN),
                WM_RBUTTONUP => Some(1),
                WM_MBUTTONDOWN => Some(2 | MOUSE_DOWN),
                WM_MBUTTONUP => Some(2),
                WM_MOUSEWHEEL if high > 0 => Some(3),
                WM_MOUSEWHEEL if high < 0 => Some(4),
                WM_XBUTTONDOWN | WM_XBUTTONUP if high == 1 || high == 2 => {
                    let down = if message as u32 == WM_XBUTTONDOWN {
                        MOUSE_DOWN
                    } else {
                        0
                    };
                    Some((4 + high as usize) | down)
                }
                _ => None,
            };
            // Menu clicks select a command. Never mount the exit click as
            // the user's last cap. Still pass releases for buttons held earlier.
            if let Some(button) = button
                && (!TRAY_MENU.load(Ordering::Relaxed)
                    || button & MOUSE_DOWN == 0 && !matches!(button, 3 | 4))
            {
                let xy =
                    ((u64::from(event.pt.y as u32) << 32) | u64::from(event.pt.x as u32)) as isize;
                TARGET.with(|target| PostMessageW(target.get(), MOUSE, button, xy));
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, message, data) }
}

pub struct Hooks {
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl Hooks {
    pub fn install(hwnd: HWND, instance: HINSTANCE) -> io::Result<Self> {
        let (ready, installed) = mpsc::sync_channel(0);
        let (hwnd, instance) = (hwnd as usize, instance as usize);
        let worker = thread::Builder::new()
            .name("input-hooks".into())
            .spawn(move || unsafe {
                TARGET.with(|target| target.set(hwnd as HWND));
                let mut message = MSG::default();
                PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let keyboard =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), instance as HINSTANCE, 0);
                if keyboard.is_null() {
                    let _ = ready.send(Err(io::Error::last_os_error()));
                    return;
                }
                let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), instance as HINSTANCE, 0);
                if mouse.is_null() {
                    let _ = ready.send(Err(io::Error::last_os_error()));
                } else {
                    if ready.send(Ok(GetCurrentThreadId())).is_ok() {
                        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
                            DispatchMessageW(&message);
                        }
                    }
                    UnhookWindowsHookEx(mouse);
                }
                UnhookWindowsHookEx(keyboard);
            })?;
        let thread_id = installed.recv().map_err(io::Error::other)??;
        Ok(Self {
            thread_id,
            worker: Some(worker),
        })
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct Apartment;

impl Apartment {
    pub fn start() -> io::Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

#[derive(Default)]
struct SteamState {
    last: Option<Instant>,
    bits: u32,
}

pub struct Pads {
    hwnd: HWND,
    notifications: Vec<(i64, fn(i64) -> windows::core::Result<()>)>,
    controllers: Vec<(Device, controller::Controller)>,
    raw: Vec<(usize, Device)>,
    steam: HashMap<usize, SteamState>,
    routes: Vec<Device>,
    buttons: HashMap<u64, u32>,
    split: [bool; 2],
    pub detached: Vec<u64>,
}

impl Pads {
    pub fn new(hwnd: HWND, routes: &[Device]) -> io::Result<Self> {
        let target = hwnd as usize;
        let mut pads = Self {
            hwnd,
            notifications: Vec::new(),
            controllers: Vec::new(),
            raw: Vec::new(),
            steam: HashMap::new(),
            routes: Vec::new(),
            buttons: HashMap::new(),
            split: [false; 2],
            detached: Vec::new(),
        };
        macro_rules! subscribe {
            ($kind:ident, $add:ident, $remove:ident) => {
                if let Ok(token) = $kind::$add(&EventHandler::<$kind>::new(move |_, _| {
                    unsafe { PostMessageW(target as HWND, GAMEPADS, 0, 0) };
                    Ok(())
                })) {
                    pads.notifications.push((token, $kind::$remove));
                }
            };
        }
        subscribe!(Gamepad, GamepadAdded, RemoveGamepadAdded);
        subscribe!(Gamepad, GamepadRemoved, RemoveGamepadRemoved);
        subscribe!(
            RawGameController,
            RawGameControllerAdded,
            RemoveRawGameControllerAdded
        );
        subscribe!(
            RawGameController,
            RawGameControllerRemoved,
            RemoveRawGameControllerRemoved
        );
        pads.select(routes)?;
        pads.refresh()?;
        Ok(pads)
    }

    pub fn refresh(&mut self) -> io::Result<()> {
        let devices = raw::enumerate()?;
        for (handle, d) in &self.raw {
            if !devices.iter().any(|(h, new)| h == handle && new.id == d.id) {
                self.steam.remove(handle);
                if !devices.iter().any(|(_, new)| new.id == d.id) {
                    self.detached.push(d.source);
                }
            }
        }
        self.raw = devices;
        let controllers = controller::controllers();
        for (old, _) in &self.controllers {
            if !controllers.iter().any(|(d, _)| d.id == old.id) {
                self.detached.push(old.source);
                self.buttons.remove(&old.source);
            }
        }
        self.controllers = controllers;
        self.publish();
        Ok(())
    }

    fn available(&self) -> Vec<Device> {
        let mut devices = self
            .controllers
            .iter()
            .map(|(d, _)| d.clone())
            .chain(
                self.raw
                    .iter()
                    .filter(|(h, d)| d.kind != DeviceKind::Gamepad || self.steam.contains_key(h))
                    .map(|(_, d)| d.clone()),
            )
            .collect::<Vec<_>>();
        devices.sort_by(|a, b| (a.kind, &a.name, &a.id).cmp(&(b.kind, &b.name, &b.id)));
        devices.dedup_by(|a, b| a.kind == b.kind && a.id == b.id);
        for i in (0..devices.len()).rev() {
            let count = devices[..=i]
                .iter()
                .filter(|d| d.kind == devices[i].kind && d.name == devices[i].name)
                .count();
            if count > 1 {
                devices[i].name = format!("#{count} · {}", devices[i].name);
            }
        }
        devices
    }

    fn publish(&self) {
        if keycap_workbench::update_devices(self.available()) {
            let hwnd = crate::window::workbench();
            if !hwnd.is_null() {
                unsafe { PostMessageW(hwnd, keycap_workbench::WM_DEVICES_CHANGED, 0, 0) };
            }
        }
    }

    pub fn select(&mut self, routes: &[Device]) -> io::Result<()> {
        let split = [DeviceKind::Keyboard, DeviceKind::Mouse]
            .map(|kind| routes.iter().any(|d| d.kind == kind && d.source != 0));
        if self.routes.is_empty() || split != self.split {
            raw::register(self.hwnd, split[0], split[1])?;
        }
        self.split = split;
        self.routes = routes.to_vec();
        self.buttons
            .retain(|s, _| routes.iter().any(|d| *s == d.source));
        Ok(())
    }

    pub fn source(&self, mouse: bool, origin: Option<usize>) -> Option<u64> {
        if origin.is_some() != self.split[usize::from(mouse)] {
            return None;
        }
        let kind = if mouse {
            DeviceKind::Mouse
        } else {
            DeviceKind::Keyboard
        };
        if let Some(handle) = origin
            && let Some((_, d)) = self
                .raw
                .iter()
                .find(|(h, d)| *h == handle && d.kind == kind)
            && self
                .routes
                .iter()
                .any(|r| r.source == d.source && r.kind == kind)
        {
            return Some(d.source);
        }
        self.routes
            .iter()
            .any(|r| r.kind == kind && r.source == 0)
            .then_some(0)
    }

    pub fn connected(&self) -> bool {
        self.controllers
            .iter()
            .any(|(d, _)| self.routes.iter().any(|r| r.source == d.source))
    }

    pub fn read(&mut self) -> Vec<(Key, bool)> {
        let mut events = Vec::new();
        for (d, controller) in &mut self.controllers {
            if self.routes.iter().any(|r| r.source == d.source) {
                let bits = controller.read();
                let prior = self.buttons.insert(d.source, bits).unwrap_or_default();
                events.extend(changes(d.source, prior, bits));
            }
        }
        events
    }

    pub fn report(&mut self, handle: usize, bits: u32, now: Instant) -> Option<(u64, u32)> {
        let (_, device) = self
            .raw
            .iter()
            .find(|(h, d)| *h == handle && d.kind == DeviceKind::Gamepad)?;
        let state = self.steam.entry(handle).or_default();
        let first = state.last.replace(now).is_none();
        let prior = std::mem::replace(&mut state.bits, bits);
        if first {
            self.publish();
        }
        (bits != prior && self.routes.iter().any(|r| r.source == device.source))
            .then_some((device.source, prior))
    }

    pub fn expire(&mut self, now: Instant) -> Option<Instant> {
        let mut next = None;
        let previous = self.steam.len();
        self.steam.retain(|h, state| {
            let due = state.last.unwrap() + Duration::from_secs(2);
            if due <= now {
                if let Some((_, d)) = self.raw.iter().find(|(id, _)| id == h) {
                    self.detached.push(d.source);
                }
                return false;
            }
            next = Some(next.map_or(due, |n: Instant| n.min(due)));
            true
        });
        if previous != self.steam.len() {
            self.publish();
        }
        next
    }
}

pub fn changes(source: u64, before: u32, bits: u32) -> impl Iterator<Item = (Key, bool)> {
    (0..30)
        .filter(move |i| (before ^ bits) & (1 << i) != 0)
        .map(move |i| (Key::pad(i).from_source(source), bits & (1 << i) != 0))
}

impl Drop for Pads {
    fn drop(&mut self) {
        for (token, remove) in &self.notifications {
            let _ = remove(*token);
        }
    }
}

fn gamepad_bits(reading: GamepadReading) -> u32 {
    let stick = |x: f64, y: f64, offset: u32| {
        if x * x + y * y < 0.42 * 0.42 {
            return 0;
        }
        let sector = ((-y).atan2(x).to_degrees() / 45.0).round() as i32;
        1 << (offset + sector.rem_euclid(8) as u32)
    };
    ((reading.Buttons.0 >> 2) & 0xfff)
        | (u32::from(reading.LeftTrigger >= 0.45) << 12)
        | (u32::from(reading.RightTrigger >= 0.45) << 13)
        | stick(reading.LeftThumbstickX, reading.LeftThumbstickY, 14)
        | stick(reading.RightThumbstickX, reading.RightThumbstickY, 22)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_posts_one_physical_key_without_typing_or_repeating() {
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let key = KBDLLHOOKSTRUCT {
            vkCode: b'Q' as u32,
            scanCode: 0x10,
            ..Default::default()
        };
        assert!(!route_binding_key(hwnd, false, &key, true));
        assert!(route_binding_key(hwnd, true, &key, true));
        assert!(route_binding_key(hwnd, false, &key, true));
        assert!(route_binding_key(hwnd, false, &key, false));
        assert!(!route_binding_key(hwnd, false, &key, true));
        let mut msg = MSG::default();
        unsafe {
            assert_ne!(PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE), 0);
            assert_eq!(msg.message, keycap_workbench::WM_BIND_KEY);
            assert_eq!(msg.wParam, b'Q' as usize);
            assert_eq!(msg.lParam, 0x0010_0001);
            assert_eq!(PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE), 0);
            DestroyWindow(hwnd);
        }
    }

    #[test]
    fn triton_reports_and_independent_presses() {
        let mut packet = [0u8; 54];
        packet[0] = 0x42;
        packet[2] = 1;
        assert_eq!(raw::triton(&packet), Some(1));
        let (a, down) = changes(1, 0, 1).next().unwrap();
        let (b, _) = changes(2, 0, 1).next().unwrap();
        assert!(down && a != b && a.id() == "PadFaceSouth");
        assert_eq!(changes(1, 1, 0).next(), Some((a, false)));
        assert_eq!(changes(1, 1, 1).count(), 0);
        packet[2..6].copy_from_slice(&((1u32 << 19) | (1 << 13)).to_le_bytes());
        packet[6..8].copy_from_slice(&23000i16.to_le_bytes());
        assert_eq!(raw::triton(&packet), Some((1 << 8) | (1 << 4) | (1 << 12)));
        packet[0] = 0x43;
        assert!(raw::triton(&packet).is_none());
        assert!(raw::triton(&packet[..5]).is_none());
    }

    #[test]
    fn physical_sources_are_exclusive_and_reordering_keeps_held_keys() {
        use crate::{App, Profile, Window};
        use keycap_profile::{DeviceKind::*, device_rows};
        let mut profile =
            Profile::load_in(&std::env::temp_dir().join("separate-input-test")).unwrap();
        let mut rows = device_rows(&profile.data);
        let mut raw = Vec::new();
        for (i, kind) in [Keyboard, Mouse, Gamepad, Gamepad].into_iter().enumerate() {
            let device = Device::new(kind, format!("physical-{i}"), "device".into());
            raw.push((i + 10, device.clone()));
            rows.push(device);
        }
        profile.data["input_devices"] =
            serde_json::Value::Array(rows.iter().map(Device::saved).collect());
        profile.data["gamepad_input_enabled"] = serde_json::json!(true);
        let mut app = App::new(Window::test_instance(), profile, None, true).unwrap();
        let mut pads = Pads {
            hwnd: app.canvas.0,
            notifications: vec![],
            controllers: vec![],
            raw,
            steam: HashMap::new(),
            routes: app.routes.clone(),
            buttons: HashMap::new(),
            split: [true, true],
            detached: vec![],
        };
        assert_eq!(pads.source(false, None), None);
        assert_eq!(pads.source(false, Some(10)), Some(rows[2].source));
        assert_eq!(pads.source(false, Some(301)), Some(0));
        assert_eq!(pads.source(true, None), None);
        assert_eq!(pads.source(true, Some(11)), Some(rows[3].source));
        assert_eq!(pads.source(true, Some(302)), Some(0));
        let now = Instant::now();
        for bits in [1, 0] {
            for handle in [12, 13] {
                let (source, old) = pads.report(handle, bits, now).unwrap();
                for (key, down) in changes(source, old, bits) {
                    assert_eq!(app.layout(key), rows[handle - 8].layout);
                    app.input(key, down, now).unwrap();
                }
            }
            app.routes.reverse();
            pads.select(&app.routes).unwrap();
        }
        assert_eq!(app.world.spawned, 2);
        app.mouse_event(0, 3, 0, now).unwrap();
        app.mouse_event(rows[3].source, 3, 0, now).unwrap();
        app.advance_pet(now + crate::WHEEL_HOLD).unwrap();
        assert_eq!(app.world.spawned, 4);
        assert!(pads.expire(now + Duration::from_secs(3)).is_none());
        assert_eq!(pads.detached.len(), 2);
    }

    #[test]
    #[ignore = "enumerates local devices"]
    fn local_device_list() {
        let _apartment = Apartment::start().unwrap();
        let win =
            crate::Window::new(crate::Window::test_instance(), Default::default(), false).unwrap();
        let mut pads = Pads::new(win.0, &[]).unwrap();
        let mut msg = MSG::default();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(500) {
            unsafe {
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            }
            while let Some(event) = crate::window::next_event() {
                if let crate::window::Event::Steam(handle, bits) = event {
                    pads.report(handle, bits, Instant::now());
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        for d in pads.available() {
            println!(
                "{:?} {} ({} interfaces)",
                d.kind,
                d.name,
                pads.raw.iter().filter(|(_, r)| r.id == d.id).count()
            );
        }
    }

    #[test]
    #[ignore = "requires a live Steam Controller and a physical press"]
    fn live_steam_eject() {
        use crate::{App, Profile, Window};
        let _apartment = Apartment::start().unwrap();
        let mut profile =
            Profile::load_in(&std::env::temp_dir().join("steam-input-probe")).unwrap();
        profile.data["gamepad_input_enabled"] = serde_json::json!(true);
        let mut app = App::new(Window::test_instance(), profile, None, true).unwrap();
        let mut pads = Pads::new(app.canvas.0, &app.routes).unwrap();
        let mut msg = MSG::default();
        let start = Instant::now();
        let mut packets = 0;
        let mut selected = None;
        while start.elapsed() < Duration::from_secs(120) {
            unsafe {
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            }
            let now = Instant::now();
            while let Some(event) = crate::window::next_event() {
                match event {
                    crate::window::Event::Gamepads => pads.refresh().unwrap(),
                    crate::window::Event::Steam(handle, bits) => {
                        let change = pads.report(handle, bits, now);
                        if !pads.steam.contains_key(&handle) {
                            continue;
                        }
                        packets += 1;
                        if selected.is_none() {
                            let d = pads
                                .raw
                                .iter()
                                .find(|(h, _)| *h == handle)
                                .unwrap()
                                .1
                                .clone();
                            println!("live={} waiting for a physical press", d.name);
                            selected = Some(d.source);
                            app.routes.push(d);
                            pads.select(&app.routes).unwrap();
                        }
                        if let Some((source, prior)) = change {
                            for (key, down) in changes(source, prior, bits) {
                                assert_eq!(Some(source), selected);
                                app.input(key, down, now).unwrap();
                            }
                        }
                        if app.world.spawned > 0 {
                            println!("physical reports={packets} spawned={}", app.world.spawned);
                            return;
                        }
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        panic!("No press and release in {packets} physical reports");
    }

    #[test]
    fn gamepad_deadzone_and_diagonal() {
        let reading = GamepadReading {
            LeftThumbstickX: 0.1,
            LeftThumbstickY: 0.1,
            RightThumbstickX: 0.9,
            RightThumbstickY: 0.9,
            RightTrigger: 0.5,
            ..Default::default()
        };
        assert_eq!(gamepad_bits(reading), (1 << 29) | (1 << 13));
    }
}
