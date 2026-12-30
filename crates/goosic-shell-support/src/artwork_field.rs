/*
 * artwork_field.rs: the moving field of colour behind the full player, made from the cover.
 *
 * Ported from Goosic's native macOS shell (NativeMacFullPlayer.swift, NowPlayingArtworkTexture and
 * NowPlayingArtworkBackground), itself ported from the previous Goosic application's full-screen
 * player.
 *
 * Copyright (C) Oscar Mantilla, George Shyshov, and Goosic contributors.
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of
 * the GNU General Public License as published by the Free Software Foundation, version 3.
 *
 * This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
 * without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details. A copy is in LICENSE-GPL-3.0 at the
 * repository root.
 */

//! The cover is twisted around its middle, blurred and graded once. Two copies of that lie over one
//! another, the rear one turned half round, and the front one swings slowly about a point off its
//! centre, so the same colours keep meeting in new places. Beside the cover the field is the
//! cover's own edge carried on out of focus, and gives way to the swirl further out.
//!
//! The full player's window is one picture instead. The cover carries on past its edge, ever softer,
//! and its own colours spread from there over the rest, with a little of the swirl stirred in.
//! [`shade`] makes the cover and the field together dark enough for the words on them.
//!
//! macOS draws the swirl with Core Animation. The GPUI shell cannot turn a picture, so it asks
//! [`compose`] for the whole field, small enough that making it again thirty times a second is
//! cheaper than the layers it replaces.
//!
//! Every picture here is four bytes a pixel: blue, green, red and alpha.

type Color = [f32; 3];

/// The swirl's edge.
const SIDE: usize = 128;
/// The edge of the out-of-focus cover. It holds no detail.
const SOFT_SIDE: usize = 64;
/// The reach of its blur, as a part of the edge.
const SOFT_SIGMA: f32 = 0.04;
/// The same for what the cover carries on as, further from it, where no shape may be left.
const HAZE_SIGMA: f32 = 0.2;
/// How far the front copy swings each way, in radians, and how long there and back twice takes.
const TURN: f64 = 0.29;
const CYCLE_SECONDS: f64 = 22.;
const FRONT_OPACITY: f32 = 0.64;
/// What the front copy swings about, from the window's middle, as parts of its size.
const PIVOT: (f64, f64) = (-0.22, -0.19);
/// The most light a colour behind white text may have, of 255: white still stands out from it by
/// three to one. Saturated colours are darker than this already and keep their full depth.
const LIGHTEST: f32 = 140.;
/// The most the full player's lightest colours may have, where the words beside the cover are and
/// under its controls, whose words are smaller.
const BESIDE: f32 = 138.;
const UNDER_CONTROLS: f32 = 122.;
const PAGE: f32 = 108.;

pub struct Texture {
    /// The cover and what it carries on as, for the full player, each more out of focus than the
    /// last.
    beyond: [Vec<Color>; BEYOND.len()],
    /// The cover's width over its height.
    aspect: f64,
    /// The one colour a page has all over.
    page: Color,
    /// What its border throws onto a page.
    glow: Vec<Glow>,
    /// A cover with a black border has none, and gives a page nothing but black.
    layers: Option<Layers>,
}

struct Layers {
    swirl: Vec<Color>,
    soft: Vec<Color>,
    haze: Vec<Color>,
    /// The light of the cover's lightest large parts.
    light: f32,
}

/// Where the field is drawn, in the window's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub cover: crate::immersive::Cover,
    /// How far past the cover its colours carry on.
    pub continues: f64,
    /// Where the words beside the full player's cover begin, which is beyond the window while there
    /// are none. The colours then go from the cover to them and to the controls by themselves
    /// ([`staged`]). Without it the cover is on a page or a card.
    pub words_x: Option<f64>,
    /// The first row that needs full contrast under the transport.
    pub controls_y: f64,
    /// Whether it is lit by the cover's border alone, as on a page, which is read and holds still.
    /// Otherwise all of the cover's colours spread there.
    pub plain: bool,
    /// How strongly they do, from 0 with no cover showing to 1.
    pub strength: f64,
    /// How long the field has moved, not counting pauses.
    pub seconds: f64,
}

/// How far round the front copy is after `seconds` of motion.
pub fn turn(seconds: f64) -> f64 {
    let quarter = (seconds / CYCLE_SECONDS).rem_euclid(1.) * 4.;
    let part = quarter.fract();
    let eased = (1. - (part * std::f64::consts::PI).cos()) / 2.;
    TURN * match quarter as usize {
        0 => eased,
        1 => 1. - eased,
        2 => -eased,
        _ => eased - 1.,
    }
}

fn mix(from: Color, to: Color, part: f32) -> Color {
    std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * part)
}

