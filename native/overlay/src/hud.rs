use crate::{
    input::Keys,
    launch::{keycap_scale, number_setting},
    pet::{Dock, Motion, View},
    physics::V,
    render::Renderer,
    window::{Desktop, Window},
};
use keycap_profile::Profile;
use serde_json::{Value, json};
use std::{io, time::Instant};
use windows_sys::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy)]
struct PopTween {
    started: Instant,
    from: f32,
    duration: f32,
}

fn spring_out(t: f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        1.0 - (-6.0 * t).exp() * (10.0 * t).cos()
    }
}

#[test]
fn hud_pop_switch_stops_an_active_bounce_and_allows_the_next_one() {
    let window = Window::new(Window::test_instance(), RECT::default(), false).unwrap();
    let mut hud = Hud::new(window);
    hud.visible = true;
    let now = Instant::now();
    hud.trigger_pop(now, 0.7, 0.35);
    assert_eq!(hud.pop_factor(now, true), 0.7);
    assert_eq!(hud.pop_factor(now, false), 1.);
    assert!(!hud.is_animating());
    hud.trigger_pop(now, 0.7, 0.35);
    assert_eq!(hud.pop_factor(now, false), 1.);
    assert_eq!(hud.pop_factor(now, true), 1.);
    hud.trigger_pop(now, 0.9, 0.22);
    assert_eq!(hud.pop_factor(now, true), 0.9);
}

#[test]
fn first_meeting_is_central_and_its_caps_fall_back_into_view() {
    use crate::{launch::{LaunchSettings, launch_plan}, physics::Direction, window::Monitor};
    let mut hud = Hud::new(Window::new(Window::test_instance(), RECT::default(), false).unwrap());
    for (right, bottom) in [(1280, 672), (1366, 720), (1920, 1032), (3840, 2112)] {
        for scale in [0.55, 1., 1.35] {
            let work = RECT { left: 0, top: 0, right, bottom };
            let desktop = Desktop {
                rect: work,
                screens: vec![Monitor { real: work, work, scale: 1. }],
            };
            let data = json!({"keycap_effect_auto_enabled": true, "keycap_ui_scale": scale});
            hud.centre_pet(&desktop, &data);
            let (w, h) = View::new(Default::default(), false, None, scale).base;
            let POINT { x: left, y: top } = hud.anchor.unwrap();
            assert!((2 * left + w - right).abs() <= 1);
            let settings = LaunchSettings::from(&data);
            let rect = RECT { left, top, right: left + w, bottom: top + h };
            let metal = keycap_spec::Material::Standard(keycap_spec::BaseMaterial::Metal);
            let plan = launch_plan(&settings, (108, 108), metal, rect, work);
            assert!(matches!(plan.direction, Direction::Up) && plan.gravity == 1.);
        }
    }
}

pub(crate) struct Hud {
    pub window: Window,
    pub rect: RECT,
    pub screen: usize,
    pub anchor: Option<POINT>,
    pub visible: bool,
    pub pet: Option<Motion>,
    pub origin: V,
    // Drag from the fixed grip so catching the pet mid-swing doesn't add
    // the animated displacement a second time.
    drag_origin: POINT,
    drag: Option<(POINT, bool)>,
    pop: Option<PopTween>,
    requested: Option<View>,
    pub pet_retry: Option<Instant>,
    pet_offset: (i32, i32),
    pet_clip: Option<RECT>,
}

impl Hud {
    pub fn new(window: Window) -> Self {
        Self {
            window,
            rect: RECT::default(),
            screen: 0,
            anchor: None,
            pet: None,
            visible: false,
            origin: V::default(),
            drag_origin: POINT::default(),
            drag: None,
            pop: None,
            requested: None,
            pet_retry: None,
            pet_offset: (0, 0),
            pet_clip: None,
        }
    }

    pub fn trigger_pop(&mut self, now: Instant, from: f32, duration: f32) {
        if self.visible && self.drag.is_none() && self.pet.is_none() {
            self.pop = Some(PopTween {
                started: now,
                from,
                duration,
            });
        }
    }

    pub fn is_animating(&self) -> bool {
        self.pop.is_some()
    }

