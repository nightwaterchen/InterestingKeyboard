//! Dimensions use the side view in docs/设计稿/2026-12-16-键帽桌宠参考.png.
//! Origin between the feet. Each limb turns about its own metal pivot.
use super::UNIT;
use crate::gpu::{Mesh, Vertex};
use std::f32::consts::{FRAC_PI_2, TAU};

type P = [f32; 3];
// Material slots are shared with switch.hlsl. Upper bits identify each articulated piece.
const HOUSING: u8 = 0;
const RIM: u8 = 1;
const WELL: u8 = 2;
const LATCH: u8 = 3;
const STEEL: u8 = 4;
const BAND: u8 = 5;
const STEM: u8 = 6;
const BRASS: u8 = 7;
const POLY: u8 = 8;
const CLEAR_EDGE: u8 = 9;
const SHADE: u8 = 10;
const ORANGE: u8 = 11;

#[derive(Default)]
struct Model(Mesh);
impl Model {
    fn ring(&mut self, mat: u8, points: impl Iterator<Item = (P, P)>, join: bool) {
        let start = u16::try_from(self.0.vertices.len()).unwrap();
        self.0
            .vertices
            .extend(points.map(|(position, normal)| Vertex {
                position,
                normal,
                part: mat as f32,
            }));
        if !join {
            return;
        }
        let count = u16::try_from(self.0.vertices.len()).unwrap() - start;
        for i in 0..count {
            let a = start + i;
            let b = start + (i + 1) % count;
            self.0
                .indices
                .extend([a - count, a, b - count, b - count, a, b]);
        }
    }

    // Turned metal, including the grooves between the thicker end sections.
    fn lathe(&mut self, mat: u8, x: f32, z: f32, rows: &[(f32, f32)]) {
        const N: usize = 20;
        for (i, &(y, r)) in rows.iter().enumerate() {
            let (top, a) = rows[i.saturating_sub(1)];
            let (bottom, b) = rows[(i + 1).min(rows.len() - 1)];
            let len = (top - bottom).hypot(b - a).max(0.001);
            self.ring(
                mat,
                (0..N).map(|j| {
                    let (sn, cs) = (TAU * j as f32 / N as f32).sin_cos();
                    (
                        [x + cs * r, y, z - sn * r],
                        [
                            cs * (top - bottom) / len,
                            (b - a) / len,
                            -sn * (top - bottom) / len,
                        ],
                    )
                }),
                i > 0,
            );
        }
    }

    // Moulded rounded rectangle, with a separate bevel around top and bottom.
    fn case(&mut self, mat: u8, [x, y, z]: P, [w, h, d]: P, radius: f32, bevel: f32, taper: f32) {
        let (upper, lower) = (y + h * 0.5, y - h * 0.5);
        let slope = (taper / h).atan();
        let rows = [
            (upper, taper + bevel, 0., true),
            (upper, taper + bevel, 0., false),
            (upper - bevel * 0.28, taper + bevel * 0.28, 0.79, false),
            (upper - bevel, taper, FRAC_PI_2 - slope, false),
            (lower + bevel, 0., FRAC_PI_2 - slope, false),
            (lower + bevel * 0.28, bevel * 0.28, 2.36, false),
            (lower, bevel, std::f32::consts::PI, false),
            (lower, bevel, std::f32::consts::PI, true),
        ];
        for (i, (py, inset, angle, center)) in rows.into_iter().enumerate() {
            let (side, ny) = angle.sin_cos();
            let half_x = w * 0.5 - inset;
            let half_z = d * 0.5 - inset;
            let r = radius.min(half_x).min(half_z);
            self.ring(
                mat,
                (0..20).map(|j| {
                    let corner = j / 5;
                    let (sn, cs) = (FRAC_PI_2 * (corner as f32 + (j % 5) as f32 / 4.)).sin_cos();
                    let nx = if corner == 0 || corner == 3 { 1. } else { -1. };
                    let nz = if corner < 2 { -1. } else { 1. };
                    let pos = if center {
                        [x, py, z]
                    } else {
                        [
                            x + nx * (half_x - r) + cs * r,
                            py,
                            z + nz * (half_z - r) - sn * r,
                        ]
                    };
                    (pos, [cs * side, ny, -sn * side])
                }),
                i > 0,
            );
        }
    }

    fn part(&mut self, mat: u8, center: P, size: P, bevel: f32) {
        self.case(mat, center, size, bevel, bevel, 0.);
    }