fn smooth(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

fn luma([blue, green, red]: Color) -> f32 {
    red * 0.2126 + green * 0.7152 + blue * 0.0722
}

/// No lighter than white text can be read on.
fn bounded(color: Color) -> Color {
    let scale = (LIGHTEST / luma(color).max(1.)).min(1.);
    color.map(|channel| channel * scale)
}

/// More saturated, with lifted midtones: the blur and the two copies both pull colours together,
/// and without this the field would be grey.
fn graded(color: Color) -> Color {
    let grey = luma(color);
    bounded(color.map(|channel| {
        let strong = (grey + (channel - grey) * 1.9).clamp(0., 255.);
        (strong / 255.).powf(0.85) * 204.
    }))
}

/// Part of a picture averaged down to a square of `side`.
fn shrunk(
    pixels: &[u8],
    width: usize,
    (left, top, across, down): (usize, usize, usize, usize),
    side: usize,
) -> Vec<Color> {
    let span = |index: usize, from: usize, of: usize| {
        let start = index * of / side;
        from + start..from + ((index + 1) * of / side).max(start + 1)
    };
    (0..side * side)
        .map(|at| {
            let (rows, columns) = (span(at / side, top, down), span(at % side, left, across));
            let count = (rows.len() * columns.len()) as f32;
            let mut sum = [0f32; 3];
            for y in rows {
                for x in columns.clone() {
                    let from = (y * width + x) * 4;
                    for (sum, byte) in sum.iter_mut().zip(&pixels[from..from + 3]) {
                        *sum += f32::from(*byte);
                    }
                }
            }
            sum.map(|channel| channel / count)
        })
        .collect()
}

/// Blurs a square picture by `weights`, across and then down. The edge goes on past itself, or the
/// picture would darken towards it.
fn blurred(picture: &[Color], side: usize, weights: &[f32]) -> Vec<Color> {
    let total: f32 = weights.iter().sum();
    let reach = weights.len() as isize / 2;
    let last = side as isize - 1;
    let pass = |from: &[Color], step: (isize, isize)| -> Vec<Color> {
        (0..side * side)
            .map(|at| {
                let (x, y) = ((at % side) as isize, (at / side) as isize);
                let mut sum = [0f32; 3];
                for (weight, d) in weights.iter().zip(-reach..) {
                    let x = (x + d * step.0).clamp(0, last) as usize;
                    let y = (y + d * step.1).clamp(0, last) as usize;
                    for (sum, part) in sum.iter_mut().zip(from[y * side + x]) {
                        *sum += part * weight / total;
                    }
                }
                sum
            })
            .collect()
    };
    pass(&pass(picture, (1, 0)), (0, 1))
}

/// A bell reaching `sigma` of the soft picture's edge.
fn bell(sigma: f32) -> Vec<f32> {
    let sigma = SOFT_SIDE as f32 * sigma;
    let reach = (sigma * 3.).ceil() as i32;
    (-reach..=reach)
        .map(|d| (-((d * d) as f32) / (2. * sigma * sigma)).exp())
        .collect()
}

/// A colour of a square picture at a place from 0 to 1, between its pixels.
fn at(picture: &[Color], side: usize, x: f32, y: f32) -> Color {
    let last = (side - 1) as f32;
    let place = |at: f32| (at * side as f32 - 0.5).clamp(0., last);
    let (x, y) = (place(x), place(y));
    let (left, top) = (x as usize, y as usize);
    let (right, bottom) = ((left + 1).min(side - 1), (top + 1).min(side - 1));
    let (across, down) = (x - left as f32, y - top as f32);
    mix(
        mix(
            picture[top * side + left],
            picture[top * side + right],
            across,
        ),
        mix(
            picture[bottom * side + left],
            picture[bottom * side + right],
            across,
        ),
        down,
    )
}

/// Inspect the outside strip before blurring. Require black on every side so a letterboxed
/// video or a single dark edge keeps its colours. Allow for compression and small labels.
fn black_border(whole: &[Color]) -> bool {
    let last = SOFT_SIDE - 1;
    let mut black = [0; 4];
    for i in 0..SOFT_SIDE {
        let indices = [i, last * SOFT_SIDE + i, i * SOFT_SIDE, i * SOFT_SIDE + last];
        for (count, index) in black.iter_mut().zip(indices) {
            if whole[index].iter().all(|&channel| channel <= 18.) {
                *count += 1;
            }
        }
    }
    black.into_iter().all(|n| n * 5 >= SOFT_SIDE * 4)
}

impl Texture {
    /// The colour of a page at a place beside this cover, both in parts of its shorter side from its
    /// corner. Every part of the border throws its own colour out like a light: next to the cover the
    /// nearest is all there is, further out they run together, and all of it grows paler.
    fn lit(&self, (x, y): (f32, f32), (wide, tall): (f32, f32)) -> Color {
        let (mut color, mut whole) = ([0.; 3], 0.);
        for light in &self.glow {
            let (across, down) = (x - light.at.0 * wide, y - light.at.1 * tall);
            let near = across * across + down * down + GLOW_NEAR * GLOW_NEAR;
            let part = light.strength / (near * near.sqrt());
            whole += part;
            for (color, light) in color.iter_mut().zip(light.color) {
                *color += light * part;
            }
        }
        if whole <= 0. {
            return self.page;
        }
        let color = color.map(|channel| channel / whole);
        let distance = outside((-x).max(x - wide), (-y).max(y - tall)).max(0.);
        let pale = smooth(distance / PALE_BY);
        let light = luma(color);
        if self.has_dark_words() {
            return mix(color, [255.; 3], 0.6 * pale);
        }
        // White words are to be read on it, so it gains only the light there is room for.
        let to = (light * 1.5 + 16.).min(PAGE).max(light);
        let brighter = color.map(|channel| channel * to / light.max(1.));
        mix(color, mix(brighter, [to; 3], 0.3), pale)
    }

    fn has_dark_words(&self) -> bool {
        wants_dark_words(self.page())
    }

    /// The one colour of a page behind this cover: red, green and blue, up to 1.
    pub fn page(&self) -> [f32; 3] {
        let [blue, green, red] = self.page.map(|channel| channel / 255.);
        [red, green, blue]
    }

    pub fn is_black(&self) -> bool {
        self.layers.is_none()
    }

    /// Makes a cover ready, or nothing when there are fewer pixels than it claims. This is a few
    /// milliseconds of work, for a background thread.
    pub fn new(pixels: &[u8], width: usize, height: usize) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() < width.checked_mul(height)?.checked_mul(4)? {
            return None;
        }
        let whole = shrunk(pixels, width, (0, 0, width, height), SOFT_SIDE);
        let beyond = carried_on(&whole);
        let page = page_color(&whole);
        let glow = glow(&whole, page);
        let aspect = width as f64 / height as f64;
        if black_border(&whole) {
            return Some(Self {
                beyond,
                aspect,
                page,
                glow,
                layers: None,
            });
        }
        let edge = width.min(height);
        let middle = ((width - edge) / 2, (height - edge) / 2, edge, edge);
        let square = shrunk(pixels, width, middle, SIDE);
        let twisted: Vec<Color> = (0..SIDE * SIDE)
            .map(|index| {
                let centre = (SIDE - 1) as f64 / 2.;
                let x = (index % SIDE) as f64 - centre;
                let y = (index / SIDE) as f64 - centre;
                let weight = (1. - x.hypot(y) / (SIDE as f64 * 0.66)).max(0.);
                let (sin, cos) = (2.9 * weight * weight).sin_cos();
                let place = |at: f64| (centre + at).round().clamp(0., (SIDE - 1) as f64) as usize;
                square[place(x * sin + y * cos) * SIDE + place(x * cos - y * sin)]
            })
            .collect();
        // A tent 37 pixels across.
        let tent: Vec<f32> = (-18i32..=18).map(|d| (19 - d.abs()) as f32).collect();
        let swirl: Vec<Color> = blurred(&twisted, SIDE, &tent)
            .into_iter()
            .map(graded)
            .collect();
        Some(Self {
            beyond,
            aspect,
            page,
            glow,
            layers: Some(Layers {
                soft: blurred(&whole, SOFT_SIDE, &bell(SOFT_SIGMA)),
                haze: blurred(&whole, SOFT_SIDE, &bell(HAZE_SIGMA)),
                light: lightest(&whole),
                swirl,
            }),
        })
    }

    fn behind(&self, place: &Behind) -> Color {
        let across = |v: f32| (v + 1.) / 3.;
        let (x, y) = (across(place.cover.0), across(place.cover.1));
        let of = |level: usize| at(&self.beyond[level], BEYOND_SIDE, x, y);
        // Between the two copies nearest to being as soft as this.
        let level = BEYOND.iter().rposition(|&sigma| sigma <= place.softness);
        let near = match level {
            None => of(0),
            Some(level) if level + 1 == BEYOND.len() => of(level),
            Some(level) => {
                let part = (place.softness / BEYOND[level]).ln()
                    / (BEYOND[level + 1] / BEYOND[level]).ln();
                mix(of(level), of(level + 1), part)
            }
        };
        // Colours that flow into one another turn grey, so they grow stronger on the way.
        let near = mix(near, vivid(near), place.strong);
        // A black border goes on as it is over the whole window. What is inside it stays there.
        let Some(layers) = self.layers.as_ref().filter(|_| place.away > 0.) else {
            return near;
        };
        let haze = at(&layers.haze, SOFT_SIDE, place.spread.0, place.spread.1);
        let front = at(&layers.swirl, SIDE, place.front.0, place.front.1);
        // It was made no lighter than white words need, which is for [`shade`] to see to here.
        let lift = (luma(haze) / luma(front).max(1.)).clamp(1., LIFT);
        let far = mix(vivid(haze), front.map(|channel| channel * lift), STIRRED);
        mix(near, far, place.away)
    }

    fn color(&self, place: &Place) -> Color {
        let Some(layers) = &self.layers else {
            return [0.; 3];
        };
        let front = at(&layers.swirl, SIDE, place.front.0, place.front.1);
        let rear = at(&layers.swirl, SIDE, place.rear.0, place.rear.1);
        let swirl = mix(rear, front, FRONT_OPACITY);
        if place.kept <= 0. {
            return swirl;
        }
        let (x, y) = place.cover;
        // Sample the broader blur a little further inside. Even if the rim is black, it
        // carries some of the interior colour out instead of repeating a black stripe.
        let inward = |v: f32| 0.5 + (v - 0.5) * 0.72;
        let haze = at(&layers.haze, SOFT_SIDE, inward(x), inward(y));
        let soft = at(&layers.soft, SOFT_SIDE, x, y);
        // A near-black border otherwise becomes a dark band between two coloured regions.
        // Ease towards the wider sample sooner, without lifting a genuinely black picture.
        let dark = 1. - smooth(luma(soft) / 48.);
        let spread = place.away + dark * place.away * (1. - place.away);
        let own = mix(soft, haze, spread);
        // Deeper, too, until it is one of the swirl's colours.
        let base = mix(bounded(own), graded(own), place.away);
        mix(swirl, mix(base, own, place.light), place.kept)
    }
}

/// What one of the field's pixels is made from.
struct Place {
    rear: (f32, f32),
    front: (f32, f32),
    cover: (f32, f32),
    kept: f32,
    away: f32,
    light: f32,
}

/// Where the two copies of the swirl are at one moment.
struct Swing {
    size: (f64, f64),
    turned: (f64, f64),
    pivot: (f64, f64),
    scale: f64,
}

impl Swing {
    fn new(scene: &Scene) -> Self {
        let (width, height) = (scene.width.max(1.), scene.height.max(1.));
        let pivot = (PIVOT.0 * width, PIVOT.1 * height);
        // Large enough that no edge of the front copy is seen as it swings.
        let travel = 4. * pivot.0.hypot(pivot.1) * (TURN / 2.).sin();
        let scale = 1.46f64
            .max(1. + (height * TURN.sin() + travel) / width)
            .max(1. + (width * TURN.sin() + travel) / height);
        Self {
            size: (width, height),
            turned: turn(scene.seconds).sin_cos(),
            pivot,
            scale,
        }
    }

    /// The places in the rear and the front copy that lie at a place in the window.
    fn at(&self, x: f64, y: f64) -> ((f32, f32), (f32, f32)) {
        let ((width, height), (sin, cos), pivot) = (self.size, self.turned, self.pivot);
        let longest = width.max(height);
        let (mx, my) = (x - width / 2., y - height / 2.);
        let (dx, dy) = (mx - pivot.0, my - pivot.1);
        let turned = (pivot.0 + dx * cos + dy * sin, pivot.1 - dx * sin + dy * cos);
        (
            ((0.5 - mx / longest) as f32, (0.5 - my / longest) as f32),
            (
                (0.5 + turned.0 / longest / self.scale) as f32,
                (0.5 + turned.1 / longest / self.scale) as f32,
            ),
        )
    }
}

/// The full player's cover has no edge. It goes out of focus from well inside it, slowly at first, and
/// past it its colours flow on ([`Surround`]). [`softness`] and [`outside`] say how much. The sharp
/// picture and the colours behind it both follow them, so that the one can end anywhere in the other.
///
/// How far out of focus the cover is `out` past its edge, or inside it below 0. Both are parts of its
/// shorter side, and what is returned is the reach of a blur.
pub fn softness(out: f32) -> f32 {
    const MOST: f32 = 0.085;
    const SLOWLY: f32 = 0.17;
    let along = ((out + IN_FOCUS) / SLOWLY).max(0.);
    MOST * (1. - (-along * along).exp())
}