    pub fn set_pet(&mut self, enabled: bool, now: Instant) {
        self.pop = None;
        self.requested = None;
        self.pet_offset = (0, 0);
        self.pet_clip = None;
        self.pet_retry = None;
        self.pet = enabled.then(|| Motion::new(now));
    }

    fn pop_factor(&mut self, now: Instant, enabled: bool) -> f32 {
        if !enabled {
            self.pop = None;
        }
        let Some(pop) = self.pop else {
            return 1.0;
        };
        let t = now.saturating_duration_since(pop.started).as_secs_f32() / pop.duration.max(0.01);
        if t >= 1.0 {
            self.pop = None;
            1.0
        } else {
            pop.from + (1.0 - pop.from) * spring_out(t)
        }
    }

    pub fn begin_drag(&mut self, point: POINT) -> bool {
        let was_popping = self.pop.take().is_some();
        self.drag = Some((
            POINT {
                x: point.x - self.drag_origin.x,
                y: point.y - self.drag_origin.y,
            },
            false,
        ));
        was_popping
    }

    pub fn drag_to(&mut self, point: POINT, now: Instant) -> bool {
        let Some((offset, moved)) = self.drag.as_mut() else {
            return false;
        };
        let desired = POINT {
            x: point.x - offset.x,
            y: point.y - offset.y,
        };
        let last = if *moved {
            self.anchor.unwrap()
        } else {
            self.drag_origin
        };
        if desired.x == last.x && desired.y == last.y {
            return false;
        }
        if let Some(motion) = &mut self.pet {
            motion.drag(
                V::new((desired.x - last.x) as f32, (desired.y - last.y) as f32),
                now,
            );
        }
        *moved = true;
        self.anchor = Some(desired);
        true
    }

    pub fn finish_drag(&mut self, desktop: &Desktop, profile: &mut Profile) -> io::Result<()> {
        if self.drag.take().is_some_and(|(_, moved)| moved) {
            if let Some(motion) = &mut self.pet {
                motion.release(Instant::now());
                profile.data["overlay_pet_edge"] = json!(motion.dock.name());
                if motion.dock == Dock::Top {
                    profile.data["overlay_pet_hang_left"] = json!(motion.hang_left);
                }
            } else {
                profile.data["overlay_pet_edge"] = json!("free");
            }
            self.anchor = Some(self.drag_origin);
            self.save_position(desktop, profile)?;
        }
        Ok(())
    }

    pub fn read_position(&mut self, desktop: &Desktop, data: &Value) {
        self.anchor = (data["overlay_hud_has_saved_position"] == true)
            .then(|| {
                let pos = &data["overlay_hud_position"];
                let x = pos["x"].as_f64().or_else(|| pos[0].as_f64())? as i32 + desktop.rect.left;
                let y = pos["y"].as_f64().or_else(|| pos[1].as_f64())? as i32 + desktop.rect.top;
                desktop
                    .screens
                    .iter()
                    .any(|m| {
                        let margin = if data["overlay_pet_edge"] == "top" {
                            64
                        } else {
                            0
                        };
                        let overhang = if data["overlay_pet_edge"] == "left" {
                            100
                        } else {
                            0
                        };
                        (m.real.left - overhang..m.real.right).contains(&x)
                            && (m.real.top - margin..m.real.bottom).contains(&y)
                    })
                    .then_some(POINT { x, y })
            })
            .flatten();
    }

    /// First meeting: the middle of the primary screen, low enough that
    /// automatic caps fly up and fall back into view.
    pub fn centre_pet(&mut self, desktop: &Desktop, data: &Value) {
        let (width, height) = View::new(Default::default(), false, None, keycap_scale(data)).base;
        let work = desktop.screens[0].work;
        self.anchor = Some(POINT {
            x: (work.left + work.right - width) / 2,
            y: (work.top + work.bottom - height) / 2 + (work.bottom - work.top) / 20,
        });
    }

