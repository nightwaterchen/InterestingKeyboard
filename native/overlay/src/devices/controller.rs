use super::{Gamepad, GamepadReading, RawGameController, gamepad_bits};
use keycap_profile::{Device, DeviceKind};
use windows::Gaming::Input::{
    GameControllerButtonLabel as Label, GameControllerSwitchPosition as Hat,
};

pub(super) enum Controller {
    Standard(Gamepad),
    Generic {
        raw: RawGameController,
        buttons: Vec<bool>,
        map: Vec<u32>,
        hats: Vec<Hat>,
        axes: Vec<f64>,
    },
}

pub(super) fn controllers() -> Vec<(Device, Controller)> {
    let mut result = Vec::new();
    // Keep WGI's normalized mappings where available. A raw controller can
    // also exist without any Gamepad projection (many DirectInput devices).
    if let Ok(list) = Gamepad::Gamepads() {
        for pad in list {
            if let Ok(raw) = RawGameController::FromGameController(&pad)
                && let Some(d) = descriptor(&raw)
            {
                result.push((d, Controller::Standard(pad)));
            }
        }
    }
    if let Ok(list) = RawGameController::RawGameControllers() {
        for raw in list {
            let Some(d) = descriptor(&raw) else { continue };
            if result.iter().any(|(other, _)| other.id == d.id) {
                continue;
            }
            let (Ok(n), Ok(h), Ok(a)) = (raw.ButtonCount(), raw.SwitchCount(), raw.AxisCount())
            else {
                continue;
            };
            if n < 0 || h < 0 || a < 0 || (n == 0 && h == 0 && a < 2) {
                continue;
            }
            let map = (0..n)
                .map(|i| button_mask(raw.GetButtonLabel(i).unwrap_or(Label::None), i as usize))
                .collect();
            let reader = Controller::Generic {
                raw,
                buttons: vec![false; n as usize],
                map,
                hats: vec![Hat::Center; h as usize],
                axes: vec![0.; a as usize],
            };
            result.push((d, reader));
        }
    }
    result
}

fn descriptor(raw: &RawGameController) -> Option<Device> {
    let id = raw.NonRoamableId().ok()?.to_string();
    if id.is_empty() {
        return None;
    }
    let name = raw.DisplayName().unwrap_or_default().to_string();
    Some(Device::new(
        DeviceKind::Gamepad,
        id,
        if name.trim().is_empty() {
            "Gamepad".into()
        } else {
            name
        },
    ))
}

impl Controller {
    pub(super) fn read(&mut self) -> u32 {
        match self {
            Self::Standard(pad) => pad
                .GetCurrentReading()
                .map(gamepad_bits)
                .unwrap_or_default(),
            Self::Generic {
                raw,
                buttons,
                map,
                hats,
                axes,
            } => {
                if raw.GetCurrentReading(buttons, hats, axes).is_err() {
                    return 0;
                }
                let mut bits = 0;
                for (&pressed, &mask) in buttons.iter().zip(map.iter()) {
                    if pressed {
                        bits |= mask;
                    }
                }
                if let Some(hat) = hats.first() {
                    bits |= [0, 1, 9, 8, 10, 2, 6, 4, 5]
                        .get(hat.0 as usize)
                        .copied()
                        .unwrap_or(0)
                        << 4;
                }
                if let [x, y, ..] = axes.as_slice() {
                    bits |= gamepad_bits(GamepadReading {
                        LeftThumbstickX: x * 2. - 1.,
                        LeftThumbstickY: 1. - y * 2.,
                        ..Default::default()
                    });
                }
                bits
            }
        }
    }
}

pub(super) fn button_mask(label: Label, index: usize) -> u32 {
    let code = match label {
        Label::XboxA | Label::LetterA | Label::Cross => 0,
        Label::XboxB | Label::LetterB | Label::Circle => 1,
        Label::XboxX | Label::LetterX | Label::Square => 2,
        Label::XboxY | Label::LetterY | Label::Triangle => 3,
        Label::XboxUp | Label::Up => 4,
        Label::XboxDown | Label::Down => 5,
        Label::XboxLeft | Label::Left => 6,
        Label::XboxRight | Label::Right => 7,
        Label::XboxLeftBumper | Label::LeftBumper | Label::Left1 => 8,
        Label::XboxRightBumper | Label::RightBumper | Label::Right1 => 9,
        Label::XboxLeftStickButton | Label::LeftStickButton | Label::Left3 => 10,
        Label::XboxRightStickButton | Label::RightStickButton | Label::Right3 => 11,
        Label::XboxLeftTrigger | Label::LeftTrigger | Label::Left2 => 12,
        Label::XboxRightTrigger | Label::RightTrigger | Label::Right2 => 13,
        Label::None => match [0, 1, 2, 3, 8, 9, 12, 13, 10, 11, 4, 5, 6, 7].get(index) {
            Some(&bit) => bit,
            None => return 0,
        },
        _ => return 0,
    };
    1 << code
}