/// How far inside its edge the cover is in focus, as a part of its shorter side.
const IN_FOCUS: f32 = 0.13;

/// How far past the cover's edge a place is, in parts of its shorter side. `past` and `below` are how
/// far it is past the nearer edge either way, and less than 0 inside. The places that are as far as
/// one another lie on a squircle, whose sides are never quite straight: the eye finds a square at
/// once, even in a blur.
pub fn outside(past: f32, below: f32) -> f32 {
    let fourth = |edge: f32| (edge + 0.5).max(0.).powi(4);
    (fourth(past) + fourth(below)).sqrt().sqrt() - 0.5
}

/// A cover with what it carries on as on every side, as far as it is long. The colours along its edge
/// flow outwards as heat would. Such colours are the mean of those around them, so that they look the
/// same however far out of focus they are, and no ring is seen where that changes. No shape of the
/// cover is seen twice either.
pub struct Surround(Vec<Color>);

impl Surround {
    /// Nothing when there are fewer pixels than it claims.
    pub fn new(pixels: &[u8], width: usize, height: usize) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() < width.checked_mul(height)?.checked_mul(4)? {
            return None;
        }
        let whole = shrunk(pixels, width, (0, 0, width, height), SOFT_SIDE);
        Some(Self::of(&whole))
    }

    fn of(whole: &[Color]) -> Self {
        // A sleeve often has a thin frame, which is not to tint all that lies past it.
        let framed = |at: usize| at.clamp(1, SOFT_SIDE - 2);
        let whole: Vec<Color> = (0..whole.len())
            .map(|at| whole[framed(at / SOFT_SIDE) * SOFT_SIDE + framed(at % SOFT_SIDE)])
            .collect();
        // From the smallest up, each beginning as what the last one came to. A colour gets no
        // further than its neighbours in one round, so the smallest, where that is furthest, has
        // the most of them.
        const FIRST: usize = 8;
        const ROUNDS: usize = 1600;
        let mut last: Option<(Vec<Color>, usize)> = None;
        let mut cover = FIRST;
        while cover <= SOFT_SIDE {
            let side = cover * 3;
            let inside = |at: usize| (cover..cover * 2).contains(&at);
            let step = SOFT_SIDE / cover;
            let mut picture: Vec<Color> = (0..side * side)
                .map(|index| {
                    let (x, y) = (index % side, index / side);
                    if inside(x) && inside(y) {
                        let mut sum = [0.; 3];
                        for at in 0..step * step {
                            let row = (y - cover) * step + at / step;
                            let column = (x - cover) * step + at % step;
                            for (sum, part) in sum.iter_mut().zip(whole[row * SOFT_SIDE + column]) {
                                *sum += part;
                            }
                        }
                        return sum.map(|channel| channel / (step * step) as f32);
                    }
                    let place = |at: usize| (at as f32 + 0.5) / side as f32;
                    let nearest = |at: usize| at.clamp(cover, cover * 2 - 1) - cover;
                    last.as_ref().map_or_else(
                        || whole[(nearest(y) * SOFT_SIDE + nearest(x)) * step],
                        |(last, side)| at(last, *side, place(x), place(y)),
                    )
                })
                .collect();
            for _ in 0..ROUNDS / cover {
                for y in 0..side {
                    for x in 0..side {
                        if inside(x) && inside(y) {
                            continue;
                        }
                        let around = [
                            picture[y * side + x.saturating_sub(1)],
                            picture[y * side + (x + 1).min(side - 1)],
                            picture[y.saturating_sub(1) * side + x],
                            picture[(y + 1).min(side - 1) * side + x],
                        ];
                        for channel in 0..3 {
                            let mean = around.iter().map(|color| color[channel]).sum::<f32>() / 4.;
                            picture[y * side + x][channel] = mean;
                        }
                    }
                }
            }
            last = Some((picture, side));
            cover *= 2;
        }
        Self(last.map(|(picture, _)| picture).unwrap_or_default())
    }

    /// The colour at a place in line with the cover, which is from 0 to 1.
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] {
        at(&self.0, BEYOND_SIDE, (x + 1.) / 3., (y + 1.) / 3.)
    }
}

/// Stronger by as much as so wide a blur has pulled the colours together.
fn vivid(color: Color) -> Color {
    let grey = luma(color);
    color.map(|channel| (grey + (channel - grey) * 1.4).clamp(0., 255.))
}

/// The light that nearly all of a cover is below, once its details are gone.
fn lightest(whole: &[Color]) -> f32 {
    let mut light: Vec<f32> = blurred(whole, SOFT_SIDE, &bell(BEYOND[1]))
        .into_iter()
        .map(luma)
        .collect();
    light.sort_by(f32::total_cmp);
    light[light.len() * 9 / 10]
}

/// How soft each copy of the cover and its surround is, as a part of its edge.
const BEYOND: [f32; 2] = [0.03, 0.085];
/// The edge of those copies: the cover in the middle, and as much again on either side.
const BEYOND_SIDE: usize = SOFT_SIDE * 3;
/// Where the cover's colours begin to spread over the rest of the window and where they have, past
/// its edge and in parts of its shorter side.
const SPREADS: (f64, f64) = (0.1, 1.4);
/// How far into the cover the colours go back on their way out, and how long that takes, in parts of
/// its length. The far side of the window has those of its far side, so that all of it is seen.
const BACK: (f32, f32) = (0.85, 2.);
/// How far they drift, as a part of the cover, and how much of the swirl is stirred into them.
const DRIFT: f32 = 0.16;
const STIRRED: f32 = 0.3;
/// How much lighter than for words the swirl may be.
const LIFT: f32 = 1.8;

/// How far past its edge the full player's cover is drawn, in parts of its shorter side, and where it
/// begins to give way to the colours behind it.
pub const REACH: f32 = 0.13;
const GIVES_WAY: f32 = -0.01;

/// How much of the cover is seen `out` past its edge, and how much of the colours behind it is not.
pub fn shows(out: f32) -> f32 {
    1. - smooth((out - GIVES_WAY) / (REACH - GIVES_WAY))
}

/// How much of the colours behind two covers are the next one's, where `new` of that and `old` of the
/// last are seen.
///
/// Two covers that both end softly cannot be faded into one another alone. As the next comes in by
/// `part` the last goes by as much, and together they hide less of what is behind them than one does,
/// by more in their middle than towards their edge. With one mixture of colours behind them all the
/// edge would be seen in the middle of every change. With this one, what is seen in the end is `part`
/// of the next cover on its own colours, and the last on its own for all the rest.
fn share(part: f32, (new, old): (f32, f32)) -> f32 {
    let seen = (1. - part * new) * (1. - (1. - part) * old);
    (part * (1. - new) / seen.max(1e-4)).clamp(0., 1.)
}

/// Where a picture of this shape lies in the room for one: as large as fits, in the middle.
fn fitted(room: crate::immersive::Cover, aspect: f64) -> crate::immersive::Cover {
    let width = room.width.min(room.height * aspect);
    let height = room.height.min(room.width / aspect);
    crate::immersive::Cover {
        x: room.x + (room.width - width) / 2.,
        y: room.y + (room.height - height) / 2.,
        width,
        height,
    }
}

/// How large the next cover and the last are drawn, `part` of the way from one to the other. The next
/// comes from a little closer and settles, and the last draws back. Each is its own size at its end.
pub fn sizes(part: f32) -> (f64, f64) {
    const NEARER: f64 = 0.05;
    const FURTHER: f64 = 0.03;
    let part = f64::from(part.clamp(0., 1.));
    (1. + NEARER * (1. - part), 1. - FURTHER * part)
}

/// The same picture at another size, about its middle.
fn sized(cover: crate::immersive::Cover, size: f64) -> crate::immersive::Cover {
    crate::immersive::Cover {
        x: cover.x - cover.width * (size - 1.) / 2.,
        y: cover.y - cover.height * (size - 1.) / 2.,
        width: cover.width * size,
        height: cover.height * size,
    }
}

/// The colour most of the cover's border has, as it is there. What is drawn over a background reaches
/// the border too, and is mostly dark or grey, so a colour counts for more than those.
fn page_color(whole: &[Color]) -> Color {
    const DEEP: usize = SOFT_SIDE / 24;
    const ALIKE: f32 = 45.;
    let rim = |at: usize| !(DEEP..SOFT_SIDE - DEEP).contains(&at);
    let border: Vec<Color> = (0..SOFT_SIDE * SOFT_SIDE)
        .filter(|at| rim(at % SOFT_SIDE) || rim(at / SOFT_SIDE))
        .map(|at| whole[at])
        .collect();
    let alike = |a: &Color, b: &Color| {
        let apart: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
        apart < ALIKE * ALIKE
    };
    let mut best = (0., [0.; 3]);
    for color in &border {
        let (mut count, mut sum) = (0., [0.; 3]);
        for other in border.iter().filter(|other| alike(color, other)) {
            count += 1.;
            for (sum, part) in sum.iter_mut().zip(other) {
                *sum += part;
            }
        }
        let most = color.iter().copied().fold(0., f32::max);
        let least = color.iter().copied().fold(255., f32::min);
        let weight = count * (0.15 + (most - least) / 255.);
        if weight > best.0 {
            best = (weight, sum.map(|sum| sum / count));
        }
    }
    best.1
}