    pub fn finish_pet(&mut self, renderer: &mut Renderer) -> io::Result<()> {
        self.pet_retry = None;
        if let Some(view) = self.requested {
            if let Some((pose, pixels)) = renderer.try_pet_frame(view, false)? {
                let (dx, dy) = view.offset();
                self.window.hud_pixels(
                    pixels,
                    self.rect.left + dx,
                    self.rect.top + dy,
                    self.pet_clip,
                )?;
                self.pet_offset = (dx, dy);
                if pose == view.pose {
                    self.requested = None;
                    return Ok(());
                }
            }
            self.pet_retry = Some(Instant::now() + std::time::Duration::from_millis(1));
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        desktop: &Desktop,
        renderer: &mut Renderer,
        keys: &Keys,
        data: &Value,
        position_only: bool,
        now: Instant,
    ) -> io::Result<(bool, Option<View>)> {
        let base_scale = if self.pet.is_some() {
            keycap_scale(data)
        } else {
            number_setting(&data["hud_scale"], 1.0, 0.65, 1.45)
        };
        let pet = self.pet.as_ref().map(|m| {
            View::new(
                m.drawn_pose(),
                m.bare_until.is_some(),
                keys.mounted().or(renderer.last),
                base_scale,
            )
        });
        let screen = self.anchor.map_or_else(
            || {
                usize::try_from(data["overlay_screen_index"].as_u64().unwrap_or(0))
                    .unwrap_or(0)
                    .min(desktop.screens.len() - 1)
            },
            |p| {
                if let Some(view) = pet {
                    // A saved left grip can put the logical origin in another monitor.
                    desktop.nearest(p.x + view.base.0 / 2, p.y + view.base.1 / 2)
                } else {
                    desktop.nearest(p.x, p.y)
                }
            },
        );
        let moved = position_only || screen != self.screen;
        let monitor = &desktop.screens[screen];
        // Match Godot reference: HUD uses 96x76 physical pixel baseline scaled only by user hud_scale.
        let pop_factor = self.pop_factor(now, data["hud_pop_enabled"] != false);
        let move_only = position_only && self.screen == screen && self.pop.is_none();
        let rendered = if !self.visible || move_only || pet.is_some() {
            None
        } else {
            Some(renderer.hud(&keys.combo, base_scale, pop_factor)?)
        };
        let (width, height) = pet
            .map(|v| v.base)
            .or_else(|| rendered.as_ref().map(|(_, base)| *base))
            .unwrap_or_else(|| {
                if self.visible {
                    (
                        self.rect.right - self.rect.left,
                        self.rect.bottom - self.rect.top,
                    )
                } else {
                    // Anchor the launch without rendering a hidden HUD for each key.
                    (
                        (96. * base_scale).ceil() as i32,
                        (76. * base_scale).ceil() as i32,
                    )
                }
            });
        let work = monitor.work;
        let margin = 8;
        let top = work.top + 64;
        let center = (work.left + work.right - width) / 2;
        let point = self.anchor.unwrap_or(POINT { x: center, y: top });
        let mut x = point.x.clamp(
            work.left + margin,
            (work.right - width - margin).max(work.left + margin),
        );
        let mut y = point.y.clamp(
            work.top + margin,
            (work.bottom - height - margin).max(work.top + margin),
        );
        self.origin = pet.map_or(V::new((width / 2) as f32, 0.), |p| p.anchor());
        let mut pinned_origin = None;
        if let Some(view) = pet {
            let pivot = view.pivot();
            let motion = self.pet.as_mut().unwrap();
            if self.drag.as_ref().is_some_and(|(_, moved)| *moved) {
                let center = V::new(point.x as f32, point.y as f32) + pivot;
                let edges = [
                    (Dock::Bottom, work.bottom as f32 - center.y),
                    (Dock::Top, center.y - work.top as f32),
                    (Dock::Left, center.x - work.left as f32),
                    (Dock::Right, work.right as f32 - center.x),
                ];
                let target = edges
                    .into_iter()
                    .filter_map(|(edge, distance)| {
                        let gap = distance / view.px - edge.release_distance();
                        let held = edge == motion.dock;
                        (gap < if held { 0. } else { -38. }).then_some((
                            edge,
                            gap - if held { 18. } else { 0. },
                            distance,
                        ))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                motion.aim(target.map_or(Dock::Free, |(edge, _, _)| edge), now);
                if let Some((edge @ (Dock::Left | Dock::Right | Dock::Top), _, distance)) = target {
                    // Rounding the window to pixels can leave half a pixel of slack.
                    let distance = if (distance - edge.contact() * view.px).abs() <= 0.5 {
                        edge.contact()
                    } else {
                        distance / view.px
                    };
                    motion.pull_from_edge(distance);
                }
            }
            let offset = motion.edge_offset() * view.px;
            let rest = motion.dock.contact() * view.px;
            let blend = |from: i32, to: f32| {
                (from as f32 + (to - from as f32) * motion.attraction(now)).round() as i32
            };
            match motion.dock {
                Dock::Bottom => y = blend(y, work.bottom as f32 - pivot.y - rest - offset.x),
                Dock::Top => {
                    let base = work.top as f32 - pivot.y + rest;
                    pinned_origin = motion.pinned().then_some(POINT {
                        x,
                        y: base.round() as i32,
                    });
                    y = blend(y, base + offset.x);
                    x += offset.y.round() as i32;
                }
                Dock::Left | Dock::Right => {
                    let (edge, sign) = if motion.dock == Dock::Left {
                        (work.left, 1.)
                    } else {
                        (work.right, -1.)
                    };
                    let base = edge as f32 - pivot.x + sign * rest;
                    pinned_origin = motion.pinned().then_some(POINT {
                        x: base.round() as i32,
                        y,
                    });
                    x = blend(x, base + sign * offset.x);
                    y += offset.y.round() as i32;
                }
                Dock::Free => {}
            }
            let clip = matches!(motion.dock, Dock::Left | Dock::Right | Dock::Top).then_some(work);
            if move_only && self.requested.is_none() {
                if clip.is_none() && self.pet_clip.is_none() {
                    self.window
                        .move_hud(x + self.pet_offset.0, y + self.pet_offset.1)?;
                } else if self.window.reposition_hud(
                    x + self.pet_offset.0,
                    y + self.pet_offset.1,
                    clip,
                    view.size,
                )? {
                    self.pet_clip = clip;
                } else {
                    self.pet_clip = clip;
                    self.requested = Some(view);
                }
            } else {
                self.pet_clip = clip;
                self.requested = Some(view);
            }
        } else if let Some((pixels, _)) = rendered {
            let draw_w = pixels.width as i32;
            let draw_h = pixels.height as i32;
            let draw_x = (x + (width - draw_w) / 2).clamp(
                work.left + margin,
                (work.right - draw_w - margin).max(work.left + margin),
            );
            let draw_y = (y + (height - draw_h) / 2).clamp(
                work.top + margin,
                (work.bottom - draw_h - margin).max(work.top + margin),
            );
            self.window.hud_pixels(&pixels, draw_x, draw_y, None)?;
        } else if self.visible {
            self.window.move_hud(x, y)?;
        }
        // The existing mouse hook only wakes a seated pet on a side change.
        let seated = self.visible && self.pet.as_ref().is_some_and(|p| p.dock == Dock::Bottom);
        crate::window::SEAT_X.store(
            if seated { x + width / 2 } else { i32::MIN },
            std::sync::atomic::Ordering::Relaxed,
        );
        self.screen = screen;
        self.drag_origin = pinned_origin.unwrap_or(POINT { x, y });
        self.rect = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        };
        if pet.is_some() && self.requested.is_some() {
            self.finish_pet(renderer)?;
        }
        Ok((moved, pet))
    }

    // Use the fixed grip, not the idle swing, when choosing automatic effects.
    pub fn placement_rect(&self) -> RECT {
        RECT {
            left: self.drag_origin.x,
            top: self.drag_origin.y,
            right: self.drag_origin.x + (self.rect.right - self.rect.left),
            bottom: self.drag_origin.y + (self.rect.bottom - self.rect.top),
        }
    }

    pub fn save_position(&self, desktop: &Desktop, profile: &mut Profile) -> io::Result<()> {
        let local = desktop.local(self.drag_origin.x, self.drag_origin.y);
        profile.data["overlay_hud_has_saved_position"] = json!(true);
        profile.data["overlay_hud_position"] = json!({"x": local.x, "y": local.y});
        profile.data["overlay_screen_index"] = json!(self.screen);
        profile.save()
    }
}
