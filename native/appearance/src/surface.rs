use keycap_spec::{BaseMaterial, KeycapStyle, SpecialKind};

use crate::{Color, WHITE, face::Rect, mix, over, smooth};

#[derive(Clone, Copy)]
pub(crate) struct Shape {
    skirt: Round,
    wall: Round,
    bevel: Round,
    top: Round,
    unit: f32,
    flat: bool,
}

#[derive(Clone, Copy)]
struct Round {
    rect: Rect,
    radius: f32,
}

impl Round {
    fn coverage(self, point: [f32; 2]) -> f32 {
        (0.5 - self.distance(point)).clamp(0.0, 1.0)
    }

    fn distance(self, [x, y]: [f32; 2]) -> f32 {
        let dx = (self.rect.left + self.radius - x).max(x - self.rect.right + self.radius);
        let dy = (self.rect.top + self.radius - y).max(y - self.rect.bottom + self.radius);
        let outside = [dx.max(0.0), dy.max(0.0)];
        outside[0].hypot(outside[1]) + dx.max(dy).min(0.0) - self.radius
    }
}

impl Shape {
    pub fn new(width: u32, height: u32, flat: bool) -> Self {
        let unit = width.min(height) as f32;
        let round = |[left, top, right, bottom]: [f32; 4], radius: f32| Round {
            rect: Rect {
                left: left * unit,
                top: top * unit,
                right: width as f32 - right * unit,
                bottom: height as f32 - bottom * unit,
            },
            radius: radius * unit,
        };
        let [skirt, wall, bevel, top] = if flat {
            [
                round([0.025, 0.031, 0.025, 0.028], 0.098),
                round([0.024, 0.019, 0.024, 0.050], 0.096),
                round([0.031, 0.022, 0.033, 0.095], 0.089),
                round(keycap_spec::face_insets(true), 0.075),
            ]
        } else {
            [
                round([0.018, 0.070, 0.018, 0.025], 0.118),
                round([0.014, 0.049, 0.014, 0.060], 0.116),
                round([0.087, 0.022, 0.087, 0.193], 0.102),
                round(keycap_spec::face_insets(false), 0.082),
            ]
        };
        Self {
            skirt,
            wall,
            bevel,
            top,
            unit,
            flat,
        }
    }

    pub fn face(self) -> (Rect, f32) {
        (self.top.rect, self.top.radius)
    }