/// A part of a cover's border, as a light.
#[derive(Clone, Copy, Debug)]
struct Glow {
    /// Where it is, in parts of the cover's width and height.
    at: (f32, f32),
    color: Color,
    strength: f32,
}

/// How near a light all of it is seen, and how far from the cover the page is as pale as it gets, in
/// parts of the cover's shorter side.
const GLOW_NEAR: f32 = 0.12;
/// How light the darkest part of a page with dark words is, next to its main colour.
const LIGHT_ENOUGH: f32 = 0.88;
const PALE_BY: f32 = 3.4;

/// The border's own colours, all the way round. What is drawn over the background and reaches the border
/// is mostly darker than it, and would throw a shadow: it is given very little to say, and the page has
/// its neighbours' colours there.
fn glow(whole: &[Color], page: Color) -> Vec<Glow> {
    const EACH: usize = 20;
    const DEEP: usize = SOFT_SIDE / 24;
    let dark_words = {
        let [blue, green, red] = page.map(|channel| channel / 255.);
        wants_dark_words([red, green, blue])
    };
    let light = |along: usize, side: usize| {
        let span = SOFT_SIDE / EACH;
        let from = (along * SOFT_SIDE / EACH).min(SOFT_SIDE - span);
        let (mut color, mut whole_weight, mut strength) = ([0.; 3], 0., 0.);
        for step in from..from + span {
            for deep in 0..DEEP {
                let far = SOFT_SIDE - 1 - deep;
                let (x, y) = [(step, deep), (far, step), (step, far), (deep, step)][side];
                let seen = whole[y * SOFT_SIDE + x];
                let most = seen.iter().copied().fold(0., f32::max);
                let least = seen.iter().copied().fold(255., f32::min);
                let shadow = smooth((luma(seen) / luma(page).max(1.) - 0.3) / 0.5);
                let weight = (0.15 + (most - least) / 255.) * (0.004 + shadow);
                whole_weight += weight;
                strength += weight / (span * DEEP) as f32;
                for (color, seen) in color.iter_mut().zip(seen) {
                    *color += seen * weight;
                }
            }
        }
        let color = color.map(|channel| channel / whole_weight.max(1e-6));
        // All of a page has the same words, so all of it is light enough for dark ones, or dark enough
        // for white ones.
        let seen = luma(color).max(1.);
        let to = if dark_words {
            seen.max(luma(page) * LIGHT_ENOUGH)
        } else {
            seen.min(PAGE)
        };
        let color = color.map(|channel| channel * to / seen);
        // What a channel cannot hold is light that is missing, and is made up for in white.
        let color = color.map(|channel| channel.min(255.));
        let missing = ((to - luma(color)) / (255. - luma(color)).max(1.)).clamp(0., 1.);
        let color = mix(color, [255.; 3], missing);
        // A light colour made dark is another colour, as cream is brown.
        let color = mix(color, page, smooth((1. - to / seen) / 0.7));
        let along = (along as f32 + 0.5) / EACH as f32;
        Glow {
            at: [(along, 0.), (1., along), (along, 1.), (0., along)][side],
            color,
            strength,
        }
    };
    let mut lights: Vec<Glow> = (0..4)
        .flat_map(|side| (0..EACH).map(move |along| (along, side)))
        .map(|(along, side)| light(along, side))
        .collect();
    // Where there is next to no background, what little there is has the drawing's colour in it.
    let usual = lights.iter().map(|light| light.strength).sum::<f32>() / lights.len() as f32;
    for light in &mut lights {
        let sure = smooth(light.strength / usual.max(1e-6) - 0.1);
        light.color = mix(page, light.color, sure);
    }
    lights
}

/// Whether words on a colour are to be dark: white ones would have less than three times its light.
/// The channels are red, green and blue, up to 1.
pub fn wants_dark_words(color: [f32; 3]) -> bool {
    let [red, green, blue] = color.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    let light = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    1.05 / (light + 0.05) < 3.
}

fn carried_on(whole: &[Color]) -> [Vec<Color>; BEYOND.len()] {
    let Surround(picture) = Surround::of(whole);
    BEYOND.map(|sigma| blurred(&picture, BEYOND_SIDE, &bell(sigma)))
}

/// The field behind the full player's cover. The window is one picture: the cover goes on past its
/// edge, and its colours spread from there over all the rest, where they drift slowly. Nothing here
/// knows of the words: [`shade`] makes all of it dark enough for them at once.
fn staged(
    now: Option<&Texture>,
    before: Option<&Texture>,
    part: f32,
    scene: Scene,
    (columns, rows): (usize, usize),
) -> Vec<u8> {
    let swing = Swing::new(&scene);
    let (width, height) = swing.size;
    let strength = scene.strength as f32;
    let phase = (scene.seconds * std::f64::consts::TAU / CYCLE_SECONDS) as f32;
    // The place in the cover whose colour is spread to a place in line with it.
    let back = |at: f32| {
        let (from, out) = if at < 0.5 { (0., -at) } else { (1., at - 1.) };
        let deep = BACK.0 * smooth(out / BACK.1);
        (at.clamp(0., 1.) + if from == 0. { deep } else { -deep }).clamp(0., 1.)
    };
    // A colour of one cover's own field, and how much of the cover is seen over it. Two covers of different shapes lie differently in the same
    // room, and each has its colours around itself.
    let own = |texture: &Texture, cover: crate::immersive::Cover, (x, y): (f64, f64)| {
        if scene.plain {
            let side = cover.width.min(cover.height).max(1.);
            let place = |at: f64| (at / side) as f32;
            let size = (place(cover.width), place(cover.height));
            let place = (place(x - cover.x), place(y - cover.y));
            return (texture.lit(place, size), strength);
        }
        let (wide, tall) = (cover.width.max(1.), cover.height.max(1.));
        let side = wide.min(tall);
        let (u, v) = (x - cover.x, y - cover.y);
        let past = ((-u).max(u - wide) / side) as f32;
        let below = ((-v).max(v - tall) / side) as f32;
        let distance = outside(past, below);
        let spreads = (f64::from(distance) - SPREADS.0) / (SPREADS.1 - SPREADS.0);
        let away = 1. - (1. - smooth(spreads as f32)) * strength;
        let (across, down) = ((u / wide) as f32, (v / tall) as f32);
        let drift = DRIFT * away;
        let (_, front) = swing.at(x, y);
        let color = texture.behind(&Behind {
            front,
            cover: (across, down),
            spread: (
                back(across) + drift * (phase + down * 2.1).sin(),
                back(down) + drift * (phase * 2. + across * 1.7).cos(),
            ),
            softness: softness(distance),
            strong: smooth(distance / 0.45),
            away,
        });
        (color, shows(distance) * strength)
    };
    let lies = |texture: Option<&Texture>| {
        texture.map_or(scene.cover, |texture| fitted(scene.cover, texture.aspect))
    };
    let (next_size, last_size) = match (before, now) {
        (Some(_), Some(_)) => sizes(part),
        _ => (1., 1.),
    };
    let lies_now = sized(lies(now), next_size);
    let lay_before = sized(lies(before), last_size);
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        let y = (row as f64 + 0.5) / rows as f64 * height;
        for column in 0..columns {
            let place = ((column as f64 + 0.5) / columns as f64 * width, y);
            let color = match (before, now) {
                (Some(before), Some(now)) if part < 1. => {
                    let (last, old) = own(before, lay_before, place);
                    let (next, new) = own(now, lies_now, place);
                    mix(last, next, share(part, (new, old)))
                }
                (_, Some(now)) => own(now, lies_now, place).0,
                (Some(before), None) => own(before, lay_before, place).0,
                (None, None) => [18.; 3],
            };
            out.extend(color.map(|channel| channel.round() as u8));
            out.push(255);
        }
    }
    out
}

/// What is to be read on a cover and its colours, and how dark they have to be for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reads {
    /// The most light there may be under the words beside the cover, and under what is below it.
    words: f32,
    controls: f32,
    /// How dark it is made there even where the cover is dark enough.
    least: f32,
    /// How far before the words it begins.
    lead: f64,
}

impl Reads {
    /// The full player's few large words, in a window this wide.
    pub fn stage(width: f64) -> Self {
        Self {
            words: BESIDE,
            controls: UNDER_CONTROLS,
            least: 0.,
            lead: 0.42 * width,
        }
    }

    /// A page's list of songs, whose words are small and many, beside and under a cover this large.
    pub fn page(side: f64, least: f32) -> Self {
        Self {
            words: PAGE,
            controls: PAGE,
            least,
            lead: 0.9 * side,
        }
    }
}

