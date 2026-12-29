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
/// The most under the controls beside a cover, where the cover itself carries on as dark as this:
/// were the field lighter, the carried part would be seen as a patch.
pub const UNDER_CONTROLS: f32 = 100.;
/// How much stronger a colour gets as it is darkened for them. Darkened alone, pale colours turn to
/// mud.
const VIVID: f32 = 0.7;
/// How much darker than that the field is where the cover's light has gone.
const SHADE: f32 = 0.32;
/// The light goes from a cover towards the words and the controls, and around the corner between
/// them, in squares with ever rounder corners. This is where it begins to go and where it has gone,
/// from the cover's middle and as parts of the way to the words. By the controls it has all gone.
const GLOW: (f64, f64) = (0.1, 1.55);
/// How square they are: 2 is a circle, and more has flatter sides.
const SQUARE: f64 = 3.;
/// How much slower the light goes over the cover, where nothing has to be read, than towards the
/// words. It only has to round that corner.
const OVERHEAD: f64 = 1.5;
/// Where the light begins to go towards the controls, as a part of the cover's height. They are
/// close, so it begins above the middle or it would all go at once.
const LOWERS: f64 = 0.28;
/// How round the corners are where the cover's shapes give way to its colours alone, and how far
/// inside its edges that begins and outside them it ends. All are parts of its shorter side.
const ROUND: f64 = 0.4;
const APART: (f64, f64) = (0.12, 0.5);

/// A black surround needs no blur layers, but still participates in track crossfades.
pub struct Texture(Option<Layers>);

struct Layers {
    swirl: Vec<Color>,
    soft: Vec<Color>,
    haze: Vec<Color>,
}

/// Where the field is drawn, in the window's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub cover: crate::immersive::Cover,
    /// How far past the cover its colours carry on.
    pub continues: f64,
    /// For a cover whose two sides look alike, where the words past its trailing edge begin and
    /// need full contrast: beyond the window when there are none. The colours darken towards them
    /// by themselves. Without it the colours are carried further on the leading side.
    pub words_x: Option<f64>,
    /// The first row that needs full contrast under the transport.
    pub controls_y: f64,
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

