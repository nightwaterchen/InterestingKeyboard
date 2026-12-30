use crate::{
    gpu::{self, DrawCap, FORMAT, Finish, Gpu, Target},
    input::{Key, Keys},
    pet::{self, Head, View},
    physics::{Body, V, World},
    projection::Projection,
    sprites::{Pixels, Sprites},
};
use keycap_spec::KeycapStyle;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Write},
    sync::Arc,
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{DXGI_STATUS_OCCLUDED, HWND, S_OK},
        Graphics::{
            Direct3D11::ID3D11Device,
            DirectComposition::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result as WinResult},
};

fn checked<T>(result: WinResult<T>) -> io::Result<T> {
    result.map_err(|error| io::Error::other(error.to_string()))
}

#[cfg(test)]
#[path = "pet/visual_tests.rs"]
mod pet_visual_tests;
#[cfg(test)]
mod review;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{f32::consts::PI, path::Path};

    #[test]
    fn the_first_impact_never_turns_a_spoken_face() {
        use crate::physics::{Direction, STEP};
        let now = Instant::now();
        let mut world = World::new(1200, 900, V::default(), vec![]);
        let style = crate::speech::letter_style("读");
        let material = KeycapStyle::from(&style).material.physics();
        world.spawn(1, (96, 96), Direction::Down, 1., 1., material, now);
        world.walls = true;
        world.bodies[0].position = V::new(450., 600.);
        world.bodies[0].mark_spoken(V::new(0., 1.));
        let mut roll = Roll::new(&world.bodies[0]);
        let front = orientation(0., 0., 0.);
        let mut seen = [false; 3];
        for tick in 1..=240 {
            world.step();
            let body = &world.bodies[0];
            roll.interpolate(body, now + STEP * tick, 0.6);
            let hits = body.letter.as_ref().unwrap().impacts() as usize;
            if hits < 2 {
                assert_eq!(roll.rows, front);
                seen[hits] = true;
            } else if roll.rows != front {
                seen[2] = true;
                break;
            }
        }
        assert_eq!(seen, [true; 3]);
    }

    #[test]
    fn offscreen_shows_face_side_and_socket_with_alpha() {
        let device = gpu::device().unwrap();
        let size = [720, 360];
        let raw = [
            json!({"material":"ice","color":"#63bcd7","body_alpha":0.34,
                "font_mode":"unique","font_text":"A","text_color":"#ff28b7","font_size":41}),
            json!({"material":"opaque","profile":"flat","color":"#df973b",
                "font_mode":"unique","font_text":"B","text_color":"#ff28b7","font_size":41}),
        ];
        let dimensions = [(130, 130), (214, 122)];
        let sprites = std::array::from_fn::<_, 2, _>(|i| {
            let style = KeycapStyle::from(&raw[i]);
            let (w, h) = dimensions[i];
            let mut pixels = gpu::ink_pixels(&style, "", [w, h], Path::new("."));
            let finish = Finish::new(&style);
            let face = gpu::face_texture(&device, [w, h], &mut pixels, &style, "", Path::new(".")).unwrap();
            Sprite {
                face,
                finish,
                appearance: None,
            }
        });
        let mut caps = Vec::new();
        for (row, (sprite, (w, h))) in sprites.iter().zip(dimensions).enumerate() {
            for (column, angles) in [
                (0.12, -0.16, 0.0),
                (1.2, -0.49, 0.11),
                (PI - 0.22, 0.20, 0.0),
            ]
            .into_iter()
            .enumerate()
            {
                caps.push(DrawCap {
                    constants: constants(
                        V::new(120.0 + 240.0 * column as f32, 90.0 + 180.0 * row as f32),
                        V::new(w as f32, h as f32),
                        orientation(angles.0, angles.1, angles.2),
                        sprite.finish,
                        1.0,
                        caps.len(),
                        size,
                        None,
                    ),
                    face: &sprite.face,
                    flat: sprite.finish.flat,
                });
            }
        }
        let bgra = gpu::capture(&device, size, &caps).unwrap();
        assert_eq!(&bgra[..4], &[0, 0, 0, 0]);
        for row in 0..2 {
            for column in 0..3 {
                let mut area = 0;
                let mut translucent = 0;
                let mut ink = 0;
                let mut min_x = 239;
                let mut max_x = 0;
                for y in 0..180 {
                    for x in 0..240 {
                        let i = ((row * 180 + y) * 720 + column * 240 + x) * 4;
                        let [b, g, r, a]: [u8; 4] = bgra[i..i + 4].try_into().unwrap();
                        assert!(b <= a && g <= a && r <= a);
                        if a > 8 {
                            area += 1;
                            min_x = min_x.min(x);
                            max_x = max_x.max(x);
                            translucent += usize::from(a < 220);
                            ink += usize::from(r > 110 && b > 70 && g.saturating_add(25) < b);
                        }
                    }
                }
                assert!(area > 3000, "view {row}/{column} area {area}");
                assert!(
                    if column == 0 {
                        ink > 50
                    } else if column == 2 {
                        ink == 0
                    } else {
                        true
                    },
                    "view {row}/{column} painted pixels {ink}"
                );
                if row == 0 {
                    assert!(translucent * 2 > area, "view {row}/{column} opaque crystal");
                } else if column != 1 {
                    assert!(max_x - min_x > 180, "wide cap width {}", max_x - min_x);
                    assert!(
                        translucent * 10 < area,
                        "view {row}/{column} too much opaque-cap transparency"
                    );
                }
                eprintln!(
                    "view={row}/{column} area={area} width={} translucent={translucent} ink={ink}",
                    max_x - min_x
                );
            }
        }
        if let Some(path) = std::env::var_os("KEYCAP_OVERLAY_TEST_CAPTURE") {
            std::fs::write(path, bgra).unwrap();
        }
    }

    #[test]
    fn whole_cap_finish_wraps_onto_walls_and_underside() {
        let device = gpu::device().unwrap();
        let size = [720, 180];
        let dir = Path::new(".");
        let render = |seed: Option<u32>| {
            let mut raw = json!({"material":"metal","color":"#999999"});
            if let Some(seed) = seed {
                raw["surface_finish"] = json!({"effect":"metal_anodized", "seed":seed});
            }
            let style = KeycapStyle::from(&raw);
            let finish = Finish::new(&style);
            let mut pixels = gpu::ink_pixels(&style, "X", [144; 2], dir);
            let face = gpu::face_texture(&device, [144; 2], &mut pixels, &style, "X", dir).unwrap();
            let caps = [0.21, PI / 2., PI].into_iter().enumerate().map(|(i, pitch)| DrawCap {
                constants: constants(
                    V::new(120. + 240. * i as f32, 90.), V::new(144., 144.),
                    orientation(pitch, 0., 0.), finish, 1., i, size, None,
                ),
                face: &face,
                flat: finish.flat,
            }).collect::<Vec<_>>();
            gpu::capture(&device, size, &caps).unwrap()
        };
        let plain = render(None);
        let first = render(Some(42));
        let second = render(Some(12345));
        assert!(first == render(Some(42)));
        for comparison in [&plain, &second] {
            let mut changed = [0; 3];
            for (i, (a, b)) in first.chunks_exact(4).zip(comparison.chunks_exact(4)).enumerate() {
                assert_eq!(a[3], b[3]);
                if a[3] > 160 && (0..3).any(|c| a[c].abs_diff(b[c]) > 10) {
                    changed[(i % 720) / 240] += 1;
                }
            }
            assert!(changed.iter().all(|&n| n > 2000), "{changed:?}");
        }
        if let Some(path) = std::env::var_os("KEYCAP_FINISH_TEST_CAPTURE") {
            std::fs::write(path, [plain, first, second].concat()).unwrap();
        }
    }

    #[test]
    fn hidden_composition_target_resizes_and_releases() {
        use crate::{physics::Direction, window::Window};
        use windows_sys::Win32::Foundation::RECT;
        let instance = Window::test_instance();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 280,
            bottom: 180,
        };
        let window = Window::new(instance, rect, true).unwrap();
        let mut renderer = Renderer::new(window.0, 800, 600, false).unwrap();
        let mut world = World::new(800, 600, V::new(120.0, 100.0), Vec::new());
        let style = json!({"material": "ice"});
        let style = KeycapStyle::from(&style);
        let cap = renderer
            .sprite(
                &world,
                &Keys::default(),
                Key::new(65, 0, false),
                "A",
                (108, 108),
                &style,
            )
            .unwrap();
        let now = Instant::now();
        world.spawn(
            cap.sprite,
            cap.size,
            Direction::Up,
            1.0,
            1.0,
            style.material.physics(),
            now,
        );
        renderer.prepare(&world, now);
        for (right, bottom) in [(280, 180), (580, 370), (240, 160)] {
            rect.right = right;
            rect.bottom = bottom;
            renderer
                .configure_canvas(
                    Projection {
                        rect,
                        scale: 1.0,
                        offset: V::default(),
                    },
                    true,
                    [800, 600],
                    V::default(),
                )
                .unwrap();
            assert!(renderer.draw(&world, now, true).unwrap());
            assert!(!window.snapshot().unwrap().1);
        }
        renderer.idle().unwrap();
        assert!(renderer.frame.is_none());
        let mut report = Vec::new();
        renderer.report(&mut report).unwrap();
        assert!(String::from_utf8(report).unwrap().contains("surface=none"));
    }
}

