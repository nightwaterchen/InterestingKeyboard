use super::{KEY_DOWN, KEY_EXTENDED, MOUSE_DOWN, gamepad_bits};
use crate::window::{Event, TRAY_MENU, queue};
use keycap_profile::{Device, DeviceKind};
use std::{io, ptr, sync::atomic::Ordering};
use windows::Gaming::Input::GamepadReading;
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::HidD_GetProductString,
    Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, POINT},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    UI::{Input::*, WindowsAndMessaging::*},
};

pub fn register(hwnd: HWND, keyboard: bool, mouse: bool) -> io::Result<()> {
    // Keep the ordinary hooks for aggregate input. Only request background
    // key/mouse packets when a physical selection needs the originating handle.
    let requests =
        [(1, 6, keyboard), (1, 2, mouse), (0xff00, 1, true)].map(|(page, usage, background)| {
            RAWINPUTDEVICE {
                usUsagePage: page,
                usUsage: usage,
                hwndTarget: hwnd,
                dwFlags: RIDEV_DEVNOTIFY | if background { RIDEV_INPUTSINK } else { 0 },
            }
        });
    if unsafe {
        RegisterRawInputDevices(
            requests.as_ptr(),
            requests.len() as _,
            size_of::<RAWINPUTDEVICE>() as _,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// Composite USB devices can expose more than one keyboard or mouse collection.
// Windows groups their interfaces by physical device container. Keep a mouse
// and a keyboard in one container separate and never collapse all root devices.
fn container(path: &[u16]) -> Option<u128> {
    use windows_sys::Win32::Devices::{DeviceAndDriverInstallation::*, Properties::*};
    let mut instance = [0u16; 512];
    let mut bytes = size_of_val(&instance) as u32;
    let mut ty = 0;
    let mut dev = 0;
    let mut guid = [0u8; 16];
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut ty,
            instance.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || ty != DEVPROP_TYPE_STRING
            || CM_Locate_DevNodeW(&mut dev, instance.as_ptr(), 0) != CR_SUCCESS
        {
            return None;
        }
        bytes = guid.len() as u32;
        if CM_Get_DevNode_PropertyW(
            dev,
            &DEVPKEY_Device_ContainerId,
            &mut ty,
            guid.as_mut_ptr(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || ty != DEVPROP_TYPE_GUID
        {
            return None;
        }
    }
    (guid[..8] != [0; 8]).then(|| u128::from_le_bytes(guid))
}

pub fn enumerate() -> io::Result<Vec<(usize, Device)>> {
    let mut result = Vec::new();
    let mut count = 0;
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    unsafe {
        if GetRawInputDeviceList(ptr::null_mut(), &mut count, size) == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        let mut entries = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let len = GetRawInputDeviceList(entries.as_mut_ptr(), &mut count, size);
        if len == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        for item in entries.into_iter().take(len as usize) {
            let mut path = [0u16; 1024];
            let mut n = path.len() as u32;
            let len = GetRawInputDeviceInfoW(
                item.hDevice,
                RIDI_DEVICENAME,
                path.as_mut_ptr().cast(),
                &mut n,
            );
            if len == 0 || len as usize >= path.len() {
                continue;
            }
            let id = String::from_utf16_lossy(&path[..len as usize])
                .trim_end_matches('\0')
                .to_ascii_lowercase();
            let steam = ["1302", "1303", "1304"]
                .iter()
                .any(|pid| id.contains(&format!("vid_28de&pid_{pid}")));
            let kind = match item.dwType {
                RIM_TYPEKEYBOARD if !steam => DeviceKind::Keyboard,
                RIM_TYPEMOUSE if !steam => DeviceKind::Mouse,
                RIM_TYPEHID if steam => DeviceKind::Gamepad,
                _ => continue,
            };
            let mut name = [0u16; 256];
            let file = CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            );
            if file != INVALID_HANDLE_VALUE {
                HidD_GetProductString(file, name.as_mut_ptr().cast(), size_of_val(&name) as _);
                CloseHandle(file);
            }
            let name = String::from_utf16_lossy(
                &name[..name.iter().position(|&x| x == 0).unwrap_or(name.len())],
            );
            let name = if steam {
                "Steam Controller".to_string()
            } else if name.trim().is_empty() {
                id.split('#').nth(1).unwrap_or("HID").to_ascii_uppercase()
            } else {
                name
            };
            let source = match kind {
                DeviceKind::Gamepad => format!("hid:{id}"),
                _ => container(&path).map_or_else(
                    || format!("hid:{id}"),
                    |guid| format!("hid:{kind:?}:{guid:032x}"),
                ),
            };
            result.push((item.hDevice as usize, Device::new(kind, source, name)));
        }
    }
    Ok(result)
}

// Triton reports use the same button/axis prefix over the Puck, USB and BLE.
// Read-only: leave Steam's desktop mappings, LEDs and controller mode alone.
pub(super) fn triton(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 18 || !matches!(bytes[0], 0x42 | 0x45 | 0x47) {
        return None;
    }
    let buttons = u32::from_le_bytes(bytes[2..6].try_into().unwrap());
    let axis = |i| f64::from(i16::from_le_bytes([bytes[i], bytes[i + 1]])) / 32768.;
    let mut bits = gamepad_bits(GamepadReading {
        LeftTrigger: axis(6),
        RightTrigger: axis(8),
        LeftThumbstickX: axis(10),
        LeftThumbstickY: axis(12),
        RightThumbstickX: axis(14),
        RightThumbstickY: axis(16),
        ..Default::default()
    });
    for (index, bit) in [0, 1, 2, 3, 13, 10, 12, 11, 19, 9, 15, 5]
        .into_iter()
        .enumerate()
    {
        bits |= ((buttons >> bit) & 1) << index;
    }
    Some(bits)
}

pub fn packet(handle: isize) {
    let mut buffer = [0u64; 512];
    let mut size = size_of_val(&buffer) as u32;
    let header_size = size_of::<RAWINPUTHEADER>();
    unsafe {
        let len = GetRawInputData(
            handle as _,
            RID_INPUT,
            buffer.as_mut_ptr().cast(),
            &mut size,
            header_size as _,
        );
        if len == u32::MAX || (len as usize) < size_of::<RAWINPUT>() {
            return;
        }
        let raw = &*buffer.as_ptr().cast::<RAWINPUT>();
        let origin = Some(raw.header.hDevice as usize);
        match raw.header.dwType {
            RIM_TYPEHID => {
                let hid = raw.data.hid;
                let stride = hid.dwSizeHid as usize;
                let start = header_size + 8;
                if stride < 18 || stride > len as usize - start {
                    return;
                }
                let bytes = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), len as usize);
                for b in bytes[start..]
                    .chunks_exact(stride)
                    .take(hid.dwCount as usize)
                {
                    if let Some(bits) = triton(b) {
                        queue(Event::Steam(raw.header.hDevice as usize, bits));
                    }
                }
            }
            RIM_TYPEKEYBOARD => {
                let k = raw.data.keyboard;
                if k.VKey == 255 || k.MakeCode == 255 {
                    return;
                }
                let extended = u32::from(k.Flags) & RI_KEY_E0 != 0;
                let key = match k.VKey {
                    0x10 => {
                        if k.MakeCode == 0x36 {
                            0xa1
                        } else {
                            0xa0
                        }
                    }
                    0x11 => {
                        if extended {
                            0xa3
                        } else {
                            0xa2
                        }
                    }
                    0x12 => {
                        if extended {
                            0xa5
                        } else {
                            0xa4
                        }
                    }
                    v => v as usize,
                };
                let bits = k.MakeCode as isize
                    | if extended { KEY_EXTENDED } else { 0 }
                    | if u32::from(k.Flags) & RI_KEY_BREAK == 0 {
                        KEY_DOWN
                    } else {
                        0
                    }
                    | if TRAY_MENU.load(Ordering::Relaxed) {
                        super::KEY_IN_BINDING
                    } else {
                        0
                    };
                queue(Event::Input {
                    mouse: false,
                    origin,
                    key,
                    bits,
                });
            }
            RIM_TYPEMOUSE => {
                let m = raw.data.mouse.Anonymous.Anonymous;
                let flags = u32::from(m.usButtonFlags);
                if flags == 0 {
                    return;
                }
                let mut pos = POINT::default();
                GetCursorPos(&mut pos);
                let bits = ((u64::from(pos.y as u32) << 32) | u64::from(pos.x as u32)) as isize;
                let emit = |key| {
                    queue(Event::Input {
                        mouse: true,
                        origin,
                        key,
                        bits,
                    })
                };
                let menu = TRAY_MENU.load(Ordering::Relaxed);
                for (index, code) in [0, 1, 2, 5, 6].into_iter().enumerate() {
                    if !menu && flags & (1 << (index * 2)) != 0 {
                        emit(code | MOUSE_DOWN);
                    }
                    if flags & (2 << (index * 2)) != 0 {
                        emit(code);
                    }
                }
                if !menu && flags & RI_MOUSE_WHEEL != 0 {
                    emit(if m.usButtonData as i16 > 0 { 3 } else { 4 });
                }
            }
            _ => {}
        }
    }
}
