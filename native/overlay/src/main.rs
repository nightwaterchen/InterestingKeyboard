#![cfg_attr(not(test), windows_subsystem = "windows")]

use keycap_appearance::gpu;
mod devices;
mod input;
use keycap_physics as physics;
mod hud;
mod launch;
mod options;
mod pet;
mod projection;
mod render;
mod speech;
mod sprites;
mod tutorial;
mod wait;
mod window;

use devices::{Apartment, Hooks, MOUSE_DOWN, Pads};
use hud::Hud;
use input::{Key, Keys};
use keycap_profile::{Profile, user_dir};
use launch::{LaunchSettings, launch_plan};
use options::Options;
use physics::{STEP, World};
use projection::Projection;
use render::Renderer;
use serde_json::json;
use std::{
    fs,
    io::{self, Write},
    ptr,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use wait::{Wait, Watch};
use window::{Desktop, Event, Floating, Tray, Window};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, POINT, RECT},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::*,
    },
};

const WHEEL_GAP: Duration = Duration::from_millis(70);
// WM_MOUSEWHEEL is a pulse. Show the 53 ms downstroke before releasing
// the key, still inside the existing interval between accepted detents.
const WHEEL_HOLD: Duration = Duration::from_millis(60);
const PAD_INTERVAL: Duration = Duration::from_millis(8);
const PROFILE_SETTLE: Duration = Duration::from_millis(100);
const LOW_CAP_LIMIT: usize = 40;

#[derive(Default)]
struct FrameBudget {
    low: bool,
    cpu_over: u8,
    gpu_over: u8,
    busy: u8,
}

impl FrameBudget {
    fn limit(&self) -> usize {
        if self.low {
            LOW_CAP_LIMIT
        } else {
            gpu::MAX_CAPS
        }
    }

