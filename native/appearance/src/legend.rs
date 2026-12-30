use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

use keycap_spec::{
    KeycapStyle, Mark,
    text_path::{Guide, TextPath, canonical, vertical},
};
use rustybuzz::{Direction, Face, UnicodeBuffer};
use swash::{
    scale::{
        Render, ScaleContext, Source, StrikeWith,
        image::{Content, Image},
    },
    zeno::{Join, Stroke, Vector},
};
use unicode_bidi::BidiInfo;

use crate::{
    Color, WHITE,
    assets::{self, Font},
    face::{Canvas, Rect, Transform},
    surface::body_color,
};

thread_local! {
    static SCALER: RefCell<ScaleContext> = RefCell::new(ScaleContext::new());
    static PARAGRAPH: RefCell<Option<Rc<Paragraph>>> = const { RefCell::new(None) };
}

// Adjacent keys use exactly the same font fallback, glyphs and advances.
// Keep only the current paragraph, including while its guide is being dragged.
struct Paragraph {
    text: String,
    main: Arc<Font>,
    tracking: f32,
    lines: Vec<Line>,
}

impl Paragraph {
    fn layout(text: &str, main: Arc<Font>, tracking: f32) -> Rc<Self> {
        PARAGRAPH.with_borrow_mut(|last| {
            if let Some(p) = last
                && p.text == text
                && p.tracking == tracking
                && Arc::ptr_eq(&main, &p.main)
            {
                return Rc::clone(p);
            }
            let lines = text
                .split('\n')
                .map(|s| {
                    let mut line = Line::shape(s, &main, 100.);
                    for (i, glyph) in line.glyphs.iter_mut().enumerate() {
                        glyph.x += i as f32 * tracking;
                    }
                    line.center_ink(100.);
                    line
                })
                .collect();
            let p = Rc::new(Self {
                text: text.to_owned(),
                main,
                tracking,
                lines,
            });
            *last = Some(Rc::clone(&p));
            p
        })
    }
}

pub(crate) fn draw(canvas: &mut Canvas, style: &KeycapStyle<'_>, fallback: &str, user_dir: &Path) {
    let print = &style.source()["batch_text"];
    if !print.is_object() {
        draw_original(canvas, style, fallback, user_dir);
        return;
    }
    if print["keep"] == true {
        draw_original(canvas, style, fallback, user_dir);
    }
    Painter { canvas, user_dir }.batch_text(style, print);
}

fn draw_original(canvas: &mut Canvas, style: &KeycapStyle<'_>, fallback: &str, user_dir: &Path) {
    if style.blank {
        return;
    }
    let layers = [
        ("text_layers", &style.text_layers),
        ("arrange_marks", &style.arrange_marks),
        ("type_marks", &style.type_marks),
    ];
    let mut text_records = layers
        .into_iter()
        .filter(|_| !style.unique)
        .flat_map(|(name, records)| {
            let positions = style.source()[name]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|record| record.is_object())
                .map(|record| record["placement"] == "cap")
                .chain(std::iter::repeat(false));
            records.iter().zip(positions)
        })
        .peekable();
    let no_text = text_records.peek().is_none();
    let mut painter = Painter { canvas, user_dir };
    if no_text && style.font_text.is_empty() && style.stamps.is_empty() {
        painter.fallback(style, fallback);
    }
    for stamp in style.stamps.iter().filter(|stamp| !stamp.is_pattern) {
        painter.stamp(stamp);
    }
    if no_text && !style.font_text.is_empty() {
        painter.unique(style);
    }
    for (text, absolute_cap_position) in text_records {
        painter.record(text, absolute_cap_position);
    }
}

