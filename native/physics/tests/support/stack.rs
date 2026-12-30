pub const CAPS: usize = 80;
pub const HALF: f32 = 54.0;
pub const WIDTH: i32 = 1920;
pub const HEIGHT: i32 = 1080;
pub const TOP: f32 = 8.0;
pub const FLOOR: f32 = 1040.0;
pub const STEPS: usize = 1200;
pub const TAIL: usize = 240;

pub fn positions() -> impl Iterator<Item = (f32, f32)> {
    (0..CAPS).map(|i| {
        let column = (i / 8) as f32;
        let row = (i % 8) as f32;
        let stagger = ((i * 7 % 13) as f32 - 6.0) * 0.22;
        (
            300.0 + column * 126.0 + stagger,
            FLOOR - HALF - 0.4 - row * 108.7,
        )
    })
}

#[derive(Clone, Copy, Default)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
}

impl Pose {
    pub fn new(x: f32, y: f32, angle: f32) -> Self {
        Self { x, y, angle }
    }

    pub fn corner_travel_bound(self, other: Self) -> f32 {
        let rotation = (self.angle - other.angle + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        (self.x - other.x).hypot(self.y - other.y)
            + rotation.abs() * HALF * std::f32::consts::SQRT_2
    }
}

// An independent pose-only SAT measurement, shared by all measured solvers.
pub fn max_penetration(poses: &[Pose; CAPS]) -> f32 {
    let axes = poses.map(|pose| {
        let (s, c) = pose.angle.sin_cos();
        [(c, s), (-s, c)]
    });
    let mut max_depth = 0.0f32;
    for (i, a) in poses.iter().enumerate() {
        let radius = HALF * (axes[i][0].0.abs() + axes[i][0].1.abs());
        max_depth = max_depth
            .max(a.y + radius - FLOOR)
            .max(TOP - (a.y - radius))
            .max(a.x + radius - WIDTH as f32)
            .max(radius - a.x);
        for (j, b) in poses.iter().enumerate().skip(i + 1) {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            if dx.abs() >= 154.0 || dy.abs() >= 154.0 {
                continue;
            }
            let mut depth = f32::INFINITY;
            for (nx, ny) in axes[i].into_iter().chain(axes[j]) {
                let radius = axes[i]
                    .into_iter()
                    .chain(axes[j])
                    .map(|(x, y)| HALF * (x * nx + y * ny).abs())
                    .sum::<f32>();
                depth = depth.min(radius - (dx * nx + dy * ny).abs());
            }
            max_depth = max_depth.max(depth);
        }
    }
    max_depth
}
