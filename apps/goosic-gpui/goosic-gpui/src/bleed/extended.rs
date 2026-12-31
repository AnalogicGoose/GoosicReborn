//! The full player's cover with what it carries on as, going out of focus from well inside it.
//! `artwork_field` has the rule, and draws the same for the rest of the window without any detail.

use goosic_shell_support::artwork_field::{outside, shows, softness, Surround, REACH};
use image::imageops::{blur, resize, FilterType::Triangle};
use image::RgbaImage;

use super::{between, in_rows, reduced, smooth, Around};

/// How far inside the edge the sharp picture begins to fade, as a part of its shorter side. It fades over a copy
/// of itself that is out of focus, so that lettering near the edge grows faint but can be read.
const FADES: f32 = 0.12;
/// How soft the first copy is, in the same parts. Each one after it is twice as soft.
const FIRST: f32 = 0.0039;
/// The shorter side of the softest copy.
const SOFTEST: u32 = 16;

pub(super) fn extended(picture: &RgbaImage) -> (RgbaImage, Around) {
    let (width, height) = picture.dimensions();
    let (wide, tall) = (width as f32, height as f32);
    let short = wide.min(tall);
    let margin = (short * REACH) as u32;
    let size = (width + 2 * margin, height + 2 * margin);
    let across = |x: f32| (x - margin as f32) / wide;
    let down = |y: f32| (y - margin as f32) / tall;

    // The copies are made of the cover and its surround together. Blurred by itself, the cover would
    // have a crease along its edge.
    let surround = Surround::new(picture, width as usize, height as usize);
    let small = reduced(picture);
    let step = wide / small.width() as f32;
    let copy = |edge: u32| (edge as f32 / step).round().max(1.) as u32;
    let (columns, rows) = (copy(size.0), copy(size.1));
    let whole = RgbaImage::from_fn(columns, rows, |x, y| {
        let x = across((x as f32 + 0.5) / columns as f32 * size.0 as f32);
        let y = down((y as f32 + 0.5) / rows as f32 * size.1 as f32);
        // The surround has no thin frame, which a sleeve often does and a blur would spread.
        let inside = |at: f32| (0.016..=0.984).contains(&at);
        let color = match &surround {
            Some(surround) if !inside(x) || !inside(y) => {
                let [blue, green, red] = surround.at(x, y);
                [blue, green, red, 255.]
            }
            _ => between(&small, (x, y)),
        };
        image::Rgba(color.map(|channel| channel.round() as u8))
    });
    let mut copies = vec![blur(&whole, 1.)];
    while let Some(last) = copies
        .last()
        .filter(|last| last.width().min(last.height()) >= SOFTEST * 2)
    {
        let half = resize(last, last.width() / 2, last.height() / 2, Triangle);
        copies.push(blur(&half, 1.));
    }

    let mut out = RgbaImage::new(size.0, size.1);
    in_rows(&mut out, |at, row| {
        let y = at as f32 + 0.5;
        let v = down(y);
        let off_y = (-v).max(v - 1.) * tall / short;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = x as f32 + 0.5;
            let u = across(x);
            let away = outside((-u).max(u - 1.) * wide / short, off_y);
            if away >= REACH {
                continue;
            }
            let sharp = || {
                let place = |at: f32, most: u32| (at as u32).saturating_sub(margin).min(most - 1);
                let sharp = picture.get_pixel(place(x, width), place(y, height));
                sharp.0.map(f32::from)
            };
            let place = (x / size.0 as f32, y / size.1 as f32);
            let soft = softness(away);
            let blurred = || {
                let level = (soft / FIRST).log2().clamp(0., (copies.len() - 1) as f32);
                let next = (level as usize + 1).min(copies.len() - 1);
                mixed(
                    between(&copies[level as usize], place),
                    between(&copies[next], place),
                    level.fract(),
                )
            };
            let mut color = match smooth(-away / FADES) {
                0. => blurred(),
                1. => sharp(),
                part => mixed(blurred(), sharp(), part),
            };
            color[3] *= shows(away);
            *pixel = color.map(|channel| channel.round() as u8);
        }
    });
    let around = Around {
        sides: margin,
        top: margin,
        foot: margin,
    };
    (out, around)
}

/// How far inside its edge a cover on a page begins to fade, in the same parts.
const FADES_ON_PAGE: f32 = 0.09;