#[derive(Eq, Hash, PartialEq)]
struct Appearance {
    key: Key,
    label: String,
    size: (u32, u32),
    style: String,
}

impl Appearance {
    fn ink_size(&self) -> [u32; 2] {
        let short = self.size.0.min(self.size.1).max(1);
        let factor = (160. / short as f32).clamp(1., 2.);
        [self.size.0, self.size.1].map(|s| (s as f32 * factor).round() as u32)
    }
}

struct Sprite {
    appearance: Option<Arc<Appearance>>,
    face: gpu::FaceTexture,
    finish: Finish,
}

impl Sprite {
    fn mounted(&self, view: View) -> DrawCap<'_> {
        let mut rows = pet::crown_rows(view.pose.yaw);
        pet::roll_rows(&mut rows, view.pose.roll);
        let mut params = constants(
            view.center,
            view.dimensions,
            rows,
            self.finish,
            1.0,
            0,
            view.size,
            None,
        );
        params[5][2] = 0.5 - view.mount_height * pet::ELEVATION.sin() * view.depth_unit();
        DrawCap {
            constants: params,
            face: &self.face,
            flat: self.finish.flat,
        }
    }

    fn flying<'a>(
        &'a self,
        body: &'a Body,
        roll: &Roll,
        now: Instant,
        index: usize,
        size: [u32; 2],
        projection: Option<Projection>,
    ) -> DrawCap<'a> {
        DrawCap {
            constants: roll.constants(body, self.finish, now, index, size, projection),
            face: &self.face,
            flat: self.finish.flat,
        }
    }
}

struct FrameSurface {
    projection: Option<Projection>,
    chain: IDXGISwapChain1,
    target: Target,
    origin: V,
    attached: bool,
}

