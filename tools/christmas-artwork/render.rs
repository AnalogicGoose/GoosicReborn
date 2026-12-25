//! Draws the picture on Goosic's Christmas greeting: a bauble in the icon's blue, with its play
//! mark, on a frosted fir bough. A small path tracer with nothing but the standard library, so the
//! picture can be made again from this file alone; README.md beside it says how.
//!
//!     rustc -O -o render render.rs && ./render <width> <samples> <folder>
//!
//! It writes `colour.png` and `mask.png`, and prints where the bulbs are in the picture.

use std::f32::consts::{PI, TAU};
use std::ops::{Add, Mul, Neg, Sub};
use std::sync::atomic::{AtomicUsize, Ordering};

// ── Vectors and chance ──────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Default)]
struct V(f32, f32, f32);

impl Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}
impl Mul for V {
    type Output = V;
    fn mul(self, o: V) -> V {
        V(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
}
impl Neg for V {
    type Output = V;
    fn neg(self) -> V {
        self * -1.
    }
}
impl V {
    fn dot(self, o: V) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: V) -> V {
        V(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    fn length(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn unit(self) -> V {
        self * (1. / self.length().max(1e-9))
    }
    fn mix(self, o: V, t: f32) -> V {
        self * (1. - t) + o * t
    }
    fn most(self) -> f32 {
        self.0.max(self.1).max(self.2)
    }
    fn at(self, axis: usize) -> f32 {
        [self.0, self.1, self.2][axis]
    }
    /// Two directions square to this one and to each other.
    fn frame(self) -> (V, V) {
        let up = if self.1.abs() < 0.95 {
            V(0., 1., 0.)
        } else {
            V(1., 0., 0.)
        };
        let side = up.cross(self).unit();
        (side, self.cross(side))
    }
}

struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.next()
    }
    fn on_sphere(&mut self) -> V {
        let (z, turn) = (self.between(-1., 1.), self.next() * TAU);
        let r = (1. - z * z).max(0.).sqrt();
        V(r * turn.cos(), r * turn.sin(), z)
    }
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn hashed(x: i32, y: i32, z: i32) -> f32 {
    let mut n = (x.wrapping_mul(374_761_393)) ^ (y.wrapping_mul(668_265_263));
    n ^= z.wrapping_mul(1_274_126_177);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xFFFF) as f32 / 65535.
}

fn noise(p: V) -> f32 {
    let (x, y, z) = (p.0.floor(), p.1.floor(), p.2.floor());
    let ease = |t: f32| t * t * (3. - 2. * t);
    let (u, v, w) = (ease(p.0 - x), ease(p.1 - y), ease(p.2 - z));
    let (x, y, z) = (x as i32, y as i32, z as i32);
    let mut sum = 0.;
    for corner in 0..8 {
        let (i, j, k) = (corner & 1, corner >> 1 & 1, corner >> 2 & 1);
        let part = |on: i32, t: f32| if on == 1 { t } else { 1. - t };
        sum += hashed(x + i, y + j, z + k) * part(i, u) * part(j, v) * part(k, w);
    }
    sum
}

// ── The scene ───────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Stuff {
    /// How far along the needle's twig it grew, for its colour.
    Needle(f32),
    Bark,
    Snow,
    Blue,
    Champagne,
    Pearl,
    Gold,
    Berry,
    Bulb,
    Key,
}

/// A rounded rod from `a` to `b`, or a ball where the two are one.
#[derive(Clone, Copy)]
struct Shape {
    a: V,
    b: V,
    r: f32,
    stuff: Stuff,
}

impl Shape {
    fn low(&self, axis: usize) -> f32 {
        self.a.at(axis).min(self.b.at(axis)) - self.r
    }
    fn high(&self, axis: usize) -> f32 {
        self.a.at(axis).max(self.b.at(axis)) + self.r
    }

    fn hit(&self, from: V, dir: V) -> Option<f32> {
        let ball = |centre: V| {
            let to = from - centre;
            let (b, c) = (to.dot(dir), to.dot(to) - self.r * self.r);
            let h = b * b - c;
            (h >= 0.).then(|| {
                let h = h.sqrt();
                if -b - h > 1e-4 {
                    -b - h
                } else {
                    -b + h
                }
            })
        };
        let (axis, to) = (self.b - self.a, from - self.a);
        let long = axis.dot(axis);
        if long < 1e-10 {
            return ball(self.a).filter(|t| *t > 1e-4);
        }
        let (along, start) = (axis.dot(dir), axis.dot(to));
        let a = long - along * along;
        let b = long * dir.dot(to) - start * along;
        let c = long * to.dot(to) - start * start - self.r * self.r * long;
        let h = b * b - a * c;
        if h < 0. {
            return None;
        }
        let t = (-b - h.sqrt()) / a.max(1e-12);
        let y = start + t * along;
        if y > 0. && y < long {
            return (t > 1e-4).then_some(t);
        }
        ball(if y <= 0. { self.a } else { self.b }).filter(|t| *t > 1e-4)
    }