    pub fn draw(self, style: &KeycapStyle<'_>, width: u32, height: u32) -> Vec<Color> {
        let tint = body_color(style);
        let material = style.material.base();
        let strength = style.tint_strength.clamp(0.0, 1.0);
        let glass_tint = mix([0.88, 0.96, 1.0, 1.0], tint, strength);
        let glass_alpha = style.body_alpha.clamp(0.0, 0.95);
        let rim_alpha = style.edge_alpha.clamp(0.0, 1.0);
        let highlight = style.highlight_amount.clamp(0.0, 1.0);
        let fog = style.fog_amount.clamp(0.0, 1.0);
        (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let point = [x as f32 + 0.5, y as f32 + 0.5];
                    let skirt = self.skirt.coverage(point);
                    let wall = self.wall.coverage(point);
                    let bevel = self.bevel.coverage(point);
                    let face_distance = self.top.distance(point);
                    let face = (0.5 - face_distance).clamp(0.0, 1.0);
                    let mask = skirt.max(wall).max(bevel);
                    if mask == 0.0 {
                        return [0.0; 4];
                    }

                    let [px, py] = point;
                    let lip = self.lighting(self.bevel.rect, point);
                    let shade = self.lighting(self.wall.rect, point);
                    let [top, bottom] = [self.top.rect.top, self.top.rect.bottom];
                    let row = ((py - top) / (bottom - top)).clamp(0.0, 1.0);
                    let grain = grain(x, y);
                    let dish = if self.flat { 0.021 } else { 0.089 };
                    let shoulder = 1.0 - smooth(0.0, self.unit * 0.151, -face_distance);
                    let dish_shadow = 4.0 * row * (1.0 - row);
                    let texture = match material {
                        BaseMaterial::Frosted => grain * 0.036,
                        BaseMaterial::Metal => {
                            (grain * 0.023)
                                + (0.5 - (y % 3) as f32 / 2.0) * 0.016
                                + (1.0 - smooth(0.03, 0.20, (row - 0.32).abs())) * 0.055
                        }
                        BaseMaterial::Wood => {
                            let wave = py * 0.69 + (px * 0.044 + py * 0.025).sin() * 2.8;
                            (wave.sin() * 0.018) + (wave.mul_add(0.67, 1.0).sin() * 0.033)
                        }
                        BaseMaterial::Ceramic => grain * 0.009,
                        BaseMaterial::Special(SpecialKind::Yarn | SpecialKind::Lace) => {
                            grain * 0.046 + ((x ^ y) % 3) as f32 * 0.016 - 0.016
                        }
                        _ => grain * 0.020,
                    };
                    if style.crystal {
                        let glaze = bevel * (1.0 - face) * highlight;
                        let haze = (grain * fog * 0.15 + shoulder * 0.062) * face;
                        let edge = mask - face * 0.76;
                        let glass = tone(glass_tint, 0.02 + shade * 0.07 + haze);
                        let base = [
                            glass[0],
                            glass[1],
                            glass[2],
                            (glass_alpha * mask + edge * rim_alpha * 0.78).min(0.95),
                        ];
                        return over(base, [1.0, 1.0, 1.0, glaze * (0.26 + lip * 0.21)]);
                    }

                    // Same taper on every key. Only the straight sections grow on a long key.
                    let skirt_color = tone(tint, -0.41 + shade * 0.07);
                    let side = tone(tint, -0.25 + shade * 0.14 + texture * 0.35);
                    let rim = tone(tint, 0.20 + lip * 0.23);
                    let face_color = tone(
                        tint,
                        0.031 + shoulder * (0.035 - lip * 0.054) - dish * dish_shadow + texture,
                    );
                    let color = mix(
                        mix(mix(skirt_color, side, wall), rim, bevel),
                        face_color,
                        face,
                    );
                    [color[0], color[1], color[2], mask * tint[3]]
                })
            })
            .collect()
    }

    pub fn draw_3d(self, style: &KeycapStyle<'_>, width: u32, height: u32) -> Vec<Color> {
        let tint = body_color(style);
        let material = style.material.base();
        let strength = style.tint_strength.clamp(0.0, 1.0);
        let glass_tint = mix([0.88, 0.96, 1.0, 1.0], tint, strength);
        let glass_alpha = style.body_alpha.clamp(0.0, 0.95);
        let rim_alpha = style.edge_alpha.clamp(0.0, 1.0);
        let highlight = style.highlight_amount.clamp(0.0, 1.0);
        let fog = style.fog_amount.clamp(0.0, 1.0);
        let aspect = (width as f32 / height.max(1) as f32).max(1.0);
        let shadow_shift = [self.unit * 0.012, self.unit * 0.024];
        let shadow_blur = (self.unit * 0.048).max(1.6);
        let [lx, ly, lz] = [-0.50_f32, -0.72_f32, 0.48_f32];
        let face_w = (self.top.rect.right - self.top.rect.left).max(1.0);
        let face_h = (self.top.rect.bottom - self.top.rect.top).max(1.0);

        (0..height)
            .flat_map(|y| {
                (0..width).map(move |x| {
                    let point = [x as f32 + 0.5, y as f32 + 0.5];
                    let skirt_dist = self.skirt.distance(point);
                    let skirt = (0.5 - skirt_dist).clamp(0.0, 1.0);
                    let wall = self.wall.coverage(point);
                    let bevel = self.bevel.coverage(point);
                    let face_distance = self.top.distance(point);
                    let face = (0.5 - face_distance).clamp(0.0, 1.0);
                    let mask = skirt.max(wall).max(bevel);

                    // Soft studio contact shadow underneath the keycap skirt.
                    let s_dist = self
                        .skirt
                        .distance([point[0] - shadow_shift[0], point[1] - shadow_shift[1]]);
                    let shadow_a = if s_dist > -shadow_blur {
                        let t = (1.0 - (s_dist / shadow_blur).clamp(0.0, 1.0)).powi(2);
                        t * if style.crystal { 0.16 } else { 0.24 }
                    } else {
                        0.0
                    };
                    let shadow_col = if style.crystal {
                        [
                            glass_tint[0] * 0.35,
                            glass_tint[1] * 0.40,
                            glass_tint[2] * 0.46,
                            shadow_a,
                        ]
                    } else {
                        [0.10, 0.12, 0.14, shadow_a]
                    };

                    if mask <= 0.0 {
                        return shadow_col;
                    }

                    let [px, py] = point;
                    let lip = self.lighting(self.bevel.rect, point);
                    let shade = self.lighting(self.wall.rect, point);
                    let u = ((px - self.top.rect.left) / face_w).clamp(0.0, 1.0);
                    let v = ((py - self.top.rect.top) / face_h).clamp(0.0, 1.0);
                    let grain = grain(x, y);

                    // 2D concave spherical/cylindrical dish normal for realistic molded PBT feel.
                    let dish_x = (2.0 * u - 1.0) / (aspect.sqrt().min(2.2));
                    let dish_y = 2.0 * v - 1.0;
                    let dish_depth = if self.flat { 0.09 } else { 0.36 };
                    let nx = dish_x * dish_depth;
                    let ny = dish_y * dish_depth;
                    let inv_len = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
                    let ndotl = (nx * lx + ny * ly + lz) * inv_len;
                    let dish_light = (ndotl - lz) * if self.flat { 0.18 } else { 0.42 };
                    let center_cup = (1.0 - (dish_x * dish_x * 0.65 + dish_y * dish_y).min(1.0))
                        * if self.flat { 0.015 } else { 0.068 };

                    // Smooth bevel shoulder specular highlight.
                    let shoulder = 1.0 - smooth(0.0, self.unit * 0.14, -face_distance);
                    let bevel_band = bevel * (1.0 - face);
                    let spec_power = match material {
                        BaseMaterial::Metal => 0.30,
                        BaseMaterial::Ceramic => 0.16,
                        BaseMaterial::Wood => 0.09,
                        _ => 0.18,
                    };
                    let bevel_spec = bevel_band * (0.28 + lip * 0.55).clamp(0.0, 1.0) * spec_power;

                    let texture = match material {
                        BaseMaterial::Frosted => grain * 0.042,
                        BaseMaterial::Metal => {
                            let brushed = (grain * 0.020)
                                + (((y as f32 * 1.15).sin()) * 0.018)
                                + (1.0 - smooth(0.02, 0.22, ((u * 0.35 + v * 0.65) - 0.36).abs()))
                                    * 0.11;
                            brushed
                        }
                        BaseMaterial::Wood => {
                            let wave = py * 0.62 + (px * 0.042 + py * 0.022).sin() * 3.1;
                            (wave.sin() * 0.022) + (wave.mul_add(0.67, 1.0).sin() * 0.038)
                        }
                        BaseMaterial::Ceramic => grain * 0.014,
                        BaseMaterial::Special(SpecialKind::Yarn | SpecialKind::Lace) => {
                            grain * 0.048 + ((x ^ y) % 3) as f32 * 0.016 - 0.016
                        }
                        _ => grain * 0.018,
                    };

                    let cap_pixel = if style.crystal {
                        let glaze = bevel_band * highlight;
                        let haze = (grain * fog * 0.14 + shoulder * 0.07) * face;
                        let edge = mask - face * 0.74;
                        let diag_glint = face
                            * (1.0 - smooth(0.0, 0.18, ((u + v) * 0.5 - 0.26).abs()))
                            * (0.10 + highlight * 0.12);
                        let glass = tone(glass_tint, 0.03 + shade * 0.09 + dish_light * 0.35 + haze);
                        let base = [
                            glass[0],
                            glass[1],
                            glass[2],
                            (glass_alpha * mask + edge * rim_alpha * 0.80).min(0.95),
                        ];
                        over(base, [1.0, 1.0, 1.0, glaze * (0.30 + lip * 0.24) + diag_glint])
                    } else {
                        // Deep contact AO along bottom skirt + sculpted side walls + concave face.
                        let ao_skirt = 1.0 - smooth(0.0, self.unit * 0.08, -skirt_dist);
                        let skirt_color = tone(tint, -0.44 + shade * 0.09 - ao_skirt * 0.10);
                        let side_top = (1.0 - smooth(0.0, self.unit * 0.26, py - self.wall.rect.top)) * 0.12;
                        let side_bottom =
                            (1.0 - smooth(0.0, self.unit * 0.32, self.wall.rect.bottom - py)) * 0.14;
                        let side = tone(
                            tint,
                            -0.22 + shade * 0.18 + side_top - side_bottom + texture * 0.45,
                        );
                        let rim = tone(tint, 0.16 + lip * 0.26 + bevel_spec);
                        let face_color = tone(
                            tint,
                            0.042 + dish_light - center_cup
                                + shoulder * (0.045 + lip * 0.035)
                                + texture,
                        );
                        let color = mix(
                            mix(mix(skirt_color, side, wall), rim, bevel),
                            face_color,
                            face,
                        );
                        [color[0], color[1], color[2], mask * tint[3]]
                    };

                    if shadow_a > 0.001 && cap_pixel[3] < 0.999 {
                        over(shadow_col, cap_pixel)
                    } else {
                        cap_pixel
                    }
                })
            })
            .collect()
    }

    fn lighting(self, rect: Rect, [x, y]: [f32; 2]) -> f32 {
        let scale = self.unit * 0.29;
        let top = 1.0 - smooth(0.0, scale, y - rect.top);
        let bottom = 1.0 - smooth(0.0, scale, rect.bottom - y);
        let left = 1.0 - smooth(0.0, scale, x - rect.left);
        let right = 1.0 - smooth(0.0, scale, rect.right - x);
        top * 0.64 - bottom * 0.64 + left * 0.23 - right * 0.23
    }
}

