use image::{Rgba, RgbaImage};

const SIZE: u32 = 256;

// Integer coordinate hash keeps the texture independent of call order.
fn hash(seed: u32, x: i32, y: i32) -> f32 {
    let mut n = seed ^ (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb_352d);
    n ^= n >> 15;
    n = n.wrapping_mul(0x846c_a68b);
    n ^= n >> 16;
    (n >> 8) as f32 / 16_777_215.
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smooth_noise(seed: u32, x: f32, y: f32) -> f32 {
    let i = x.floor() as i32;
    let j = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sx = fx * fx * (3. - 2. * fx);
    let sy = fy * fy * (3. - 2. * fy);
    mix(
        mix(hash(seed, i, j), hash(seed, i + 1, j), sx),
        mix(hash(seed, i, j + 1), hash(seed, i + 1, j + 1), sx),
        sy,
    )
}

fn color(dark: [f32; 3], light: [f32; 3], tone: f32, opacity: f32) -> Rgba<u8> {
    let [r, g, b] =
        std::array::from_fn(|i| mix(dark[i], light[i], tone.clamp(0., 1.)).round() as u8);
    Rgba([r, g, b, (opacity.clamp(0., 1.) * 255.).round() as u8])
}

// Jittered hammer blows form adjacent depressions with differently angled
// reflective slopes. Use a broad cell size to retain the relief on a small cap.
fn hammer(seed: u32, x: f32, y: f32) -> (f32, f32) {
    let mut deepest = 0.;
    let mut slope = 0.;
    let i = x.floor() as i32;
    let j = y.floor() as i32;
    for v in j - 1..=j + 1 {
        for u in i - 1..=i + 1 {
            let dx = x - u as f32 - 0.12 - hash(seed, u, v) * 0.76;
            let dy = y - v as f32 - 0.12 - hash(seed ^ 0x435a_6c72, u, v) * 0.76;
            let radius = 0.53 + hash(seed ^ 0x91b2_01cd, u, v) * 0.25;
            let d = (dx * dx + dy * dy) / (radius * radius);
            if d < 1. {
                // Each later blow blends into its neighbours. Ease the lip
                // into the unworked metal instead of leaving a sharp seam.
                let bowl = (1. - d) * (1. - d * 0.64);
                let depth = bowl * (0.67 + hash(seed ^ 0x6ad4, u, v) * 0.32);
                let weight = (0.5 + (depth - deepest) * 3.8).clamp(0., 1.);
                slope = mix(slope, dx * 0.65 + dy * 0.85, weight);
                deepest = mix(deepest, depth, weight) + 0.13 * weight * (1. - weight);
            }
        }
    }
    (deepest, (0.49 + slope).clamp(0., 1.))
}

/// The software preview uses straight RGBA. For recessed finishes alpha also
/// records the cut depth, before any view-dependent shading is applied.
pub(crate) fn generate(effect: &str, seed: u32) -> RgbaImage {
    let angle = hash(seed, 19, 31) * std::f32::consts::TAU;
    let (sin, cos) = angle.sin_cos();
    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let u = (x as f32 + 0.5) / SIZE as f32;
        let v = (y as f32 + 0.5) / SIZE as f32;
        let nx = (u - 0.5) * cos - (v - 0.5) * sin;
        let ny = (u - 0.5) * sin + (v - 0.5) * cos;
        let coarse = smooth_noise(seed, nx * 4., ny * 4.);
        let grain = hash(seed, x as i32, y as i32);
        match effect {
            "metal_blue" => {
                // Heat fronts progress through straw and violet into deep blue.
                let heat = coarse * 0.69 + smooth_noise(seed, nx * 11., ny * 11.) * 0.26
                    + 0.05 * smooth_noise(seed, nx * 35., ny * 35.);
                let stops = [
                    [188., 145., 81.], [103., 66., 107.], [43., 56., 111.],
                    [26., 55., 87.], [47., 103., 137.], [103., 154., 166.],
                ];
                let t = ((heat - 0.06) * 6.1).clamp(0., 5.);
                let i = (t as usize).min(4);
                color(stops[i], stops[i + 1], t - i as f32, 0.86 + 0.13 * heat)
            }
            "metal_anodized" => {
                // A broad oxide-thickness gradient with seeded direction and
                // wavering transition boundaries. It crosses all color bands.
                let stops = [
                    [24., 81., 127.],
                    [39., 172., 184.],
                    [75., 89., 187.],
                    [148., 73., 155.],
                    [222., 128., 92.],
                    [229., 193., 103.],
                ];
                let span = sin.abs() + cos.abs();
                let t = (0.5 + nx / span + (coarse - 0.5) * 0.17).clamp(0., 1.) * 5.;
                let i = (t as usize).min(4);
                color(stops[i], stops[i + 1], t - i as f32, 0.84 + 0.03 * t)
            }
            "metal_hammer" => {
                let (depth, tone) = hammer(seed, nx * 8., ny * 8.);
                color([46., 46., 52.], [232., 221., 206.], tone, depth)
            }
            "electro_etch" => {
                // Irregular branching tracks are etched dark; softer bands
                // of corrosion feather outward into the original surface.
                let field = smooth_noise(seed, nx * 6., ny * 6.)
                    + 0.22 * smooth_noise(seed ^ 0xca83_76bd, nx * 19., ny * 19.);
                let dist = (field - 0.58).abs();
                let cut = (1. - dist * 16.).max(0.);
                let halo = (1. - dist * 3.9).max(0.);
                let detail = smooth_noise(seed ^ 0x47c1, nx * 27., ny * 27.);
                let fork = (1. - (dist + detail * 0.4 - 0.32).abs() * 24.).max(0.);
                let depth = cut * 0.54 + halo * (0.13 + grain * 0.10 + fork * 0.23);
                color([24., 25., 30.], [136., 101., 65.], grain * 0.38 + halo * (1. - cut) * 0.38, depth)
            }
            "wood_carve" => {
                // Long tapered gouges, with a fine second pass along the grain.
                let path = nx * 31. + 4.6 * (ny * 5. + coarse * 2.).sin() + coarse * 7.;
                let primary = (1. - (path.sin() - 0.24).abs() * 1.72).max(0.);
                let score = (1. - (path.sin() + 0.68).abs() * 6.).max(0.);
                let depth = (0.86 * primary + 0.35 * score) * (0.80 + coarse * 0.20);
                color([19., 13., 9.], [82., 56., 34.], grain * 0.44, depth)
            }
            _ => Rgba([0, 0, 0, 0]),
        }
    })
}