    fn limbs(&mut self, side: f32) {
        let leg = if side < 0. { 96 } else { 128 };
        let foot = side * 26.;
        self.lathe(
            leg + STEEL,
            foot,
            0.,
            &[
                (61., 0.),
                (61., 3.8),
                (59., 4.),
                (16., 4.),
                (15., 4.8),
                (14., 5.7),
                (13., 5.7),
                (12., 0.),
            ],
        );
        self.lathe(
            leg + BAND,
            foot,
            0.,
            &[(18., 0.), (18., 6.), (16., 6.3), (8., 6.3), (7., 0.)],
        );
        self.lathe(
            leg + STEEL,
            foot,
            0.,
            &[
                (19., 0.),
                (19., 6.1),
                (18., 7.),
                (14., 7.),
                (13., 6.2),
                (13., 0.),
            ],
        );
        self.lathe(
            leg + STEEL,
            foot,
            0.,
            &[
                (12., 0.),
                (12., 6.2),
                (11., 7.),
                (3., 7.),
                (1., 6.2),
                (0., 4.6),
                (0., 0.),
            ],
        );
        self.lathe(
            leg + BAND,
            foot,
            0.,
            &[(2., 0.), (2., 6.4), (1., 6.5), (0., 5.4), (0., 0.)],
        );
        let pivot = side * 72.;
        let arm = if side < 0. { 32 } else { 64 };
        // Cast collar behind the chrome shoulder pin, turned about the X axis.
        let collar = self.0.vertices.len();
        self.lathe(
            RIM,
            0.,
            0.,
            &[
                (72., 0.),
                (72., 10.),
                (71., 13.),
                (68., 15.),
                (63., 15.),
                (63., 0.),
            ],
        );
        for vertex in &mut self.0.vertices[collar..] {
            let [x, y, z] = vertex.position;
            vertex.position = [side * y, 124. - side * x, z];
            let [x, y, z] = vertex.normal;
            vertex.normal = [side * y, -side * x, z];
        }
        let ball: Vec<_> = (0..=12)
            .map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::PI / 12.).sin_cos();
                (124. + c * 8.4, s * 8.4)
            })
            .collect();
        self.lathe(STEEL, pivot, 0., &ball);
        self.lathe(
            arm + STEEL,
            pivot,
            0.,
            &[
                (124., 0.),
                (124., 4.),
                (115., 3.5),
                (67., 3.5),
                (66., 4.),
                (65., 0.),
            ],
        );
        self.lathe(
            arm + BAND,
            pivot,
            0.,
            &[(70., 0.), (70., 5.8), (69., 6.3), (46., 6.3), (45., 0.)],
        );
        self.lathe(
            arm + STEEL,
            pivot,
            0.,
            &[
                (70., 0.),
                (70., 5.4),
                (69., 7.),
                (65., 7.),
                (64., 6.),
                (64., 0.),
            ],
        );
        self.lathe(
            arm + STEEL,
            pivot,
            0.,
            &[
                (62., 0.),
                (62., 6.4),
                (61., 7.1),
                (48., 7.1),
                (46., 6.4),
                (45., 5.),
                (45., 0.),
            ],
        );
        self.lathe(
            arm + BAND,
            pivot,
            0.,
            &[(46., 0.), (46., 5.6), (45., 5.9), (44., 4.8), (44., 0.)],
        );
        // The small magnetic jaws fold out of the existing steel cuffs.
        let jaw = if side < 0. { 160 } else { 192 };
        self.lathe(
            jaw + STEEL,
            pivot,
            0.,
            &[
                (47., 0.),
                (47., 6.),
                (43., 9.),
                (41., 10.),
                (39., 10.),
                (39., 0.),
            ],
        );
        for sign in [-1., 1.] {
            self.part(
                jaw + STEEL,
                [pivot + sign * 8., 36., 0.],
                [5., 11., 13.],
                1.1,
            );
            self.part(
                jaw + BAND,
                [pivot + sign * 6., 31., 0.],
                [8., 3.5, 15.],
                0.8,
            );
        }
    }

    fn switch(&mut self) {
        self.part(SHADE, [0., -1., 0.], [158., 0.2, 106.], 0.05);
        // The visible dark inset is a recess behind the retaining clip.
        self.case(HOUSING, [0., 82., 0.], [130., 50., 124.], 6., 2., -4.);
        self.case(WELL, [0., 109., 0.], [139., 8., 135.], 6., 1., 0.);
        self.case(RIM, [0., 112., 0.], [145., 11., 141.], 5., 1.6, 0.);
        self.case(LATCH, [0., 118., 0.], [132., 4., 128.], 5., 1., 0.);
        // The front has a central retaining tongue. The rear has a single
        // rectangular opening and a transverse rib below it.
        self.part(WELL, [0., 96., 64.], [60., 39., 5.], 1.);
        self.part(HOUSING, [0., 82., 66.], [41., 47., 6.], 1.2);
        self.part(LATCH, [0., 104., 68.], [17., 22., 3.], 0.6);
        self.part(RIM, [0., 93., 69.], [17., 5., 4.], 0.7);
        self.part(WELL, [0., 94., -65.], [33., 34., 5.], 1.);
        self.part(HOUSING, [0., 76., -65.], [68., 11., 7.], 1.2);
        self.part(LATCH, [0., 106., -67.], [29., 6., 5.], 0.8);
        for side in [-1., 1.] {
            self.limbs(side);
            self.part(HOUSING, [side * 24., 93., -66.], [19., 34., 6.], 1.2);
            self.part(WELL, [side * 66., 94., 0.], [5., 43., 47.], 1.);
            self.part(LATCH, [side * 68., 107., 0.], [7., 35., 40.], 1.);
            self.part(HOUSING, [side * 68., 85., 0.], [6., 8., 40.], 0.9);
            for k in [-1., 1.] {
                self.part(RIM, [side * 50., 85., k * 62.], [7., 49., 6.], 1.);
                self.part(HOUSING, [side * 65., 84., k * 39.], [10., 53., 16.], 1.2);
            }
        }

        // Gold contacts, return sleeve and a real cross stem inside the polycarbonate lid.
        self.lathe(
            BRASS,
            0.,
            0.,
            &[
                (166., 0.),
                (166., 24.),
                (163., 25.),
                (123., 25.),
                (120., 28.),
                (119., 0.),
            ],
        );
        self.case(STEM, [0., 148., 0.], [51., 45., 48.], 4., 1.5, 0.);
        for side in [-1., 1.] {
            self.part(BRASS, [side * 34., 141., -23.], [7., 42., 34.], 1.2);
            self.part(STEM, [side * 29., 149., 0.], [11., 34., 29.], 1.);
            self.part(BAND, [side * 45., 134., 32.], [6., 27., 10.], 1.);
            self.part(BRASS, [side * 45., 149., 32.], [6.5, 5., 11.], 0.6);
        }
        self.case(WELL, [0., 165., 0.], [53., 6., 52.], 4., 1., 0.);
        self.case(STEM, [0., 169., 0.], [44., 7., 42.], 3., 1., 0.);
        self.part(STEM, [0., 184., 0.], [39., 29., 12.], 1.05);
        self.part(STEM, [0., 184., 0.], [12., 29.2, 39.], 1.05);

        self.case(POLY, [0., 143., 0.], [132., 47., 128.], 6., 2.0, 8.);
        for side in [-1., 1.] {
            self.part(CLEAR_EDGE, [side * 58., 122., 0.], [17., 8., 123.], 1.4);
            self.part(CLEAR_EDGE, [0., 122., side * 59.], [124., 8., 12.], 1.4);
            self.part(POLY, [0., 143., side * 57.], [25., 37., 11.], 1.8);
            for k in [-1., 1.] {
                self.case(
                    CLEAR_EDGE,
                    [side * 48., 141., k * 49.],
                    [16., 42., 19.],
                    2.,
                    1.,
                    2.,
                );
            }
        }
        self.case(CLEAR_EDGE, [0., 164., 0.], [118., 5., 114.], 5., 1., 0.);
    }

    fn idle_cap(&mut self) {
        // Reuse the hollow desktop cap, but give its blank crown the high, raked
        // rear wall of the orange reference. The lip stays horizontal.
        let cap = Mesh::cap(false);
        let base = u16::try_from(self.0.vertices.len()).unwrap();
        for v in cap.vertices {
            let [x, y, z] = v.position;
            let [nx, ny, nz] = v.normal;
            let depth = 177. + 48. * y;
            self.0.vertices.push(Vertex {
                position: [x * UNIT, 166. + (z + 0.235) * depth, -y * UNIT],
                normal: [nx, nz * UNIT / depth, -ny + nz * 48. * (z + 0.235) / depth],
                part: (if v.part > 0.5 && v.part < 4.5 {
                    ORANGE + 1
                } else {
                    ORANGE
                }) as f32,
            });
        }
        self.0.indices.extend(cap.indices.iter().map(|i| base + i));
    }
}

pub fn build() -> (Mesh, u32) {
    let mut model = Model::default();
    model.switch();
    let bare_count = model.0.indices.len() as u32;
    model.idle_cap();
    (model.0, bare_count)
}