struct Roll {
    position: V,
    strain: V,
    support: V,
    outline: Option<V>,
    distance: f32,
    shift: V,
    pet_shift: V,
    last_seat: Option<Instant>,
    tilt_bias: V,
    contact: [f32; 4],
    rows: [[f32; 3]; 3],
    start: Option<Takeoff>,
    scale: f32,
}

struct Takeoff {
    at: Instant,
    roll: f32,
    yaw: f32,
    scale: f32,
}

impl Roll {
    fn new(body: &Body) -> Self {
        Self {
            position: body.position,
            strain: body.deformation_scale(),
            support: body.extent(),
            outline: None,
            distance: 0.0,
            shift: V::default(),
            pet_shift: V::default(),
            last_seat: None,
            tilt_bias: V::default(),
            contact: [0.; 4],
            rows: [[0.0; 3]; 3],
            start: None,
            scale: 1.,
        }
    }

    #[cfg(test)]
    fn follow(&mut self, body: &Body, now: Instant) {
        self.interpolate(body, now, 1.);
    }

    fn interpolate(&mut self, body: &Body, now: Instant, phase: f32) {
        let (from, rotation) = body.previous.unwrap_or((body.position, body.angle));
        let current = from + (body.position - from) * phase;
        let angle = rotation + (body.angle - rotation) * phase;
        let mut movement = current - self.position;
        self.position = current;
        let (strain, support) = body.render_shape(phase);
        let unit = body.width.min(body.height).max(1.);
        if strain.y != self.strain.y
            && matches!(
                body.material_kind(),
                keycap_spec::SpecialKind::Yarn | keycap_spec::SpecialKind::Lace
            )
        {
            // A recovering sidewall raises the center without rolling the
            // cap across the desk. Keep tangential travel and free tumble.
            let tangent = body.strain_axis();
            let normal = V::new(-tangent.y, tangent.x);
            let rise = (strain.y - self.strain.y).abs() * unit * 0.5;
            let travel = movement.x * normal.x + movement.y * normal.y;
            movement = movement - normal * travel.clamp(-rise, rise);
        }
        self.strain = strain;
        self.support = support;
        self.distance += movement.x.hypot(movement.y) / unit;
        let hash = body.id.wrapping_mul(0x9e37_79b9);
        let varying = (hash & 127) as f32 / 127.0;
        let mut pitch = self.distance * (0.73 + varying * 0.67) + (varying - 0.5) * 0.44;
        let mut yaw =
            self.distance * (0.42 + varying * 0.52) * if hash & 128 == 0 { -1.0 } else { 1.0 }
                + (0.5 - varying) * 0.65;
        if let Some(letter) = &body.letter {
            if letter.impacts() < 2 {
                self.distance = 0.;
                self.rows = orientation(0., 0., 0.);
                return;
            }
            pitch *= letter.turn();
            yaw *= letter.turn();
        }
        if body.is_lace() {
            // A little drift on top of the same 3D tumble as other keycaps.
            pitch += 0.24 * (body.flutter * 0.91 + varying).sin() * body.airflow;
            yaw += 0.17 * (body.flutter * 0.68 + 2. * varying).cos() * body.airflow;
        }
        // A level edge in the solver can still show one corner in 3D. Turn
        // the supporting face down, keeping its new orientation on lift-off.
        if body.resting_on_pet
            && let Some(last) = self.last_seat
        {
            let dt = now.saturating_duration_since(last).as_secs_f32();
            let (tilt, bias) = if body.axes[0].y.abs() < 0.5 {
                (pitch, &mut self.tilt_bias.x)
            } else {
                (yaw, &mut self.tilt_bias.y)
            };
            let current = tilt + *bias;
            let pi = std::f32::consts::PI;
            let error = (current / pi).round() * pi - current;
            *bias += (error * 14.).clamp(-6., 6.) * dt.min(1. / 14.);
        }
        pitch += self.tilt_bias.x;
        yaw += self.tilt_bias.y;
        if let Some(start) = &self.start {
            // Begin with the mounted cap's true basis and pixel size. Spin into the
            // existing flight without a second cap, a dissolve or a physics change.
            let t = (now.saturating_duration_since(start.at).as_secs_f32()
                / pet::BARE.as_secs_f32())
            .min(1.);
            let t = t * t * (3. - 2. * t);
            let k = 1. - t;
            self.scale = 1. + k * (start.scale - 1.);
            self.rows = orientation(
                k * (pet::ELEVATION - std::f32::consts::FRAC_PI_2) + t * pitch,
                t * yaw,
                angle,
            );
            let (s, c) = (k * start.yaw).sin_cos();
            for row in &mut self.rows {
                (row[0], row[1]) = (row[0] * c + row[1] * s, row[1] * c - row[0] * s);
            }
            pet::roll_rows(&mut self.rows, k * start.roll);
            if t >= 1. {
                self.start = None;
            }
        } else {
            self.rows = orientation(pitch, yaw, angle);
        }
    }

    // Swapping a spacebar for a bare stem changes the support instantly.
    // Limit only the projected contact offset, never the physical trajectory.
    fn pet_offset(&mut self, dt: f32, unit: f32, target: V) -> V {
        let limit = unit * 1.75 * dt;
        let delta = target - self.pet_shift;
        let distance = delta.x.hypot(delta.y);
        self.pet_shift = if distance > limit {
            self.pet_shift + delta * (limit / distance)
        } else {
            target
        };
        self.pet_shift
    }

