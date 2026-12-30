use super::{Body, DEFAULT_FRICTION, Ground, MAX_CAPS, STEP, V, World, bounds_at, separating_axis};

const CONTACT_MARGIN: f32 = 0.18;
const PENETRATION_SLOP: f32 = 0.03;

struct Contact {
    a: usize,
    b: Option<usize>,
    normal: V,
    position_delta: V,
    depth: f32,
    inverse_mass_a: f32,
    inverse_mass_b: f32,
    friction: f32,
    points: [ContactPoint; 2],
}

#[derive(Clone, Copy, Default)]
struct ContactPoint {
    ra: V,
    rb: V,
    normal_mass: f32,
    tangent_mass: f32,
    normal_impulse: f32,
    tangent_impulse: f32,
}

impl ContactPoint {
    fn new(point: V, a: &Body, b: Option<&Body>, normal: V) -> Self {
        let (ra, rb) = if a.material.kind == super::SpecialKind::Yarn
            || b.is_some_and(|body| body.material.kind == super::SpecialKind::Yarn)
        {
            // Keep the same broad support patch as the moving solver.
            (
                normal * a.projection(normal),
                b.map_or(V::default(), |body| normal * -body.projection(normal)),
            )
        } else {
            (
                point - a.position,
                b.map_or(V::default(), |body| point - body.position),
            )
        };
        let effective_mass = |axis: V| {
            let inverse = |body: &Body, lever: V| {
                (1.0 + lever.cross(axis).powi(2) * body.shape_inertia_inv) / body.mass
            };
            (inverse(a, ra) + b.map_or(0.0, |body| inverse(body, rb))).recip()
        };
        Self {
            ra,
            rb,
            normal_mass: effective_mass(normal),
            tangent_mass: effective_mass(normal.perp()),
            ..Self::default()
        }
    }

    fn solve_velocity(
        &mut self,
        a: &mut Body,
        mut b: Option<&mut Body>,
        normal: V,
        inverse_masses: (f32, f32),
        friction: f32,
    ) {
        let relative_velocity = |a: &Body, b: Option<&Body>, ra, rb| {
            b.map_or(V::default(), |body| body.velocity_at(rb)) - a.velocity_at(ra)
        };
        let approach = relative_velocity(a, b.as_deref(), self.ra, self.rb).dot(normal);
        let normal_impulse = (self.normal_impulse - approach * self.normal_mass).max(0.0);
        let delta = normal * (normal_impulse - self.normal_impulse);
        self.normal_impulse = normal_impulse;
        a.apply_impulse(self.ra, delta * -inverse_masses.0);
        if let Some(b) = b.as_deref_mut() {
            b.apply_impulse(self.rb, delta * inverse_masses.1);
        }

        let tangent = normal.perp();
        let slip = relative_velocity(a, b.as_deref(), self.ra, self.rb).dot(tangent);
        let limit = friction * normal_impulse;
        let tangent_impulse =
            (self.tangent_impulse - slip * self.tangent_mass).clamp(-limit, limit);
        let delta = tangent * (tangent_impulse - self.tangent_impulse);
        self.tangent_impulse = tangent_impulse;
        a.apply_impulse(self.ra, delta * -inverse_masses.0);
        if let Some(b) = b {
            b.apply_impulse(self.rb, delta * inverse_masses.1);
        }
    }
}

impl Contact {
    fn new(
        a: (usize, &Body),
        b: Option<(usize, &Body)>,
        normal: V,
        depth: f32,
        friction: f32,
        points: [Option<V>; 2],
    ) -> Self {
        let b_body = b.map(|(_, body)| body);
        Self {
            a: a.0,
            b: b.map(|(i, _)| i),
            normal,
            position_delta: b_body.map_or(V::default(), |body| body.position) - a.1.position,
            depth,
            inverse_mass_a: a.1.mass.recip(),
            inverse_mass_b: b_body.map_or(0.0, |body| body.mass.recip()),
            friction,
            points: points.map(|p| {
                p.map_or_else(ContactPoint::default, |p| {
                    ContactPoint::new(p, a.1, b_body, normal)
                })
            }),
        }
    }

    fn solve(&mut self, bodies: &mut [Body]) {
        let (a, mut b) = match self.b {
            Some(i) => {
                let (before, after) = bodies.split_at_mut(i);
                (&mut before[self.a], Some(&mut after[0]))
            }
            None => (&mut bodies[self.a], None),
        };
        let delta = b.as_deref().map_or(V::default(), |body| body.position) - a.position;
        let depth = self.depth - self.normal.dot(delta - self.position_delta);
        let correction = self.normal
            * ((depth - PENETRATION_SLOP).max(0.0) * 0.8
                / (self.inverse_mass_a + self.inverse_mass_b));
        a.position = a.position - correction * self.inverse_mass_a;
        if let Some(b) = b.as_deref_mut() {
            b.position = b.position + correction * self.inverse_mass_b;
        }
        for point in &mut self.points {
            if point.normal_mass > 0.0 {
                point.solve_velocity(
                    a,
                    b.as_deref_mut(),
                    self.normal,
                    (self.inverse_mass_a, self.inverse_mass_b),
                    self.friction,
                );
            }
        }
    }
}

