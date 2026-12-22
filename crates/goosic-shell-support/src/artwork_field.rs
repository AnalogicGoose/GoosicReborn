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
//! cover's own edge carried on, mirrored and out of focus, and gives way to the swirl further out.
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
const SOFT_SIGMA: f32 = 0.08;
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

/// A cover made ready for [`compose`].
pub struct Texture {
    swirl: Vec<Color>,
    soft: Vec<Color>,
    haze: Vec<Color>,
    /// The part of the picture's height that is shown: a tall picture keeps its middle square.
    shown: f32,
}

/// Where the field is drawn, in the window's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub cover_x: f64,
    pub cover_width: f64,
    pub cover_height: f64,
    /// How far past the cover its colours carry on, `Layout::continues`.
    pub continues: f64,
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

impl Texture {
    /// Makes a cover ready, or nothing when there are fewer pixels than it claims. This is a few
    /// milliseconds of work, for a background thread.
    pub fn new(pixels: &[u8], width: usize, height: usize) -> Option<Self> {
        if width == 0 || height == 0 || pixels.len() < width.checked_mul(height)?.checked_mul(4)? {
            return None;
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
        let whole = shrunk(pixels, width, (0, 0, width, height), SOFT_SIDE);
        Some(Self {
            swirl,
            soft: blurred(&whole, SOFT_SIDE, &bell(SOFT_SIGMA)),
            haze: blurred(&whole, SOFT_SIDE, &bell(HAZE_SIGMA)),
            shown: edge as f32 / height as f32,
        })
    }

    /// The cover out of focus, at a place in the whole picture from 0 to 1 each way.
    pub fn soft(&self, x: f32, y: f32) -> [f32; 3] {
        at(&self.soft, SOFT_SIDE, x, y)
    }

    fn color(&self, place: &Place) -> Color {
        let front = at(&self.swirl, SIDE, place.front.0, place.front.1);
        let rear = at(&self.swirl, SIDE, place.rear.0, place.rear.1);
        let swirl = mix(rear, front, FRONT_OPACITY);
        if place.kept <= 0. {
            return swirl;
        }
        let (x, y) = place.cover;
        let y = 0.5 + (y - 0.5) * self.shown;
        // Less of a shape and more of a colour with every step.
        let own = mix(self.soft(x, y), at(&self.haze, SOFT_SIDE, x, y), place.away);
        // Deeper, too, until it is one of the swirl's colours.
        let own = mix(bounded(own), graded(own), place.away);
        mix(swirl, own, place.kept)
    }
}

/// What one of the field's pixels is made from.
struct Place {
    rear: (f32, f32),
    front: (f32, f32),
    cover: (f32, f32),
    kept: f32,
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
    let phase = scene.seconds * std::f64::consts::TAU / CYCLE_SECONDS;
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        for column in 0..columns {
            let x = (column as f64 + 0.5) / columns as f64 * width;
            let y = (row as f64 + 0.5) / rows as f64 * height;
            let (mx, my) = (x - width / 2., y - height / 2.);
            let (dx, dy) = (mx - pivot.0, my - pivot.1);
            let turned = (pivot.0 + dx * cos + dy * sin, pivot.1 - dx * sin + dy * cos);
            let wide = scene.cover_width.max(1.);
            let past = (scene.cover_x - x).max(x - scene.cover_x - wide).max(0.);
            let below = (y - scene.cover_height).max(0.);
            let away = past.hypot(below) / reach;
            let kept = (1. - smooth(away as f32)) * scene.strength as f32;
            // Past its edge the cover is mirrored, and stirred more the further out it is, so what
            // carries on moves with the swirl it runs into.
            let stir = 0.1 * away.min(1.);
            let across = (x - scene.cover_x) / wide + stir * (phase + y / reach * 2.).sin();
            let down = y / scene.cover_height.max(1.) + stir * (phase * 0.7 + x / reach * 2.).cos();
            let mirrored = |at: f64| {
                let at = at.rem_euclid(2.);
                (if at > 1. { 2. - at } else { at }) as f32
            };
            let place = Place {
                rear: ((0.5 - mx / longest) as f32, (0.5 - my / longest) as f32),
                front: (
                    (0.5 + turned.0 / longest / scale) as f32,
                    (0.5 + turned.1 / longest / scale) as f32,
                ),
                cover: (mirrored(across), mirrored(down)),
                kept,
                away: smooth(away as f32 * 2.),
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
            cover_x: 0.,
            cover_width: 600.,
            cover_height: 600.,
            continues: 300.,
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
        for at in field.chunks(4) {
            assert!(at[1] <= LIGHTEST as u8 + 1 && at[3] == 255);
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
        let edge = bounded(cover.soft(0.97, 0.5));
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
