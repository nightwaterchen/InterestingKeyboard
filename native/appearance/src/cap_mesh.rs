use std::f32::consts::FRAC_PI_2;
type Point = [f32; 3];

#[repr(C)]
pub struct Vertex {
    pub position: Point,
    pub part: f32,
    pub normal: Point,
}
#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
    pub exterior_start: u32,
}

impl Mesh {
    fn ring(&mut self, part: f32, ring: impl IntoIterator<Item = (Point, Point)>) -> u16 {
        let start = u16::try_from(self.vertices.len()).unwrap();
        self.vertices
            .extend(ring.into_iter().map(|(position, normal)| Vertex {
                position,
                part,
                normal,
            }));
        start
    }

    fn strip(&mut self, a: u16, b: u16, reverse: bool) {
        let n = b - a;
        for i in 0..n {
            let j = (i + 1) % n;
            let mut tri = [a + i, b + i, a + j, a + j, b + i, b + j];
            if reverse {
                tri.reverse();
            }
            self.indices.extend(tri);
        }
    }

    // All horizontal sections run counterclockwise from above, including the
    // cross-shaped cavity. Sharp changes of finish get their own normal rings.
    fn shell(&mut self, part: f32, profiles: &[[f32; 5]], inside: bool) {
        self.shell_segments(part, profiles, inside, 6);
    }

    fn shell_segments(&mut self, part: f32, profiles: &[[f32; 5]], inside: bool, straight: usize) {
        let mut prev = None;
        let sign = if inside { -1. } else { 1. };
        for &[half, r, z, theta, dish] in profiles {
            // Both sides of the dish start at one centre. A fan avoids
            // duplicating it in every sector and emitting zero-area triangles.
            if half == 0. {
                prev = Some(self.ring(part, [([0., 0., z], [0., 0., sign])]));
                continue;
            }
            let mut pts = Vec::with_capacity(4 * (straight + 6));
            let (s, c) = theta.to_radians().sin_cos();
            for k in 0..4 {
                let (sy, cx) = (k as f32 * FRAC_PI_2).sin_cos();
                let w = half - r;
                for i in 0..straight + 6 {
                    let (x, y, dx, dy) = if i <= 6 {
                        let (s, c) = (i as f32 * FRAC_PI_2 / 6.).sin_cos();
                        (w + r * c, w + r * s, c, s)
                    } else {
                        (
                            w * (1. - (i - 6) as f32 / (straight as f32 * 0.5)),
                            half,
                            0.,
                            1.,
                        )
                    };
                    let (x, y) = (x * cx - y * sy, x * sy + y * cx);
                    let (dx, dy) = (dx * cx - dy * sy, dx * sy + dy * cx);
                    pts.push((
                        [x, y, z + dish * x * x],
                        [sign * (s * dx - 2. * x * dish * c), sign * s * dy, sign * c],
                    ));
                }
            }
            let count = pts.len() as u16;
            let cur = self.ring(part, pts);
            if let Some(old) = prev {
                if cur == old + 1 {
                    for i in 0..count {
                        let mut face = [old, cur + i, cur + (i + 1) % count];
                        if inside {
                            face.reverse();
                        }
                        self.indices.extend(face);
                    }
                } else {
                    self.strip(old, cur, inside);
                }
            }
            prev = Some(cur);
        }
    }