    fn normal(&self, at: V) -> V {
        let axis = self.b - self.a;
        let long = axis.dot(axis);
        let part = if long < 1e-10 {
            0.
        } else {
            ((at - self.a).dot(axis) / long).clamp(0., 1.)
        };
        (at - self.a - axis * part).unit()
    }

    fn along(&self, at: V) -> f32 {
        let axis = self.b - self.a;
        ((at - self.a).dot(axis) / axis.dot(axis).max(1e-9)).clamp(0., 1.)
    }
}

struct Node {
    low: V,
    high: V,
    /// The first shape and how many, or the second child and none.
    first: usize,
    count: usize,
}

struct Scene {
    shapes: Vec<Shape>,
    nodes: Vec<Node>,
    bulbs: Vec<V>,
    sparks: Vec<(V, f32, V)>,
}

fn build(shapes: &mut [Shape], offset: usize, nodes: &mut Vec<Node>) {
    let bound = |pick: fn(&Shape, usize) -> f32, best: fn(f32, f32) -> f32, start: f32| {
        let of = |axis| {
            shapes
                .iter()
                .fold(start, |held, s| best(held, pick(s, axis)))
        };
        V(of(0), of(1), of(2))
    };
    let low = bound(Shape::low, f32::min, f32::MAX);
    let high = bound(Shape::high, f32::max, f32::MIN);
    let here = nodes.len();
    nodes.push(Node {
        low,
        high,
        first: offset,
        count: shapes.len(),
    });
    if shapes.len() <= 4 {
        return;
    }
    let size = high - low;
    let axis = (0..3)
        .max_by(|a, b| size.at(*a).total_cmp(&size.at(*b)))
        .unwrap();
    let middle = |s: &Shape| s.a.at(axis) + s.b.at(axis);
    let half = shapes.len() / 2;
    shapes.select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
    let (left, right) = shapes.split_at_mut(half);
    build(left, offset, nodes);
    let second = nodes.len();
    build(right, offset + half, nodes);
    nodes[here].first = second;
    nodes[here].count = 0;
}

impl Scene {
    fn hit(&self, from: V, dir: V, nearest: f32) -> Option<(f32, usize)> {
        let over = V(1. / dir.0, 1. / dir.1, 1. / dir.2);
        let mut best = (nearest, usize::MAX);
        let mut waiting = [0usize; 64];
        let mut held = 1;
        while held > 0 {
            held -= 1;
            let at = waiting[held];
            let node = &self.nodes[at];
            let (a, b) = ((node.low - from) * over, (node.high - from) * over);
            let enter = a.0.min(b.0).max(a.1.min(b.1)).max(a.2.min(b.2));
            let leave = a.0.max(b.0).min(a.1.max(b.1)).min(a.2.max(b.2));
            if leave < enter.max(0.) || enter > best.0 {
                continue;
            }
            if node.count > 0 {
                for index in node.first..node.first + node.count {
                    if let Some(t) = self.shapes[index].hit(from, dir) {
                        if t < best.0 {
                            best = (t, index);
                        }
                    }
                }
            } else {
                waiting[held] = node.first;
                waiting[held + 1] = at + 1;
                held += 2;
            }
        }
        (best.1 != usize::MAX).then_some(best)
    }
}

const KEY: (V, f32) = (V(-6.5, 7.5, 7.), 2.1);
const KEY_LIGHT: V = V(20., 23., 29.);
const BULB: f32 = 0.052;
const BULB_LIGHT: V = V(34., 17., 5.6);
/// What the lens sees of one, which keeps its colour where the film would burn out.
const BULB_SEEN: V = V(5.2, 2.7, 0.95);

fn curve(p: [V; 4], t: f32) -> V {
    let u = 1. - t;
    p[0] * (u * u * u) + p[1] * (3. * u * u * t) + p[2] * (3. * u * t * t) + p[3] * (t * t * t)
}

/// A twig, with its needles, and the snow that lies on it.
fn twig(shapes: &mut Vec<Shape>, p: [V; 4], thick: f32, length: f32, chance: &mut Chance) {
    let steps = 26;
    let points: Vec<V> = (0..=steps)
        .map(|i| curve(p, i as f32 / steps as f32))
        .collect();
    let whole: f32 = points.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    for (i, pair) in points.windows(2).enumerate() {
        let r = thick * (1. - 0.75 * i as f32 / steps as f32);
        shapes.push(Shape {
            a: pair[0],
            b: pair[1],
            r,
            stuff: Stuff::Bark,
        });
    }
    let needles = (whole * 235.) as usize;
    for i in 0..needles {
        let t = (i as f32 + chance.next()) / needles as f32;
        let at = curve(p, t);
        let ahead = (curve(p, (t + 0.02).min(1.)) - curve(p, (t - 0.02).max(0.))).unit();
        let (side, up) = ahead.frame();
        // A fir's needles part to either side and stand up a little, with few beneath.
        let turn = loop {
            let turn = chance.next() * TAU;
            if chance.next() < 0.35 + 0.65 * turn.cos().abs() && turn.sin() > -0.75 {
                break turn;
            }
        };
        let out = side * turn.cos() + up * turn.sin();
        let lean = chance.between(0.62, 1.02) * (1. - 0.45 * smooth(0.86, 1., t));
        let way = (ahead * lean.cos() + out * lean.sin()).unit();
        let size = length * chance.between(0.78, 1.1) * (1. - 0.35 * smooth(0.8, 1., t));
        let tip = at + way * size + V(0., -0.016, 0.);
        let bend = at + way * (size * 0.55) + V(0., 0.006, 0.);
        let shade = chance.next();
        shapes.push(Shape {
            a: at,
            b: bend,
            r: 0.0125,
            stuff: Stuff::Needle(shade),
        });
        shapes.push(Shape {
            a: bend,
            b: tip,
            r: 0.0095,
            stuff: Stuff::Needle(shade),
        });
    }
    // Powder, thickest where the noise says a clump has settled.
    for _ in 0..(whole * 1500.) as usize {
        let at = curve(p, chance.next());
        let clump = noise(at * 2.6 + V(7., 3., 11.));
        if chance.next() > smooth(0.5, 0.74, clump) {
            continue;
        }
        let spread = V(chance.between(-1., 1.), 0., chance.between(-1., 1.));
        let away = spread.dot(spread).min(1.);
        let deep = 0.085 * (1. - away) * smooth(0.5, 0.85, clump) * 1.7;
        let lift = 0.035 + chance.next() * deep;
        let centre = at + spread * 0.125 + V(0., lift, 0.);
        let r = chance.between(0.013, 0.034);
        shapes.push(Shape {
            a: centre,
            b: centre,
            r,
            stuff: Stuff::Snow,
        });
    }
}

/// A bough: a stem with twigs to either side, shorter towards its tip.
fn bough(shapes: &mut Vec<Shape>, p: [V; 4], reach: f32, twigs: usize, chance: &mut Chance) {
    twig(shapes, p, 0.045, 0.27, chance);
    for i in 0..twigs {
        let t = 0.1 + 0.84 * i as f32 / twigs as f32;
        let at = curve(p, t);
        let ahead = (curve(p, t + 0.03) - curve(p, t - 0.03)).unit();
        let (side, up) = ahead.frame();
        let hand = if i % 2 == 0 { 1. } else { -1. };
        // Twigs open towards the viewer and away as well as up and down, or a bough looks pressed.
        let out = (up * hand * 0.85 + side * chance.between(-0.55, 0.75)).unit();
        let long = reach * (1. - 0.62 * t) * chance.between(0.8, 1.12);
        let way = (ahead * 0.78 + out * 0.72).unit();
        let droop = V(0., -0.13 * long, 0.);
        let q = [
            at,
            at + way * (long * 0.35),
            at + way * (long * 0.7) + droop * 0.5,
            at + way * long + ahead * (long * 0.12) + droop * 1.4,
        ];
        twig(shapes, q, 0.022, 0.235, chance);
    }
}

fn ornament(shapes: &mut Vec<Shape>, centre: V, r: f32, stuff: Stuff, top: V) {
    shapes.push(Shape {
        a: centre,
        b: centre,
        r,
        stuff,
    });
    let gold = |a, b, r| Shape {
        a,
        b,
        r,
        stuff: Stuff::Gold,
    };
    // The cap: a short fluted crown, and a ring through which the thread runs.
    let base = centre + V(0., r * 0.965, 0.);
    for i in 0..28 {
        let turn = TAU * i as f32 / 28.;
        let out = V(turn.cos(), 0., turn.sin()) * (r * 0.155);
        shapes.push(gold(
            base + out,
            base + out * 0.93 + V(0., r * 0.13, 0.),
            r * 0.021,
        ));
    }
    let lid = base + V(0., r * 0.13, 0.);
    for i in 0..10 {
        let turn = PI * i as f32 / 10.;
        let across = V(turn.cos(), 0., turn.sin()) * (r * 0.135);
        shapes.push(gold(lid - across, lid + across, r * 0.03));
    }
    let ring = lid + V(0., r * 0.115, 0.);
    for i in 0..30 {
        let on = |i: i32| {
            let turn = TAU * i as f32 / 30.;
            ring + V(turn.cos() * 0.88, turn.sin(), turn.cos() * 0.47) * (r * 0.09)
        };
        shapes.push(gold(on(i), on(i + 1), r * 0.018));
    }
    shapes.push(gold(ring + V(0., r * 0.085, 0.), top, 0.0085));
}

fn scene() -> Scene {
    let mut chance = Chance(20_261_225);
    let mut shapes = Vec::new();
    let boughs: [([V; 4], f32, usize); 9] = [
        // The two that reach out, one before the other.
        (
            [
                V(0.5, 2.75, -0.5),
                V(-1.2, 2.7, -0.3),
                V(-2.7, 2.15, 0.),
                V(-4.0, 1.1, 0.25),
            ],
            1.3,
            17,
        ),
        (
            [
                V(-0.6, 2.8, -0.7),
                V(1.3, 2.75, -0.5),
                V(2.8, 2.3, -0.2),
                V(4.05, 1.35, 0.1),
            ],
            1.3,
            17,
        ),
        // Shorter ones that fill the middle and hang in front.
        (
            [
                V(0.3, 2.9, -0.1),
                V(-0.6, 2.6, 0.2),
                V(-1.5, 2.05, 0.45),
                V(-2.35, 1.2, 0.5),
            ],
            0.95,
            11,
        ),
        (
            [
                V(-0.2, 2.9, -0.2),
                V(0.8, 2.65, 0.),
                V(1.6, 2.15, 0.25),
                V(2.4, 1.35, 0.35),
            ],
            0.95,
            11,
        ),
        (
            [
                V(0.1, 3.0, -0.6),
                V(-0.2, 2.6, -0.5),
                V(-0.6, 2.1, -0.5),
                V(-1.0, 1.35, -0.55),
            ],
            0.7,
            8,
        ),
        (
            [
                V(0., 3.0, -0.6),
                V(0.3, 2.65, -0.5),
                V(0.75, 2.2, -0.5),
                V(1.15, 1.5, -0.6),
            ],
            0.7,
            8,
        ),
        (
            [
                V(-1.4, 3.1, -0.9),
                V(-0.3, 2.95, -0.8),
                V(0.6, 2.9, -0.8),
                V(1.6, 2.7, -0.9),
            ],
            0.8,
            9,
        ),
        (
            [
                V(-0.5, 3.1, 0.1),
                V(-0.35, 2.7, 0.25),
                V(-0.3, 2.3, 0.3),
                V(-0.42, 1.75, 0.3),
            ],
            0.6,
            8,
        ),
        (
            [
                V(0.6, 3.1, 0.),
                V(0.42, 2.75, 0.2),
                V(0.3, 2.4, 0.25),
                V(0.36, 1.9, 0.2),
            ],
            0.6,
            8,
        ),
    ];
    for (p, reach, twigs) in boughs {
        bough(&mut shapes, p, reach, twigs, &mut chance);
    }

    ornament(
        &mut shapes,
        V(0., 0., 0.1),
        1.,
        Stuff::Blue,
        V(0.03, 2.3, 0.05),
    );
    ornament(
        &mut shapes,
        V(-2.12, 0.02, -0.35),
        0.4,
        Stuff::Champagne,
        V(-2.1, 1.75, -0.2),
    );
    ornament(
        &mut shapes,
        V(1.95, 0.32, -0.45),
        0.46,
        Stuff::Pearl,
        V(1.95, 1.9, -0.3),
    );

    for (x, y, z) in [
        (-0.62, 1.78, 0.62),
        (0.72, 1.86, 0.5),
        (-3.0, 1.62, 0.3),
        (2.95, 1.86, 0.2),
    ] {
        for i in 0..4 {
            let turn = i as f32 * 2.1 + x;
            let near = V(
                turn.cos() * 0.1,
                turn.sin() * 0.09,
                (i as f32 * 1.7).sin() * 0.07,
            );
            let centre = V(x, y, z) + near;
            shapes.push(Shape {
                a: centre,
                b: centre,
                r: 0.077,
                stuff: Stuff::Berry,
            });
        }
    }

    // A string of lights, wound loosely round the two long boughs.
    let mut bulbs = Vec::new();
    for (which, count) in [(0usize, 11), (1, 11), (2, 5), (3, 5)] {
        for i in 0..count {
            let t = 0.16 + 0.76 * (i as f32 + 0.5) / count as f32;
            let turn = i as f32 * 2.4 + which as f32;
            let out = V(0., turn.sin() * 0.24 - 0.02, turn.cos().abs() * 0.3 + 0.14);
            let centre = curve(boughs[which].0, t) + out;
            // Not over the bauble's own thread and cap.
            if centre.0.abs() > 0.3 {
                bulbs.push(centre);
                shapes.push(Shape {
                    a: centre,
                    b: centre,
                    r: BULB,
                    stuff: Stuff::Bulb,
                });
                let cap = centre + V(0., BULB * 0.8, 0.);
                shapes.push(Shape {
                    a: cap,
                    b: cap + V(0., 0.05, 0.),
                    r: 0.026,
                    stuff: Stuff::Bark,
                });
            }
        }
    }
    shapes.push(Shape {
        a: KEY.0,
        b: KEY.0,
        r: KEY.1,
        stuff: Stuff::Key,
    });

    // What the baubles reflect from the room behind the viewer: points of warm light.
    let mut sparks = Vec::new();
    while sparks.len() < 90 {
        let way = chance.on_sphere();
        if way.1 < -0.75 || way.1 > 0.6 {
            continue;
        }
        let warm = [V(1., 0.55, 0.2), V(1., 0.72, 0.4), V(1., 0.42, 0.16)][sparks.len() % 3];
        let wide = chance.between(0.012, 0.045);
        sparks.push((way, wide.cos(), warm * chance.between(2.5, 9.)));
    }
    let mut nodes = Vec::new();
    build(&mut shapes, 0, &mut nodes);
    Scene {
        shapes,
        nodes,
        bulbs,
        sparks,
    }
}

/// The night around the scene, seen only in reflections and as a soft light.
fn night(scene: &Scene, dir: V) -> V {
    let up = dir.1 * 0.5 + 0.5;
    let mut sky = V(0.012, 0.02, 0.055).mix(V(0.09, 0.16, 0.36), smooth(0.25, 1., up));
    // A warm glow low down, as from the windows of a house.
    let low = (-(dir.1 + 0.22).powi(2) * 16.).exp() * (0.45 + 0.55 * dir.2.max(0.));
    sky = sky + V(0.62, 0.26, 0.08) * low * 0.75;
    // A tall soft window, the highlight that makes a sphere read as glass.
    let window = |way: V, wide: f32, tall: f32| {
        let (side, up) = way.frame();
        let near = dir.dot(way);
        if near <= 0. {
            return 0.;
        }
        let (x, y) = (dir.dot(side) / near, dir.dot(up) / near);
        smooth(wide, wide * 0.8, x.abs()) * smooth(tall, tall * 0.85, y.abs())
    };
    sky = sky + V(2.6, 3.1, 4.) * window(V(0.95, 0.35, 0.35).unit(), 0.2, 0.75);
    sky = sky + V(1.1, 1.5, 2.3) * window(V(0.6, 0.5, -0.9).unit(), 0.5, 0.5);
    for (way, near, light) in &scene.sparks {
        if dir.dot(*way) > *near {
            sky = sky + *light;
        }
    }
    sky
}

// ── Light ───────────────────────────────────────────────────────────────────────────────────

/// How far inside the play mark's edge a point of the bauble's front is, as the icon has it.
fn play_mark(x: f32, y: f32) -> f32 {
    const ROUND: f32 = 0.085;
    let corners: [(f32, f32); 3] = [(-0.225, 0.33), (-0.225, -0.33), (0.36, 0.)];
    let mut outside = f32::MIN;
    let mut nearest = f32::MAX;
    for i in 0..3 {
        let ((ax, ay), (bx, by)) = (corners[i], corners[(i + 1) % 3]);
        let (ex, ey) = (bx - ax, by - ay);
        let long = (ex * ex + ey * ey).sqrt();
        outside = outside.max(((x - ax) * ey - (y - ay) * ex) / long);
        let t = (((x - ax) * ex + (y - ay) * ey) / (long * long)).clamp(0., 1.);
        nearest = nearest.min(((x - ax - ex * t).powi(2) + (y - ay - ey * t).powi(2)).sqrt());
    }
    ROUND - if outside <= 0. { -nearest } else { nearest }
}

/// A finish: what is under the lacquer, how rough that is, and the lacquer over it.
struct Finish {
    colour: V,
    metal: bool,
    rough: f32,
    lacquer: f32,
}

fn finish(shape: &Shape, at: V, normal: &mut V, chance: &mut Chance) -> Finish {
    let plain = |colour, lacquer| Finish {
        colour,
        metal: false,
        rough: 1.,
        lacquer,
    };
    let frost = |colour: V, amount: f32| colour.mix(V(0.86, 0.91, 0.98), amount.clamp(0., 1.));
    match shape.stuff {
        Stuff::Needle(shade) => {
            let green = V(0.018, 0.075, 0.042).mix(V(0.05, 0.145, 0.06), shade);
            let along = shape.along(at);
            let settled = noise(at * 3.1 + V(4., 9., 2.));
            let snow = smooth(-0.05, 0.75, normal.1) * smooth(0.36, 0.68, settled) * 0.92;
            plain(frost(green, snow + along * along * 0.1), 0.035)
        }
        Stuff::Bark => plain(V(0.075, 0.042, 0.026), 0.02),
        Stuff::Snow => plain(V(0.9, 0.935, 0.985), 0.01),
        Stuff::Berry => plain(V(0.62, 0.014, 0.022), 0.05),
        Stuff::Champagne => {
            let grain = chance.on_sphere() * 0.05;
            *normal = (*normal + grain).unit();
            Finish {
                colour: V(0.95, 0.7, 0.4),
                metal: true,
                rough: 0.3,
                lacquer: 0.,
            }
        }
        Stuff::Pearl => plain(V(0.8, 0.84, 0.92), 0.075),
        Stuff::Gold => Finish {
            colour: V(1., 0.72, 0.32),
            metal: true,
            rough: 0.16,
            lacquer: 0.,
        },
        Stuff::Blue => {
            // Turned a little away and up, so that it reads as a ball and not as a disc.
            let (yaw, pitch) = (0.2f32, 0.07f32);
            let n = *normal;
            let x = n.0 * yaw.cos() - n.2 * yaw.sin();
            let z = n.0 * yaw.sin() + n.2 * yaw.cos();
            let y = n.1 * pitch.cos() - z * pitch.sin();
            let ahead = z > 0.;
            let mark = play_mark(x, y);
            if ahead && mark > 0. {
                // Its rim is rounded off into the glass.
                let step = 0.004;
                let slope = V(
                    play_mark(x + step, y) - mark,
                    play_mark(x, y + step) - mark,
                    0.,
                ) * (1. / step);
                let rim = 1. - smooth(0., 0.075, mark);
                *normal = (n - slope * (rim * 0.75)).unit();
                // White above and a breath of the blue below, as on the icon. More than all the
                // light comes back from it, so that it stays white in a dark room.
                let white = V(0.98, 1.12, 1.3).mix(V(1.3, 1.32, 1.36), smooth(-0.4, 0.2, y));
                return plain(white, 0.05);
            }
            let colour = V(0.02, 0.12, 0.75).mix(V(0.055, 0.4, 1.), smooth(-0.8, 0.9, n.1));
            Finish {
                colour,
                metal: chance.next() < 0.62,
                rough: 0.34,
                lacquer: 0.055,
            }
        }
        Stuff::Bulb | Stuff::Key => plain(V::default(), 0.),
    }
}

fn scattered(normal: V, chance: &mut Chance) -> V {
    (normal + chance.on_sphere() * 0.9999).unit()
}

/// What a lamp gives to `at`, if nothing stands between: one lamp, chosen by how much it matters.
fn lamps(scene: &Scene, at: V, normal: V, chance: &mut Chance) -> V {
    let mut sum = V::default();
    let mut lamp = |centre: V, r: f32, light: V, odds: f32, chance: &mut Chance| {
        let to = centre + chance.on_sphere() * r - at;
        let far = to.length();
        let dir = to * (1. / far);
        let facing = normal.dot(dir);
        if facing <= 0. {
            return;
        }
        let toward = (centre - at).length();
        let clear = scene
            .hit(at + normal * 1e-3, dir, far * 0.999)
            .is_none_or(|(_, index)| {
                let stuff = scene.shapes[index].stuff;
                (stuff == Stuff::Bulb || stuff == Stuff::Key) && scene.shapes[index].a.0 == centre.0
            });
        if clear {
            // The solid angle of a ball, near enough for ones this small.
            sum = sum + light * (facing * r * r / (toward * toward).max(r * r) / odds);
        }
    };
    lamp(KEY.0, KEY.1, KEY_LIGHT, 1., chance);
    let weight = |bulb: &V| 1. / (*bulb - at).dot(*bulb - at).max(0.02);
    let total: f32 = scene.bulbs.iter().map(weight).sum();
    let mut pick = chance.next() * total;
    for bulb in &scene.bulbs {
        let own = weight(bulb);
        pick -= own;
        if pick <= 0. {
            lamp(*bulb, BULB, BULB_LIGHT, own / total, chance);
            break;
        }
    }
    sum
}

/// The light along a ray, and whether it met anything.
fn trace(scene: &Scene, mut from: V, mut dir: V, chance: &mut Chance) -> (V, bool) {
    let mut light = V::default();
    let mut carried = V(1., 1., 1.);
    // Lamps are counted where they light a surface, and again only when seen or mirrored.
    let mut sees_lamps = true;
    for depth in 0..7 {
        let Some((t, index)) = scene.hit(from, dir, f32::MAX) else {
            if depth == 0 {
                return (light, false);
            }
            let sky = carried * night(scene, dir);
            return (light + sky * (6. / sky.most().max(6.)), true);
        };
        let shape = &scene.shapes[index];
        let at = from + dir * t;
        match shape.stuff {
            Stuff::Bulb | Stuff::Key => {
                // The camera is before the key light and never sees it.
                if depth == 0 && shape.stuff == Stuff::Key {
                    return (light, false);
                }
                if sees_lamps {
                    let own = match shape.stuff {
                        Stuff::Key => KEY_LIGHT * 0.16,
                        // Brighter towards its middle, like a frosted bulb.
                        _ if depth == 0 => {
                            BULB_SEEN * (0.35 + 0.9 * -shape.normal(at).dot(dir).min(0.))
                        }
                        _ => BULB_LIGHT,
                    };
                    let seen = carried * own;
                    light = light + seen * (14. / seen.most().max(14.));
                }
                return (light, true);
            }
            _ => {}
        }
        let mut normal = shape.normal(at);
        let finish = finish(shape, at, &mut normal, chance);
        if normal.dot(dir) > 0. {
            normal = (normal - dir * (normal.dot(dir) * 1.02)).unit();
        }
        let mirrored = dir - normal * (2. * normal.dot(dir));
        let glancing = (1. - (-normal.dot(dir)).max(0.)).powi(5);
        let lacquer = if finish.lacquer > 0. {
            finish.lacquer + (1. - finish.lacquer) * glancing * 0.85
        } else {
            0.
        };
        let start = at + normal * 1e-3;
        if chance.next() < lacquer {
            let rough = match shape.stuff {
                Stuff::Blue | Stuff::Berry => 0.,
                Stuff::Pearl => 0.12,
                _ => 0.35,
            };
            (from, dir) = (start, (mirrored + chance.on_sphere() * rough).unit());
            sees_lamps = true;
        } else if finish.metal {
            let tint = finish.colour.mix(V(1., 1., 1.), glancing * 0.6);
            carried = carried * tint;
            (from, dir) = (start, (mirrored + chance.on_sphere() * finish.rough).unit());
            if dir.dot(normal) <= 0. {
                return (light, true);
            }
            sees_lamps = true;
        } else {
            carried = carried * finish.colour;
            let given = carried * lamps(scene, at, normal, chance);
            light = light + given * (10. / given.most().max(10.));
            (from, dir) = (start, scattered(normal, chance));
            sees_lamps = false;
        }
        if depth > 2 {
            let live = carried.most().min(0.95);
            if chance.next() > live {
                break;
            }
            carried = carried * (1. / live);
        }
    }
    (light, true)
}

// ── The picture ─────────────────────────────────────────────────────────────────────────────

/// What part of the scene the picture holds, at the bauble's depth.
const LEFT: f32 = -4.45;
const RIGHT: f32 = 4.45;
const TOP: f32 = 2.72;
const FOOT: f32 = -1.2;
const EYE: V = V(0., 0.35, 13.);
const LENS: f32 = 0.055;

fn toned(light: f32) -> f32 {
    // Narkowicz's fit of the ACES film curve, then the screen's own.
    let x = light * 0.8;
    let film = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let film = film.clamp(0., 1.);
    if film <= 0.003_130_8 {
        film * 12.92
    } else {
        1.055 * film.powf(1. / 2.4) - 0.055
    }
}

fn png(path: &str, width: usize, height: usize, channels: usize, pixels: &[u8]) {
    let crc = |bytes: &[u8]| {
        let mut crc = !0u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    crc >> 1 ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        let mut whole = name.to_vec();
        whole.extend(body);
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(&whole);
        out.extend(crc(&whole).to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, if channels == 1 { 0 } else { 2 }, 0, 0, 0]);
    chunk(b"IHDR", &head);
    let mut raw = Vec::new();
    for row in pixels.chunks(width * channels) {
        raw.push(0);
        raw.extend(row);
    }
    // Stored, not squeezed: sips makes the JPEG that is kept.
    let mut body = vec![0x78, 1];
    let blocks = raw.chunks(65535).count();
    for (i, part) in raw.chunks(65535).enumerate() {
        body.push(u8::from(i + 1 == blocks));
        body.extend((part.len() as u16).to_le_bytes());
        body.extend((!(part.len() as u16)).to_le_bytes());
        body.extend(part);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    body.extend((b << 16 | a).to_be_bytes());
    chunk(b"IDAT", &body);
    chunk(b"IEND", &[]);
    std::fs::write(path, out).expect("the picture is written");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let number = |i: usize, or: usize| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (width, samples) = (number(1, 800), number(2, 48));
    let folder = args.get(3).cloned().unwrap_or_else(|| ".".into());
    let height = (width as f32 * (TOP - FOOT) / (RIGHT - LEFT)).round() as usize;
    let scene = scene();
    eprintln!(
        "{} shapes, {width} by {height}, {samples} samples",
        scene.shapes.len()
    );

    let mut rows: Vec<Vec<[f32; 4]>> = vec![Vec::new(); height];
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let made = std::thread::scope(|scope| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let y = next.fetch_add(1, Ordering::Relaxed);
                if y >= height {
                    return mine;
                }
                let mut chance = Chance((y as u64 + 1) * 0x1234_5678_9ABC);
                let row = (0..width).map(|x| {
                    let mut sum = [0f32; 4];
                    for _ in 0..samples {
                        // A tent over two pixels, which is what keeps needles from crawling.
                        let tent = |a: f32, b: f32| a + b - 0.5;
                        let px = x as f32 + tent(chance.next(), chance.next());
                        let py = y as f32 + tent(chance.next(), chance.next());
                        let aim = V(
                            LEFT + (RIGHT - LEFT) * px / width as f32,
                            TOP - (TOP - FOOT) * py / height as f32,
                            0.55,
                        );
                        let turn = chance.next() * TAU;
                        let away = chance.next().sqrt() * LENS;
                        let eye = EYE + V(turn.cos() * away, turn.sin() * away, 0.);
                        let (light, met) = trace(&scene, eye, (aim - eye).unit(), &mut chance);
                        if met {
                            for (held, new) in sum.iter_mut().zip([light.0, light.1, light.2, 1.]) {
                                *held += new;
                            }
                        }
                    }
                    let seen = sum[3].max(1.);
                    [
                        sum[0] / seen,
                        sum[1] / seen,
                        sum[2] / seen,
                        sum[3] / samples as f32,
                    ]
                });
                mine.push((y, row.collect()));
            }
        };
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>()
    });
    for (y, row) in made {
        rows[y] = row;
    }

    let (mut colour, mut mask) = (Vec::new(), Vec::new());
    for [r, g, b, a] in rows.concat() {
        // Nothing at all is the needles' own dark, so a JPEG has no edge to ring around.
        let dark = 1. - (a * 6.).min(1.);
        for (light, nothing) in [(r, 0.012), (g, 0.035), (b, 0.04)] {
            colour.push((toned(light * (1. - dark) + nothing * dark) * 255.).round() as u8);
        }
        mask.push((a * 255.).round() as u8);
    }
    png(&format!("{folder}/colour.png"), width, height, 3, &colour);
    png(&format!("{folder}/mask.png"), width, height, 1, &mask);

    // Seen from the lens's middle, on the plane the picture is measured in.
    for bulb in &scene.bulbs {
        let part = (EYE.2 - 0.55) / (EYE.2 - bulb.2);
        let x = EYE.0 + (bulb.0 - EYE.0) * part;
        let y = EYE.1 + (bulb.1 - EYE.1) * part;
        println!(
            "({:.4}, {:.4}),",
            (x - LEFT) / (RIGHT - LEFT),
            (TOP - y) / (TOP - FOOT)
        );
    }
}