    /// The rigid solver keeps the accepted 2D mass trajectories. Seat the
    /// projected shell at the contact plane as the cap tumbles onto its side.
    fn seat(&mut self, world: &World, body: &Body, finish: Finish, now: Instant) {
        // Include the first frame after a zero offset or a gap in contact.
        let dt = self
            .last_seat
            .replace(now)
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32());
        self.contact = [0.; 4];
        self.outline = None;
        self.shift = V::default();
        let soft = matches!(finish.material[0] as u32, 6..=8);
        let ground = world.bounds_for(body);
        let unit = body.width.min(body.height);
        let pet = world.pet_for(body).and_then(|(parts, strength)| {
            body.pet_contact(parts, self.position, unit * 0.48)
                .map(|mut hit| {
                    if soft {
                        let delta = self.support - body.extent();
                        let change = delta.x * hit.normal.x.abs() + delta.y * hit.normal.y.abs();
                        hit.reach += change;
                        hit.gap -= change;
                    }
                    (hit, strength)
                })
        });
        if !soft && ground.is_none() && pet.is_none() {
            if self.pet_shift != V::default() {
                self.shift = self.pet_offset(dt, unit, V::default());
            }
            return;
        }
        let wall = ground.unwrap_or(crate::physics::Ground {
            left: -1e6,
            right: 1e6,
            top: -1e6,
            floor: 1e6,
        });
        let p = self.position;
        let e = self.support;
        let band = unit * 0.76;
        let fade = |gap: f32| {
            let t = (1. - gap / band).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let mut near = [
            fade(p.x - wall.left - e.x),
            fade(wall.right - p.x - e.x),
            fade(p.y - wall.top - e.y),
            fade(wall.floor - p.y - e.y),
        ];
        let mut approach = |other: &Body| {
            let delta = other.position - p;
            let ext = other.extent() + e;
            let gx = delta.x.abs() - ext.x;
            let gy = delta.y.abs() - ext.y;
            if gx > band || gy > band {
                return;
            }
            let (side, gap, cross) = if gx > gy {
                (usize::from(delta.x > 0.), gx, gy)
            } else {
                (2 + usize::from(delta.y > 0.), gy, gx)
            };
            let weight = fade(gap)
                * ((gap - cross) / (band * 0.5)).clamp(0., 1.)
                * (1. + gap / band).clamp(0., 1.);
            if weight > near[side] {
                // The next cap starts on the switch. Fade in its projected
                // contact over the same interval as takeoff so an older cap
                // cannot snap to a newly created neighbour's full outline.
                let newer = if body.id > other.id { body } else { other };
                let t = (newer.age(now).as_secs_f32() / pet::BARE.as_secs_f32()).min(1.);
                near[side] = near[side].max(weight * t * t * (3. - 2. * t));
            }
        };
        if soft {
            for other in &world.bodies {
                if other.id != body.id {
                    approach(other);
                }
            }
        }
        if near == [0.; 4] && pet.is_none() && (ground.is_none() || body.width == body.height) {
            if self.pet_shift != V::default() {
                self.shift = self.pet_offset(dt, unit, V::default());
            }
            return;
        }
        let projection = gpu::silhouette(
            finish,
            [body.width * self.scale, body.height * self.scale],
            self.rows,
            self.strain_constants(body),
            self.fabric(body),
            pet.map_or([0.; 2], |(hit, _)| [hit.normal.x, hit.normal.y]),
        );
        let [left, right, top, bottom] = projection.bounds;
        if soft {
            // Reuse the mold projection we just measured instead of growing
            // both dimensions of the redraw area as the cap gets thinner.
            let pad = 2. + unit * self.scale * 0.035;
            self.outline = Some(V::new(left.max(right) + pad, top.max(bottom) + pad));
        }
        let align = |weights: [f32; 4]| {
            V::new(
                (left - e.x) * weights[0] - (right - e.x) * weights[1],
                (top - e.y) * weights[2] - (bottom - e.y) * weights[3],
            )
        };
        let mut shift = align(near);
        if pet.is_some() || self.pet_shift != V::default() {
            // Use exactly the solver's rounded normal. A change of support
            // from the cap to the housing must never snap between X and Y.
            let offset = pet.map_or(V::default(), |(hit, strength)| {
                let t = (1. - hit.gap / (unit * 0.48)).clamp(0., 1.);
                let error = (projection.reach - hit.reach).clamp(-unit * 0.16, unit * 0.16);
                // A glancing pass should not be pulled toward the pet.
                let travel = body
                    .previous
                    .map_or(V::default(), |(from, _)| body.position - from);
                let along = travel.x * hit.normal.x + travel.y * hit.normal.y;
                let head_on =
                    (along * along + 0.05) / (travel.x * travel.x + travel.y * travel.y + 0.05);
                hit.normal * (error * strength * t * t * (3. - 2. * t) * head_on)
            });
            shift = shift + self.pet_offset(dt, unit, offset);
        }
        let place = |pos: f32, delta: f32, min: f32, max: f32| {
            if min > max {
                0.
            } else {
                (pos + delta).clamp(min, max) - pos
            }
        };
        self.shift = V::new(
            place(p.x, shift.x, wall.left + left, wall.right - right),
            place(p.y, shift.y, wall.top + top, wall.floor - bottom),
        );
        let gap = (wall.floor - p.y - self.shift.y - bottom).max(0.);
        let contact = (1. - gap / (unit * 0.48)).clamp(0., 1.);
        if contact > 0. {
            let radius =
                (projection.foot_half_width * 1.26 + unit * 0.36 + gap * 0.44).min(left + right);
            let shadow = 0.41 * contact * contact * finish.tint[3].sqrt();
            self.contact = [
                p.x + self.shift.x + projection.foot_x,
                wall.floor,
                radius,
                shadow,
            ];
        }
    }