    fn socket(&mut self) {
        let (a, b) = (0.041, 0.118);
        let mut outline = Vec::new();
        for k in 0..4 {
            let (s, c) = (k as f32 * FRAC_PI_2).sin_cos();
            for (x, y) in [
                (b, -a),
                (b, 0.),
                (b, a),
                ((a + b) * 0.5, a),
                (a, a),
                (a, (a + b) * 0.5),
            ] {
                outline.push([x * c - y * s, x * s + y * c]);
            }
        }
        let circle = |z, radius| {
            outline.iter().map(move |&[x, y]| {
                let d = x.hypot(y);
                ([radius * x / d, radius * y / d, z], [x / d, y / d, 0.])
            })
        };
        let down = [0., 0., -1.];
        let wall = self.ring(4., outline.iter().map(|&[x, y]| ([x, y, -0.203], down)));
        let base = self.ring(4., outline.iter().map(|&[x, y]| ([x, y, 0.121], down)));
        let center = self.ring(4., [([0., 0., 0.121], down)]);
        for i in 0..outline.len() as u16 {
            self.indices
                .extend([center, base + (i + 1) % outline.len() as u16, base + i]);
        }
        self.strip(wall, base, false);
        let top = self.ring(2., circle(0.155, 0.165));
        let end = self.ring(2., circle(-0.203, 0.153));
        self.strip(top, end, false);
        let rim = self.ring(3., circle(-0.203, 0.153).map(|(p, _)| (p, down)));
        let cross = self.ring(3., outline.iter().map(|&[x, y]| ([x, y, -0.203], down)));
        self.strip(rim, cross, false);
    }

    fn ribs(&mut self) {
        for k in 0..4 {
            let (s, c) = (k as f32 * FRAC_PI_2).sin_cos();
            let ring = |z, outer| {
                [
                    (0.154, -0.012),
                    (outer, -0.012),
                    (outer, 0.012),
                    (0.154, 0.012),
                ]
                .map(|(x, y)| ([x * c - y * s, x * s + y * c, z], [-s * y, c * y, -0.002]))
            };
            let a = self.ring(2., ring(0.15, 0.36));
            let b = self.ring(2., ring(-0.052, 0.39));
            self.strip(a, b, false);
            self.indices.extend([b, b + 2, b + 1, b, b + 3, b + 2]);
        }
    }

    // A rounded skirt, shoulder and lip are sufficient for the support
    // function. Omit all inner surfaces and the dished centre.
    pub(crate) fn hull(flat: bool) -> Vec<Point> {
        Self::cap(flat)
            .vertices
            .into_iter()
            .filter(|v| v.part == 0.)
            .map(|v| v.position)
            .collect()
    }