    fn sample(
        &mut self,
        count: usize,
        cpu: Duration,
        gpu_ms: Option<f64>,
        ready: bool,
        frame: Duration,
    ) -> bool {
        if self.low {
            return false;
        }
        if count == 0 {
            self.cpu_over = 0;
            self.gpu_over = 0;
            self.busy = 0;
            return false;
        }
        let observed = |value: &mut u8, over| {
            *value = if over {
                value.saturating_add(1)
            } else {
                value.saturating_sub(1)
            };
        };
        // Leave a quarter of each frame for desktop composition and other work.
        let ceiling = frame.mul_f64(0.75);
        observed(&mut self.cpu_over, cpu > ceiling);
        if let Some(gpu_ms) = gpu_ms {
            observed(&mut self.gpu_over, gpu_ms > ceiling.as_secs_f64() * 1000.0);
        }
        observed(&mut self.busy, !ready);
        self.low = [self.cpu_over, self.gpu_over, self.busy]
            .into_iter()
            .max()
            .unwrap_or(0)
            >= 12;
        self.low
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn sustained_gpu_pressure_changes_only_the_cap_limit() {
        let mut budget = FrameBudget::default();
        let frame = Duration::from_secs_f64(1.0 / 60.0);
        assert_eq!(budget.limit(), 80);
        for _ in 0..24 {
            assert!(!budget.sample(0, Duration::ZERO, Some(30.0), false, frame));
        }
        for _ in 0..11 {
            assert!(!budget.sample(72, Duration::ZERO, Some(14.0), true, frame));
        }
        assert!(budget.sample(72, Duration::ZERO, Some(14.0), true, frame));
        assert_eq!(budget.limit(), 40);
        assert!(!budget.sample(40, Duration::ZERO, Some(1.0), true, frame));
        assert_eq!(budget.limit(), 40);
        assert_eq!(frame.as_millis(), 16);
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CanvasMode {
    Bounded,
    LocalVisuals,
    LocalComposite,
    Small,
    Full,
}

impl CanvasMode {
    fn preferred_local() -> Self {
        Self::LocalComposite
    }

    fn dynamic(self) -> bool {
        matches!(self, Self::Bounded | Self::Small) || self.local()
    }

    fn local(self) -> bool {
        matches!(self, Self::LocalVisuals | Self::LocalComposite)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Bounded => "bounded",
            Self::LocalVisuals => "local-visuals",
            Self::LocalComposite => "local-composite",
            Self::Small => "small",
            Self::Full => "full",
        }
    }
}

struct App {
    routes: Vec<keycap_profile::Device>,
    canvas: Window,
    canvas_mode: CanvasMode,
    active_canvas: Option<Projection>,
    spare_since: Option<Instant>,
    canvas_shown: bool,
    local_projection: Option<Projection>,
    canvas_moves: u64,
    peak_canvas_area: i64,
    hud: Hud,
    desktop: Desktop,
    profile: Profile,
    launch_settings: LaunchSettings,
    renderer: Renderer,
    world: World,
    frame_budget: FrameBudget,
    hidden_replay: bool,
    keys: Keys,
    speech: Option<speech::Speech>,
    tutorial: Option<tutorial::Tutorial>,
    bench: keycap_workbench::Report,
    last_wheel: std::collections::HashMap<u64, Instant>,
    wheel_release: Vec<(Key, Instant)>,
    workbench: Option<JoinHandle<()>>,
    paints: u64,
    commits: u64,
    active_paints: u64,
    peak_bodies: usize,
    diagnostics: Vec<String>,
    last_frame: Option<Instant>,
}

impl App {
    fn new(
        instance: HINSTANCE,
        profile: Profile,
        mode_override: Option<CanvasMode>,
        hidden_replay: bool,
    ) -> io::Result<Self> {
        let mode = mode_override.unwrap_or(CanvasMode::Bounded);
        let desktop = Desktop::read()?;
        // The transparent host stays fixed. DirectComposition moves only the
        // active surface in the same commit as the pixels for that position.
        let canvas = Window::new(instance, desktop.rect, true)?;
        let hud = Window::new(instance, desktop.rect, false)?;
        let (w, h) = desktop.dimensions();
        let mut renderer = Renderer::new(canvas.0, w, h, mode == CanvasMode::Full)?;
        let launch_settings = LaunchSettings::from(&profile.data);
        let mut world = World::new(w, h, Default::default(), Vec::new());
        desktop.apply_boundaries(&mut world, launch_settings.intercept);
        let now = Instant::now();
        renderer.draw(&world, now, false)?;
        let mut app = Self {
            routes: keycap_profile::device_rows(&profile.data),
            canvas,
            canvas_mode: mode,
            active_canvas: None,
            spare_since: None,
            canvas_shown: false,
            local_projection: None,
            canvas_moves: 0,
            peak_canvas_area: if mode.dynamic() {
                0
            } else {
                window::area(desktop.rect)
            },
            hud: Hud::new(hud),
            desktop,
            launch_settings,
            profile,
            renderer,
            world,
            frame_budget: FrameBudget::default(),
            hidden_replay,
            keys: Keys::default(),
            speech: None,
            tutorial: None,
            bench: Default::default(),
            last_wheel: Default::default(),
            wheel_release: Vec::new(),
            workbench: None,
            paints: 0,
            commits: 0,
            active_paints: 0,
            peak_bodies: 0,
            diagnostics: Vec::new(),
            last_frame: None,
        };
        app.hud.read_position(&app.desktop, &app.profile.data);
        if !hidden_replay
            && app.profile.data["overlay_tutorial"] == 1
            && app.profile.data["overlay_floating"] == "pet"
        {
            app.hud.centre_pet(&app.desktop, &app.profile.data);
        }
        app.update_hud(false, now)?;
        app.apply_z_order()?;
        Ok(app)
    }

    fn apply_z_order(&self) -> io::Result<()> {
        if self.hidden_replay {
            return Ok(());
        }
        let topmost = self.profile.data["overlay_always_on_top"] != false;
        let visible = !self.canvas_mode.dynamic() || self.canvas_shown;
        if self.hud.pet.is_some() {
            // A cap thrown downwards passes in front of the housing. The animation
            // window itself is click-through, including above the switch.
            self.hud.window.place(None, topmost)?;
            if visible {
                self.canvas.place(None, topmost)?;
            }
        } else {
            if visible {
                self.canvas.place(None, topmost)?;
            }
            if self.hud.visible {
                self.hud.window.place(None, topmost)?;
            } else {
                self.hud.window.hide();
            }
        }
        Ok(())
    }

    fn check_order(&self) -> io::Result<()> {
        if !self.hidden_replay
            && self.profile.data["overlay_always_on_top"] != false
            && ((self.canvas_shown || !self.canvas_mode.dynamic()) && !self.canvas.is_topmost()
                || self.hud.visible && !self.hud.window.is_topmost())
        {
            self.apply_z_order()?;
        }
        Ok(())
    }

    fn pet_parts(&self, view: pet::View) -> [physics::PetPart; 2] {
        let r = self.hud.rect;
        let anchor = self.desktop.local(r.left, r.top) + view.anchor();
        if self.canvas_mode.local() {
            let p = self.local_projection.unwrap_or_else(|| {
                Projection::local(&self.desktop, self.hud.screen, self.world.hud_center)
            });
            view.collision_parts(p.unproject(&self.desktop, anchor), p.scale)
        } else {
            view.collision_parts(anchor, 1.)
        }
    }

    fn advance_pet(&mut self, now: Instant) -> io::Result<()> {
        if let Some(motion) = self.hud.pet.as_ref().filter(|m| now >= m.deadline()) {
            // An obstructed launch can spend its momentum lifting a resting cap.
            // Leave the stem exposed until the outgoing cap clears the next crown.
            // Pressing again cancels the wait immediately, as for a normal launch.
            let blocked = if motion.bare_until.is_some_and(|t| now >= t)
                && let (Some(last), Some(body)) = (self.renderer.last, self.world.bodies.back())
                && body.sprite == last.sprite
                && body.letter.is_none()
                && body.age(now) < Duration::from_millis(720)
            {
                let view = pet::View::new(
                    motion.drawn_pose(),
                    false,
                    Some(last),
                    self.launch_settings.scale,
                );
                body.pet_contact(
                    &self.pet_parts(view)[..1],
                    body.position,
                    0.08 * body.width.min(body.height),
                )
                .is_some()
            } else {
                false
            };
            let motion = self.hud.pet.as_mut().unwrap();
            if blocked {
                motion.bare_until = Some(now + STEP * 2);
            }
            if now >= motion.deadline() {
                motion.advance(now);
                self.update_hud(false, now)?;
            }
        }
        while let Some(i) = self.wheel_release.iter().position(|(_, due)| now >= *due) {
            let (key, _) = self.wheel_release.remove(i);
            self.input(key, false, now)?;
        }
        Ok(())
    }

    fn update_hud(&mut self, position_only: bool, now: Instant) -> io::Result<()> {
        let mode = match self.profile.data["overlay_floating"].as_str() {
            Some("hud") => Floating::Hud,
            Some("pet") => Floating::Pet,
            _ => Floating::Hidden,
        };
        let pet_enabled = mode == Floating::Pet;
        if !pet_enabled {
            self.speech = None;
        }
        self.canvas.check_mode(mode);
        if pet_enabled != self.hud.pet.is_some() || self.hud.visible != (mode != Floating::Hidden) {
            self.hud.visible = mode != Floating::Hidden;
            self.hud.set_pet(pet_enabled, now);
            if let Some(motion) = &mut self.hud.pet {
                let r = self.desktop.screens[self.hud.screen].real;
                motion.set_refresh(keycap_workbench::frame_clock::refresh_hz(
                    (r.left + r.right) / 2,
                    (r.top + r.bottom) / 2,
                ));
                motion.hang_left = self.profile.data["overlay_pet_hang_left"] == true;
                motion.place(pet::Dock::read(
                    self.profile.data["overlay_pet_edge"].as_str(),
                ));
            }
            self.local_projection = None;
            if !pet_enabled {
                self.renderer.release_pet();
            } else if let Err(error) =
                self.renderer
                    .restore_head(&self.profile, &self.world, &self.keys)
            {
                self.log_error(format!("读取上次桌宠键帽失败 · {error}"));
            }
        }
        // Resolve a random/custom face once, at the first visible press. When a
        // chord unwinds, the still-held key brings back its own frozen face.
        if pet_enabled
            && self.keys.mounted().is_none()
            && let Some(key) = self.keys.top()
        {
            let cap = self.resolve_cap(key)?;
            self.keys.mount(cap);
        }
        let (moved, pet_view) = self.hud.update(
            &self.desktop,
            &mut self.renderer,
            &self.keys,
            &self.profile.data,
            position_only,
            now,
        )?;
        if moved {
            self.local_projection = None;
        }
        let r = self.hud.rect;
        let anchor = self.desktop.local(r.left, r.top) + self.hud.origin;
        self.world.hud_center = anchor;
        let parts = pet_view.map(|view| self.pet_parts(view));
        self.world.set_pet(parts);
        let taskbar = self.launch_settings.intercept.taskbar;
        self.world.set_local_ground(
            self.canvas_mode
                .local()
                .then(|| projection::monitor_ground(&self.desktop, self.hud.screen, taskbar)),
        );
        Ok(())
    }

    fn show_mode(&mut self, mode: Floating, now: Instant) -> io::Result<()> {
        let old = self.profile.data["overlay_floating"].take();
        self.profile.data["overlay_floating"] = json!(match mode {
            Floating::Hidden => "hidden",
            Floating::Hud => "hud",
            Floating::Pet => "pet",
        });
        if let Err(error) = self.profile.save() {
            self.profile.data["overlay_floating"] = old;
            return Err(error);
        }
        self.update_hud(false, now)?;
        self.apply_z_order()
    }

    fn reset_hud(&mut self, now: Instant) -> io::Result<()> {
        self.hud.anchor = None;
        self.profile.data["overlay_pet_edge"] = json!("free");
        if let Some(motion) = &mut self.hud.pet {
            motion.place(pet::Dock::Free);
        }
        self.local_projection = None;
        self.profile.data["overlay_screen_index"] = json!(0);
        if !self.hidden_replay {
            self.hud.trigger_pop(now, 0.9, 0.22);
        }
        self.update_hud(false, now)?;
        self.apply_z_order()?;
        self.hud.save_position(&self.desktop, &mut self.profile)
    }

    fn start_tutorial(&mut self, step: usize, now: Instant) -> io::Result<()> {
        // Saving the place may fail. The lesson can still be given.
        self.tutorial = Some(tutorial::Tutorial::new(step, self.bench));
        if step == 0 {
            self.warm_speech(tutorial::FIRST_LINE);
        }
        if step == 0
            && let Some(motion) = &mut self.hud.pet
        {
            motion.place(pet::Dock::Free);
            self.profile.data["overlay_pet_edge"] = json!("free");
            self.hud.centre_pet(&self.desktop, &self.profile.data);
            self.local_projection = None;
            self.update_hud(false, now)?;
            self.apply_z_order()?;
            self.hud.save_position(&self.desktop, &mut self.profile)?;
        }
        Ok(())
    }

    /// Let the lesson speak, wave and remember where it got to.
    fn teach(&mut self, now: Instant) -> io::Result<()> {
        let Some(tutorial) = &mut self.tutorial else {
            return Ok(());
        };
        let mut line = None;
        tutorial.pause(self.hud.pet.is_none());
        if let Some(motion) = &mut self.hud.pet {
            if self.speech.is_none() {
                line = tutorial.advance(now);
            } else if let (Some(speech), Some(words)) = (&mut self.speech, tutorial.keep()) {
                speech.keep(words);
            }
            motion.greet(tutorial.waving(), now);
        }
        let done = tutorial.done();
        let step = if done { 0 } else { tutorial.step() + 1 };
        if done {
            self.tutorial = None;
        }
        window::TEACHING.store(!done, std::sync::atomic::Ordering::Relaxed);
        if let Some(line) = line {
            self.say(line, now)?;
        }
        if self.profile.data["overlay_tutorial"] != json!(step) {
            self.profile.data["overlay_tutorial"] = json!(step);
            self.profile.save()?;
        }
        Ok(())
    }

    fn reload(&mut self, profile: Profile, now: Instant) -> io::Result<()> {
        let routes = keycap_profile::device_rows(&profile.data);
        for old in &self.routes {
            if !routes.iter().any(|d| d.kind == old.kind && d.source == old.source && d.layout == old.layout) {
                if old.kind == keycap_profile::DeviceKind::Mouse {
                    self.last_wheel.remove(&old.source);
                    self.wheel_release.retain(|(key,_)| key.source != old.source);
                }
                if old.source != 0 { self.keys.clear_source(old.source); }
                else { self.keys.clear_default(u8::from(old.kind == keycap_profile::DeviceKind::Mouse)); }
            }
        }
        self.routes = routes;
        let caps_changed = !self.profile.same_caps(&profile);
        self.launch_settings = LaunchSettings::from(&profile.data);
        if profile.data["overlay_hud_position"] != self.profile.data["overlay_hud_position"]
            || profile.data["overlay_hud_has_saved_position"]
                != self.profile.data["overlay_hud_has_saved_position"]
            || profile.data["overlay_screen_index"] != self.profile.data["overlay_screen_index"]
        {
            self.profile = profile;
            self.local_projection = None;
            self.hud.read_position(&self.desktop, &self.profile.data);
        } else {
            self.profile = profile;
        }
        for (setting, device) in [("mouse_input_enabled", 1), ("gamepad_input_enabled", 2)] {
            if self.profile.data[setting] == false {
                self.keys.clear_device(device);
                if device == 1
                    && !std::mem::take(&mut self.wheel_release).is_empty()
                    && self.keys.top().is_none()
                    && let Some(motion) = &mut self.hud.pet
                {
                    motion.release_stem(now, false);
                }
            }
        }
        self.desktop
            .apply_boundaries(&mut self.world, self.launch_settings.intercept);
        if caps_changed {
            self.renderer.invalidate_sprites(&self.world, &self.keys);
            self.renderer
                .warm_keys(&self.profile, &self.launch_settings);
        }
        self.update_hud(false, now)?;
        self.apply_z_order()
    }

    fn change_display(&mut self) -> io::Result<()> {
        let updated = Desktop::read()?;
        let identical = |a: &RECT, b: &RECT| {
            (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
        };
        if identical(&self.desktop.rect, &updated.rect)
            && self.desktop.screens.len() == updated.screens.len()
            && self
                .desktop
                .screens
                .iter()
                .zip(&updated.screens)
                .all(|(a, b)| {
                    identical(&a.real, &b.real) && identical(&a.work, &b.work) && a.scale == b.scale
                })
        {
            return Ok(());
        }
        let (old_width, old_height) = self.desktop.dimensions();
        if !identical(&self.desktop.rect, &updated.rect) {
            self.canvas.resize_canvas(updated.rect)?;
            self.canvas_moves += 1;
        }
        self.desktop = updated;
        let (w, h) = self.desktop.dimensions();
        if self.canvas_mode == CanvasMode::Full && (w != old_width || h != old_height) {
            self.renderer.resize(w, h)?;
        }
        let mut world = World::new(w, h, self.world.hud_center, Vec::new());
        world.spawned = self.world.spawned;
        self.desktop
            .apply_boundaries(&mut world, self.launch_settings.intercept);
        self.world = world;
        self.last_frame = None;
        let now = Instant::now();
        self.draw(now)?;
        if !self.hidden_replay && !self.canvas_mode.dynamic() {
            self.canvas.place(
                Some(self.desktop.rect),
                self.profile.data["overlay_always_on_top"] != false,
            )?;
            self.peak_canvas_area = self.peak_canvas_area.max(window::area(self.desktop.rect));
        }
        self.hud.read_position(&self.desktop, &self.profile.data);
        self.update_hud(false, now)?;
        self.apply_z_order()
    }

    fn draw(&mut self, now: Instant) -> io::Result<bool> {
        self.renderer.prepare(&self.world, now);
        let target = match self.canvas_mode {
            CanvasMode::Full => {
                return self.renderer.draw(&self.world, now, !self.frame_budget.low);
            }
            CanvasMode::Bounded | CanvasMode::Small => {
                self.local_projection = None;
                self.desktop
                    .active_canvas(self.renderer.visible_extents(&self.world))
                    .map(|candidate| {
                        // A little headroom avoids allocations while a key travels.
                        let screen = self.desktop.rect;
                        let mut rect = RECT {
                            left: (candidate.left - 384).max(screen.left),
                            top: (candidate.top - 384).max(screen.top),
                            right: (candidate.right + 384).min(screen.right),
                            bottom: (candidate.bottom + 384).min(screen.bottom),
                        };
                        if let Some(old) = self.active_canvas.filter(|p| p.scale == 1.) {
                            let r = old.rect;
                            if window::contains(r, candidate) {
                                // A long run can span multiple monitors. Reclaim the
                                // surface only after the crowd has stayed small.
                                if window::area(rect) * 2 >= window::area(r) {
                                    self.spare_since = None;
                                    return old;
                                }
                                if now
                                    .saturating_duration_since(*self.spare_since.get_or_insert(now))
                                    < Duration::from_secs(1)
                                {
                                    return old;
                                }
                            } else {
                                if candidate.left >= r.left {
                                    rect.left = r.left;
                                }
                                if candidate.top >= r.top {
                                    rect.top = r.top;
                                }
                                if candidate.right <= r.right {
                                    rect.right = r.right;
                                }
                                if candidate.bottom <= r.bottom {
                                    rect.bottom = r.bottom;
                                }
                            }
                        }
                        self.spare_since = None;
                        Projection::bounded(rect, &self.desktop)
                    })
            }
            CanvasMode::LocalVisuals | CanvasMode::LocalComposite => {
                if self.world.bodies.is_empty() {
                    self.local_projection = None;
                    None
                } else {
                    // Freeze the view across combo text-width changes. Explicit HUD moves
                    // or a monitor change invalidate it before the next frame.
                    Some(*self.local_projection.get_or_insert_with(|| {
                        Projection::local(&self.desktop, self.hud.screen, self.world.hud_center)
                    }))
                }
            }
        };

        if let Some(target) = target {
            if self
                .active_canvas
                .is_none_or(|active| !active.matches(target))
            {
                let (width, height) = self.desktop.dimensions();
                self.renderer.configure_canvas(
                    target,
                    self.canvas_mode.local(),
                    [width as u32, height as u32],
                    self.desktop.local(target.rect.left, target.rect.top),
                )?;
                self.peak_canvas_area = self.peak_canvas_area.max(window::area(target.rect));
                self.active_canvas = Some(target);
            }
        } else {
            self.spare_since = None;
            if self.active_canvas.take().is_some() {
                self.canvas.hide();
                self.canvas_shown = false;
            }
            self.renderer.idle()?;
            return Ok(true);
        }
        let committed = self
            .renderer
            .draw(&self.world, now, !self.frame_budget.low)?;
        if committed && target.is_some() && !self.canvas_shown {
            self.canvas_shown = true;
            self.apply_z_order()?;
        }
        Ok(committed)
    }

    // False means the editor thread is still starting or releasing its window.
    fn open(&mut self, settings: bool) -> io::Result<bool> {
        if self
            .workbench
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            let hwnd = window::workbench();
            if hwnd.is_null() {
                return Ok(false);
            }
            window::show_workbench(hwnd, settings);
            return Ok(true);
        }
        // Keep editing, dialogs and GDI+ on a separate message queue. Closing it
        // releases all editor textures while the same process continues simulating.
        let listener = self.canvas.0 as usize;
        self.workbench = Some(std::thread::Builder::new().name("workbench".into()).spawn(
            move || {
                if let Err(error) = keycap_workbench::run_embedded(settings, listener) {
                    let _ = fs::write(
                        user_dir().join("keycap_workbench_error.txt"),
                        error.to_string(),
                    );
                }
            },
        )?);
        Ok(true)
    }

    fn close_editor(&mut self) -> bool {
        let Some(thread) = self.workbench.as_ref() else {
            return true;
        };
        if !thread.is_finished() {
            let hwnd = window::workbench();
            if hwnd.is_null() {
                return false;
            }
            unsafe {
                SendMessageW(hwnd, WM_CLOSE, 0, 0);
                if IsWindow(hwnd) != 0 {
                    return false;
                }
            }
        }
        if let Some(thread) = self.workbench.take() {
            let _ = thread.join();
        }
        true
    }

    fn layout(&self, key: Key) -> &str {
        if key.source != 0 && let Some(d) = self.routes.iter().find(|d| d.source == key.source) {
            return &d.layout;
        }
        let data = &self.profile.data;
        match key.device() {
            1 => "mouse_device",
            2 => data["gamepad_visual_layout_id"]
                .as_str()
                .unwrap_or("gamepad_xbox"),
            _ => data["current_layout_id"].as_str().unwrap_or("full_104"),
        }
    }

    fn resolve_cap(&mut self, key: Key) -> io::Result<pet::Mounted> {
        let layout = self.layout(key);
        let id = key.id();
        let label = key.display(true, keycap_profile::template(layout));
        let value = self
            .profile
            .runtime_style(layout, &id)
            .unwrap_or_else(|| keycap_profile::default_cap_style(&id));
        let style = keycap_spec::KeycapStyle::from(&value);
        let size = self.launch_settings.size(keycap_profile::template(layout), &id);
        self.renderer
            .sprite(&self.world, &self.keys, key, &label, size, &style)
    }

    fn input(&mut self, key: Key, down: bool, now: Instant) -> io::Result<()> {
        // The hardware hook still passes the input to the foreground program.
        // Do not buffer a second shower of keys for the end of a sentence.
        if self.speech.is_some() {
            return Ok(());
        }
        if (key.device() == 1 && self.profile.data["mouse_input_enabled"] == false)
            || (key.device() == 2 && self.profile.data["gamepad_input_enabled"] == false)
        {
            return Ok(());
        }
        if down {
            let old_combo =
                (self.hidden_replay && self.hud.pet.is_none()).then(|| self.keys.combo.clone());
            if self.keys.press(key, key.display(false, keycap_profile::template(self.layout(key)))) && self.hud.visible {
                if let Some(motion) = &mut self.hud.pet {
                    motion.press(now);
                    self.update_hud(false, now)?;
                } else if !self.hidden_replay {
                    self.hud.trigger_pop(now, 0.7, 0.35);
                    self.update_hud(false, now)?;
                } else if old_combo.as_ref() != Some(&self.keys.combo) {
                    self.update_hud(false, now)?;
                }
            }
        } else if let Some(released) = self.keys.release(key) {
            let cap = match released.cap {
                Some(cap) => cap,
                None => self.resolve_cap(key)?,
            };
            self.renderer.last = Some(cap);
            if self.hud.visible && self.hud.pet.is_none() && !self.hidden_replay {
                self.hud.trigger_pop(now, 0.7, 0.35);
                self.update_hud(false, now)?;
            }
            self.launch_cap(cap, now);
            if released.top && let Some(motion) = &mut self.hud.pet {
                motion.eject(now, self.keys.top().is_some());
                self.update_hud(false, now)?;
            }
        }
        Ok(())
    }

    fn launch_cap(&mut self, cap: pet::Mounted, now: Instant) {
        let view = self.hud.pet.as_ref().map(|motion| {
            pet::View::new(
                motion.drawn_pose(),
                false,
                Some(cap),
                self.launch_settings.scale,
            )
        });
        let screen = &self.desktop.screens[self.hud.screen];
        let placement = self.hud.placement_rect();
        let plan = launch_plan(
            &self.launch_settings,
            cap.size,
            cap.material,
            placement,
            screen.work,
        );
        self.world.spawn(
            cap.sprite,
            plan.size,
            plan.direction,
            plan.force,
            plan.gravity,
            plan.material,
            now,
        );
        if self.world.bodies.len() > self.frame_budget.limit() {
            self.world.bodies.pop_front();
        }
        if let Some(view) = view {
            let r = self.hud.rect;
            let mut origin = self.desktop.local(r.left, r.top) + view.anchor();
            let mut scale = 1.;
            if self.canvas_mode.local() {
                let p = *self.local_projection.get_or_insert_with(|| {
                    Projection::local(&self.desktop, self.hud.screen, self.world.hud_center)
                });
                scale = p.scale;
                origin = p.unproject(&self.desktop, origin);
            }
            // A mechanical switch ejects through its stem, not the jittered HUD slot.
            let body = self.world.bodies.back_mut().unwrap();
            body.position = origin;
            if let Some(speech) = &self.speech {
                body.mark_spoken(speech.launch_vector(plan.direction));
            } else {
                self.renderer.take_off(&self.world, view, scale, now);
            }
        }
        self.world.start_ejection();
        self.peak_bodies = self.peak_bodies.max(self.world.bodies.len());
    }

    fn mouse_event(&mut self, source: u64, word: usize, bits: isize, now: Instant) -> io::Result<()> {
        let code = (word & 0xff) as u32;
        let x = bits as i32;
        let y = ((bits as u64) >> 32) as i32;
        let r = self.hud.rect;
        let over_hud = self.hud.visible
            && if self.hud.pet.is_some() {
                self.hud.window.hit(POINT { x, y })
            } else {
                (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
            };
        let wheel = code == 3 || code == 4;
        let key = Key::mouse(code).from_source(source);
        if word & MOUSE_DOWN != 0
            && code <= 1
            && self.profile.data["mouse_input_enabled"] != false
            && self.canvas.tray_hit(POINT { x, y })
        {
            return Ok(());
        }
        if over_hud && (wheel || word & MOUSE_DOWN != 0) {
            return Ok(());
        }
        if wheel {
            if self
                .last_wheel.get(&source)
                .is_some_and(|last| now.duration_since(*last) < WHEEL_GAP)
            {
                return Ok(());
            }
            if !self.wheel_release.is_empty() {
                // A delayed message pump may receive the next detent first.
                self.advance_pet(now)?;
            }
            self.last_wheel.insert(source, now);
            self.input(key, true, now)?;
            if self.hud.pet.is_some() && self.keys.top() == Some(key) {
                self.wheel_release.push((key, now + WHEEL_HOLD));
                Ok(())
            } else {
                self.input(key, false, now)
            }
        } else {
            self.input(key, word & MOUSE_DOWN != 0, now)
        }
    }

    fn log_error(&mut self, message: String) {
        if self.diagnostics.len() < 20 && !self.diagnostics.contains(&message) {
            self.diagnostics.push(message);
        }
    }
}

fn replay_key(index: u32, mixed: bool) -> Key {
    const TEXT: &[u8] = b"THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG ";
    if mixed {
        match index % 10 {
            0..=2 => return Key::mouse(index % 10),
            3 => return Key::mouse(3),
            4..=6 => return Key::pad(index % 10 - 4),
            7 => return Key::pad(12),
            8 => return Key::pad(21),
            _ => (),
        }
    }
    Key::new(u32::from(TEXT[index as usize % TEXT.len()]), 0, false)
}

fn run(options: &Options, log: &mut dyn Write) -> io::Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if !options.hidden_replay
        && options.exit.is_none()
        && window::activate_existing(options.open_settings.unwrap_or(false))
    {
        return Ok(());
    }
    let _apartment = Apartment::start()?;
    let instance = unsafe { GetModuleHandleW(ptr::null()) } as HINSTANCE;
    Window::register(instance)?;
    let synthetic = options.keys > 0 || options.exit.is_some();
    let mut profile = Profile::load()?;
    // Measurements keep the ordinary start position and stay silent.
    let lesson = profile.data["overlay_tutorial"].take();
    let teach = !synthetic && !options.hidden_replay;
    if teach {
        profile.data["overlay_tutorial"] = lesson.clone();
    }
    let mut app = App::new(
        instance,
        profile,
        options.mode,
        options.hidden_replay,
    )?;
    app.profile.data["overlay_tutorial"] = lesson;
    if app.profile.is_new()
        && !options.hidden_replay
        && options.exit.is_none()
        && std::env::var_os("KEYCAP_USER_DIR").is_none_or(|path| path.is_empty())
    {
        app.profile.save()?;
    }
    app.renderer.warm_keys(&app.profile, &app.launch_settings);
    let mut tray = Tray::new(app.canvas.0);
    if !options.hidden_replay
        && let Err(error) = tray.add()
    {
        writeln!(log, "tray_error={error}")?;
    }
    if let Some(settings) = options.open_settings {
        app.open(settings)?;
    }
    let mut pads = if options.hidden_replay {
        None
    } else {
        match Pads::new(app.canvas.0, &app.routes) {
            Ok(pads) => Some(pads),
            Err(error) => {
                writeln!(log, "gamepad_error={error}")?;
                None
            }
        }
    };
    let _hooks = (!options.hidden_replay)
        .then(|| Hooks::install(app.canvas.0, instance))
        .transpose()?;
    let watch = Watch::start(user_dir())?;
    let wait = Wait::new()?;

    let start = Instant::now();
    let replay = start + Duration::from_secs(u64::from(options.delay));
    let replay_count = options.keys * options.seconds;
    let exit = options
        .exit
        .map(|seconds| start + Duration::from_secs(u64::from(seconds)));
    let refresh = |screen: usize, desktop: &window::Desktop| {
        let r = desktop.screens[screen].real;
        if options.fps > 0 {
            options.fps
        } else {
            keycap_workbench::frame_clock::refresh_hz(
                (r.left + r.right) / 2,
                (r.top + r.bottom) / 2,
            )
        }
    };
    let mut clock_screen = app.hud.screen;
    let fps = refresh(clock_screen, &app.desktop);
    if let Some(motion) = &mut app.hud.pet {
        motion.set_refresh(fps);
    }
    let mut frame = Duration::from_secs_f64(1.0 / f64::from(fps));
    let mut next_frame = None;
    let mut next_profile = None;
    let mut pending_open = None;
    let mut next_pad = start;
    let mut physics_clock = start;
    let mut replayed = 0u32;
    let mut report = start + Duration::from_secs(1);
    let mut message = MSG::default();
    let mut quit = false;
    let mut ready_gpu = true;
    let (width, height) = app.desktop.dimensions();
    writeln!(
        log,
        "ready pid={} mode={} fps={} adapter={} desktop={},{},{width},{height} screens={} connected_gamepads={} tray={}",
        std::process::id(),
        app.canvas_mode.name(),
        fps,
        app.renderer.adapter,
        app.desktop.rect.left,
        app.desktop.rect.top,
        app.desktop.screens.len(),
        pads.as_ref().is_some_and(Pads::connected),
        tray.is_added()
    )?;
    app.canvas.report("canvas", log)?;
    app.hud.window.report("hud", log)?;
    app.renderer.report(log)?;
    for monitor in &app.desktop.screens {
        writeln!(
            log,
            "screen={},{},{},{} work={},{},{},{} scale={:.2}",
            monitor.real.left,
            monitor.real.top,
            monitor.real.right,
            monitor.real.bottom,
            monitor.work.left,
            monitor.work.top,
            monitor.work.right,
            monitor.work.bottom,
            monitor.scale
        )?;
    }
    log.flush()?;
    if teach
        && let Some(step @ 1..=6) = app.profile.data["overlay_tutorial"].as_u64()
        && let Err(error) = app.start_tutorial(step as usize - 1, Instant::now())
    {
        app.log_error(format!("开始教程失败 · {error}"));
    }

    loop {
        unsafe {
            while PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if message.message == WM_QUIT {
                    quit = true;
                    break;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let now = Instant::now();
        let mut drag_moved = false;
        while let Some(event) = window::next_event() {
            if drag_moved && !matches!(event, Event::DragMove(_)) {
                app.update_hud(true, now)?;
                drag_moved = false;
            }
            match event {
                Event::Quit => quit = app.close_editor(),
                Event::Input { mouse, origin, key, bits } if !synthetic => {
                    // A click dismisses the editor even when that mouse is not a cap source.
                    let point = POINT { x: bits as i32, y: (bits >> 32) as i32 };
                    let click = mouse && key & MOUSE_DOWN != 0;
                    let mut on_pet = false;
                    if let Some(tutorial) = &mut app.tutorial
                        && origin.is_none()
                        && (click || !mouse && devices::keyboard_event(key, bits).1)
                    {
                        on_pet = click && app.hud.pet.is_some() && app.hud.window.hit(point);
                        tutorial.pressed(on_pet, now);
                    }
                    // During the tutorial a click on the pet repeats its line and keeps the editor.
                    if click && origin.is_none() && app.workbench.is_some() && !on_pet {
                        window::dismiss_outside(point);
                    }
                    let Some(source) = pads.as_ref().map_or_else(|| origin.is_none().then_some(0),
                        |p| p.source(mouse, origin)) else { continue };
                    if mouse {
                        app.mouse_event(source, key, bits, now)?;
                    } else {
                        let (key, down, binding) = devices::keyboard_event(key, bits);
                        let key = key.from_source(source);
                        let was_top = app.hud.pet.is_some() && app.keys.top() == Some(key);
                        if app
                            .keys
                            .allow_hardware_key(key, down, binding || app.speech.is_some())
                        {
                            app.input(key, down, now)?;
                        } else if was_top {
                            app.update_hud(false, now)?;
                        }
                    }
                }
                Event::Input { .. } => {}
                Event::Steam(handle, bits) => {
                    if let Some(pads) = pads.as_mut()
                        && let Some((source,prior)) = pads.report(handle,bits,now)
                        && !synthetic
                    {
                        for (key,down) in devices::changes(source,prior,bits) {
                            app.input(key,down,now)?;
                        }
                    }
                }
                Event::Gamepads => {
                    if let Some(pads) = pads.as_mut() {
                        if let Err(e) = pads.refresh() {
                            app.log_error(format!("刷新输入设备失败：{e}"));
                        }
                    }
                    next_pad = now;
                }
                Event::Display => {
                    app.change_display()?;
                    clock_screen = usize::MAX; // Refresh rate alone need not change the desktop bounds.
                }
                Event::TrayReady => {
                    app.apply_z_order()?;
                    if !options.hidden_replay
                        && let Err(error) = tray.add()
                    {
                        app.log_error(format!("托盘恢复失败：{error}"));
                    }
                }
                Event::Activated => {
                    if app.profile.data["overlay_always_on_top"] != false {
                        app.apply_z_order()?;
                    }
                }
                Event::CheckOrder => app.check_order()?,
                Event::Look(right) => {
                    if let Some(pet) = &mut app.hud.pet {
                        pet.notice_cursor(right, now);
                    }
                }
                Event::DragStart(point) => {
                    if let Some(tutorial) = &mut app.tutorial {
                        let scale = app.desktop.screens[app.hud.screen].scale;
                        tutorial.grabbed((point.x, point.y), scale);
                    }
                    if app.hud.begin_drag(point) {
                        app.update_hud(false, now)?;
                    }
                }
                Event::DragMove(point) => {
                    if let Some(tutorial) = &mut app.tutorial {
                        tutorial.dragged((point.x, point.y));
                    }
                    drag_moved |= app.hud.drag_to(point, now);
                }
                Event::DragEnd => {
                    if let Err(error) = app.hud.finish_drag(&app.desktop, &mut app.profile) {
                        app.log_error(format!("保存 HUD 位置失败：{error}"));
                    }
                    if let (Some(tutorial), Some(motion)) = (&mut app.tutorial, &app.hud.pet) {
                        tutorial.released(motion.dock, now);
                    }
                }
                Event::Speak => {
                    if let Err(error) = app.say(speech::EXAMPLE, now) {
                        app.log_error(format!("键帽交流失败 · {error}"));
                    }
                }
                Event::Tutorial => {
                    if let Some(tutorial) = &mut app.tutorial {
                        tutorial.finish();
                    } else if let Err(error) = app
                        .show_mode(Floating::Pet, now)
                        .and_then(|_| app.start_tutorial(0, now))
                    {
                        app.log_error(format!("重看教程失败 · {error}"));
                    }
                }
                Event::Workbench(report) => {
                    app.bench = report;
                    if let Some(tutorial) = &mut app.tutorial {
                        tutorial.workbench(report);
                    }
                }
                Event::Show(mode) => {
                    if let Err(error) = app.show_mode(mode, now) {
                        app.log_error(format!("切换悬浮控件失败 · {error}"));
                    }
                }
                Event::ResetHud => {
                    if let Err(error) = app.reset_hud(now) {
                        app.log_error(format!("重置 HUD 失败：{error}"));
                    }
                }
                Event::Open { settings } => {
                    // As in the original overlay, a tray recall also restores the
                    // requested order after Show Desktop or a fullscreen app.
                    app.apply_z_order()?;
                    pending_open = Some(settings);
                }
            }
        }
        if drag_moved {
            app.update_hud(true, now)?;
        }
        if quit || exit.is_some_and(|exit| now >= exit) {
            break;
        }
        if let Some(settings) = pending_open.take() {
            match app.open(settings) {
                Ok(false) => pending_open = Some(settings),
                Ok(true) => {}
                Err(error) => app.log_error(format!("打开工作台失败：{error}")),
            }
        }
        if next_profile.is_some_and(|at| now >= at) {
            match Profile::load() {
                Ok(profile) if profile.data != app.profile.data => {
                    if let Err(error) = app.reload(profile, now) {
                        app.log_error(format!("重读配置失败：{error}"));
                    }
                    if let Some(pads) = pads.as_mut() {
                        if let Err(e) = pads.select(&app.routes) {
                            app.log_error(format!("更新输入设备失败：{e}"));
                        }
                        next_pad = now;
                    }
                }
                Ok(_) => {}
                Err(error) => app.log_error(format!("重读配置失败：{error}")),
            }
            next_profile = None;
        }
        let steam_deadline = pads.as_mut().and_then(|p| p.expire(now));
        if let Some(pads) = &mut pads && !pads.detached.is_empty() {
            for source in pads.detached.drain(..) { app.keys.clear_source(source); }
            app.update_hud(false,now)?;
        }
        let pad_active = !synthetic
            && app.profile.data["gamepad_input_enabled"] != false
            && (pads.as_ref().is_some_and(Pads::connected) || next_pad <= now);
        if pad_active && now >= next_pad {
            if let Some(pads) = pads.as_mut() {
                for (key, down) in pads.read() {
                    app.input(key, down, now)?;
                }
            }
            next_pad = now + PAD_INTERVAL;
        }

        let replay_due = |count| {
            replay + Duration::from_secs_f64(f64::from(count) / f64::from(options.keys.max(1)))
        };
        while replayed < replay_count && now >= replay_due(replayed) {
            let key = replay_key(replayed, options.mixed);
            app.input(key, true, now)?;
            app.input(key, false, now)?;
            replayed += 1;
        }

        if app.speech.as_ref().is_some_and(|s| now >= s.next)
            && let Err(error) = app.speak_beat(now)
        {
            app.speech = None;
            app.log_error(format!("键帽交流失败 · {error}"));
        }
        if let Err(error) = app.teach(now) {
            app.log_error(format!("首次使用教程失败 · {error}"));
        }
        app.advance_pet(now)?;
        let now = Instant::now();
        if app.hud.pet_retry.is_some_and(|at| at <= now) {
            app.hud.finish_pet(&mut app.renderer)?;
        }
        if app.hud.screen != clock_screen {
            clock_screen = app.hud.screen;
            let hz = refresh(clock_screen, &app.desktop);
            frame = Duration::from_secs_f64(1. / f64::from(hz));
            if let Some(motion) = &mut app.hud.pet {
                motion.set_refresh(hz);
            }
        }
        if next_frame.is_none() && (!app.world.bodies.is_empty() || app.hud.is_animating()) {
            next_frame = Some(now);
            // Seed the first interpolation pair now. Otherwise both of the
            // first two frames on a >120 Hz monitor show the same position.
            physics_clock = now - STEP;
        }
        if let Some(scheduled) = next_frame.filter(|scheduled| now >= *scheduled) {
            if app.hud.is_animating() {
                app.update_hud(false, now)?;
            }
            let work_started = Instant::now();
            let had_bodies = !app.world.bodies.is_empty();
            app.world.expire(now);
            let active = !app.world.bodies.is_empty();
            if active {
                physics_clock = physics_clock.max(now - STEP * 8);
                while physics_clock + STEP <= now {
                    app.world.step();
                    physics_clock += STEP;
                }
            }
            if had_bodies || active || !app.canvas_mode.dynamic() || app.canvas_shown {
                app.paints += 1;
                // Some compositor-driven band changes arrive without a
                // window message. Reuse the active frame clock, never wake
                // an idle overlay or repeatedly raise an already pinned one.
                if app.canvas_shown && app.paints.is_multiple_of(16) {
                    app.check_order()?;
                }
                app.renderer.phase = (now.saturating_duration_since(physics_clock).as_secs_f32()
                    / STEP.as_secs_f32())
                .min(1.);
                ready_gpu = app.draw(now)?;
                if app.frame_budget.sample(
                    app.world.bodies.len(),
                    work_started.elapsed(),
                    app.renderer.gpu_ms,
                    ready_gpu || app.renderer.occluded,
                    frame,
                ) {
                    let excess = app
                        .world
                        .bodies
                        .len()
                        .saturating_sub(app.frame_budget.limit());
                    app.world.bodies.drain(..excess);
                    writeln!(
                        log,
                        "render cap_limit={} reason=frame_budget",
                        app.frame_budget.limit()
                    )?;
                }
                if ready_gpu {
                    app.commits += 1;
                    if active {
                        app.active_paints += 1;
                    }
                }
            } else {
                ready_gpu = true;
            }
            // A hidden, empty animation window needs no retry, even if the desktop
            // compositor did not accept its final transparent frame.
            let retry_visible = !ready_gpu
                && !app.renderer.occluded
                && (!app.canvas_mode.dynamic() || app.canvas_shown);
            // An inactive Windows desktop declines presentation. Keep physics
            // current, but do not spend the full refresh rate on invisible frames.
            let interval = if app.renderer.occluded {
                frame.max(Duration::from_millis(32))
            } else {
                frame
            };
            next_frame = (active || retry_visible || app.hud.is_animating()).then(|| {
                keycap_workbench::frame_clock::advance(scheduled, Instant::now(), interval)
            });
            if had_bodies || active {
                app.last_frame = Some(now);
            }
        }

        if options.log.is_some() && now >= report {
            let r = app.hud.rect;
            let (canvas, visible) = app.canvas.snapshot()?;
            let visible_area = if !visible {
                0
            } else {
                app.active_canvas
                    .map_or_else(|| window::area(canvas), |p| window::area(p.rect))
            };
            writeln!(
                log,
                "t_ms={} replayed={replayed} spawned={} live={} peak={} paints={} commits={} active_commits={} gpu_ready={ready_gpu} cap_limit={} gpu_ms={:.3} hud={},{},{},{} canvas={},{},{},{} canvas_visible={visible} canvas_area={visible_area} canvas_moves={} canvas_mode={} projection_scale={:.6}",
                (now - start).as_millis(),
                app.world.spawned,
                app.world.bodies.len(),
                app.peak_bodies,
                app.paints,
                app.commits,
                app.active_paints,
                app.frame_budget.limit(),
                app.renderer.gpu_ms.unwrap_or(-1.),
                r.left,
                r.top,
                r.right,
                r.bottom,
                canvas.left,
                canvas.top,
                canvas.right,
                canvas.bottom,
                app.canvas_moves,
                app.canvas_mode.name(),
                app.active_canvas.map_or(0.0, |projection| projection.scale)
            )?;
            log.flush()?;
            report = now + Duration::from_secs(1);
        }
        for error in app.diagnostics.drain(..) {
            writeln!(log, "warning={error}")?;
        }

        let next = [
            next_frame,
            app.hud.pet.as_ref().map(pet::Motion::deadline),
            app.wheel_release.iter().map(|(_, due)| *due).min(),
            app.hud.pet_retry,
            app.speech.as_ref().map(|s| s.next),
            app.tutorial
                .as_ref()
                .filter(|_| app.hud.pet.is_some())
                .and_then(tutorial::Tutorial::deadline),
            next_profile,
            pending_open.map(|_| now + Duration::from_millis(16)),
            steam_deadline,
            exit,
            pads.as_ref()
                .is_some_and(Pads::connected)
                .then_some(next_pad)
                .filter(|_| pad_active),
            (replayed < replay_count).then(|| replay_due(replayed)),
            options.log.is_some().then_some(report),
        ]
        .into_iter()
        .flatten()
        .min();
        if wait.event(&watch, next)? {
            watch.rearm()?;
            next_profile = Some(Instant::now() + PROFILE_SETTLE);
        }
    }
    if !synthetic && app.world.spawned > 0 {
        app.renderer.save_head(&app.profile)?;
    }
    app.renderer.report(log)?;
    app.canvas.report("final_canvas", log)?;
    let last_frame = app.last_frame.map_or(0, |at| (at - start).as_millis());
    writeln!(
        log,
        "summary replayed={replayed} spawned={} live={} peak={} paints={} commits={} active_commits={} last_active_ms={last_frame} peak_canvas_area={} canvas_moves={}",
        app.world.spawned,
        app.world.bodies.len(),
        app.peak_bodies,
        app.paints,
        app.commits,
        app.active_paints,
        app.peak_canvas_area,
        app.canvas_moves
    )?;
    Ok(())
}

fn main() {
    let run_main = || -> io::Result<()> {
        let options = Options::parse()?;
        let mut log: Box<dyn Write> = if let Some(path) = &options.log {
            Box::new(io::BufWriter::new(fs::File::create(path)?))
        } else {
            Box::new(io::sink())
        };
        let result = run(&options, log.as_mut());
        if let Err(error) = &result {
            let _ = writeln!(log, "fatal={error}");
        }
        result
    };
    if let Err(error) = run_main() {
        let dir = user_dir();
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("keycap_overlay_error.txt"), format!("{error}\n"));
        std::process::exit(1);
    }
}