/// Brought `part` of the way to no more light than `most`, and stronger the more light it loses, so
/// that a pale cover keeps its own hue where it is dark. Grey stays grey.
pub fn sunk(color: Color, most: f32, part: f32) -> Color {
    let light = luma(color);
    let scale = 1. + ((most / light.max(1.)).min(1.) - 1.) * part;
    let left = light * scale;
    let strong = 1. + VIVID * (1. - scale);
    let color = color.map(|channel| (left + (channel * scale - left) * strong).clamp(0., 255.));
    // A channel that ran out has left the colour a little lighter.
    let over = (left / luma(color).max(1.)).min(1.);
    color.map(|channel| channel * over)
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
    pub fn is_black(&self) -> bool {
        self.0.is_none()
    }

    /// Makes a cover ready, or nothing when there are fewer pixels than it claims. This is a few
    /// milliseconds of work, for a background thread.
    pub fn new(pixels: &[u8], width: usize, height: usize) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() < width.checked_mul(height)?.checked_mul(4)? {
            return None;
        }
        let whole = shrunk(pixels, width, (0, 0, width, height), SOFT_SIDE);
        if black_border(&whole) {
            return Some(Self(None));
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
        let swirl = blurred(&twisted, SIDE, &tent)
            .into_iter()
            .map(graded)
            .collect();
        Some(Self(Some(Layers {
            swirl,
            soft: blurred(&whole, SOFT_SIDE, &bell(SOFT_SIGMA)),
            haze: blurred(&whole, SOFT_SIDE, &bell(HAZE_SIGMA)),
        })))
    }

    fn color(&self, place: &Place) -> Color {
        let Some(layers) = &self.0 else {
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
    let (width, height) = (scene.width.max(1.), scene.height.max(1.));
    let longest = width.max(height);
    let (sin, cos) = turn(scene.seconds).sin_cos();
    let pivot = (PIVOT.0 * width, PIVOT.1 * height);
    // Large enough that no edge of the front copy is seen as it swings.
    let travel = 4. * pivot.0.hypot(pivot.1) * (TURN / 2.).sin();
    let scale = 1.46f64
        .max(1. + (height * TURN.sin() + travel) / width)
        .max(1. + (width * TURN.sin() + travel) / height);
    let reach = scene.continues.max(1.);
    let wide = scene.cover.width.max(1.);
    let tall = scene.cover.height.max(1.);
    // Begin diffusing inside the perimeter, before the foreground becomes transparent.
    let short = wide.min(tall);
    let inset = 0.15 * short;
    let radius = 0.32 * short;
    // Where the picture nearly meets the window, carry its edge colours all the way to
    // the glass. As the player centres, restore the full fade on the newly exposed side.
    // With `words_x` both sides have what the leading one does, or the cover looks off its
    // centre.
    let even = scene.words_x.is_some();
    let extend = |gap: f64| radius * (1. - f64::from(smooth((gap / radius) as f32)));
    let sides = extend(scene.cover.x);
    let top = extend(scene.cover.y);
    // The cover's light goes as slowly as the room to the words and the controls allows. Words
    // that are still outside the window are counted as further away than they are, so that nothing
    // is darkened for them yet.
    let middle = (scene.cover.x + wide / 2., scene.cover.y + tall / 2.);
    let to_words = scene.words_x.map_or(f64::MAX, |words| {
        (words - middle.0 + 2. * (words - scene.width).max(0.)).max(0.5 * wide)
    });
    // The name stands on the light under the cover alone, so all of it has gone there.
    let lowers = scene.cover.y + LOWERS * tall;
    let to_controls = ((scene.controls_y - lowers) / GLOW.1).max(1.);
    let sideways = |x: f64| (x - middle.0).max(0.) / to_words;
    let downwards = |y: f64| ((y - lowers) / to_controls).max(0.);
    let glow = |far: f64| 1. - smooth(((far - GLOW.0) / (GLOW.1 - GLOW.0)) as f32);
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
        let sinks = if even {
            // Later than the light, which has gone some of this way already.
            (1. - glow(downwards(y))).powi(2)
        } else {
            0.
        };
        let across_phase = (phase + y / reach * 2.).sin();
        for &(x, down_phase) in &columns_phase {
            let (mx, my) = (x - width / 2., y - height / 2.);
            let (dx, dy) = (mx - pivot.0, my - pivot.1);
            let turned = (pivot.0 + dx * cos + dy * sin, pivot.1 - dx * sin + dy * cos);
            let (u, v) = (x - scene.cover.x, y - scene.cover.y);
            let past = if even {
                (-u).max(u - wide) - sides
            } else {
                (-u - sides).max(u - wide)
            };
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
            let (light, lit) = if even {
                let beside = sideways(x);
                let level = downwards(y).max((middle.1 - y) / (OVERHEAD * to_words));
                let far = (beside.powf(SQUARE) + level.powf(SQUARE)).powf(1. / SQUARE);
                (glow(far), 1. - SHADE * (1. - glow(beside)))
            } else {
                (foot * smooth(((wide - u) / (0.15 * short)) as f32), 1.)
            };
            // What is left of the cover's shapes goes gradually as well, from a little inside its
            // edges and around rounded corners. All at once, it would end in an upright edge.
            let apart = if even {
                let past = ((-u).max(u - wide) + ROUND * short).max(0.);
                let below = ((-v).max(v - tall) + ROUND * short).max(0.);
                let margin = past.hypot(below) / short - ROUND;
                smooth(((margin + APART.0) / (APART.0 + APART.1)) as f32)
            } else {
                0.65 * smooth(((-u).max(-v) / (0.1 * short)) as f32)
            };
            let place = Place {
                rear: ((0.5 - mx / longest) as f32, (0.5 - my / longest) as f32),
                front: (
                    (0.5 + turned.0 / longest / scale) as f32,
                    (0.5 + turned.1 / longest / scale) as f32,
                ),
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
            let color = sunk(color, UNDER_CONTROLS, sinks);
            out.extend(color.map(|channel| (channel * lit).round() as u8));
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

    #[test]
    fn a_cover_in_the_middle_is_lit_the_same_on_both_sides() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let mut view = scene(0.);
        (view.cover.x, view.cover.y, view.words_x) = (340., 40., Some(2560.));
        view.controls_y = 700.;
        let field = compose(Some(&white), None, 1., view, (128, 80));
        for out in [1, 4, 12, 24] {
            // The cover runs from column 34 to column 94.
            let leading = pixel(&field, 128, 34 - out, 30);
            let trailing = pixel(&field, 128, 93 + out, 30);
            for channel in 0..3 {
                assert!(
                    (leading[channel] - trailing[channel]).abs() < 6.,
                    "{out}: {leading:?} {trailing:?}"
                );
            }
        }
        // With words beside it, the light is back under the limit where they begin.
        view.words_x = Some(1000.);
        let field = compose(Some(&white), None, 1., view, (128, 80));
        assert!(pixel(&field, 128, 101, 30)[1] <= LIGHTEST + 1.);
    }

    /// The full player at 1280 by 800, whose words begin 66 units past the cover.
    fn beside_words() -> Scene {
        Scene {
            cover: crate::immersive::Cover {
                x: 28.,
                y: 36.,
                width: 514.,
                height: 514.,
            },
            continues: 570.,
            words_x: Some(608.),
            controls_y: 530.,
            ..scene(0.)
        }
    }

    #[test]
    fn a_bright_cover_close_to_the_words_ends_in_no_line() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let field = compose(Some(&white), None, 1., beside_words(), (128, 80));
        let light = |x: usize| luma(pixel(&field, 128, x, 25));
        // Four columns are 40 units. The light once lost more than 100 in them.
        for x in 10..124 {
            let lost = light(x) - light(x + 4);
            assert!((-6. ..24.).contains(&lost), "{x}: {lost}");
        }
        // The words can be read from their first letter on, and are on the darkest part soon after.
        assert!(light(61) <= LIGHTEST + 1., "{}", light(61));
        assert!(light(84) <= LIGHTEST * (1. - SHADE) + 1.);
        // The name under the cover can be read as well.
        for x in 3..60 {
            let under = luma(pixel(&field, 128, x, 53));
            assert!(under <= UNDER_CONTROLS + 1., "{x}: {under}");
        }
    }

    #[test]
    fn a_pale_colour_keeps_its_hue_where_it_is_darkened() {
        let pink = [200., 160., 240.];
        let dark = sunk(pink, 100., 1.);
        assert!((luma(dark) - 100.).abs() < 1.);
        let spread = |[blue, green, red]: Color| (red - green) / (red + green + blue);
        assert!(spread(dark) > 1.2 * spread(pink), "{dark:?}");
        assert!(dark[2] > dark[0] && dark[0] > dark[1], "{dark:?}");
        // Grey stays grey, and what is dark enough already is left alone.
        let grey = sunk([250.; 3], 100., 1.);
        assert!(grey.iter().all(|channel| (channel - 100.).abs() < 0.5));
        assert_eq!(sunk([20., 30., 40.], 100., 1.), [20., 30., 40.]);
    }

    #[test]
    fn the_light_beside_words_goes_around_rounded_corners() {
        let white = Texture::new(&[255; 64 * 64 * 4], 64, 64).unwrap();
        let field = compose(Some(&white), None, 1., beside_words(), (128, 80));
        let light = |x: usize, y: usize| luma(pixel(&field, 128, x, y));
        // Column 50 is near the cover's trailing edge, and the light goes down from a little above
        // the cover's middle. An upright fade would be as light in the corners.
        let beside = light(50, 20);
        assert!(light(50, 45) < beside - 30.);
        assert!(light(50, 2) < beside - 8., "{beside} {}", light(50, 2));
        // The leading edge has nothing to be read beside it and stays lit.
        assert!(light(1, 20) > 235., "{}", light(1, 20));
    }

    #[test]
    fn the_words_darken_nothing_until_their_column_is_in_the_window() {
        let cover = halves();
        let mut view = beside_words();
        // The column begins to open, and the cover has not left the middle.
        view.cover.x = 383.;
        let field = |words| {
            let view = Scene {
                words_x: Some(words),
                ..view
            };
            compose(Some(&cover), None, 1., view, (128, 80))
        };
        let (closed, opening) = (field(2560.), field(608. + 1280.));
        assert!(closed
            .iter()
            .zip(&opening)
            .all(|(closed, opening)| closed.abs_diff(*opening) <= 2));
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
}
