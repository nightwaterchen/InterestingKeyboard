//! The switch has its own clock. Only the cap follows input.
mod model;
mod renderer;
#[cfg(test)]
mod tests;
pub(crate) use renderer::PetGpu;

use crate::physics::{PetPart, V};
use keycap_spec::Material;
use std::time::Duration;

pub const BARE: Duration = Duration::from_millis(145);
pub const UNIT: f32 = 146.0;
pub const ELEVATION: f32 = 0.225;
const FLOOR: f32 = 279.0;
const SIDE: f32 = 244.0;
const HEIGHT: f32 = 300.0;
const MAX_YAW: f32 = 0.55;
const PIVOT: f32 = 124.;
const TRAVEL: f32 = 18.;
const CLEARANCE: f32 = TRAVEL * 1.16;

#[derive(Clone, Copy)]
pub struct Mounted {
    pub sprite: u64,
    pub size: (u32, u32),
    pub material: Material,
    pub flat: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Head {
    Orange,
    Bare,
    Key(u64),
}

mod motion;
pub use motion::{Dock, Motion, Pose};

#[derive(Clone, Copy)]
pub struct View {
    pub pose: Pose,
    pub head: Head,
    pub px: f32,
    pub size: [u32; 2],
    pub expanded: bool,
    pub base: (i32, i32),
    pub origin: V,
    pub center: V,
    pub dimensions: V,
    pub lift: f32,
    pub mount_height: f32,
}

impl View {
    pub fn new(pose: Pose, bare: bool, mounted: Option<Mounted>, scale: f32) -> Self {
        let px = scale * 0.56;
        let (head, width, height, flat) = match (bare, mounted) {
            (true, _) => (Head::Bare, 1.0, 1.0, false),
            (_, None) => (Head::Orange, 1.0, 1.0, false),
            (_, Some(cap)) => {
                let (w, h) = cap.size;
                let u = w.min(h).max(1) as f32;
                (Head::Key(cap.sprite), w as f32 / u, h as f32 / u, cap.flat)
            }
        };
        // Keep the feet, drag target and launch axis fixed. Long caps only widen the
        // transparent drawing surface and never move the switch when near an edge.
        let even = |v: f32| (v * px * 0.5).ceil() as u32 * 2;
        let base = (even(SIDE) as i32, even(HEIGHT) as i32);
        // A turned spacebar can project above the rest pose. Reserve the maximum
        // once for this key so the surface does not resize during a gesture.
        let rise = 0.5 * UNIT * ELEVATION.sin() * (width * MAX_YAW.sin() + height);
        let highest = (166. + CLEARANCE + 0.47 * UNIT) * ELEVATION.cos() + rise;
        // Compare pixel dimensions after rounding. At 65%, the nominal 124.49
        // pixel width rounds up to 126 and is still the regular surface.
        let regular_width = even(342.);
        // The orange reference has a taller, sloped back. Reserve its full
        // travel on the same target as normal caps, including the return spring.
        let regular_height = even(HEIGHT + 32.);
        let mut size = [
            regular_width.max(even((width + height * MAX_YAW.sin()) * UNIT + 8.0)),
            regular_height.max(even(HEIGHT + 2. * (highest + 4. - FLOOR).max(0.))),
        ];
        let (s, c) = pose.roll.sin_cos();
        if pose.roll.abs() > 0.0001 || pose.grip != [0.; 2] || pose.sit > 0. || pose.legs != [0.; 2]
        {
            // Bounding sphere keeps the render target stable through a turn.
            // When settled a wide cap needs room only along its long axis.
            let outer = 0.5 * UNIT * width.hypot(height) + 8.;
            let rise = (Self::mount_height(false) + CLEARANCE - PIVOT + UNIT * 0.24)
                * ELEVATION.cos()
                + outer * ELEVATION.sin();
            let side = (outer * c.abs() + rise * s.abs()).max(199.);
            let tall = (outer * s.abs() + rise * c.abs()).max(200.);
            let rotating = s.abs() > 0.001 && c.abs() > 0.001;
            size = if rotating {
                [even(2. * outer.hypot(rise).max(222.)); 2]
            } else {
                [even(2. * side), even(2. * tall + 24.)]
            };
        }
        let shift_y = (base.1 - size[1] as i32) / 2;
        let pivot = PIVOT * ELEVATION.cos() * px;
        let origin = V::new(
            size[0] as f32 * 0.5 + s * pivot,
            FLOOR * px - shift_y as f32 - pivot + c * pivot,
        );
        let lift = TRAVEL * (1. - pose.press);
        let mount_height = Self::mount_height(flat) + lift;
        let height_px = mount_height * px * ELEVATION.cos();
        let center = origin - V::new(s, c) * height_px;
        let dimensions = V::new(width * UNIT * px, height * UNIT * px);
        Self {
            pose,
            head,
            px,
            size,
            expanded: size[0] > regular_width || size[1] > regular_height,
            base,
            origin,
            center,
            dimensions,
            lift,
            mount_height,
        }
    }