    fn fabric(&self, body: &Body) -> [f32; 2] {
        if body.is_lace() {
            let (s, c) = body.flutter.sin_cos();
            let pressure = 1. - self.strain.x.min(self.strain.y);
            [
                0.105 * s * body.airflow,
                0.082 * c * body.airflow + 0.32 * pressure,
            ]
        } else if body.material_kind() == keycap_spec::SpecialKind::Yarn {
            let d = self.strain;
            [0.14 * (d.y - d.x), 0.24 * (d.x + d.y - 2.)]
        } else {
            [0.; 2]
        }
    }

    fn strain_constants(&self, body: &Body) -> [f32; 4] {
        let d = self.strain;
        let axis = body.strain_axis();
        [d.x, d.y, axis.y, axis.x]
    }

    fn constants(
        &self,
        body: &Body,
        finish: Finish,
        now: Instant,
        index: usize,
        size: [u32; 2],
        projection: Option<Projection>,
    ) -> gpu::CapConstants {
        let mut pose = constants(
            self.position + self.shift,
            V::new(body.width, body.height) * self.scale,
            self.rows,
            finish,
            body.opacity(now),
            index,
            size,
            projection,
        );
        pose[7] = self.strain_constants(body);
        let [twist, bend] = self.fabric(body);
        pose[9] = [twist, bend, 0., 0.];
        if finish.material[0] == 7. {
            let (s, c) = body.flutter.sin_cos();
            let tension = (1. - pose[7][0].min(pose[7][1])).max(0.);
            let motion = 0.045 * body.airflow + 0.13 * tension;
            pose[9][2] = s * motion;
            pose[9][3] = c * motion;
        }
        let [x, y, radius, alpha] = self.contact;
        if alpha > 0. {
            let center = V::new(x, y);
            let (scale, center) =
                projection.map_or((1., center), |p| (p.scale, center * p.scale + p.offset));
            pose[8] = [
                2. * center.x / size[0] as f32 - 1.,
                1. - 2. * center.y / size[1] as f32,
                2. * radius * scale / size[0] as f32,
                alpha,
            ];
        }
        pose
    }

    // Use a loose radius so the skirt, yarn tips, deformed shoulders and
    // remaining shadow always clear the target before the draw is skipped.
    fn in_view(&self, body: &Body, scale: f32, offset: V, size: [u32; 2]) -> bool {
        let p = (self.position + self.shift) * scale + offset;
        let r = body.width.max(body.height) * self.scale * scale * 1.5;
        self.contact[3] > 0.
            || (p.x >= -r && p.y >= -r && p.x <= size[0] as f32 + r && p.y <= size[1] as f32 + r)
    }

    fn extent(&self, body: &Body) -> V {
        let deform = self.strain;
        let width = body.width * self.scale;
        let height = body.height * self.scale;
        let depth = width.min(height) * 0.24;
        let extent =
            |[x, y, z]: [f32; 3]| x.abs() * width * 0.5 + y.abs() * height * 0.5 + z.abs() * depth;
        let mut e = self.outline.unwrap_or_else(|| {
            let e = V::new(extent(self.rows[0]), extent(self.rows[1]));
            if deform == V::new(1., 1.) {
                return e;
            }
            // Free flight has no contact projection to reuse. Bound the
            // two-axis strain T diag(sx,sy) Tᵀ directly. The flank bulge in
            // cap_vertex varies from -0.42 to 0.19 times positive strain.
            let axis = body.strain_axis();
            let (s, c) = (axis.y, axis.x);
            let expand = V::new((deform.x - 1.).max(0.), (deform.y - 1.).max(0.));
            let lo = deform - expand * 0.42;
            let hi = deform + expand * 0.19;
            let cross = (s * c).abs() * (hi.x - lo.y).abs().max((hi.y - lo.x).abs());
            let trim = width.min(height) * 0.12; // crown, twist and curled hem
            V::new(
                (c * c * hi.x + s * s * hi.y) * e.x + cross * e.y + trim,
                (s * s * hi.x + c * c * hi.y) * e.y + cross * e.x + trim,
            )
        });
        // Keep protruding ends inside the active surface even when only
        // the fibers are still over a monitor edge.
        if body.material_kind() == keycap_spec::SpecialKind::Yarn {
            let fringe = width.min(height) * 0.22;
            e = e + V::new(fringe, fringe);
        }
        e = e + V::new(self.shift.x.abs(), self.shift.y.abs());
        if self.contact[3] > 0. {
            e.x =
                e.x.max((self.contact[0] - body.position.x).abs() + self.contact[2]);
            e.y = e.y.max((self.contact[1] - body.position.y).abs());
        }
        e
    }
}

// Local coordinates are right-handed, with Y up and Z pointing out of the desktop.
fn orientation(pitch: f32, yaw: f32, clockwise: f32) -> [[f32; 3]; 3] {
    let (s, c) = pitch.sin_cos();
    let (u, v) = yaw.sin_cos();
    let (a, b) = clockwise.sin_cos();
    [
        [b * v, b * u * s + a * c, b * u * c - a * s],
        [-a * v, -a * u * s + b * c, -a * u * c - b * s],
        [-u, v * s, v * c],
    ]
}

fn constants(
    center: V,
    deform: V,
    position: [[f32; 3]; 3],
    finish: Finish,
    fade: f32,
    index: usize,
    size: [u32; 2],
    projection: Option<Projection>,
) -> gpu::CapConstants {
    let (scale, center) =
        projection.map_or((1.0, center), |p| (p.scale, center * p.scale + p.offset));
    let unit = deform.x.min(deform.y).max(1.0);
    let clip_x = 2.0 / size[0] as f32;
    let clip_y = 2.0 / size[1] as f32;
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = position;
    let x = unit * scale * clip_x;
    let y = unit * scale * clip_y;
    [
        [xx * x, xy * x, xz * x, center.x * clip_x - 1.0],
        [yx * y, yy * y, yz * y, 1.0 - center.y * clip_y],
        [zx, zy, zz, 0.0],
        finish.tint,
        finish.material,
        [
            deform.x / unit - 1.0,
            deform.y / unit - 1.0,
            0.99 - index as f32 * 0.012,
            fade,
        ],
        finish.optics,
        [1., 1., 0., 1.],
        [0.; 4],
        [0.; 4],
    ]
}