/// What lies over the full player's cover and the field together, so that white words can be read on
/// them: black that lets more or less of both through. It comes in across the whole cover, over as
/// long a way as there is, and nothing begins where the words do. There is none for a cover that is
/// dark enough by itself.
pub fn shade(
    now: Option<&Texture>,
    before: Option<&Texture>,
    part: f32,
    scene: Scene,
    reads: Reads,
    (columns, rows): (usize, usize),
) -> Option<Vec<u8>> {
    /// Where it begins before the controls, and past their head, in parts of the cover's shorter side.
    const ABOVE: f64 = 0.62;
    const UNDER: f64 = 0.08;
    if scene.plain {
        return Some(plain_shade(
            now,
            before,
            part,
            scene,
            reads,
            (columns, rows),
        ));
    }
    let words = scene.words_x?;
    let light = |texture: &Texture| texture.layers.as_ref().map_or(0., |layers| layers.light);
    let light = match (before, now) {
        (Some(before), Some(now)) => light(before) + (light(now) - light(before)) * part,
        // One that goes with nothing to follow it keeps its shade until it has gone.
        (Some(only), None) | (None, Some(only)) => light(only),
        (None, None) => return None,
    };
    let needs = |most: f32| (1. - (most / light.max(1.)).min(1.)).max(reads.least);
    let (for_words, for_controls) = (needs(reads.words), needs(reads.controls));
    if for_controls <= 0. {
        return None;
    }
    let (width, height) = (scene.width.max(1.), scene.height.max(1.));
    let side = scene.continues.max(1.);
    let strength = scene.strength as f32;
    let across: Vec<f32> = (0..columns)
        .map(|column| {
            let x = (column as f64 + 0.5) / columns as f64 * width;
            let part = smooth(((x - words) / reads.lead + 1.) as f32);
            for_words * part.max(1. - strength)
        })
        .collect();
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        let y = (row as f64 + 0.5) / rows as f64 * height;
        let from = scene.controls_y - ABOVE * side;
        let down = for_controls * smooth(((y - from) / ((ABOVE + UNDER) * side)) as f32);
        for &across in &across {
            // Both together are little more than the stronger one, without a crease between them.
            let covers = (across.powi(6) + down.powi(6)).powf(1. / 6.).min(1.);
            out.extend([0, 0, 0, (covers * 255.).round() as u8]);
        }
    }
    Some(out)
}

/// The same for a page: as dark all over it, and less over the cover alone, so that one colour stays one.
fn plain_shade(
    now: Option<&Texture>,
    before: Option<&Texture>,
    part: f32,
    scene: Scene,
    reads: Reads,
    (columns, rows): (usize, usize),
) -> Vec<u8> {
    // Only where the words are white: dark ones stand on the colour as it is.
    let dark = |texture: &Texture| {
        let [blue, green, red] = texture.page.map(|channel| channel / 255.);
        if wants_dark_words([red, green, blue]) {
            0.
        } else {
            {
                let lights = texture.glow.iter().map(|light| luma(light.color));
                let light = lights.fold(0., f32::max);
                (1. - reads.words / light.max(1.)).max(reads.least)
            }
        }
    };
    let dark = match (before, now) {
        (Some(before), Some(now)) => dark(before) + (dark(now) - dark(before)) * part,
        (Some(only), None) | (None, Some(only)) => dark(only),
        (None, None) => 0.,
    };
    let cover = now
        .or(before)
        .map_or(scene.cover, |texture| fitted(scene.cover, texture.aspect));
    let side = cover.width.min(cover.height).max(1.);
    let past =
        |at: f64, from: f64, length: f64| ((from - at).max(at - from - length) / side) as f32;
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        let y = (row as f64 + 0.5) / rows as f64 * scene.height;
        let below = past(y, cover.y, cover.height);
        for column in 0..columns {
            let x = (column as f64 + 0.5) / columns as f64 * scene.width;
            let distance = outside(past(x, cover.x, cover.width), below);
            let covers = dark * smooth((distance + 0.12) / 0.12);
            out.extend([0, 0, 0, (covers * 255.).round() as u8]);
        }
    }
    out
}

/// What one of [`staged`]'s pixels is made from.
struct Behind {
    front: (f32, f32),
    cover: (f32, f32),
    spread: (f32, f32),
    softness: f32,
    strong: f32,
    away: f32,
}