/// One texture sample per fragment. Compute slopes before mip filtering so
/// small moving caps lose fine highlights smoothly instead of sparkling.
#[cfg(windows)]
pub(crate) fn pack_relief(image: &RgbaImage, output: &mut [u8]) {
    let data = image.as_raw();
    let row = SIZE as usize * 4;
    for (pixel, result) in output.chunks_exact_mut(4).enumerate() {
        let i = pixel * 4 + 3;
        let x = i % row;
        let slope = |a: usize, b: usize| {
            (128 + 2 * (i32::from(data[b]) - i32::from(data[a]))).clamp(0, 255) as u8
        };
        result[0] = slope(if x < 4 { i } else { i - 4 }, if x + 4 >= row { i } else { i + 4 });
        result[1] = slope(if i < row { i } else { i - row }, if i + row >= data.len() { i } else { i + row });
        result[2] = data[i - 3];
        // Alpha remains the height below the uncut surface.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_cap_effects_are_reproducible_and_vary_at_key_size() {
        for effect in [
            "metal_blue",
            "metal_hammer",
            "metal_anodized",
            "electro_etch",
            "wood_carve",
        ] {
            let a = generate(effect, 42);
            assert_eq!(a.dimensions(), (256, 256));
            assert_eq!(a, generate(effect, 42), "{effect}");
            let b = generate(effect, 12345);
            // Measure the visible change on a neutral mid-gray material after
            // resampling. A different seed must change more than fine grain.
            let preview = |image: &RgbaImage| {
                let composited = image::RgbImage::from_fn(SIZE, SIZE, |x, y| {
                    let [r, g, b, a] = image.get_pixel(x, y).0;
                    let alpha = f32::from(a) / 255.;
                    image::Rgb([r, g, b].map(|value| mix(128., f32::from(value), alpha) as u8))
                });
                image::imageops::resize(&composited, 32, 32, image::imageops::FilterType::Triangle)
            };
            let a = preview(&a);
            let b = preview(&b);
            let difference: u32 = a
                .as_raw()
                .iter()
                .zip(b.as_raw())
                .map(|(&a, &b)| u32::from(a.abs_diff(b)))
                .sum();
            assert!(difference > 6 * 32 * 32 * 3, "{effect}: {difference}");
        }
    }
}