pub struct Renderer {
    device: ID3D11Device,
    composition: IDCompositionDevice,
    _target: IDCompositionTarget,
    root: IDCompositionVisual,
    source: Sprites,
    gpu: Option<Gpu>,
    pet: Option<pet::PetGpu>,
    frame: Option<FrameSurface>,
    ids: HashMap<Arc<Appearance>, u64>,
    pub last: Option<pet::Mounted>,
    textures: HashMap<u64, Sprite>,
    roll: VecDeque<(u64, Roll)>,
    next_texture: u64,
    staged: HashMap<Arc<Appearance>, std::sync::mpsc::Receiver<Vec<u8>>>,
    pub gpu_ms: Option<f64>,
    pub occluded: bool,
    pub phase: f32,
    pub adapter: String,
}

impl Renderer {
    pub fn new(
        window: windows_sys::Win32::Foundation::HWND,
        width: i32,
        height: i32,
        full: bool,
    ) -> io::Result<Self> {
        unsafe {
            let device = checked(gpu::device())?;
            let dxgi: IDXGIDevice = checked(device.cast())?;
            let adapter = checked(checked(dxgi.GetAdapter())?.GetDesc())?;
            let name = String::from_utf16_lossy(&adapter.Description);
            let adapter = format!(
                "{} {:04x}:{:04x} luid=0x{:08x}_0x{:08x}",
                name.trim_end_matches('\0'),
                adapter.VendorId,
                adapter.DeviceId,
                adapter.AdapterLuid.HighPart as u32,
                adapter.AdapterLuid.LowPart
            );

            let composition: IDCompositionDevice = checked(DCompositionCreateDevice(&dxgi))?;
            let target = checked(composition.CreateTargetForHwnd(HWND(window), true))?;
            let root = checked(composition.CreateVisual())?;
            checked(target.SetRoot(&root))?;
            let mut renderer = Self {
                device,
                composition,
                _target: target,
                root,
                source: Sprites::new()?,
                gpu: None,
                pet: None,
                frame: None,
                ids: HashMap::new(),
                last: None,
                textures: HashMap::new(),
                roll: VecDeque::with_capacity(gpu::MAX_CAPS),
                next_texture: 0,
                staged: HashMap::new(),
                gpu_ms: None,
                occluded: false,
                phase: 1.,
                adapter,
            };
            if full {
                renderer.use_surface([width as u32, height as u32], None, V::default())?;
            } else {
                checked(renderer.composition.Commit())?;
            }
            Ok(renderer)
        }
    }

    fn use_surface(
        &mut self,
        size: [u32; 2],
        projection: Option<Projection>,
        origin: V,
    ) -> io::Result<()> {
        if let Some(frame) = &mut self.frame
            && frame.origin.x == origin.x
            && frame.origin.y == origin.y
            && frame.target.size == size
        {
            frame.projection = projection;
            return Ok(());
        }
        // A chain never moves. Attach replacement pixels and their new origin
        // together only after the first successful present. In steady flight
        // there is no synchronous DComp atlas copy or tree commit per frame.
        unsafe {
            let factory: IDXGIFactory2 = checked(CreateDXGIFactory1())?;
            let chain = checked(factory.CreateSwapChainForComposition(
                &self.device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: size[0],
                    Height: size[1],
                    Format: FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 3,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None::<&IDXGIOutput>,
            ))?;
            let target = checked(Target::swap(&self.device, &chain, size))?;
            self.frame = Some(FrameSurface {
                projection,
                chain,
                target,
                origin,
                attached: false,
            });
        }
        Ok(())
    }

    pub fn hud(
        &self,
        combo: &str,
        base_scale: f32,
        pop_factor: f32,
    ) -> io::Result<(Pixels, (i32, i32))> {
        self.source.hud(combo, base_scale, pop_factor)
    }

    #[cfg(test)]
    pub fn pet_frame(&mut self, view: View) -> io::Result<&Pixels> {
        Ok(self.try_pet_frame(view, true)?.unwrap().1)
    }

    pub fn try_pet_frame(
        &mut self,
        view: View,
        wait: bool,
    ) -> io::Result<Option<(pet::Pose, &Pixels)>> {
        if self.gpu.is_none() {
            self.gpu = Some(checked(Gpu::new(&self.device))?);
        }
        if self.pet.is_none() {
            self.pet = Some(checked(pet::PetGpu::new(&self.device))?);
        }
        let cap = match view.head {
            Head::Key(id) => Some(self.textures[&id].mounted(view)),
            _ => None,
        };
        checked(self.pet.as_mut().unwrap().frame(
            &self.device,
            self.gpu.as_mut().unwrap(),
            view,
            cap,
            wait,
        ))
    }

    pub fn release_pet(&mut self) {
        if let Some(gpu) = &self.gpu {
            unsafe {
                gpu.context.ClearState();
            }
        }
        self.pet = None;
        if self.frame.is_none() {
            self.gpu = None;
        }
    }