    /// Permanent tapered fibers on the rolled knit edges. Root, tip and
    /// normal are all in the same mold space as the cap, including long keys.
    pub fn knit(flat: bool) -> Self {
        let mut mesh = Self::build(flat, true);
        // Fine, curved flyaways close the silhouette. Face fibres are
        // baked into the stitch texture, so these need no interior shells.
        let mut seed = 0x162f_4ca7u32;
        let mut rand = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / 16_777_216.
        };
        for side in 0..4 {
            let (s, c) = (side as f32 * FRAC_PI_2).sin_cos();
            let rotate = |[x, y, z]: Point| [x * c - y * s, y * c + x * s, z];
            for i in 0..120 {
                let end = i == 3;
                let crown = i % 2 == 1;
                let (rim, z) = if crown {
                    if flat { (0.462, 0.17) } else { (0.385, 0.185) }
                } else {
                    (0.487, -0.191)
                };
                let along = (rand() - 0.5) * 1.79 * rim;
                let reach = if end {
                    (if flat { 0.036 } else { 0.059 }) + 0.022 * rand()
                } else {
                    0.012 + 0.025 * rand()
                };
                let curl = (rand() - 0.5) * 2.8;
                let rise = if crown { 0.4 + rand() } else { rand() - 0.64 };
                let width = if end {
                    0.0028
                } else {
                    0.0012 + 0.0022 * rand()
                };
                let steps = if end {
                    7
                } else if i % 3 == 0 {
                    2
                } else {
                    1
                };
                for k in 0..=steps {
                    let t = k as f32 / steps as f32;
                    let (sn, cs) = (t * if end { 4.8 } else { 3.3 }).sin_cos();
                    let x = rim + reach * (0.40 * (1. - cs) + 0.2 * t);
                    let y = along + reach * curl * (t + 0.24 * sn);
                    let z = z * if flat { 0.43 } else { 1. } + reach * (rise * t + 0.29 * sn);
                    let a = mesh.ring(
                        6. + t,
                        [-1., 1.].map(|sign| {
                            let w = width * sign * (1. - 0.93 * t);
                            (
                                rotate([x - w * curl, y + w, z + w * 0.48]),
                                rotate([0.8, 0.2, 0.6]),
                            )
                        }),
                    );
                    if k > 0 {
                        // The same thin ribbon can be seen from either side.
                        mesh.indices.extend([
                            a - 2,
                            a - 1,
                            a,
                            a,
                            a - 1,
                            a + 1,
                            a,
                            a - 1,
                            a - 2,
                            a + 1,
                            a - 1,
                            a,
                        ]);
                    }
                }
            }
        }
        mesh
    }

    pub fn cap(flat: bool) -> Self {
        Self::build(flat, false)
    }

    #[expect(
        clippy::approx_constant,
        reason = "0.318 is the inner cap half-width in key units"
    )]
    fn build(flat: bool, knit: bool) -> Self {
        let mut m = Self::default();
        // Section: half-width, corner radius, z, normal angle and dish curvature.
        // Layer the inner faces, support webs, socket, then the exterior. No
        // per-pixel sorting pass. The ordering is an approximation at grazing angles.
        m.shell(
            1.,
            &[
                [0., 0., 0.142, 0., 0.23],
                [0.16, 0.038, 0.142, 0., 0.23],
                [0.318, 0.07, 0.142, 0., 0.23],
                [0.349, 0.08, 0.129, 48., 0.21],
                [0.36, 0.083, 0.107, 76., 0.14],
                [0.437, 0.078, -0.214, 80., 0.],
                [0.444, 0.078, -0.233, 116., 0.],
            ],
            true,
        );
        m.ribs();
        m.socket();
        m.exterior_start = m.indices.len() as u32;
        let shoulder = if flat {
            [0.422, 0.061, 0.197, 0., 0.035]
        } else {
            [0.343, 0.085, 0.197, 0., 0.26]
        };
        let mut crown = Vec::new();
        let rings = if knit { 9 } else { 7 };
        let straight = if knit { 12 } else { 6 };
        for i in 0..=rings {
            let t = i as f32 / rings as f32;
            crown.push([
                shoulder[0] * t,
                shoulder[1] * t,
                shoulder[2],
                0.,
                shoulder[4],
            ]);
        }
        m.shell_segments(5., &crown, false, straight);
        let mut skirt = vec![
            shoulder,
            if flat {
                [0.447, 0.069, 0.193, 20., 0.035]
            } else {
                [0.361, 0.089, 0.193, 20., 0.26]
            },
            if flat {
                [0.466, 0.077, 0.18, 46., 0.03]
            } else {
                [0.381, 0.094, 0.18, 46., 0.245]
            },
            if flat {
                [0.477, 0.084, 0.16, 67., 0.02]
            } else {
                [0.394, 0.098, 0.16, 67., 0.225]
            },
            if flat {
                [0.483, 0.092, 0.141, 76., 0.015]
            } else {
                [0.401, 0.099, 0.141, 76., 0.214]
            },
            if flat {
                [0.49, 0.096, -0.042, 76., 0.005]
            } else {
                [0.445, 0.096, -0.042, 76., 0.102]
            },
            [0.49, 0.092, -0.204, 76., 0.],
            [0.49, 0.092, -0.216, 99., 0.],
            [0.484, 0.089, -0.228, 136., 0.],
            [0.472, 0.085, -0.235, 177., 0.],
            [0.444, 0.078, -0.233, 202., 0.],
        ];
        if knit {
            // Add stations between shoulder and lip so each stitch can
            // displace the silhouette, even on a cap seen edge-on.
            for i in [5, 4] {
                let (a, b) = (skirt[i], skirt[i + 1]);
                skirt.splice(
                    i + 1..i + 1,
                    (1..=2).map(|step| {
                        std::array::from_fn(|j| a[j] + (b[j] - a[j]) * (step as f32 / 3.))
                    }),
                );
            }
        }
        m.shell_segments(0., &skirt, false, straight);
        if flat {
            for vertex in &mut m.vertices {
                vertex.position[2] *= 0.43;
                vertex.normal[2] /= 0.43;
            }
        }
        m
    }
}