/// Draw the menu label with the same face, shaping and fallback as the cap.
pub fn render_font_name(
    user_dir: &Path,
    id: &str,
    title: &str,
    [width, height]: [u32; 2],
    rgb: [u8; 3],
) -> Vec<u8> {
    let main = assets::user_font(user_dir, id).unwrap_or_else(assets::builtin_font);
    let map = main.as_ref().as_ref().charmap();
    // Imported files can have a localized name in a script the font lacks.
    // Keep that name and show the font's own family beside it in its native face.
    let supports = |s: &str| s.chars().any(|ch| ch.is_alphabetic() && map.map(ch) != 0);
    let label = if supports(title) {
        title.to_owned()
    } else {
        let family = Face::from_slice(&main.bytes, 0).and_then(|face| {
            face.names()
                .into_iter()
                .filter(|n| n.name_id == rustybuzz::ttf_parser::name_id::FAMILY)
                .filter_map(|n| n.to_string())
                .find(|s| supports(s))
        });
        format!("{title}  {}", family.as_deref().unwrap_or("Aa"))
    };
    let mut size = height as f32 * 0.78;
    let mut line = Line::shape(&label, &main, size);
    line.center_ink(size);
    let fit = ((width as f32 - 4.) / line.width.max(1.))
        .min((height as f32 - 4.) / (line.ascent + line.descent).max(1.));
    if fit < 1. {
        size *= fit.max(0.01);
        line = Line::shape(&label, &main, size);
        line.center_ink(size);
    }
    let mut canvas = Canvas::transparent(width, height);
    let [r, g, b] = rgb.map(|v| f32::from(v) / 255.);
    let mut style = TextStyle::custom(id, size, [r, g, b, 1.], false);
    style.size = size;
    let area = TextBox {
        origin: [0., 0.],
        size: [line.width + 4., height as f32],
        rotation: 0.,
        grows: false,
    };
    Painter {
        canvas: &mut canvas,
        user_dir,
    }
    .paint_lines(vec![line], area, style);
    canvas.into_rgba()
}

struct Painter<'a> {
    canvas: &'a mut Canvas,
    user_dir: &'a Path,
}

struct TextStyle<'a> {
    font: &'a str,
    size: f32,
    fill: Color,
    outline: Option<(f32, Color)>,
    shadow: bool,
    gradient: Option<(Color, Color, f32)>,
}

struct TextBox {
    origin: [f32; 2],
    size: [f32; 2],
    rotation: f32,
    grows: bool,
}