/// The cover of a page, sharp until it fades at its edge. The page has one colour, the border's own, so
/// there is nothing for it to carry on as: out of focus, whatever is dark at the border would be a
/// smudge on the page.
pub(super) fn faded(mut picture: RgbaImage) -> RgbaImage {
    let (wide, tall) = (picture.width() as f32, picture.height() as f32);
    let short = wide.min(tall);
    in_rows(&mut picture, |at, row| {
        let y = at as f32 + 0.5;
        let below = (-y).max(y - tall) / short;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = x as f32 + 0.5;
            let away = outside((-x).max(x - wide) / short, below);
            pixel[3] = (f32::from(pixel[3]) * smooth(-away / FADES_ON_PAGE)).round() as u8;
        }
    });
    picture
}

fn mixed(from: [f32; 4], to: [f32; 4], part: f32) -> [f32; 4] {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines two pixels wide, from head to foot.
    fn lines(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, _| {
            let light = if x / 2 % 2 == 0 { 0 } else { 90 };
            image::Rgba([light, light, light, 255])
        })
    }

    #[test]
    fn the_cover_itself_is_untouched_but_for_its_rim() {
        let cover = lines(400, 400);
        let (out, around) = extended(&cover);
        let margin = around.sides;
        assert_eq!((around.top, around.foot), (margin, margin));
        assert_eq!(out.dimensions(), (400 + 2 * margin, 400 + 2 * margin));
        let mut kept = 0;
        for (x, y) in (0..400).flat_map(|x| (0..400).map(move |y| (x, y))) {
            let past = |at: u32| (at as f32 + 0.5 - 200.).abs() / 400. - 0.5;
            if outside(past(x), past(y)) < -FADES {
                let seen = out.get_pixel(margin + x, margin + y);
                assert_eq!(seen, cover.get_pixel(x, y), "{x} {y}");
                kept += 1;
            }
        }
        assert!(kept > 400 * 400 / 2, "{kept}");
    }

    #[test]
    fn it_goes_out_of_focus_and_then_away_with_no_step_anywhere() {
        let (out, around) = extended(&lines(400, 400));
        let middle = out.height() / 2;
        let edge = out.width() - around.sides;
        let contrast = |from: u32| {
            let row = (from..from + 8).map(|x| out.get_pixel(x, middle)[0]);
            row.clone().max().unwrap() - row.min().unwrap()
        };
        assert_eq!(contrast(edge - 60), 90);
        // Lettering near the edge is faint, and can still be read.
        assert!((60..90).contains(&contrast(edge - 36)));
        assert!((20..60).contains(&contrast(edge - 24)));
        // No line of it is left where it still has most of its strength.
        assert!(contrast(edge) < 6, "{}", contrast(edge));
        assert!(out.get_pixel(edge, middle)[3] > 220);
        let strength: Vec<_> = (edge - 30..out.width())
            .map(|x| i32::from(out.get_pixel(x, middle)[3]))
            .collect();
        assert!(strength
            .windows(2)
            .all(|pair| (0..9).contains(&(pair[0] - pair[1]))));
        assert_eq!(strength.last(), Some(&0));
        // The corners are round, or the fade would have a square outline.
        let out_at = |by: u32| edge + by;
        assert!(out.get_pixel(out_at(20), out_at(20))[3] < out.get_pixel(out_at(20), middle)[3]);
    }

    #[test]
    fn a_pages_cover_is_itself_until_it_fades() {
        let cover = lines(400, 400);
        let out = faded(cover.clone());
        assert_eq!(out.dimensions(), cover.dimensions());
        for (x, y, pixel) in out.enumerate_pixels() {
            assert_eq!(pixel.0[..3], cover.get_pixel(x, y).0[..3]);
        }
        assert_eq!(out.get_pixel(40, 200)[3], 255);
        let strength: Vec<_> = (0..40).map(|x| out.get_pixel(x, 200)[3]).collect();
        assert_eq!(strength[0], 0);
        assert!(strength
            .windows(2)
            .all(|pair| pair[0] <= pair[1] && pair[1] - pair[0] < 14));
        assert_eq!(out.get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn a_video_and_a_portrait_carry_on_as_far_on_every_side() {
        for (width, height) in [(1200, 675), (675, 1200)] {
            let (out, around) = extended(&lines(width, height));
            assert_eq!(
                out.dimensions(),
                (width + 2 * around.sides, height + 2 * around.top)
            );
            assert_eq!((around.sides, around.top), (87, 87));
            assert_eq!(out.get_pixel(out.width() / 2, out.height() / 2)[3], 255);
        }
        // The smallest there are must not end in an empty copy.
        for size in [(1, 1), (3, 40)] {
            extended(&lines(size.0, size.1));
        }
    }
}