    /// Rasterize common typing keys on a short-lived CPU worker. The input
    /// thread never waits for it. Only the first use uploads a texture.
    pub fn warm_keys(
        &mut self,
        profile: &keycap_profile::Profile,
        settings: &crate::LaunchSettings,
    ) {
        self.staged.clear();
        let layout = profile.data["current_layout_id"]
            .as_str()
            .unwrap_or("full_104");
        if profile.random_mode(layout) != keycap_profile::RandomMode::Off {
            return;
        }
        let mut jobs = Vec::new();
        for vk in [32, 8, 13, 0xa0, 0xa1]
            .into_iter()
            .chain(65..=90)
            .chain(48..=57)
            .chain([
                9, 0xbc, 0xbe, 0xbf, 0xba, 0xde, 0xbd, 0xbb, 0xdb, 0xdd, 0xdc, 0xc0,
            ])
        {
            let key = Key::new(vk, 0, false);
            let id = key.id();
            let value = match profile.style(layout, &id) {
                Some(value) => value,
                None => keycap_profile::default_cap_style(&id),
            };
            let appearance = Appearance {
                key,
                label: key.display(true, layout),
                size: settings.size(layout, &id),
                style: value.to_string(),
            };
            jobs.push((appearance, value));
        }
        self.warm(jobs);
    }

    pub fn warm_letters(&mut self, letters: impl Iterator<Item = (char, u32)>) {
        if self.staged.len() > 96 {
            self.staged.retain(|face, _| face.key.vk != 0);
        }
        self.warm(letters.map(|(ch, side)| {
            let label = ch.to_string();
            let value = crate::speech::letter_style(&label);
            (
                Appearance {
                    key: Key::new(0, 0, false),
                    size: (side, side),
                    style: value.to_string(),
                    label,
                },
                value,
            )
        }));
    }

    fn warm(&mut self, faces: impl IntoIterator<Item = (Appearance, serde_json::Value)>) {
        let mut jobs = Vec::new();
        for (appearance, value) in faces {
            if self.ids.contains_key(&appearance) || self.staged.contains_key(&appearance) {
                continue;
            }
            let face = Arc::new(appearance);
            let (tx, rx) = std::sync::mpsc::channel();
            self.staged.insert(face.clone(), rx);
            jobs.push((tx, face, value));
        }
        if jobs.is_empty() {
            return;
        }
        let dir = keycap_profile::user_dir();
        let _ = std::thread::Builder::new()
            .name("ink".into())
            .spawn(move || {
                for (tx, face, value) in jobs {
                    let pixels = gpu::ink_pixels(
                        &KeycapStyle::from(&value),
                        &face.label,
                        face.ink_size(),
                        &dir,
                    );
                    let _ = tx.send(pixels);
                }
            });
    }

    pub fn save_head(&self, profile: &keycap_profile::Profile) -> io::Result<()> {
        if let Some(cap) = self.last
            && let Some(face) = self.textures[&cap.sprite].appearance.as_ref()
        {
            let style = serde_json::from_str::<serde_json::Value>(&face.style)?;
            profile.save_pet_head(
                &serde_json::json!({"style":style,"size":face.size,"label":face.label}),
            )?;
        }
        Ok(())
    }

    pub fn restore_head(
        &mut self,
        profile: &keycap_profile::Profile,
        world: &World,
        keys: &Keys,
    ) -> io::Result<()> {
        if self.last.is_none()
            && let Some(face) = profile.pet_head()?
            && let Some(label) = face["label"].as_str()
            && let Ok((w, h)) = serde_json::from_value::<(u32, u32)>(face["size"].clone())
            && w.min(h) > 0
            && w.max(h) <= 2048
            && w.max(h) <= 12 * w.min(h)
            && face["style"].is_object()
        {
            self.last = Some(self.sprite(
                world,
                keys,
                Key::new(0, 0, false),
                label,
                (w, h),
                &KeycapStyle::from(&face["style"]),
            )?);
        }
        Ok(())
    }

    pub fn invalidate_sprites(&mut self, world: &World, keys: &Keys) {
        self.ids.clear();
        self.textures.retain(|id, _| {
            self.last.is_some_and(|cap| cap.sprite == *id)
                || keys.keeps(*id)
                || world.bodies.iter().any(|body| body.sprite == *id)
        });
    }

    pub fn sprite(
        &mut self,
        world: &World,
        keys: &Keys,
        key: Key,
        label: &str,
        size: (u32, u32),
        style: &KeycapStyle<'_>,
    ) -> io::Result<pet::Mounted> {
        let cap = |sprite, flat| pet::Mounted {
            sprite,
            size,
            material: style.material,
            flat,
        };
        let appearance = Appearance {
            key,
            label: label.into(),
            size,
            style: style.source().to_string(),
        };
        if let Some(&id) = self.ids.get(&appearance) {
            return Ok(cap(id, self.textures[&id].finish.flat));
        }
        if self.textures.len() >= 256 {
            self.ids.retain(|_, id| {
                self.last.is_some_and(|cap| cap.sprite == *id)
                    || keys.keeps(*id)
                    || world.bodies.iter().any(|body| body.sprite == *id)
            });
            self.textures.retain(|id, _| {
                self.last.is_some_and(|cap| cap.sprite == *id)
                    || keys.keeps(*id)
                    || world.bodies.iter().any(|body| body.sprite == *id)
            });
        }
        // Paint fine strokes once at a readable size. Hardware mip levels
        // filter the print when a rolling cap is edge-on or far away.
        let ink_size = appearance.ink_size();
        let mut pixels = self
            .staged
            .remove(&appearance)
            .and_then(|rx| rx.try_recv().ok())
            .unwrap_or_else(|| {
                gpu::ink_pixels(style, label, ink_size, &keycap_profile::user_dir())
            });
        let finish = Finish::new(style);
        let face = checked(gpu::face_texture(
            &self.device,
            ink_size,
            &mut pixels,
            style,
            label,
            &keycap_profile::user_dir(),
        ))?;
        self.next_texture += 1;
        let appearance = Arc::new(appearance);
        self.ids.insert(appearance.clone(), self.next_texture);
        self.textures.insert(
            self.next_texture,
            Sprite {
                face,
                finish,
                appearance: Some(appearance),
            },
        );
        Ok(cap(self.next_texture, finish.flat))
    }