impl Painter<'_> {
    // The frame is in key pitches, relative to this key. Measure the same
    // paragraph at a fixed em on every cap, then clip it to the actual crown.
    fn batch_text(&mut self, style: &KeycapStyle<'_>, print: &serde_json::Value) {
        let Some(label) = print["label"].as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        let Some([cx, cy, width, height, angle]) =
            serde_json::from_value::<[f32; 5]>(print["frame"].clone()).ok()
        else {
            return;
        };
        let unit = self.canvas.size().into_iter().fold(f32::INFINITY, f32::min);
        let font = print["font"].as_str().unwrap_or_default();
        let main = assets::user_font(self.user_dir, font).unwrap_or_else(assets::builtin_font);
        let tracking = print["tracking"].as_f64().unwrap_or_default() as f32;
        let leading = print["leading"].as_f64().unwrap_or(20.) as f32;
        let zoom = print["zoom"].as_f64().unwrap_or(100.) as f32 * 0.01;
        let paragraph = Paragraph::layout(label, main, tracking);
        let lines = &paragraph.lines;
        let w = lines.iter().map(|l| l.width).fold(1., f32::max);
        let h = lines.iter().map(|l| l.ascent + l.descent).sum::<f32>()
            + (lines.len() - 1) as f32 * leading;
        let each = print["each"] == true;
        let (sin, cos) = angle.sin_cos();
        let (fit_w, fit_h) = if each {
            (w * cos.abs() + h * sin.abs(), h * cos.abs() + w * sin.abs())
        } else {
            (w, h)
        };
        let fit =
            (unit * zoom * (width / fit_w.max(1.)).min(height / fit_h.max(1.))).clamp(0.002, 12.);
        let turn = (print["turn"].as_f64().unwrap_or_default() as f32).to_radians();
        let follow = print["follow"].as_bool().unwrap_or(true);
        let path = if !each && print["follow"].is_boolean() {
            serde_json::from_value::<Guide>(print["line"].clone())
                .ok()
                .map(|guide| {
                    let ([a, b], bend, _) =
                        canonical(guide, print["bend"].as_f64().unwrap_or_default() as f32);
                    let (dx, dy) = ((b.0 - a.0) * 0.5, (b.1 - a.1) * 0.5);
                    (TextPath::new([(-dx, -dy), (dx, dy)], bend), vertical(guide))
                })
        } else {
            None
        };
        let (x, y) = (cx * unit, cy * unit);
        let [cw, ch] = self.canvas.size();
        let size = 100. * fit;
        let mut top = -h * fit * 0.5;
        let fill = if style.source()["text_color"].is_string() {
            style.text_ink
        } else if body_color(style)[..3].iter().sum::<f32>() > 1.45 {
            [0.10, 0.11, 0.14, 1.]
        } else {
            [0.98, 0.97, 0.93, 1.]
        };
        let mut ink = TextStyle::custom(font, size, fill, print["hollow"] == true);
        if print["hollow"] == true {
            ink.outline = Some(((size * 0.045).max(2.), fill));
        } else if print["each"] != true {
            ink.outline = Some((size * 0.035, fill));
        }
        SCALER.with_borrow_mut(|scaler| {
            for line in lines {
                let baseline = top + line.ascent * fit;
                for glyph in &line.glyphs {
                    let u = (glyph.x - line.width * 0.5) * fit;
                    let v = baseline - glyph.y * fit;
                    // Rotate each letter about its own center, independently
                    // of the reading direction. Old straight prints keep their frame.
                    let (gx, gy, rotation) = if !each && (path.is_some() || turn != 0.) {
                        let ax = (glyph.x + glyph.center - line.width * 0.5) * fit;
                        let ay = baseline - (line.ascent - line.descent) * 0.5 * fit;
                        let (px, py, tangent) = if let Some((curve, vert)) = &path {
                            let (along, across) = if *vert { (ay, -ax) } else { (ax, ay) };
                            let ((px, py), t) = curve.at(curve.length() * 0.5 + along / unit);
                            (
                                px * unit - t.sin() * across,
                                py * unit + t.cos() * across,
                                t,
                            )
                        } else {
                            (ax, ay, 0.)
                        };
                        let rot = turn + if follow { tangent } else { 0. };
                        let (s, c) = rot.sin_cos();
                        (
                            x + px + (u - ax) * c - (v - ay) * s,
                            y + py + (u - ax) * s + (v - ay) * c,
                            rot,
                        )
                    } else {
                        (x + u * cos - v * sin, y + u * sin + v * cos, angle)
                    };
                    // Most of a long line lies outside this key. Avoid rasterizing it.
                    let pad = 2. * size + 2.;
                    if gx < -pad || gy < -pad || gx > cw + pad || gy > ch + pad {
                        continue;
                    }
                    let mut transform = Transform::new([gx, gy], rotation);
                    if let Some(face) = self.canvas.surface_bounds.filter(|_| print["each"] != true)
                    {
                        transform = transform.on_face(face, [cw, ch]);
                    }
                    for (stroke, color) in ink.outline.into_iter().chain([(0., ink.fill)]) {
                        if let Some(image) = glyph.raster(scaler, size, stroke, [0., 0.]) {
                            self.glyph(
                                transform,
                                [0., 0.],
                                &image,
                                color,
                                None::<&fn(f32, f32) -> Color>,
                            );
                        }
                    }
                }
                top += (line.ascent + line.descent + leading) * fit;
            }
        });
    }

    fn fallback(&mut self, style: &KeycapStyle<'_>, legend: &str) {
        let [canvas_w, canvas_h] = self.canvas.size();
        let (origin, [width, height]) =
            self.canvas
                .surface_bounds
                .map_or(([0.0, 0.0], [canvas_w, canvas_h]), |face| {
                    (
                        [face.left, face.top],
                        [face.right - face.left, face.bottom - face.top],
                    )
                });
        let units: f32 = legend
            .chars()
            .map(|ch| match ch {
                ' ' => 0.35,
                '0'..='9' | 'a'..='z' | 'A'..='Z' => 0.68,
                ch if ch.is_ascii() => 0.50,
                _ => 1.0,
            })
            .sum();
        let max_size: f32 = if width > height { 39.0 } else { 33.0 };
        let mut size = ((width - 16.0).max(12.0) / (units.max(1.0) * 0.58))
            .min((height - 12.0).max(12.0) * 0.58)
            .floor()
            .clamp(10.0, max_size);
        if self.canvas.surface_bounds.is_some() {
            let unit = canvas_w.min(canvas_h);
            if self.canvas.workbench {
                size = (unit * 0.37)
                    .min(width * 0.88 / units.max(0.68))
                    .min(height * 0.68)
                    .max(1.0);
            } else {
                size = (unit * 0.39).min(width * 0.92 / units.max(0.68)).max(1.0);
            }
        }
        let fill = if self.canvas.surface_bounds.is_some() && !style.crystal {
            if style.source()["text_color"].is_string() {
                style.text_ink
            } else {
                let [r, g, b, _] = body_color(style);
                let shade = r * 0.2126 + g * 0.7152 + b * 0.0722;
                let ink = if shade >= 0.47 {
                    [0.11, 0.118, 0.126]
                } else {
                    [0.961, 0.954, 0.924]
                };
                [ink[0], ink[1], ink[2], style.text_ink[3]]
            }
        } else if style.unstyled {
            WHITE
        } else {
            style.text_ink
        };
        // Only fit automatic key names. User lettering and rotated stamps keep
        // their explicit size and position, including intentional overhangs.
        if legend.is_empty() {
            return;
        }
        let font = if style.font.starts_with("gf_") || style.source()["batch_font"] == true {
            style.font
        } else { "" };
        let main = assets::user_font(self.user_dir, font).unwrap_or_else(assets::builtin_font);
        let mut lines: Vec<_> = legend.split('\n').map(|s| Line::shape(s, &main, size)).collect();
        if self.canvas.surface_bounds.is_some() {
            // A pixel face can be a full em wide even on a narrow letter.
            // Measure ink after shaping, including any fallback glyphs.
            let limit = width * 0.84;
            if !font.is_empty() || lines.iter().any(|line| line.width > limit) {
                for line in &mut lines {
                    line.center_ink(size);
                }
                let ink_w = lines.iter().map(|line| line.width).fold(0., f32::max);
                let ink_h = lines.iter().map(|line| line.ascent + line.descent).sum::<f32>();
                let fit = (limit / ink_w.max(1.)).min(height * 0.8 / ink_h.max(1.));
                if fit < 1. {
                    size *= fit;
                    for line in &mut lines {
                        line.width *= fit;
                        line.ascent *= fit;
                        line.descent *= fit;
                        for glyph in &mut line.glyphs {
                            glyph.x *= fit;
                            glyph.y *= fit;
                        }
                    }
                }
            }
        } else if !font.is_empty() && let [line] = lines.as_mut_slice() {
            line.center_ink(size);
        }
        let outline = if style.font.starts_with("gf_")
            && style.text_ink[..3] == [0., 0., 0.]
            && body_color(style)[..3].iter().sum::<f32>() < 1.25
        {
            // A narrow light underprint keeps black type legible on charcoal caps.
            Some(((size * 0.095).max(1.), [1., 0.98, 0.91, 0.86]))
        } else if style.unstyled {
            None
        } else if style.crystal {
            Some((1.0, [1.0, 1.0, 1.0, 0.48]))
        } else if self.canvas.surface_bounds.is_some() {
            None
        } else {
            Some((2.0, [0.0, 0.0, 0.0, 0.55]))
        };
        self.paint_lines(
            lines,
            TextBox {
                origin,
                size: [width, height],
                rotation: 0.0,
                grows: false,
            },
            TextStyle {
                font,
                size,
                fill,
                outline,
                gradient: style.text_gradient,
                shadow: style.crystal,
            },
        );
    }

    fn unique(&mut self, style: &KeycapStyle<'_>) {
        let [w, h] = [style.font_source_w.max(1.0), style.font_source_h.max(1.0)];
        let (center, scale) = self.placement([w, h], [style.font_x, style.font_y], false);
        let mut text_style = TextStyle::custom(
            style.font,
            style.font_size * scale,
            style.text_ink,
            style.hollow,
        );
        text_style.gradient = style.text_gradient;
        self.text(
            style.font_text,
            TextBox::mark(center, text_style.size, 0.0, false),
            text_style,
        );
    }

    fn record(&mut self, record: &Mark<'_>, absolute_cap_position: bool) {
        let (center, scale) = self.record_position(record, absolute_cap_position);
        let mut style = TextStyle::custom(
            record.font,
            record.font_size * scale,
            record.ink,
            record.hollow,
        );
        style.gradient = record.gradient;
        self.text(
            record.text,
            TextBox::mark(
                center,
                style.size,
                record.rotation,
                record.centered_rotation,
            ),
            style,
        );
    }

    fn stamp(&mut self, record: &Mark<'_>) {
        let (center, scale) = self.record_position(record, false);
        let size = [(28.0 * scale).max(18.0), (24.0 * scale).max(16.0)];
        let origin = [center[0] - size[0] * 0.5, center[1] - size[1] * 0.5];
        let rotation = record.rotation;
        let mut fill = record.color.unwrap_or(WHITE);
        fill[3] = 0.82;
        let rect = Rect {
            left: 0.0,
            top: 0.0,
            right: size[0],
            bottom: size[1],
        };
        self.canvas
            .paint(Transform::new(origin, rotation), rect.inset(-1.0), |p| {
                let outer = rect.inset(0.5).mask(p, 4.5, 1.0);
                let inner = rect.inset(1.0).mask(p, 4.0, 1.0).min(outer);
                let alpha = fill[3] * inner + 0.35 * (outer - inner);
                if alpha <= 0.0 {
                    return [0.0; 4];
                }
                let white = 0.35 * (outer - inner) / alpha;
                [
                    fill[0] + (1.0 - fill[0]) * white,
                    fill[1] + (1.0 - fill[1]) * white,
                    fill[2] + (1.0 - fill[2]) * white,
                    alpha,
                ]
            });
        self.text(
            record.mark,
            TextBox {
                origin,
                size,
                rotation,
                grows: true,
            },
            TextStyle {
                font: "",
                size: (13.0 * scale).round().clamp(8.0, 1024.0),
                fill: [0.06, 0.05, 0.04, 0.95],
                outline: None,
                gradient: None,
                shadow: false,
            },
        );
    }

    fn record_position(&self, record: &Mark<'_>, absolute_cap_position: bool) -> ([f32; 2], f32) {
        let w = record.source_w.unwrap_or(74.0).max(1.0);
        let h = record.source_h.unwrap_or(74.0).max(1.0);
        self.placement(
            [w, h],
            [record.x.unwrap_or(w * 0.5), record.y.unwrap_or(h * 0.5)],
            absolute_cap_position,
        )
    }

    fn placement(
        &self,
        [w, h]: [f32; 2],
        [x, y]: [f32; 2],
        absolute_cap_position: bool,
    ) -> ([f32; 2], f32) {
        let [width, height] = self.canvas.size();
        let sx = width / w;
        let sy = height / h;
        let center = match self.canvas.surface_bounds {
            // Old marks used nearly the whole sprite. Keep their relative placement on the face.
            Some(face) if !absolute_cap_position => [
                face.left + (x / w) * (face.right - face.left),
                face.top + (y / h) * (face.bottom - face.top),
            ],
            _ => [x * sx, y * sy],
        };
        (center, sx.min(sy))
    }

    fn text(&mut self, text: &str, area: TextBox, style: TextStyle<'_>) {
        if text.is_empty() {
            return;
        }
        let main =
            assets::user_font(self.user_dir, style.font).unwrap_or_else(assets::builtin_font);
        let mut lines: Vec<_> = text
            .split('\n')
            .map(|line| Line::shape(line, &main, style.size))
            .collect();
        // Display typefaces have very different line gaps. Centre their ink
        // around the chosen stamp point. Keep legacy font coordinates intact.
        if style.font.starts_with("gf_")
            && let [line] = lines.as_mut_slice()
        {
            line.center_ink(style.size);
        }
        self.paint_lines(lines, area, style);
    }

    fn paint_lines(&mut self, lines: Vec<Line>, area: TextBox, style: TextStyle<'_>) {
        let height: f32 = lines.iter().map(|line| line.ascent + line.descent).sum();
        let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
        let [mut box_w, mut box_h] = area.size;
        if area.grows && !style.font.starts_with("gf_") {
            box_w = box_w.max(width);
            box_h = box_h.max(height);
        }
        let gradient = style.gradient.map(|(a, b, angle)| {
            let (sin, cos) = angle.sin_cos();
            let length = (width * cos.abs() + height * sin.abs()).max(1.);
            move |x: f32, y: f32| {
                let t = 0.5 + ((x - box_w * 0.5) * cos + (y - box_h * 0.5) * sin) / length;
                crate::mix(a, b, t.clamp(0., 1.))
            }
        });
        let mut top = ((box_h - height) * 0.5).floor();
        let transform = Transform::new(area.origin, area.rotation);
        SCALER.with_borrow_mut(|scaler| {
            for line in lines {
                let left = if self.canvas.workbench {
                    ((box_w - line.width) * 0.5).floor()
                } else {
                    ((box_w - line.width) * 0.5).floor().max(0.0)
                };
                let y = top + line.ascent;
                for (stroke, fill, dy) in [
                    style.shadow.then_some((0.0, [0.0, 0.0, 0.0, 0.20], 1.0)),
                    style.outline.map(|(stroke, color)| (stroke, color, 0.0)),
                    Some((0.0, style.fill, 0.0)),
                ]
                .into_iter()
                .flatten()
                {
                    for glyph in &line.glyphs {
                        let position = [left + glyph.x, y - glyph.y + dy];
                        if let Some(image) = glyph.raster(scaler, style.size, stroke, position) {
                            self.glyph(transform, position, &image, fill, gradient.as_ref());
                        }
                    }
                }
                top += line.ascent + line.descent;
            }
        });
    }

    fn glyph(
        &mut self,
        transform: Transform,
        [x, y]: [f32; 2],
        image: &Image,
        color: Color,
        gradient: Option<&impl Fn(f32, f32) -> Color>,
    ) {
        let left = x.floor() + image.placement.left as f32;
        let top = y.floor() - image.placement.top as f32;
        let w = image.placement.width as i32;
        let h = image.placement.height as i32;
        let rect = Rect {
            left,
            top,
            right: left + w as f32,
            bottom: top + h as f32,
        };
        self.canvas.paint(transform, rect.inset(-0.5), |[x, y]| {
            let color = if let Some(sample) = gradient {
                let [r, g, b, _] = sample(x, y);
                [r, g, b, color[3]]
            } else {
                color
            };
            let xf = x - left - 0.5;
            let yf = y - top - 0.5;
            let (ix, iy) = (xf.floor() as i32, yf.floor() as i32);
            let read = |x: i32, y: i32| -> Color {
                if x < 0 || x >= w || y < 0 || y >= h {
                    return [0.0; 4];
                }
                let i = (y * w + x) as usize;
                if image.content == Content::Color {
                    let px = &image.data[i * 4..i * 4 + 4];
                    let alpha = f32::from(px[3]) / 255.0;
                    return [
                        f32::from(px[0]) / 255.0 * alpha,
                        f32::from(px[1]) / 255.0 * alpha,
                        f32::from(px[2]) / 255.0 * alpha,
                        alpha,
                    ];
                }
                let alpha = f32::from(image.data[i]) / 255.0;
                [color[0] * alpha, color[1] * alpha, color[2] * alpha, alpha]
            };
            let t = xf.fract().rem_euclid(1.0);
            let u = yf.fract().rem_euclid(1.0);
            let upper = crate::mix(read(ix, iy), read(ix + 1, iy), t);
            let lower = crate::mix(read(ix, iy + 1), read(ix + 1, iy + 1), t);
            let [r, g, b, alpha] = crate::mix(upper, lower, u);
            if alpha <= 0.0 {
                return [0.0; 4];
            }
            [r / alpha, g / alpha, b / alpha, alpha * color[3]]
        });
    }
}

