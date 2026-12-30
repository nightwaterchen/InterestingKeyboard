#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Key {
    pub vk: u32,
    extra: u32,
    pub source: u64,
}

impl Key {
    pub fn new(vk: u32, scan: u32, extended: bool) -> Self {
        let extra = match vk {
            0xe7 => scan, // VK_PACKET from KEYEVENTF_UNICODE.
            0x0c | 0x0d | 0x21..=0x28 | 0x2d..=0x2e => u32::from(extended),
            _ => 0,
        };
        Self { vk, extra, source: 0 }
    }

    pub fn from_source(mut self, source: u64) -> Self {
        self.source = source;
        self
    }

    pub fn mouse(code: u32) -> Self {
        Self::new(0x100 + code, 0, false)
    }

    pub fn pad(code: u32) -> Self {
        Self::new(0x120 + code, 0, false)
    }

    pub fn device(self) -> u8 {
        match self.vk {
            0x100..=0x11f => 1,
            0x120.. => 2,
            _ => 0,
        }
    }

    pub fn id(self) -> String {
        let id = match self.vk {
            0x0d if self.extra != 0 => "NumEnter",
            0x10 | 0xa0 => "LeftShift",
            0xa1 => "RightShift",
            0x11 | 0xa2 => "LeftCtrl",
            0xa3 => "RightCtrl",
            0x12 | 0xa4 => "LeftAlt",
            0xa5 => "RightAlt",
            0x5b => "LeftWin",
            0x5c => "RightWin",
            0x14 => "Caps",
            0x21 if self.extra != 0 => "PgUp",
            0x22 if self.extra != 0 => "PgDn",
            0x25..=0x28 if self.extra != 0 => {
                ["ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown"][(self.vk - 0x25) as usize]
            }
            0x2c => "Prt",
            0x2d if self.extra != 0 => "Ins",
            0x2e if self.extra != 0 => "Del",
            0x2e | 0x6e => "NumDot",
            0x6a => "NumStar",
            0x6b => "NumPlus",
            0x6d => "NumMinus",
            0x6f => "NumSlash",
            0x91 => "Scr",
            0xa6..=0xac => [
                "BrowserBack",
                "BrowserForward",
                "BrowserRefresh",
                "BrowserStop",
                "BrowserSearch",
                "BrowserFavorites",
                "BrowserHome",
            ][(self.vk - 0xa6) as usize],
            0xad..=0xb3 => [
                "VolumeMute",
                "VolumeDown",
                "VolumeUp",
                "MediaNext",
                "MediaPrevious",
                "MediaStop",
                "MediaPlayPause",
            ][(self.vk - 0xad) as usize],
            0xba..=0xc0 => [
                "Semicolon",
                "Equal",
                "Comma",
                "Minus",
                "Period",
                "Slash",
                "Backquote",
            ][(self.vk - 0xba) as usize],
            0xdb => "BracketLeft",
            0xdc | 0xe2 => "Backslash",
            0xdd => "BracketRight",
            0xde => "Quote",
            0x100..=0x106 => [
                "MouseLeft",
                "MouseRight",
                "MouseMiddle",
                "MouseWheelUp",
                "MouseWheelDown",
                "MouseBack",
                "MouseForward",
            ][(self.vk - 0x100) as usize],
            0x120..=0x12d => [
                "PadFaceSouth",
                "PadFaceEast",
                "PadFaceWest",
                "PadFaceNorth",
                "PadDpadUp",
                "PadDpadDown",
                "PadDpadLeft",
                "PadDpadRight",
                "PadL1",
                "PadR1",
                "PadLeftStickClick",
                "PadRightStickClick",
                "PadL2",
                "PadR2",
            ][(self.vk - 0x120) as usize],
            0x12e..=0x13d => {
                let index = (self.vk - 0x12e) as usize;
                let side = if index < 8 { "Left" } else { "Right" };
                let direction = [
                    "Right",
                    "DownRight",
                    "Down",
                    "DownLeft",
                    "Left",
                    "UpLeft",
                    "Up",
                    "UpRight",
                ][index % 8];
                return format!("Pad{side}Stick{direction}");
            }
            _ => return self.name(false),
        };
        id.into()
    }

    pub fn display(self, cap: bool, layout: &str) -> String {
        let label = match self.vk {
            0x100..=0x106 => ["左键", "右键", "中键", "滚轮↑", "滚轮↓", "后退", "前进"]
                [(self.vk - 0x100) as usize],
            0x120..=0x123 => {
                let faces = match layout {
                    "gamepad_ps5" => ["✕", "○", "□", "△"],
                    "gamepad_nintendo" => ["B", "A", "Y", "X"],
                    _ => ["A", "B", "X", "Y"],
                };
                faces[(self.vk - 0x120) as usize]
            }
            0x124..=0x127 => ["↑", "↓", "←", "→"][(self.vk - 0x124) as usize],
            0x128..=0x129 | 0x12c..=0x12d => {
                let labels = match layout {
                    "gamepad_ps5" => ["L1", "R1", "L2", "R2"],
                    "gamepad_nintendo" => ["L", "R", "ZL", "ZR"],
                    _ => ["LB", "RB", "LT", "RT"],
                };
                labels[if self.vk < 0x12a {
                    self.vk - 0x128
                } else {
                    self.vk - 0x12a
                } as usize]
            }
            0x12a => "L3",
            0x12b => "R3",
            0x12e..=0x13d => {
                let index = (self.vk - 0x12e) as usize;
                let side = if index < 8 { "L" } else { "R" };
                return format!(
                    "{side}{}",
                    ["→", "↘", "↓", "↙", "←", "↖", "↑", "↗"][index % 8]
                );
            }
            _ => return self.name(cap),
        };
        label.into()
    }

