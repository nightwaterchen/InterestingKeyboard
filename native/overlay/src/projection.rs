use crate::{
    physics::{Ground, V},
    window::Desktop,
};
use windows_sys::Win32::Foundation::RECT;

#[derive(Clone, Copy)]
pub struct Projection {
    pub rect: RECT,
    pub scale: f32,
    pub offset: V,
}

impl Projection {
    pub fn bounded(rect: RECT, desktop: &Desktop) -> Self {
        Self {
            rect,
            scale: 1.0,
            offset: desktop.local(rect.left, rect.top) * -1.0,
        }
    }

    pub fn local(desktop: &Desktop, screen: usize, anchor: V) -> Self {
        let monitor = desktop.screens[screen].real;
        let width = monitor.right - monitor.left;
        let height = monitor.bottom - monitor.top;
        let source = desktop.local(monitor.left, monitor.top);
        let anchor_x = f64::from(anchor.x - source.x).clamp(0.0, f64::from(width));
        let anchor_y = f64::from(anchor.y - source.y).clamp(0.0, f64::from(height));
        // Leave a pixel for floor/ceil so physical raster bounds stay at half width and height.
        let scale = ((f64::from(width / 2 - 1) / f64::from(width))
            .min(f64::from(height / 2 - 1) / f64::from(height))
            * 0.999_999) as f32;
        let scale64 = f64::from(scale);
        let left = f64::from(monitor.left) + anchor_x * (1.0 - scale64);
        let top = f64::from(monitor.top) + anchor_y * (1.0 - scale64);
        let right = left + f64::from(width) * scale64;
        let bottom = top + f64::from(height) * scale64;
        let rect = RECT {
            left: (left.floor() as i32).max(monitor.left),
            top: (top.floor() as i32).max(monitor.top),
            right: (right.ceil() as i32).min(monitor.right),
            bottom: (bottom.ceil() as i32).min(monitor.bottom),
        };
        Self {
            rect,
            scale,
            offset: V::new(
                (left - f64::from(rect.left) - f64::from(source.x) * scale64) as f32,
                (top - f64::from(rect.top) - f64::from(source.y) * scale64) as f32,
            ),
        }
    }

    pub fn unproject(self, desktop: &Desktop, point: V) -> V {
        (point - desktop.local(self.rect.left, self.rect.top) - self.offset) * (1. / self.scale)
    }

    pub fn has_rect(self, rect: RECT) -> bool {
        (
            self.rect.left,
            self.rect.top,
            self.rect.right,
            self.rect.bottom,
        ) == (rect.left, rect.top, rect.right, rect.bottom)
    }

    pub fn matches(self, other: Self) -> bool {
        self.scale == other.scale
            && self.offset.x == other.offset.x
            && self.offset.y == other.offset.y
            && self.has_rect(other.rect)
    }
}

pub fn monitor_ground(desktop: &Desktop, screen: usize, taskbar: bool) -> Ground {
    let monitor = &desktop.screens[screen];
    let r = if taskbar { monitor.work } else { monitor.real };
    let near = desktop.local(r.left, r.top);
    let far = desktop.local(r.right, r.bottom);
    Ground {
        left: near.x,
        right: far.x,
        top: near.y,
        floor: far.y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Monitor, area, contains};

    #[test]
    fn projection_at_the_seam_keeps_one_unit_readable() {
        let right = RECT {
            left: 0,
            top: 0,
            right: 3840,
            bottom: 2160,
        };
        let left = RECT {
            left: -2560,
            top: -360,
            right: 0,
            bottom: 1080,
        };
        let desktop = Desktop {
            rect: RECT {
                left: -2560,
                top: -360,
                right: 3840,
                bottom: 2160,
            },
            screens: vec![
                Monitor {
                    real: right,
                    work: right,
                    scale: 2.0,
                },
                Monitor {
                    real: left,
                    work: left,
                    scale: 1.0,
                },
            ],
        };
        for (screen, x, y) in [(0, 1920, 128), (0, 96, 128), (1, -850, -250), (1, -96, 300)] {
            let anchor = desktop.local(x, y);
            let projection = Projection::local(&desktop, screen, anchor);
            let monitor = desktop.screens[screen].real;
            assert!(contains(monitor, projection.rect));
            assert!(area(projection.rect) * 4 <= area(monitor));
            assert!(108.0 * projection.scale >= 50.0);
            let projected = anchor * projection.scale + projection.offset;
            assert!((projected.x + projection.rect.left as f32 - x as f32).abs() < 0.001);
            assert!((projected.y + projection.rect.top as f32 - y as f32).abs() < 0.001);
            let near =
                desktop.local(monitor.left, monitor.top) * projection.scale + projection.offset;
            let far =
                desktop.local(monitor.right, monitor.bottom) * projection.scale + projection.offset;
            assert!(near.x >= -0.001 && near.y >= -0.001);
            assert!(far.x <= (projection.rect.right - projection.rect.left) as f32 + 0.001);
            assert!(far.y <= (projection.rect.bottom - projection.rect.top) as f32 + 0.001);
        }
    }
}
