use super::{BenchState, Cap, Value, json};

pub(super) const DEFAULT_SPRAY_COLOR: &str = "#d46a40";
pub(super) const GRADIENT_END: &str = "#3868ad";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SprayMode {
    Paint,
    Dye,
    Erase,
    Polish,
    Frost,
    Gradient,
}

impl SprayMode {
    pub(super) const ALL: [Self; 6] = [
        Self::Paint,
        Self::Dye,
        Self::Erase,
        Self::Polish,
        Self::Frost,
        Self::Gradient,
    ];
    pub(crate) fn uses_color(self) -> bool {
        matches!(self, Self::Paint | Self::Dye | Self::Gradient)
    }
}

const SHORT_SIDE: usize = 32;
const MAX_SIDE: usize = 7 * SHORT_SIDE;
type Point = (f32, f32);

#[derive(Clone)]
pub(super) struct SprayStroke {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    // Polish and frost coverage, independent of the legacy RGBA pigment.
    finish: Vec<u8>,
    ink: [u8; 4],
    end: [u8; 4],
    radius: f32,
    softness: f32,
    flow_scale: f32,
    mode: SprayMode,
    last: Option<Point>,
    pending: bool,
}

pub(super) fn parse_hex_rgba(color: &str, saturation: f32, opacity: f32) -> [u8; 4] {
    let bytes = color.strip_prefix('#').unwrap_or(color).as_bytes();
    let mut rgb = match bytes.len() {
        3 => [
            hex_byte(&[bytes[0]; 2]).unwrap_or(0) as f32 / 255.,
            hex_byte(&[bytes[1]; 2]).unwrap_or(0) as f32 / 255.,
            hex_byte(&[bytes[2]; 2]).unwrap_or(0) as f32 / 255.,
        ],
        6 | 8 => [
            hex_byte(&bytes[0..2]).unwrap_or(0) as f32 / 255.,
            hex_byte(&bytes[2..4]).unwrap_or(0) as f32 / 255.,
            hex_byte(&bytes[4..6]).unwrap_or(0) as f32 / 255.,
        ],
        _ => [212. / 255., 106. / 255., 64. / 255.],
    };
    let base_alpha = if bytes.len() == 8 {
        hex_byte(&bytes[6..8]).unwrap_or(255) as f32 / 255.
    } else {
        1.0
    };
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let low = rgb[0].min(rgb[1]).min(rgb[2]);
    let sat = saturation.clamp(0., 2.);
    if peak > low {
        let factor = sat.min(peak / (peak - low));
        for c in &mut rgb {
            *c = (peak - (peak - *c) * factor).clamp(0., 1.);
        }
    }
    [
        (rgb[0] * 255.).round().clamp(0., 255.) as u8,
        (rgb[1] * 255.).round().clamp(0., 255.) as u8,
        (rgb[2] * 255.).round().clamp(0., 255.) as u8,
        (base_alpha * opacity.clamp(0.05, 1.) * 255.)
            .round()
            .clamp(0., 255.) as u8,
    ]
}

impl BenchState {
    pub fn spray_active(&self) -> bool {
        self.processing.spray.is_some()
    }

    pub(super) fn capture_spray_snapshot(&mut self) {
        if self.processing.spray_snapshot.is_none()
            && let Some(cap) = self.processing.pattern_cap()
        {
            self.processing.spray_snapshot = Some(cap.style["spray"].clone());
        }
    }

    pub(super) fn track_spray(&mut self, (x, y): Point) {
        let super::Hit::PatternItem(i) = self.hit(x, y) else {
            if let Some(stroke) = self.processing.spray.as_mut() {
                stroke.last = None;
            }
            return;
        };
        if self.processing.pattern_tray.single() != Some(i) {
            self.finish_spray();
            self.focus_tray_item(i);
        }
        let uv = self.tray_uv(i, (x, y));
        self.capture_spray_snapshot();
        let cap = &self.processing.pattern_tray.items[i].cap;
        let color = self
            .processing
            .spray_color
            .as_deref()
            .unwrap_or(DEFAULT_SPRAY_COLOR)
            .to_owned();
        let radius = (self.processing.spray_radius / 4.0).clamp(1.6, 12.0);
        let softness = self.processing.spray_softness.clamp(0.05, 1.0);
        let flow = self.processing.spray_flow.clamp(0.1, 1.0);
        let saturation = self.processing.spray_saturation;
        let opacity = self.processing.spray_opacity;
        let mode = self.processing.spray_mode;
        let end = self.processing.gradient_end.as_str();
        let stroke = self.processing.spray.get_or_insert_with(|| {
            SprayStroke::new(
                cap, &color, end, radius, softness, flow, saturation, opacity, mode,
            )
        });
        #[cfg(feature = "ui")]
        let uv = keycap_appearance::workbench_ink_uv(&cap.style, cap.ratio, uv);
        stroke.track(uv);
    }