fn face(body: &Body, axis: usize, normal: V) -> (V, V) {
    let (normal_half, tangent_half) = if axis == 0 {
        (body.half.x, body.half.y)
    } else {
        (body.half.y, body.half.x)
    };
    let center =
        body.position + body.axes[axis] * (normal_half * body.axes[axis].dot(normal).signum());
    (center, body.axes[1 - axis] * tangent_half)
}

fn face_along(body: &Body, normal: V) -> (V, V) {
    let normals = body.face_normals();
    let axis = usize::from(normals[1].dot(normal).abs() > normals[0].dot(normal).abs());
    face(body, axis, normal)
}

fn pair_contact(a: (usize, &Body), b: (usize, &Body)) -> Option<Contact> {
    let (normal, depth, axis) = separating_axis(a.1, b.1, CONTACT_MARGIN)?;
    let (reference, incident, outward) = if axis < 2 {
        (a.1, b.1, normal)
    } else {
        (b.1, a.1, normal * -1.0)
    };
    let (reference_center, reference_tangent) = face(reference, axis % 2, outward);
    let (incident_center, incident_tangent) = face_along(incident, outward * -1.0);
    // Clip the incident edge to the two sides of the reference face.
    let scale = reference_tangent.dot(reference_tangent).recip();
    let center = (incident_center - reference_center).dot(reference_tangent) * scale;
    let slope = incident_tangent.dot(reference_tangent) * scale;
    let (lo, hi) = if slope.abs() < 0.0001 {
        if center.abs() > 1.0 {
            return None;
        }
        (-1.0, 1.0)
    } else {
        let t0 = (-1.0 - center) / slope;
        let t1 = (1.0 - center) / slope;
        (t0.min(t1).max(-1.0), t0.max(t1).min(1.0))
    };
    if lo > hi {
        return None;
    }
    let mut points = [lo, hi].map(|t| {
        let point = incident_center + incident_tangent * t;
        let separation = (point - reference_center).dot(outward);
        (separation <= CONTACT_MARGIN).then_some(point - outward * (separation * 0.5))
    });
    if hi - lo < 0.0001 {
        points[1] = None;
    }
    let friction = (a.1.material.friction + b.1.material.friction) * 0.5;
    Some(Contact::new(a, Some(b), normal, depth, friction, points))
}

impl World {
    pub(super) fn solve_resting(&mut self) -> bool {
        let mut contacts = Vec::with_capacity(self.bodies.len() * 2);
        let bodies = self.bodies.make_contiguous();
        for (i, a) in bodies.iter().enumerate() {
            let Ground {
                left,
                right,
                top,
                floor,
            } = bounds_at(a.position, self.local_ground, &self.floors, self.extent);
            let walls = [
                (V::new(0.0, 1.0), floor - a.position.y),
                (V::new(0.0, -1.0), a.position.y - top),
                (V::new(-1.0, 0.0), a.position.x - left),
                (V::new(1.0, 0.0), right - a.position.x),
            ];
            let friction = self.params.wall_friction * (a.material.friction / DEFAULT_FRICTION);
            for (normal, distance) in walls {
                let depth = a.projection(normal) - distance;
                if depth >= -CONTACT_MARGIN {
                    let (center, tangent) = face_along(a, normal);
                    let points = [center - tangent, center + tangent].map(|point| {
                        (distance - (point - a.position).dot(normal) <= CONTACT_MARGIN)
                            .then_some(point)
                    });
                    contacts.push(Contact::new((i, a), None, normal, depth, friction, points));
                }
            }
            for (j, b) in bodies.iter().enumerate().skip(i + 1) {
                if let Some(contact) = pair_contact((i, a), (j, b)) {
                    contacts.push(contact);
                }
            }
        }
        for _ in 0..self.params.resting_iterations {
            for contact in &mut contacts {
                contact.solve(bodies);
            }
        }
        let mut support = [0.0f32; MAX_CAPS];
        for contact in contacts {
            let impulse = contact.points[0].normal_impulse + contact.points[1].normal_impulse;
            let a = &mut bodies[contact.a];
            a.compress(0., impulse / a.mass, contact.normal * -1.);
            support[contact.a] +=
                (impulse * contact.normal.y * bodies[contact.a].gravity.signum()).max(0.0);
            if let Some(b) = contact.b {
                let other = &mut bodies[b];
                other.compress(0., impulse / other.mass, contact.normal);
                support[b] += (-impulse * contact.normal.y * bodies[b].gravity.signum()).max(0.0);
            }
        }
        let support_factor = self.params.gravity_acceleration * STEP.as_secs_f32() * 0.25;
        bodies.iter().enumerate().all(|(i, body)| {
            if body.gravity == 0.0 {
                body.surface_speed() < 0.01
            } else {
                support[i] > body.gravity.abs() * body.mass * support_factor
            }
        })
    }
}