/// The field for a window, `columns` by `rows` opaque pixels to be stretched over it. `before` is
/// the last song's, and `part` how far the change to `now` has come.
pub fn compose(
    now: Option<&Texture>,
    before: Option<&Texture>,
    part: f32,
    scene: Scene,
    (columns, rows): (usize, usize),
) -> Vec<u8> {
    if columns == 0 || rows == 0 {
        return Vec::new();
    }
    if scene.words_x.is_some() {
        return staged(now, before, part, scene, (columns, rows));
    }
    let swing = Swing::new(&scene);
    let (width, height) = swing.size;
    let reach = scene.continues.max(1.);
    let wide = scene.cover.width.max(1.);
    let tall = scene.cover.height.max(1.);
    // Begin diffusing inside the perimeter, before the foreground becomes transparent.
    let short = wide.min(tall);
    let inset = 0.15 * short;
    let radius = 0.32 * short;
    // Where the picture nearly meets the window, carry its edge colours all the way to
    // the glass. As the player centres, restore the full fade on the newly exposed side.
    let extend = |gap: f64| radius * (1. - f64::from(smooth((gap / radius) as f32)));
    let leading = extend(scene.cover.x);
    let top = extend(scene.cover.y);
    // A longer gradient should carry colour farther without extending details as streaks.
    let blur_reach = reach.min(0.6 * wide);
    let phase = scene.seconds * std::f64::consts::TAU / CYCLE_SECONDS;
    // Column and row phases are separable. Preserve the original arithmetic order while
    // avoiding two transcendental calls per output pixel.
    let columns_phase: Vec<_> = (0..columns)
        .map(|column| {
            let x = (column as f64 + 0.5) / columns as f64 * width;
            (x, (phase * 0.7 + x / reach * 2.).cos())
        })
        .collect();
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        let y = (row as f64 + 0.5) / rows as f64 * height;
        let foot = smooth(((scene.controls_y - y) / (0.24 * short)) as f32);
        let across_phase = (phase + y / reach * 2.).sin();
        for &(x, down_phase) in &columns_phase {
            let (rear, front) = swing.at(x, y);
            let (u, v) = (x - scene.cover.x, y - scene.cover.y);
            let past = (-u - leading).max(u - wide);
            let below = (-v - top).max(v - tall);
            let outside = past.max(below).max(0.);
            // Round off the corners of the colour field as well as the foreground.
            let distance = (past + radius).max(0.).hypot((below + radius).max(0.)) - radius;
            let progress = |length: f64| ((distance + inset) / (length + inset)) as f32;
            let kept = (1. - smooth(progress(reach))) * scene.strength as f32;
            // Only stir the continuation. The soft image under the sharp one stays registered.
            let stir = 0.1 * (outside / reach).min(1.);
            let across = u / wide + stir * across_phase;
            let down = v / tall + stir * down_phase;
            // Extend the nearest edge instead of reflecting a second copy of a face
            // or a dark rim into the margin.
            let edge = |at: f64| at.clamp(0., 1.) as f32;
            // Carry the original brightness out under the title bar and to both sides, and bring
            // the contrast limit back gradually before either the controls or the words begin.
            let light = foot * smooth(((wide - u) / (0.15 * short)) as f32);
            let apart = 0.65 * smooth(((-u).max(-v) / (0.1 * short)) as f32);
            let place = Place {
                rear,
                front,
                cover: (edge(across), edge(down)),
                kept,
                // Diffuse the top and side margins too, so individual stripes in a
                // busy sleeve cannot stretch all the way to the window edge.
                away: smooth(progress(blur_reach) * 2.).max(apart),
                light,
            };
            let color = match (before, now) {
                (Some(before), Some(now)) if part < 1. => {
                    mix(before.color(&place), now.color(&place), part)
                }
                (_, Some(now)) => now.color(&place),
                (Some(before), None) => before.color(&place),
                (None, None) => [18.; 3],
            };
            out.extend(color.map(|channel| channel.round() as u8));
            out.push(255);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(seconds: f64) -> Scene {
        Scene {
            width: 1280.,
            height: 800.,
            cover: crate::immersive::Cover {
                x: 0.,
                y: 0.,
                width: 600.,
                height: 600.,
            },
            continues: 300.,
            words_x: None,
            controls_y: 600.,
            plain: false,
            strength: 1.,
            seconds,
        }
    }

    fn pixel(field: &[u8], columns: usize, x: usize, y: usize) -> Color {
        let from = (y * columns + x) * 4;
        std::array::from_fn(|channel| f32::from(field[from + channel]))
    }

    /// Red on the leading half and blue on the trailing one.
    fn halves() -> Texture {
        let pixels: Vec<u8> = (0..200 * 200)
            .flat_map(|at| {
                if at % 200 < 100 {
                    [20, 20, 200, 255]
                } else {
                    [200, 20, 20, 255]
                }
            })
            .collect();
        Texture::new(&pixels, 200, 200).unwrap()
    }

    #[test]
    fn empty_fields_have_no_pixels_in_either_orientation() {
        for dims in [(0, 0), (13, 0), (0, 9)] {
            assert!(compose(None, None, 0.5, scene(3.), dims).is_empty());
        }
    }

    #[test]
    fn it_swings_both_ways_and_comes_back() {
        assert_eq!(turn(0.), 0.);
        assert!((turn(5.5) - TURN).abs() < 1e-9);
        assert!(turn(11.).abs() < 1e-9);
        assert!((turn(16.5) + TURN).abs() < 1e-9);
        assert!((turn(22. + 3.) - turn(3.)).abs() < 1e-9);
        // No jump anywhere: a step never exceeds what the fastest part of an ease can move.
        for step in 0..2200 {
            let (from, to) = (turn(step as f64 / 100.), turn((step + 1) as f64 / 100.));
            assert!((to - from).abs() < 0.001);
        }
    }

    #[test]
    fn white_text_can_be_read_over_any_cover() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let field = compose(Some(&white), None, 1., scene(3.), (96, 60));
        for (i, at) in field.chunks(4).enumerate() {
            assert_eq!(at[3], 255);
            if i % 96 >= 45 || i / 96 >= 45 {
                assert!(at[1] <= LIGHTEST as u8 + 1);
            }
        }
        // A strong colour keeps its depth.
        let red = graded([30., 30., 200.]);
        assert!(red[2] > 160. && red[0] < 30., "{red:?}");
    }

    #[test]
    fn the_cover_carries_on_past_its_edge_and_gives_way_to_the_swirl() {
        let cover = halves();
        let field = compose(Some(&cover), None, 1., scene(4.), (128, 80));
        // Just past its trailing edge, which is blue, the field is that same blue.
        let beside = pixel(&field, 128, 62, 30);
        let edge = bounded([200., 20., 20.]);
        for channel in 0..3 {
            assert!(
                (beside[channel] - edge[channel]).abs() < 24.,
                "{beside:?} {edge:?}"
            );
        }
        // Further than it reaches, the cover has no say.
        let alone = Scene {
            strength: 0.,
            ..scene(4.)
        };
        let swirl = compose(Some(&cover), None, 1., alone, (128, 80));
        assert_eq!(pixel(&field, 128, 100, 30), pixel(&swirl, 128, 100, 30));
        assert_ne!(pixel(&field, 128, 62, 30), pixel(&swirl, 128, 62, 30));
    }

    /// The full player at 1280 by 800 with words beside its cover, or with none.
    fn on_stage(opened: bool) -> Scene {
        let at = crate::immersive::stage(1280., 800., 1., 168., if opened { 1. } else { 0. });
        Scene {
            cover: at.cover,
            continues: at.cover.width.min(at.cover.height),
            words_x: Some(if opened { at.pane_x } else { 2560. }),
            controls_y: at.controls_y,
            ..scene(0.)
        }
    }

    #[test]
    fn a_cover_in_the_middle_is_lit_the_same_on_both_sides() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let field = compose(Some(&white), None, 1., on_stage(false), (128, 80));
        for column in 0..64 {
            let (leading, trailing) = (
                pixel(&field, 128, column, 25),
                pixel(&field, 128, 127 - column, 25),
            );
            for channel in 0..3 {
                assert!(
                    (leading[channel] - trailing[channel]).abs() < 2.,
                    "{column}"
                );
            }
        }
    }

    /// What is seen of a field through its shade.
    fn shaded(cover: &Texture, scene: Scene) -> Vec<u8> {
        let mut field = compose(Some(cover), None, 1., scene, (128, 80));
        if let Some(shade) = shade(Some(cover), None, 1., scene, Reads::stage(1280.), (128, 80)) {
            for (pixel, over) in field.chunks_exact_mut(4).zip(shade.chunks_exact(4)) {
                for channel in &mut pixel[..3] {
                    *channel = (u32::from(*channel) * u32::from(255 - over[3]) / 255) as u8;
                }
            }
        }
        field
    }

    #[test]
    fn a_bright_cover_is_one_picture_with_the_window_and_the_words_can_be_read() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let view = on_stage(true);
        // The colours themselves are as light everywhere as the cover is.
        let field = compose(Some(&white), None, 1., view, (128, 80));
        assert!(field.chunks(4).all(|at| at[1] > 225));
        let field = shaded(&white, view);
        let light = |x: usize, y: usize| luma(pixel(&field, 128, x, y));
        // Neither the words nor the controls begin with a line: 40 units lose a tenth at most.
        for x in 0..124 {
            let lost = light(x, 25) - light(x + 4, 25);
            assert!((-1. ..18.).contains(&lost), "{x}: {lost}");
        }
        for y in 0..76 {
            let lost = light(10, y) - light(10, y + 4);
            assert!((-1. ..34.).contains(&lost), "{y}: {lost}");
        }
        assert!(light(14, 14) > 235.);
        let words = (view.words_x.unwrap() / 10.) as usize + 1;
        assert!((words..128).all(|x| light(x, 25) <= BESIDE + 3.));
        let name = (view.controls_y / 10.) as usize + 1;
        for (x, y) in (0..128).flat_map(|x| [(x, name), (x, 79)]) {
            let light = light(x, y);
            assert!(
                (80. ..=UNDER_CONTROLS + 6.).contains(&light),
                "{x} {y}: {light}"
            );
        }
    }

    #[test]
    fn a_dark_cover_has_no_shade_and_one_changes_with_the_song() {
        let night = Texture::new(&[60, 20, 40, 255].repeat(64 * 64), 64, 64).unwrap();
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let view = on_stage(true);
        assert!(shade(Some(&night), None, 1., view, Reads::stage(1280.), (16, 10)).is_none());
        // Nor has a cover on a page, whose field sees to its own words.
        assert!(shade(
            Some(&white),
            None,
            1.,
            scene(0.),
            Reads::stage(1280.),
            (16, 10)
        )
        .is_none());
        let most = |part| {
            let shade = shade(
                Some(&white),
                Some(&night),
                part,
                view,
                Reads::stage(1280.),
                (16, 10),
            );
            shade.map_or(0, |shade| shade.chunks(4).map(|at| at[3]).max().unwrap())
        };
        assert_eq!(most(0.), 0);
        assert!(most(0.7) > 0 && most(0.7) < most(1.));
        // A cover that goes with nothing to follow it is as dark as before until it has gone.
        assert_eq!(
            shade(None, Some(&white), 1., view, Reads::stage(1280.), (16, 10)),
            shade(Some(&white), None, 1., view, Reads::stage(1280.), (16, 10))
        );
    }

    #[test]
    fn the_far_side_of_the_window_has_the_colours_of_the_far_side_of_the_cover() {
        // Red on the leading half, blue on the trailing one.
        let cover = halves();
        let field = compose(Some(&cover), None, 1., on_stage(true), (128, 80));
        let near = pixel(&field, 128, 56, 30);
        let far = pixel(&field, 128, 126, 30);
        assert!(near[0] > near[2], "{near:?}");
        assert!(far[2] > far[0], "{far:?}");
    }

    #[test]
    fn what_is_past_a_cover_flows_on_from_its_edge() {
        // Red with blue at its foot, a green middle and a thin white frame.
        let pixels: Vec<u8> = (0..200 * 200)
            .flat_map(|at| {
                let (x, y) = (at % 200, at / 200);
                match (x.min(199 - x).min(199 - y).min(y), y) {
                    (0..=2, _) => [255, 255, 255, 255],
                    (40.., _) => [0, 255, 0, 255],
                    (_, 0..=99) => [0, 0, 200, 255],
                    _ => [200, 0, 0, 255],
                }
            })
            .collect();
        let surround = Surround::new(&pixels, 200, 200).unwrap();
        for step in -95..195 {
            for across in [-0.5, -0.05, 0.4, 1.02, 1.6] {
                let y = step as f32 / 100.;
                if (0. ..=1.).contains(&across) && (0. ..=1.).contains(&y) {
                    continue;
                }
                // Neither the frame nor the middle is seen there.
                let [blue, green, red] = surround.at(across, y);
                assert!(green < 1., "{across} {y}: {green}");
                assert!((190. ..=201.).contains(&(blue + red)), "{across} {y}");
            }
        }
        // It has the colours of the nearest edge, and less and less of them.
        let blue = |x, y| surround.at(x, y)[0];
        assert!(blue(0.5, -0.05) < 10. && blue(0.5, 1.05) > 190.);
        assert!(blue(0.5, -0.8) > blue(0.5, -0.3) && blue(0.5, -0.3) > blue(0.5, -0.05));
        assert!(Surround::new(&pixels, 400, 200).is_none());
    }

    #[test]
    fn it_is_in_focus_inside_and_goes_out_of_it_slowly() {
        assert_eq!(softness(-0.5), 0.);
        assert_eq!(softness(-IN_FOCUS), 0.);
        assert!((0.02..0.06).contains(&softness(0.)));
        for step in 0..100 {
            let (from, to) = (step as f32 / 100. - 0.2, step as f32 / 100. - 0.19);
            assert!((0. ..0.006).contains(&(softness(to) - softness(from))));
        }
    }

    #[test]
    fn the_places_as_far_from_a_cover_as_each_other_lie_on_a_squircle() {
        for far in [-0.4, 0., 0.2] {
            assert!((outside(far, -0.5) - far).abs() < 1e-5);
            assert!((outside(-0.5, far) - far).abs() < 1e-5);
        }
        // Its corners are round, and its sides already bend on their way there.
        assert!(outside(0., 0.) > 0.09 && outside(-0.05, -0.05) > 0.03);
        assert!(outside(0., -0.25) > 0.005 && outside(0., -0.1) > 0.04);
        // A video is wider than that. Its middle is past neither edge.
        assert_eq!(outside(-0.9, -0.5), -0.5);
    }

    #[test]
    fn no_shape_of_the_cover_is_left_far_from_it() {
        // Black bars from head to foot, as wide as hair beside a face.
        let pixels: Vec<u8> = (0..200 * 200)
            .flat_map(|at| match at % 200 {
                30..=59 | 140..=169 => [0, 0, 0, 255],
                _ => [200, 150, 240, 255],
            })
            .collect();
        let cover = Texture::new(&pixels, 200, 200).unwrap();
        let view = on_stage(true);
        let field = compose(Some(&cover), None, 1., view, (128, 80));
        let row = ((view.cover.y + view.cover.height + 150.) / 10.) as usize;
        let light: Vec<_> = (14..50).map(|x| luma(pixel(&field, 128, x, row))).collect();
        assert!(
            light.windows(5).all(|near| (near[4] - near[0]).abs() < 18.),
            "{light:?}"
        );
    }

    #[test]
    fn with_no_cover_showing_the_words_can_be_read_everywhere() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let view = Scene {
            strength: 0.,
            ..on_stage(false)
        };
        let field = shaded(&white, view);
        assert!(field.chunks(4).all(|at| at[1] <= LIGHTEST as u8 + 1));
    }

    #[test]
    fn the_words_darken_nothing_until_their_column_is_in_the_window() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        // The column begins to open, and the cover has not left the middle.
        let shade = |words| {
            let view = Scene {
                words_x: Some(words),
                ..on_stage(false)
            };
            shade(Some(&white), None, 1., view, Reads::stage(1280.), (128, 80)).unwrap()
        };
        assert_eq!(shade(2560.), shade(659. + 1280.));
        assert_ne!(shade(2560.), shade(659.));
    }

    #[test]
    fn each_margin_samples_its_nearest_border() {
        // Four distinct bands around a neutral centre, in BGRA order.
        let pixels: Vec<u8> = (0..100 * 100)
            .flat_map(|i| match (i % 100, i / 100) {
                (0..=14, _) => [0, 0, 180, 255],
                (85.., _) => [0, 180, 0, 255],
                (_, 0..=14) => [180, 0, 0, 255],
                (_, 85..) => [160, 0, 160, 255],
                _ => [80, 80, 80, 255],
            })
            .collect();
        let cover = Texture::new(&pixels, 100, 100).unwrap();
        let mut view = scene(0.);
        view.cover.x = 40.;
        view.cover.y = 40.;
        view.controls_y = 640.;
        let field = compose(Some(&cover), None, 1., view, (128, 80));
        let left = pixel(&field, 128, 3, 34);
        let right = pixel(&field, 128, 64, 34);
        let top = pixel(&field, 128, 34, 3);
        let bottom = pixel(&field, 128, 34, 64);
        assert!(left[2] > 150. && left[1] < 25., "{left:?}");
        assert!(right[1] > 100. && right[2] < 50., "{right:?}");
        assert!(top[0] > 150. && top[2] < 25., "{top:?}");
        assert!(
            bottom[0] > 90. && bottom[2] > 90. && bottom[1] < 50.,
            "{bottom:?}"
        );
    }

    #[test]
    fn a_black_border_keeps_a_bright_center_out_of_the_entire_backdrop() {
        let mut pixels = [4, 8, 6, 255].repeat(128 * 128);
        for y in 4..124 {
            for x in 4..124 {
                pixels[(y * 128 + x) * 4..][..4].copy_from_slice(&[40, 150, 240, 255]);
            }
        }
        // A small imprint on the bottom edge should not colour the backdrop.
        pixels[127 * 128 * 4..][..12 * 4].fill(255);
        let cover = Texture::new(&pixels, 128, 128).unwrap();
        assert!(cover.is_black());
        for seconds in [0., 5.5, 12.] {
            let field = compose(Some(&cover), None, 1., scene(seconds), (64, 40));
            assert!(field.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
        }
        let old = halves();
        let start = compose(Some(&old), None, 1., scene(0.), (16, 10));
        let halfway = compose(Some(&cover), Some(&old), 0.5, scene(0.), (16, 10));
        for (from, to) in start.chunks_exact(4).zip(halfway.chunks_exact(4)) {
            assert!((0..3).all(|i| to[i].abs_diff(from[i] / 2) <= 1));
        }
    }

    #[test]
    fn a_nearly_black_cover_has_no_edge_in_the_full_player() {
        // Compressed black is rarely 0, and black beside it would show where the cover ends.
        let mut pixels = [14, 11, 12, 255].repeat(128 * 128);
        for y in 30..98 {
            for x in 30..98 {
                pixels[(y * 128 + x) * 4..][..4].copy_from_slice(&[40, 150, 240, 255]);
            }
        }
        let cover = Texture::new(&pixels, 128, 128).unwrap();
        assert!(cover.is_black());
        let view = on_stage(true);
        assert!(shade(Some(&cover), None, 1., view, Reads::stage(1280.), (16, 10)).is_none());
        let field = compose(Some(&cover), None, 1., view, (128, 80));
        let across = |at: f64| ((view.cover.x + view.cover.width * at) / 10.) as usize;
        for x in across(1.)..128 {
            let color = pixel(&field, 128, x, 25);
            for (channel, border) in [14., 11., 12.].into_iter().enumerate() {
                assert!((color[channel] - border).abs() < 5., "{x}: {color:?}");
            }
        }
    }

    #[test]
    fn covers_of_two_shapes_each_have_their_colours_around_themselves() {
        let square = halves();
        let video = Texture::new(&[30, 120, 90, 255].repeat(160 * 90), 160, 90).unwrap();
        let view = on_stage(false);
        // The room is a video's by the time the square cover begins to go.
        let room = crate::immersive::Cover {
            x: 320.,
            y: 100.,
            width: 640.,
            height: 360.,
        };
        let wide = Scene {
            cover: room,
            ..view
        };
        let alone = Scene {
            cover: crate::immersive::Cover {
                x: 460.,
                width: 360.,
                ..room
            },
            ..view
        };
        assert_eq!(
            compose(Some(&video), Some(&square), 0., wide, (64, 40)),
            compose(Some(&square), None, 1., alone, (64, 40))
        );
    }

    #[test]
    fn each_cover_is_its_own_size_at_its_end_of_a_change() {
        assert_eq!(sizes(0.).1, 1.);
        assert_eq!(sizes(1.).0, 1.);
        assert!(sizes(0.).0 > 1. && sizes(1.).1 < 1.);
    }

    #[test]
    fn a_page_is_dark_enough_for_small_words_and_leaves_the_covers_head_its_light() {
        let white = Texture::new(&[255; 4].repeat(90 * 90), 90, 90).unwrap();
        let night = Texture::new(&[12, 10, 14, 255].repeat(90 * 90), 90, 90).unwrap();
        let view = Scene {
            cover: crate::immersive::Cover {
                x: 260.,
                y: 90.,
                width: 280.,
                height: 280.,
            },
            continues: 280.,
            words_x: Some(596.),
            controls_y: 398.,
            ..on_stage(true)
        };
        let reads = Reads::page(280., 0.2);
        let light = |cover: &Texture, x: usize, y: usize| {
            let shade = shade(Some(cover), None, 1., view, reads, (128, 80)).unwrap();
            1. - f32::from(shade[(y / 10 * 128 + x / 10) * 4 + 3]) / 255.
        };
        for (x, y) in [(600, 200), (900, 120), (300, 420), (900, 780)] {
            assert!(light(&white, x, y) * 255. <= PAGE + 2., "{x} {y}");
            // What is dark already is made a little darker, as every page is.
            assert!((light(&night, x, y) - 0.79).abs() < 0.02);
        }
        assert!(light(&white, 280, 110) > 0.95);
    }

    #[test]
    fn no_edge_is_seen_while_one_cover_gives_way_to_the_next() {
        let plain =
            |color: [u8; 4], wide: usize| Texture::new(&color.repeat(wide * 90), wide, 90).unwrap();
        let pale = [240, 235, 230, 255];
        let dark = [30, 20, 60, 255];
        let view = on_stage(true);
        // As few as the full player has then, which its pixels lie between.
        let size = (224, 140);
        let of = |field: &[u8], (x, y): (f64, f64)| {
            let field: Vec<Color> = field
                .chunks(4)
                .map(|at| std::array::from_fn(|channel| f32::from(at[channel])))
                .collect();
            let place = |at: f64, of: f64, count: usize| {
                let at = (at / of * count as f64 - 0.5).clamp(0., (count - 1) as f64);
                (at as usize, at.fract() as f32)
            };
            let ((left, across), (top, down)) =
                (place(x, view.width, size.0), place(y, view.height, size.1));
            let row = |y: usize| {
                let right = (left + 1).min(size.0 - 1);
                mix(field[y * size.0 + left], field[y * size.0 + right], across)
            };
            mix(row(top), row((top + 1).min(size.1 - 1)), down)[1]
        };
        for (from, to) in [(pale, dark), (dark, pale)] {
            for wide in [90, 160] {
                let (old, new) = (plain(from, 90), plain(to, wide));
                for part in [0.1, 0.3, 0.5, 0.7, 0.9] {
                    // Each by itself, as large as it is by then.
                    let (nearer, further) = sizes(part);
                    let alone = |texture: &Texture, by: f64| {
                        let cover = sized(view.cover, by);
                        compose(Some(texture), None, 1., Scene { cover, ..view }, size)
                    };
                    let (last, next) = (alone(&old, further), alone(&new, nearer));
                    let field = compose(Some(&new), Some(&old), part, view, size);
                    // Out through the middle of a side, and through a corner.
                    for (step, corner) in (0..90).flat_map(|step| [(step, false), (step, true)]) {
                        let room = view.cover;
                        let out = room.width / 2. + f64::from(step) * 2. - 60.;
                        let middle = (room.x + room.width / 2., room.y + room.height / 2.);
                        let at = (middle.0 + out, middle.1 + if corner { out } else { 0. });
                        let seen = |texture: &Texture, by: f64| {
                            let cover = sized(fitted(room, texture.aspect), by);
                            let side = cover.width.min(cover.height);
                            shows(outside(
                                ((at.0 - cover.x - cover.width) / side) as f32,
                                ((at.1 - cover.y - cover.height) / side) as f32,
                            ))
                        };
                        let (over, under) = (seen(&new, nearer), seen(&old, further));
                        let (from, to) = (f32::from(from[1]), f32::from(to[1]));
                        let under_it = (1. - part) * under;
                        let behind = from * under_it + of(&field, at) * (1. - under_it);
                        let drawn = to * part * over + behind * (1. - part * over);
                        let last = from * under + of(&last, at) * (1. - under);
                        let next = to * over + of(&next, at) * (1. - over);
                        let wanted = last + (next - last) * part;
                        assert!(
                            (drawn - wanted).abs() < 2.5,
                            "{wide} {part} {at:?}: {drawn} {wanted}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn two_black_sides_keep_the_inner_colour_without_a_stripe() {
        let pixels: Vec<u8> = (0..100 * 100)
            .flat_map(|i| {
                let x = i % 100;
                if (18..82).contains(&x) {
                    [20, 90, 220, 255]
                } else {
                    [0, 0, 0, 255]
                }
            })
            .collect();
        let cover = Texture::new(&pixels, 100, 100).unwrap();
        let field = compose(Some(&cover), None, 1., scene(0.), (256, 160));
        // The boundary is at column 120. Neither side should fall back to the black rim.
        let reds: Vec<_> = (117..126).map(|x| pixel(&field, 256, x, 60)[2]).collect();
        assert!(reds.iter().all(|red| *red > 25.), "{reds:?}");
        assert!(
            reds.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 10.),
            "{reds:?}"
        );
        let black = Texture::new(&[0, 0, 0, 255].repeat(100), 10, 10).unwrap();
        let dark = compose(Some(&black), None, 1., scene(0.), (32, 20));
        assert!(dark.chunks_exact(4).all(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn the_field_follows_a_portrait_below_the_title_bar() {
        let pixels: Vec<u8> = (0..100 * 300)
            .flat_map(|i| match i / 100 {
                0..=74 => [0, 0, 200, 255],
                225.. => [200, 0, 0, 255],
                _ => [0, 120, 0, 255],
            })
            .collect();
        let cover = Texture::new(&pixels, 100, 300).unwrap();
        let mut view = scene(0.);
        view.cover.x = 200.;
        view.cover.y = 100.;
        view.cover.width = 200.;
        let field = compose(Some(&cover), None, 1., view, (128, 80));
        assert!(pixel(&field, 128, 30, 15)[2] > 170.);
        assert!(pixel(&field, 128, 30, 40)[1] > 100.);
        assert!(pixel(&field, 128, 30, 65)[0] > 170.);
    }

    #[test]
    fn it_moves_a_little_at_a_time_and_a_new_song_comes_in_over_the_last() {
        let cover = halves();
        let one = compose(Some(&cover), None, 1., scene(4.), (64, 40));
        let next = compose(Some(&cover), None, 1., scene(4.033), (64, 40));
        assert_ne!(one, next);
        assert!(one.iter().zip(&next).all(|(a, b)| a.abs_diff(*b) < 6));
        let dark = Texture::new(&[0; 400], 10, 10).unwrap();
        let begun = compose(Some(&dark), Some(&cover), 0., scene(4.), (64, 40));
        assert_eq!(begun, one);
    }

    #[test]
    fn a_picture_that_is_not_all_there_is_refused() {
        assert!(Texture::new(&[0; 12], 4, 4).is_none());
        assert!(Texture::new(&[], 0, 0).is_none());
        assert!(Texture::new(&[0; 4], usize::MAX, 2).is_none());
    }

    #[test]
    fn every_part_of_a_covers_border_lights_the_page_beside_it() {
        // Pink on the left and gold on the right, with hair over the head and the foot.
        let picture = |left: [u8; 4], right: [u8; 4]| {
            let pixels = move |x: usize, y: usize| match (x, y) {
                (20..80, 0..15 | 85..) => [0, 0, 0, 255],
                (0..50, _) => left,
                _ => right,
            };
            let picture: Vec<u8> = (0..100 * 100)
                .flat_map(|at| pixels(at % 100, at / 100))
                .collect();
            Texture::new(&picture, 100, 100).unwrap()
        };
        let gap = |a: Color, b: [u8; 4]| {
            let apart = a.iter().zip(b).map(|(a, b)| (a - f32::from(b)).abs());
            apart.fold(0., f32::max)
        };
        let paleness = |color: Color| {
            let most = color.iter().copied().fold(0., f32::max);
            color.iter().copied().fold(255., f32::min) / most.max(1.)
        };
        let (pink, gold) = ([206, 173, 255, 255], [90, 200, 245, 255]);
        let (navy, wine) = ([110, 50, 30, 255], [50, 30, 110, 255]);
        for (left, right, dark_words) in [(pink, gold, true), (navy, wine, false)] {
            let cover = picture(left, right);
            assert_eq!(cover.has_dark_words(), dark_words);
            let at = |x: f32, y: f32| cover.lit((x, y), (1., 1.));
            assert!(gap(at(-0.02, 0.5), left) < 30., "{:?}", at(-0.02, 0.5));
            assert!(gap(at(1.02, 0.5), right) < 30., "{:?}", at(1.02, 0.5));
            // Hair throws no shadow.
            let dark = luma(at(0.5, -0.1)).min(luma(at(0.5, 1.1)));
            assert!(dark > 0.8 * luma(cover.page), "{dark}");
            // It loses its colour and gains light on the way out.
            let along: Vec<_> = [1.05, 1.6, 2.4, 3.6, 4.6].map(|x| at(x, 0.5)).to_vec();
            for pair in along.windows(2) {
                assert!(paleness(pair[1]) > paleness(pair[0]), "{along:?}");
            }
            assert!(luma(along[4]) > luma(along[0]), "{along:?}");
            // The words can be read wherever they stand.
            for step in 0..400 {
                let (x, y) = ((step % 20) as f32 / 4. - 0.9, (step / 20) as f32 / 5. - 0.3);
                let [blue, green, red] = at(x, y).map(|channel| channel / 255.);
                assert_eq!(wants_dark_words([red, green, blue]), dark_words, "{x} {y}");
            }
        }
    }

    #[test]
    fn a_page_of_one_colour_needs_nothing_over_it_for_its_words() {
        let picture = [206, 173, 255, 255].repeat(100 * 100);
        let cover = Texture::new(&picture, 100, 100).unwrap();
        let mut scene = scene(0.);
        scene.plain = true;
        scene.words_x = Some(scene.width / 2.);
        let shades = shade(
            Some(&cover),
            None,
            1.,
            scene,
            Reads::page(280., 0.),
            (26, 24),
        )
        .unwrap();
        assert!(shades.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0));
    }

    #[test]
    fn words_are_white_until_a_colour_is_too_light_for_them() {
        for dark in [[1., 0.68, 0.81], [1.; 3], [0.95, 0.85, 0.5]] {
            assert!(wants_dark_words(dark), "{dark:?}");
        }
        for light in [
            [0.; 3],
            [0.24, 0.47, 0.78],
            [0.6, 0.1, 0.1],
            [0.3, 0.4, 0.1],
        ] {
            assert!(!wants_dark_words(light), "{light:?}");
        }
    }
}