    pub fn configure_canvas(
        &mut self,
        projection: Projection,
        local: bool,
        desktop: [u32; 2],
        origin: V,
    ) -> io::Result<()> {
        let rect = projection.rect;
        let size = [
            (rect.right - rect.left) as u32,
            (rect.bottom - rect.top) as u32,
        ];
        // Round up in bands to reuse the color and depth buffers across frames.
        let size = if local {
            size
        } else {
            std::array::from_fn(|i| (size[i].div_ceil(256) * 256).min(desktop[i]))
        };
        self.use_surface(size, Some(projection), origin)
    }

    pub fn resize(&mut self, width: i32, height: i32) -> io::Result<()> {
        self.use_surface([width as u32, height as u32], None, V::default())
    }

    pub fn idle(&mut self) -> io::Result<()> {
        if let Some(pet) = &mut self.pet {
            pet.idle();
        }
        if self.frame.take().is_some() {
            unsafe {
                checked(self.root.SetContent(None::<&windows::core::IUnknown>))?;
                checked(self.composition.Commit())?;
            }
        }
        self.gpu_ms = None;
        self.occluded = false;
        Ok(())
    }

    fn sync_rolls(&mut self, world: &World) {
        while self
            .roll
            .front()
            .is_some_and(|(id, _)| world.bodies.front().is_none_or(|body| *id < body.id))
        {
            self.roll.pop_front();
        }
        for body in world.bodies.iter().skip(self.roll.len()) {
            self.roll.push_back((body.id, Roll::new(body)));
        }
    }

    pub fn take_off(&mut self, world: &World, view: View, projection_scale: f32, now: Instant) {
        self.sync_rolls(world);
        let body = world.bodies.back().unwrap();
        self.roll.back_mut().unwrap().1.start = Some(Takeoff {
            at: now,
            yaw: view.pose.yaw,
            roll: view.pose.roll,
            scale: view.px * pet::UNIT / (body.width.min(body.height) * projection_scale),
        });
    }

    pub fn prepare(&mut self, world: &World, now: Instant) {
        self.sync_rolls(world);
        for ((_, roll), body) in self.roll.iter_mut().zip(&world.bodies) {
            roll.interpolate(body, now, self.phase);
            roll.seat(world, body, self.textures[&body.sprite].finish, now);
        }
    }

    pub fn visible_extents<'a>(&'a self, world: &'a World) -> impl Iterator<Item = (&'a Body, V)> {
        self.roll
            .iter()
            .zip(&world.bodies)
            .map(|((_, roll), body)| {
                let delta = body.position - roll.position;
                (
                    body,
                    roll.extent(body) + V::new(delta.x.abs(), delta.y.abs()),
                )
            })
    }

    pub fn report(&self, log: &mut dyn Write) -> io::Result<()> {
        if let Some(pet) = &self.pet {
            writeln!(
                log,
                "pet d3d11 draws={} reused={} cache_bytes={}",
                pet.draws,
                pet.hits,
                pet.cache_pixels() * 4
            )?;
        }
        if let Some(frame) = &self.frame {
            let [w, h] = frame.target.size;
            writeln!(
                log,
                "render {} backend=d3d11-3d surface={w}x{h} cached_faces={}",
                if frame.projection.is_some() {
                    "local-precomposed"
                } else {
                    "full"
                },
                self.textures.len()
            )
        } else {
            writeln!(
                log,
                "render idle backend=d3d11-3d surface=none cached_faces={}",
                self.textures.len()
            )
        }
    }

    pub fn draw(&mut self, world: &World, now: Instant, sample: bool) -> io::Result<bool> {
        let Some(frame) = &mut self.frame else {
            return Ok(true);
        };
        if self.gpu.is_none() {
            self.gpu = Some(checked(Gpu::new(&self.device))?);
        }
        let gpu = self.gpu.as_mut().unwrap();
        let target = &frame.target;
        let (scale, offset) = frame
            .projection
            .map_or((1., V::default()), |p| (p.scale, p.offset));
        let mut caps = Vec::with_capacity(world.bodies.len());
        for (index, ((_, roll), body)) in self.roll.iter().zip(&world.bodies).enumerate() {
            // Keep physics, roll distance and ordering even while off screen.
            if !roll.in_view(body, scale, offset, target.size) {
                continue;
            }
            let sprite = &self.textures[&body.sprite];
            caps.push(sprite.flying(body, roll, now, index, target.size, frame.projection));
        }
        checked(gpu.draw(target, &caps, sample))?;
        self.gpu_ms = gpu.elapsed_ms;
        unsafe {
            let result = frame.chain.Present(0, DXGI_PRESENT_DO_NOT_WAIT);
            self.occluded = result == DXGI_STATUS_OCCLUDED;
            if result == DXGI_ERROR_WAS_STILL_DRAWING {
                return Ok(false);
            }
            checked(result.ok())?;
            if !frame.attached && result == S_OK {
                checked(self.root.SetContent(&frame.chain))?;
                checked(self.root.SetOffsetX2(frame.origin.x))?;
                checked(self.root.SetOffsetY2(frame.origin.y))?;
                checked(self.composition.Commit())?;
                frame.attached = true;
            }
            Ok(result == S_OK)
        }
    }
}
