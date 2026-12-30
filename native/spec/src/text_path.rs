//! The guide, the hit test and the printed letters share one path in key pitches.
pub type Point = (f32, f32);
pub type Guide = [Point; 2];

const STEPS: usize = 48;
pub struct TextPath {
    pub points: [Point; STEPS + 1],
    distances: [f32; STEPS + 1],
}

impl TextPath {
    // Positive bend is a signed distance from the chord to the middle of the arc.
    pub fn new([a, b]: Guide, bend: f32) -> Self {
        let (x, y) = (b.0 - a.0, b.1 - a.1);
        let chord = x.hypot(y).max(0.0001);
        let points = std::array::from_fn(|i| {
            let t = i as f32 / STEPS as f32;
            let h = 4. * bend * t * (1. - t) / chord;
            (a.0 + x * t - y * h, a.1 + y * t + x * h)
        });
        let mut distances = [0.; STEPS + 1];
        for (i, p) in points.windows(2).enumerate() {
            distances[i + 1] = distances[i] + (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1);
        }
        Self { points, distances }
    }

    pub fn midpoint(&self) -> Point {
        self.points[STEPS / 2]
    }
    pub fn length(&self) -> f32 {
        self.distances[STEPS]
    }

    // Arc-length placement avoids crowding the middle of a bent line.
    // Overhanging letters continue along the end tangent.
    pub fn at(&self, distance: f32) -> (Point, f32) {
        let j = self
            .distances
            .partition_point(|&d| d < distance)
            .clamp(1, STEPS);
        let a = self.points[j - 1];
        let b = self.points[j];
        let t = (distance - self.distances[j - 1])
            / (self.distances[j] - self.distances[j - 1]).max(0.000001);
        let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let slope = |i: usize| {
            let l = self.points[i.saturating_sub(1)];
            let r = self.points[(i + 1).min(STEPS)];
            (r.0 - l.0, r.1 - l.1)
        };
        let (u, v) = slope(j - 1);
        let (x, y) = slope(j);
        let s = t.clamp(0., 1.);
        (p, (v + (y - v) * s).atan2(u + (x - u) * s))
    }

    pub fn distance_to(&self, p: Point) -> f32 {
        self.points
            .windows(2)
            .map(|seg| {
                let (a, b) = (seg[0], seg[1]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let (u, v) = (p.0 - a.0, p.1 - a.1);
                let t = ((u * dx + v * dy) / (dx * dx + dy * dy).max(0.000001)).clamp(0., 1.);
                (u - t * dx).hypot(v - t * dy)
            })
            .fold(f32::INFINITY, f32::min)
    }
}

pub fn vertical([a, b]: Guide) -> bool {
    (a.0 - b.0).abs() < (a.1 - b.1).abs() * 0.25
}

// Normalize the geometric path independently from the reading direction.
pub fn canonical([a, b]: Guide, bend: f32) -> (Guide, f32, bool) {
    let flip = if vertical([a, b]) {
        b.1 < a.1
    } else {
        b.0 < a.0
    };
    if flip {
        ([b, a], -bend, true)
    } else {
        ([a, b], bend, false)
    }
}