impl TextStyle<'_> {
    fn custom(font: &str, size: f32, mut fill: Color, hollow: bool) -> TextStyle<'_> {
        let outline = hollow.then_some((2.0, fill));
        if hollow {
            fill[3] *= 0.16;
        }
        TextStyle {
            font,
            size: size.round().clamp(10.0, 1024.0),
            fill,
            outline,
            gradient: None,
            shadow: false,
        }
    }
}

impl TextBox {
    fn mark(center: [f32; 2], size: f32, rotation: f32, centered: bool) -> Self {
        let size = [(size + 14.0).max(28.0), (size + 12.0).max(28.0)];
        // Older records rotate from the top left. Newly edited glyphs turn
        // about their own anchor so the group center stays under the dial.
        let (sin, cos) = if centered {
            rotation.sin_cos()
        } else {
            (0., 1.)
        };
        let origin = [
            center[0] - (size[0] * cos - size[1] * sin) * 0.5,
            center[1] - (size[0] * sin + size[1] * cos) * 0.5,
        ];
        Self {
            origin,
            size,
            rotation,
            grows: !centered,
        }
    }
}

struct Line {
    glyphs: Vec<Glyph>,
    width: f32,
    ascent: f32,
    descent: f32,
}

impl Line {
    fn center_ink(&mut self, size: f32) {
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut top = f32::NEG_INFINITY;
        let mut bottom = f32::INFINITY;
        for glyph in &mut self.glyphs {
            let Some(face) = Face::from_slice(&glyph.font.bytes, 0) else {
                continue;
            };
            let Some(b) = face.glyph_bounding_box(rustybuzz::ttf_parser::GlyphId(glyph.id)) else {
                continue;
            };
            let s = size / face.units_per_em() as f32;
            glyph.center = (f32::from(b.x_min) + f32::from(b.x_max)) * 0.5 * s;
            left = left.min(glyph.x + f32::from(b.x_min) * s);
            right = right.max(glyph.x + f32::from(b.x_max) * s);
            top = top.max(glyph.y + f32::from(b.y_max) * s);
            bottom = bottom.min(glyph.y + f32::from(b.y_min) * s);
        }
        if right > left && top > bottom {
            for glyph in &mut self.glyphs {
                glyph.x -= left;
            }
            self.width = right - left;
            self.ascent = top;
            self.descent = -bottom;
        }
    }

