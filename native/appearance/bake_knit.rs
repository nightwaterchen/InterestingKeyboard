//! Bake one seamless 3 x 4 stockinette swatch. All caps share the same
//! undyed stitch normals, fibre shading and height, including the mip chain.
use std::f32::consts::TAU;

const N: i32 = 384;
const UNIT: f32 = N as f32 / 3.;
const COUNT: usize = (N * N) as usize;

fn index(x: i32, y: i32) -> usize {
    (x.rem_euclid(N) + N * y.rem_euclid(N)) as usize
}

// One continuous course. The crown and the sinker loop tuck behind the
// two raised legs. Adjacent rows overlap in depth, not just on the UV plane.
fn curve(row: f32, u: f32) -> [f32; 3] {
    let t = u * TAU;
    let phase = t / 3. + row * 0.5 * TAU;
    let (s, c) = t.sin_cos();
    let x = u + 0.245 * (2. * t).sin() + 0.038 * phase.sin();
    let y = row * 0.75 + 0.665 * c + 0.041 * (2. * phase).cos();
    let z = 0.187 * (s * s - c * c) + 0.033 * phase.cos();
    [x * UNIT, y * UNIT, z * UNIT]
}

#[derive(Clone, Copy, Default)]
struct Sample {
    height: f32,
    normal: [f32; 2],
    ply: f32,
    lint: f32,
}

pub fn tile() -> Vec<u8> {
    let mut field = vec![
        Sample {
            height: -UNIT,
            ..Sample::default()
        };
        COUNT
    ];
    // Sweep a circular cross section along each course. Keep the upper
    // envelope where one loop passes through the next.
    const STEPS: usize = 480;
    for row in 0..4 {
        for i in 0..3 * STEPS {
            let u = i as f32 / STEPS as f32;
            let [cx, cy, cz] = curve(row as f32, u);
            let [x1, y1, _] = curve(row as f32, u + 0.001);
            let [dx, dy] = [x1 - cx, y1 - cy];
            let inv = dx.hypot(dy).recip();
            let r = UNIT * (0.237 + 0.020 * (u * TAU * 3. + row as f32).sin());
            let twist = u * TAU * 14. + row as f32 * 2.4;
            for y in (cy - r).floor() as i32..=(cy + r) as i32 {
                let v = y as f32 + 0.5 - cy;
                let span = (r * r - v * v).max(0.).sqrt();
                for x in (cx - span).floor() as i32..=(cx + span) as i32 {
                    let pixel = &mut field[index(x, y)];
                    if cz + r <= pixel.height {
                        continue;
                    }
                    let h = x as f32 + 0.5 - cx;
                    let dz = r * r - h * h - v * v;
                    if dz <= 0. {
                        continue;
                    }
                    let height = cz + dz.sqrt();
                    if height <= pixel.height {
                        continue;
                    }
                    let across = (dx * v - dy * h) * inv / r;
                    let phase = twist + 5.6 * across;
                    let fine = (phase * 5. + 17. * across).sin();
                    *pixel = Sample {
                        height,
                        normal: [h / r, v / r],
                        ply: 0.063 * phase.cos() + 0.051 * fine,
                        lint: 0.,
                    };
                }
            }
        }
    }

    // Soft curved fibres cross gaps as well as the bright tops. Keep them
    // attached to the knit when the cap rolls and the texture minifies.
    let mut seed = 0x53c7_4769u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / 16777216.
    };
    for i in 0..8400 {
        let x = random() * N as f32;
        let y = random() * N as f32;
        let [nx, ny] = field[index(x as i32, y as i32)].normal;
        let angle = ny.atan2(nx) + 0.25 * TAU + (random() - 0.5) * 0.9;
        let (s, c) = angle.sin_cos();
        let len = 6. + random() * if i % 9 == 0 { 39. } else { 18. };
        let curl = (random() - 0.5) * len * 0.55;
        let opacity = 0.15 + random() * 0.54;
        for k in 0..len as i32 {
            let t = k as f32 / len;
            let arc = 4. * t * (1. - t);
            let h = arc * curl;
            let px = (x + c * k as f32 - s * h).round() as i32;
            let py = (y + s * k as f32 + c * h).round() as i32;
            let sample = &mut field[index(px, py)];
            sample.lint = sample.lint.max(arc * opacity);
        }
    }

    let mut tile = Vec::with_capacity(COUNT * 4);
    let encode = |v: f32| (255. * v.clamp(0., 1.) + 0.5) as u8;
    for pixel in field {
        let loft = ((pixel.height / UNIT - 0.035) / 0.405).clamp(0., 1.);
        let [nx, ny] = pixel.normal;
        let grain = random() - 0.5;
        let nap = pixel.lint;
        let tone = (0.18 + 0.73 * loft + pixel.ply + 0.29 * grain) * (1. - nap) + nap;
        tile.extend([
            encode(0.5 + nx * 0.5),
            encode(0.5 + ny * 0.5),
            encode(tone),
            encode(loft),
        ]);
    }
    tile
}
