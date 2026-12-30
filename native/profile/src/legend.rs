use serde_json::{Value, json};

fn base_text(key: &str) -> &str {
    match key {
        "Minus" | "NumMinus" => "-",
        "Equal" => "=",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" | "NumDot" => ".",
        "Slash" | "NumSlash" => "/",
        "Backslash" => "\\",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backquote" => "\x60",
        "NumStar" => "*",
        "NumPlus" => "+",
        "NumEnter" => "Enter",
        "NumLock" => "Num",
        "LeftShift" | "RightShift" => "Shift",
        "LeftCtrl" | "RightCtrl" => "Ctrl",
        "LeftAlt" | "RightAlt" => "Alt",
        "Meta" | "LeftWin" | "RightWin" => "Win",
        "Backspace" => "Bksp",
        "ArrowUp" | "PadDpadUp" => "↑",
        "ArrowDown" | "PadDpadDown" => "↓",
        "ArrowLeft" | "PadDpadLeft" => "←",
        "ArrowRight" | "PadDpadRight" => "→",
        "MouseLeft" => "左",
        "MouseRight" => "右",
        "MouseMiddle" => "按下",
        "MouseWheelUp" => "轮↑",
        "MouseWheelDown" => "轮↓",
        "PadFaceSouth" => "A",
        "PadFaceEast" => "B",
        "PadFaceWest" => "X",
        "PadFaceNorth" => "Y",
        "PadL1" => "LB",
        "PadR1" => "RB",
        "PadL2" => "LT",
        "PadR2" => "RT",
        "PadLeftStickClick" => "LS",
        "PadRightStickClick" => "RS",
        _ => key
            .strip_prefix("Num")
            .filter(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
            .unwrap_or(key),
    }
}

pub fn text_for(key: &str, logic: &str) -> String {
    let mut base = base_text(key).to_owned();
    for (prefix, label) in [("PadLeftStick", "LS"), ("PadRightStick", "RS")] {
        if let Some(direction) = key.strip_prefix(prefix).filter(|s| *s != "Click") {
            let suffix = match direction {
                "Up" => "↑",
                "Down" => "↓",
                "Right" => "→",
                "Left" => "←",
                "UpRight" => "↗",
                "DownRight" => "↘",
                "UpLeft" => "↖",
                "DownLeft" => "↙",
                s => s,
            };
            base = format!("{label}{suffix}");
        }
    }
    match logic {
        "lower" => base.to_lowercase(),
        "custom" => base,
        "symbol" => {
            let symbols = match key {
                "Minus" => Some("_"),
                "Equal" => Some("+"),
                "Semicolon" => Some(":"),
                "Quote" => Some("\""),
                "Comma" => Some("<"),
                "Period" => Some(">"),
                "Slash" => Some("?"),
                "Backslash" => Some("|"),
                "BracketLeft" => Some("{"),
                "BracketRight" => Some("}"),
                "Backquote" => Some("~"),
                _ => None,
            };
            if let Some(symbol) = symbols {
                return symbol.to_owned();
            }
            if base.len() == 1 && base.as_bytes()[0].is_ascii_digit() {
                return (b")!@#$%^&*("[(base.as_bytes()[0] - b'0') as usize] as char).to_string();
            }
            base.to_uppercase()
        }
        _ => base.to_uppercase(),
    }
}

pub(crate) fn resolve(mut style: Value, key: &str) -> Value {
    if style["blank"] == true {
        return style;
    }
    let unique = style["font_mode"] == "unique";
    let layers = ["text_layers", "arrange_marks", "type_marks"];
    if style["font_text_custom"] != true
        && (style.get("font_text_logic").is_some()
            || (style["font_mode"] != "text_layers"
                && style["font_mode"] != "arrangement"
                && !layers.iter().any(|layer| style.get(*layer).is_some())
                && style["font"].as_str().is_some_and(|s| !s.is_empty())))
    {
        style["font_text"] = json!(text_for(
            key,
            style["font_text_logic"].as_str().unwrap_or("upper")
        ));
    }
    for layer in layers {
        if unique || !style[layer].is_array() {
            style[layer] = json!([]);
            continue;
        }
        let records = style[layer].as_array_mut().unwrap();
        records.retain(Value::is_object);
        for record in records {
            if let Some(logic) = record["text_logic"].as_str().filter(|s| !s.is_empty()) {
                record["text"] = json!(text_for(key, logic));
            }
        }
    }
    style
}