    /// Accumulate a batch of paint and expose it to the renderer at its preview cadence.
    pub fn advance_spray(&mut self, dt: f32) -> bool {
        let Some(stroke) = &mut self.processing.spray else {
            return false;
        };
        let tray = &mut self.processing.pattern_tray;
        let Some(i) = tray.single() else { return false };
        let cap = &mut tray.items[i].cap;
        if let Some(at) = stroke.last.filter(|_| dt > 0.) {
            stroke.dab(at, (dt.min(0.1) * 3.6).min(0.32));
        }
        if !std::mem::take(&mut stroke.pending) {
            return false;
        }
        if stroke.is_empty() {
            cap.style.as_object_mut().unwrap().remove("spray");
        } else {
            cap.style["spray"] = stroke.record();
        }
        cap.style
            .as_object_mut()
            .unwrap()
            .remove("workbench_reuse_id");
        cap.edited = true;
        true
    }

    pub(super) fn finish_spray(&mut self) -> bool {
        let changed = self.advance_spray(0.);
        self.processing.spray = None;
        changed
    }
}

impl SprayStroke {
    #[allow(clippy::too_many_arguments)]
    fn new(
        cap: &Cap,
        color: &str,
        gradient_end: &str,
        radius: f32,
        softness: f32,
        flow_scale: f32,
        saturation: f32,
        opacity: f32,
        mode: SprayMode,
    ) -> Self {
        let (width, height) = saved_size(&cap.style["spray"]).unwrap_or_else(|| {
            let side = |ratio: f32| (SHORT_SIDE as f32 * ratio.max(1.)).round() as usize;
            (
                side(cap.ratio).min(MAX_SIDE),
                side(cap.ratio.recip()).min(MAX_SIDE),
            )
        });
        let mut pixels = vec![0; width * height * 4];
        if let Some(hex) = cap.style["spray"]["rgba"]
            .as_str()
            .filter(|s| s.len() == pixels.len() * 2)
        {
            for (out, pair) in pixels.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
                *out = hex_byte(pair).unwrap_or(0);
            }
        }
        let mut finish = vec![0; width * height * 2];
        if let Some(hex) = cap.style["spray"]["finish"]
            .as_str()
            .filter(|s| s.len() == finish.len() * 2)
        {
            for (out, pair) in finish.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
                *out = hex_byte(pair).unwrap_or(0);
            }
        }
        let ink = if mode.uses_color() {
            parse_hex_rgba(color, saturation, opacity)
        } else {
            [0, 0, 0, (255. * opacity).round() as u8]
        };
        Self {
            width,
            height,
            pixels,
            finish,
            ink,
            end: parse_hex_rgba(gradient_end, saturation, opacity),
            radius,
            softness,
            flow_scale,
            mode,
            last: None,
            pending: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.pixels.chunks_exact(4).all(|px| px[3] == 0) && self.finish.iter().all(|&v| v == 0)
    }

    fn track(&mut self, (u, v): Point) {
        let next = (u * self.width as f32, v * self.height as f32);
        if let Some(last) = self.last {
            let dx = next.0 - last.0;
            let dy = next.1 - last.1;
            let step_len = (self.radius * 0.28).clamp(1.0, 2.5);
            let steps = (dx.hypot(dy) / step_len).ceil().max(1.) as usize;
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                self.dab((last.0 + dx * t, last.1 + dy * t), 0.11);
            }
        } else {
            self.dab(next, 0.28);
        }
        self.last = Some(next);
    }

    fn dab(&mut self, (x, y): Point, base_flow: f32) {
        let radius = self.radius;
        let flow = base_flow * self.flow_scale;
        let start_x = (x - radius).floor().max(0.) as usize;
        let end_x = ((x + radius).ceil() as usize).min(self.width);
        let start_y = (y - radius).floor().max(0.) as usize;
        let end_y = ((y + radius).ceil() as usize).min(self.height);
        // Low softness -> flatter hard-edged brush; high softness -> smooth airbrush falloff.
        let power = 0.55 + self.softness * 2.15;
        let grain_amp = 0.03 + self.softness * 0.06;
        for row in start_y..end_y {
            for col in start_x..end_x {
                let distance = ((col as f32 + 0.5 - x).powi(2) + (row as f32 + 0.5 - y).powi(2))
                    / radius.powi(2);
                if distance >= 1.0 {
                    continue;
                }
                let falloff = (1. - distance).max(0.).powf(power);
                let grain = (1.0 - grain_amp * 5.0)
                    + ((col * 137 + row * 331 + row * col * 11) % 11) as f32 * grain_amp;
                let idx = row * self.width + col;
                let pixel = &mut self.pixels[idx * 4..][..4];
                let finish = &mut self.finish[idx * 2..][..2];
                if self.mode == SprayMode::Erase {
                    let loss = (falloff * flow * grain * 1.45).clamp(0., 1.);
                    if loss < 0.002 {
                        continue;
                    }
                    for a in std::iter::once(&mut pixel[3]).chain(finish) {
                        if *a != 0 {
                            *a = (f32::from(*a) * (1. - loss)).floor() as u8;
                            self.pending = true;
                        }
                    }
                    if pixel[3] == 0 {
                        pixel.fill(0);
                    }
                    continue;
                }
                if matches!(self.mode, SprayMode::Polish | SprayMode::Frost) {
                    let amount = (falloff * flow * self.ink[3] as f32 / 255.).clamp(0., 1.);
                    let active = usize::from(self.mode == SprayMode::Frost);
                    for (i, ch) in finish.iter_mut().enumerate() {
                        let goal = if i == active { 255. } else { 0. };
                        let next = (f32::from(*ch) * (1. - amount) + goal * amount).round() as u8;
                        self.pending |= *ch != next;
                        *ch = next;
                    }
                    continue;
                }
                // Both stops are anchored to the cap so separate passes meet seamlessly.
                let mut ink = self.ink;
                if self.mode == SprayMode::Gradient {
                    let t = ((col as f32 + 0.5) / self.width as f32 - 0.12) / 0.76;
                    for (c, end) in ink.iter_mut().zip(self.end) {
                        let start = f32::from(*c);
                        *c = (start + (f32::from(end) - start) * t.clamp(0., 1.)).round() as u8;
                    }
                }
                let spray = (falloff * flow * grain * f32::from(ink[3]) / 255.).clamp(0., 1.);
                let retained = f32::from(pixel[3]) * (1. - spray);
                let deposited = 255. * spray;
                let alpha = retained + deposited;
                if deposited < 0.5 {
                    continue;
                }
                let result = [
                    ((retained * f32::from(pixel[0]) + deposited * f32::from(ink[0])) / alpha)
                        .round() as u8,
                    ((retained * f32::from(pixel[1]) + deposited * f32::from(ink[1])) / alpha)
                        .round() as u8,
                    ((retained * f32::from(pixel[2]) + deposited * f32::from(ink[2])) / alpha)
                        .round() as u8,
                    alpha.round().min(255.) as u8,
                ];
                if pixel != result {
                    pixel.copy_from_slice(&result);
                    self.pending = true;
                }
            }
        }
    }

    fn record(&self) -> Value {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let encode = |pixels: &[u8]| {
            let mut hex = String::with_capacity(pixels.len() * 2);
            for &byte in pixels {
                hex.push(HEX[(byte >> 4) as usize] as char);
                hex.push(HEX[(byte & 15) as usize] as char);
            }
            hex
        };
        let mut value =
            json!({"width": self.width, "height": self.height, "rgba": encode(&self.pixels)});
        if self.finish.iter().any(|&v| v != 0) {
            value["finish"] = Value::String(encode(&self.finish));
        }
        value
    }
}

fn saved_size(record: &Value) -> Option<(usize, usize)> {
    let side = |key: &str| {
        record[key]
            .as_u64()
            .filter(|n| (1..=MAX_SIDE as u64).contains(n))
    };
    let (width, height) = (side("width")? as usize, side("height")? as usize);
    (width.min(height) <= SHORT_SIDE).then_some((width, height))
}

fn hex_byte(bytes: &[u8]) -> Option<u8> {
    let high = (bytes[0] as char).to_digit(16)? as u8;
    let low = (bytes[1] as char).to_digit(16)? as u8;
    Some(high * 16 + low)
}