pub(crate) fn is_flat(style: &KeycapStyle<'_>) -> bool {
    matches!(
        style.source()["profile"].as_str(),
        Some("flat" | "membrane")
    )
}

pub(crate) fn body_color(style: &KeycapStyle<'_>) -> Color {
    if style.crystal {
        return style.color.unwrap_or(style.body_tint);
    }
    style.color.unwrap_or(match style.material.base() {
        BaseMaterial::Frosted => [0.87, 0.89, 0.90, 1.0],
        BaseMaterial::Metal => [0.70, 0.74, 0.77, 1.0],
        BaseMaterial::Wood => [0.67, 0.48, 0.34, 1.0],
        BaseMaterial::Ceramic => [0.90, 0.91, 0.93, 1.0],
        _ => [0.943, 0.916, 0.859, 1.0],
    })
}

fn grain(x: u32, y: u32) -> f32 {
    let n = x
        .wrapping_mul(374761393)
        .wrapping_add(y.wrapping_mul(668265263));
    let n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((n ^ (n >> 16)) & 255) as f32 / 255.0 - 0.5
}

fn tone(tint: Color, light: f32) -> Color {
    if light >= 0.0 {
        mix(tint, WHITE, light)
    } else {
        mix(tint, [0.15, 0.14, 0.13, 1.0], -light)
    }
}