    pub fn modifier(self) -> Option<usize> {
        match self.vk {
            0x11 | 0xa2 | 0xa3 => Some(0),
            0x10 | 0xa0 | 0xa1 => Some(1),
            0x12 | 0xa4 | 0xa5 => Some(2),
            0x5b | 0x5c => Some(3),
            _ => None,
        }
    }

    pub fn name(self, cap: bool) -> String {
        if self.extra == 0 {
            let num = match self.vk {
                0x2d => Some("Num0"),
                0x23 => Some("Num1"),
                0x28 => Some("Num2"),
                0x22 => Some("Num3"),
                0x25 => Some("Num4"),
                0x0c => Some("Num5"),
                0x27 => Some("Num6"),
                0x24 => Some("Num7"),
                0x26 => Some("Num8"),
                0x21 => Some("Num9"),
                0x2e => Some(if cap { "." } else { "Num ." }),
                _ => None,
            };
            if let Some(num) = num {
                return num.into();
            }
        }
        let label = match self.vk {
            0x08 => {
                if cap {
                    "Bksp"
                } else {
                    "Backspace"
                }
            }
            0x09 => "Tab",
            0x0d => {
                if self.extra != 0 && !cap {
                    "Num Enter"
                } else {
                    "Enter"
                }
            }
            0x10 | 0xa0 | 0xa1 => "Shift",
            0x11 | 0xa2 | 0xa3 => "Ctrl",
            0x12 | 0xa4 | 0xa5 => "Alt",
            0x13 => "Pause",
            0x14 => {
                if cap {
                    "Caps"
                } else {
                    "CapsLock"
                }
            }
            0x1b => "Esc",
            0x20 => "Space",
            0x21 => {
                if cap {
                    "PgUp"
                } else {
                    "PageUp"
                }
            }
            0x22 => {
                if cap {
                    "PgDn"
                } else {
                    "PageDown"
                }
            }
            0x23 => "End",
            0x24 => "Home",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2c => {
                if cap {
                    "Prt"
                } else {
                    "PrintScreen"
                }
            }
            0x2d => {
                if cap {
                    "Ins"
                } else {
                    "Insert"
                }
            }
            0x2e => {
                if cap {
                    "Del"
                } else {
                    "Delete"
                }
            }
            0x30..=0x39 | 0x41..=0x5a => return (self.vk as u8 as char).to_string(),
            0x5b | 0x5c => "Meta",
            0x5d => "Menu",
            0x60..=0x69 => return format!("Num{}", self.vk - 0x60),
            0x6a => {
                if cap {
                    "*"
                } else {
                    "Num *"
                }
            }
            0x6b => {
                if cap {
                    "+"
                } else {
                    "Num +"
                }
            }
            0x6d => {
                if cap {
                    "-"
                } else {
                    "Num -"
                }
            }
            0x6e => {
                if cap {
                    "."
                } else {
                    "Num ."
                }
            }
            0x6f => {
                if cap {
                    "/"
                } else {
                    "Num /"
                }
            }
            0x70..=0x87 => return format!("F{}", self.vk - 0x6f),
            0x90 => "NumLock",
            0x91 => {
                if cap {
                    "Scr"
                } else {
                    "ScrollLock"
                }
            }
            0xa6 => "Back",
            0xa7 => "Fwd",
            0xa8 => "Reload",
            0xa9 => "Stop",
            0xaa => "Search",
            0xab => "Fav",
            0xac => "Home",
            0xad => {
                if cap {
                    "Mute"
                } else {
                    "静音"
                }
            }
            0xae => {
                if cap {
                    "Vol-"
                } else {
                    "音量-"
                }
            }
            0xaf => {
                if cap {
                    "Vol+"
                } else {
                    "音量+"
                }
            }
            0xb0 => {
                if cap {
                    "Next"
                } else {
                    "下一首"
                }
            }
            0xb1 => {
                if cap {
                    "Prev"
                } else {
                    "上一首"
                }
            }
            0xb2 => {
                if cap {
                    "Stop"
                } else {
                    "停止"
                }
            }
            0xb3 => {
                if cap {
                    "Play"
                } else {
                    "播放/暂停"
                }
            }
            0xba => ";",
            0xbb => "=",
            0xbc => ",",
            0xbd => "-",
            0xbe => ".",
            0xbf => "/",
            0xc0 => "·",
            0xdb => "[",
            0xdc | 0xe2 => "\\",
            0xdd => "]",
            0xde => "'",
            0xe7 => {
                return char::from_u32(self.extra)
                    .filter(|ch| !ch.is_control())
                    .unwrap_or('�')
                    .to_string();
            }
            _ => return format!("VK_{:02X}", self.vk),
        };
        label.into()
    }
}