    fn shape(text: &str, main: &Arc<Font>, size: f32) -> Self {
        let builtin = assets::builtin_font();
        let metrics = main.as_ref().as_ref().metrics(&[]).scale(size);
        let mut line = Self {
            glyphs: Vec::new(),
            width: 0.0,
            ascent: metrics.ascent.ceil(),
            descent: metrics.descent.ceil(),
        };
        let bidi = BidiInfo::new(text, None);
        for paragraph in &bidi.paragraphs {
            let (levels, visual_runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for range in visual_runs {
                let rtl = levels[range.start].is_rtl();
                let text = &text[range];
                let preferred = main.as_ref().as_ref().charmap();
                let default = builtin.as_ref().as_ref().charmap();
                let mut runs: Vec<(Arc<Font>, &str)> = Vec::new();
                let mut start = 0;
                let mut last = Arc::clone(main);
                for (index, ch) in text.char_indices() {
                    let font = if preferred.map(ch) != 0
                        || ch.is_control()
                        || ch == '\u{200d}'
                        || matches!(ch, '\u{fe0e}' | '\u{fe0f}')
                    {
                        Arc::clone(main)
                    } else if default.map(ch) != 0 {
                        Arc::clone(&builtin)
                    } else {
                        assets::system_fallback(ch).unwrap_or_else(|| Arc::clone(main))
                    };
                    if !Arc::ptr_eq(&last, &font) {
                        if start < index {
                            runs.push((last, &text[start..index]));
                        }
                        start = index;
                        last = font;
                    }
                }
                runs.push((last, &text[start..]));
                if rtl {
                    runs.reverse();
                }
                for (font, text) in runs {
                    line.shape_run(text, font, size, rtl);
                }
            }
        }
        line
    }

    fn shape_run(&mut self, text: &str, font: Arc<Font>, size: f32, rtl: bool) {
        let Some(face) = Face::from_slice(&font.bytes, 0) else {
            return;
        };
        let metrics = font.as_ref().as_ref().metrics(&[]).scale(size);
        self.ascent = self.ascent.max(metrics.ascent.ceil());
        self.descent = self.descent.max(metrics.descent.ceil());
        let factor = size / face.units_per_em() as f32;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&face, &[], buffer);
        for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            self.glyphs.push(Glyph {
                font: Arc::clone(&font),
                center: 0.,
                id: info.glyph_id as u16,
                x: self.width + pos.x_offset as f32 * factor,
                y: pos.y_offset as f32 * factor,
            });
            self.width += pos.x_advance as f32 * factor;
        }
    }
}

struct Glyph {
    font: Arc<Font>,
    center: f32,
    id: u16,
    x: f32,
    y: f32,
}

impl Glyph {
    fn raster(
        &self,
        cache: &mut ScaleContext,
        size: f32,
        outline: f32,
        [x, y]: [f32; 2],
    ) -> Option<Image> {
        let mut scaler = cache
            .builder(self.font.as_ref().as_ref())
            .size(size)
            .hint(true)
            .build();
        let sources = [
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ];
        let mut render = Render::new(if outline > 0.0 {
            &sources[2..]
        } else {
            &sources
        });
        render.offset(Vector::new(x - x.floor(), -(y - y.floor())));
        if outline > 0.0 {
            // Godot passes outline_size * 16 in FreeType's 26.6 radius units.
            // Zeno takes the full stroke width in pixels.
            let mut stroke = Stroke::new(outline * 0.5);
            stroke.join = Join::Round;
            render.style(stroke);
        }
        render.render(&mut scaler, self.id)
    }
}