    pub fn pivot(&self) -> V {
        V::new(
            self.base.0 as f32 * 0.5,
            (FLOOR - PIVOT * ELEVATION.cos()) * self.px,
        )
    }

    pub fn mount_height(flat: bool) -> f32 {
        166.0 + 0.235 * UNIT * if flat { 0.43 } else { 1.0 }
    }

    pub fn offset(&self) -> (i32, i32) {
        (
            (self.base.0 - self.size[0] as i32) / 2,
            (self.base.1 - self.size[1] as i32) / 2,
        )
    }

    pub fn anchor(&self) -> V {
        let (x, y) = self.offset();
        self.center + V::new(x as f32, y as f32)
    }

    /// Coarse head and housing silhouettes only. Transparent padding, shadows
    /// and the gaps between the hands and feet never become a window-sized wall.
    pub fn collision_parts(&self, anchor: V, scale: f32) -> [PetPart; 2] {
        let (s, c) = self.pose.roll.sin_cos();
        let (u, v) = self.pose.yaw.sin_cos();
        let axis = V::new(s, c);
        let px = self.px;
        let part = |offset: V, half: V| PetPart {
            center: anchor + offset * (1. / scale),
            half: V::new(
                half.x * c.abs() + half.y * s.abs(),
                half.x * s.abs() + half.y * c.abs(),
            ) * (1. / scale),
        };
        let head = if self.head == Head::Bare {
            part(axis * (18. * px), V::new(24., 21.) * px)
        } else {
            let w = self.dimensions.x;
            let d = self.dimensions.y;
            let half_width = (w * v.abs() + d * u.abs()) * 0.47 - 0.055 * w.min(d);
            let half_depth = (w * u.abs() + d * v.abs()) * 0.5;
            let skirt = (self.mount_height - 166. - self.lift) * ELEVATION.cos() * px;
            // Only the raised crown reaches the top of the silhouette.
            // Using the full skirt depth puts an invisible ledge above it.
            let flat = (self.mount_height - self.lift - Self::mount_height(true)).abs() < 0.01;
            let crown = if flat { 0.85 } else { 0.70 };
            part(
                V::default(),
                V::new(
                    half_width,
                    skirt * 0.90 + half_depth * crown * ELEVATION.sin(),
                ),
            )
        };
        let sit = self.pose.sit;
        let body = part(
            self.pivot() - self.anchor() + axis * ((38. - 26. * sit) * px),
            V::new(75. + 21. * u.abs(), 79. - 26. * sit) * px,
        );
        [head, body]
    }

    // Match the cap shader's per-instance depth interval, also for wide/tall keys.
    pub fn depth_unit(&self) -> f32 {
        0.007 * self.px / self.dimensions.x.max(self.dimensions.y)
    }
}

pub fn roll_rows(rows: &mut [[f32; 3]; 3], angle: f32) {
    let (s, c) = angle.sin_cos();
    let [x, y, _] = rows;
    for (u, v) in x.iter_mut().zip(y) {
        (*u, *v) = (*u * c - *v * s, *u * s + *v * c);
    }
}

// Cap local +Z points out through the crown and +Y towards the back of the switch.
pub fn crown_rows(yaw: f32) -> [[f32; 3]; 3] {
    let (s, c) = yaw.sin_cos();
    let (a, b) = ELEVATION.sin_cos();
    [[c, -s, 0.0], [a * s, a * c, b], [-b * s, -b * c, a]]
}