struct Press {
    key: Key,
    label: String,
    cap: Option<crate::pet::Mounted>,
}

#[derive(Default)]
pub struct Keys {
    down: Vec<Press>,
    captured: std::collections::HashSet<Key>,
    pub combo: String,
}

impl Keys {
    pub fn allow_hardware_key(&mut self, key: Key, down: bool, binding: bool) -> bool {
        let captured = if down {
            if binding {
                self.captured.insert(key);
            }
            self.captured.contains(&key)
        } else {
            self.captured.remove(&key)
        };
        if binding || captured {
            self.release(key);
            return false;
        }
        true
    }

    pub fn press(&mut self, key: Key, label: String) -> bool {
        if self.down.iter().any(|item| item.key == key) {
            return false;
        }
        self.down.push(Press {
            key,
            label,
            cap: None,
        });
        let mut parts = Vec::with_capacity(5);
        for (index, label) in ["Ctrl", "Shift", "Alt", "Meta"].into_iter().enumerate() {
            if self
                .down
                .iter()
                .any(|item| item.key.modifier() == Some(index))
            {
                parts.push(label.into());
            }
        }
        if let Some(normal) = self
            .down
            .iter()
            .rev()
            .find(|item| item.key.modifier().is_none())
        {
            parts.push(normal.label.clone());
        }
        self.combo = parts.join(" + ");
        true
    }

    pub fn clear_pressed(&mut self) {
        self.captured.extend(
            self.down
                .drain(..)
                .map(|p| p.key)
                .filter(|k| k.device() == 0),
        );
        self.combo.clear();
    }

    pub fn clear_default(&mut self, kind: u8) {
        self.down.retain(|p| p.key.source != 0 || p.key.device() != kind);
        self.captured.retain(|key| key.source != 0 || key.device() != kind);
    }

    pub fn clear_source(&mut self, source: u64) {
        self.down.retain(|item| item.key.source != source);
        self.captured.retain(|key| key.source != source);
    }

    pub fn clear_device(&mut self, device: u8) {
        self.down.retain(|item| item.key.device() != device);
    }

    pub fn top(&self) -> Option<Key> {
        self.down.last().map(|item| item.key)
    }

    pub fn mounted(&self) -> Option<crate::pet::Mounted> {
        self.down.last()?.cap
    }

    pub fn mount(&mut self, cap: crate::pet::Mounted) {
        self.down.last_mut().unwrap().cap = Some(cap);
    }

    pub fn keeps(&self, sprite: u64) -> bool {
        self.down
            .iter()
            .any(|item| item.cap.is_some_and(|cap| cap.sprite == sprite))
    }

    pub fn release(&mut self, key: Key) -> Option<Released> {
        let position = self.down.iter().position(|item| item.key == key)?;
        let top = position + 1 == self.down.len();
        Some(Released {
            cap: self.down.remove(position).cap,
            top,
        })
    }
}

pub struct Released {
    pub cap: Option<crate::pet::Mounted>,
    pub top: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_repeat_and_latched_combo() {
        let mut keys = Keys::default();
        let ctrl = Key::new(0xa2, 29, false);
        let a = Key::new(0x41, 0, false);
        assert!(keys.release(a).is_none());
        assert!(keys.press(ctrl, ctrl.name(false)));
        assert!(keys.press(a, a.name(false)));
        assert!(!keys.press(a, a.name(false)));
        assert!(keys.release(a).is_some());
        assert!(keys.release(a).is_none());
        assert_eq!(keys.combo, "Ctrl + A");
    }

    #[test]
    fn numpad_and_unicode_packets() {
        assert_eq!(Key::new(0x2d, 0, false).name(true), "Num0");
        assert_eq!(Key::new(0x2d, 0, true).name(true), "Ins");
        assert_eq!(Key::new(0x0d, 0, true).id(), "NumEnter");
        assert_eq!(Key::new(0xe7, '字' as u32, false).name(true), "字");
    }

    #[test]
    fn binding_suppresses_repeat_and_release_after_the_window_clears_its_flag() {
        let mut keys = Keys::default();
        let bound = Key::new(0x41, 0, false);
        let other = Key::new(0x42, 0, false);

        assert!(!keys.allow_hardware_key(bound, true, true));
        assert!(!keys.allow_hardware_key(bound, true, false));
        assert!(keys.allow_hardware_key(other, true, false));
        assert!(!keys.allow_hardware_key(bound, false, false));
        assert!(keys.allow_hardware_key(bound, true, false));
    }
}
