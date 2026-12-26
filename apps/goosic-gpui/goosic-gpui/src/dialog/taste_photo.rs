//! The artist's photograph on a Taste Card: read, cut to the card, and melted into one colour of
//! its own where the words go, so that white words can be read over any photograph.
use super::poster::{Paint, HEIGHT, WIDTH};
use image::{imageops, DynamicImage, ImageReader, RgbImage};
use std::{io::Cursor, sync::LazyLock};

/// The photograph is a square as wide as the card, which is as large as the catalog gives one.
const SIDE: u32 = WIDTH;
/// One smaller than this would be soft across the card. It gives the card its colours only.
const SHARP_FROM: u32 = 400;
const MAX_EDGE: u32 = 6000;
/// How light, as WCAG measures it, anything under the words may be. White is 7 to 1 on it, and
/// the quieter words, which let a fifth of it through, are more than 4.5.
const DARK: f32 = 0.1;
/// The blur grows downwards through these, in pixels of the card.
const BLURS: [f32; 3] = [8., 28., 72.];
/// Blurred pictures hold no detail, so they are made this much smaller.
const LESS: usize = 4;

pub(super) struct Photo {
    square: RgbImage,
    /// Large enough to be shown.
    pub(super) sharp: bool,
    ground: Paint,
    upper: Paint,
}

impl Photo {
    /// Nothing for what cannot be read, or is too large to be a picture for this.
    pub(super) fn read(bytes: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_EDGE);
        limits.max_image_height = Some(MAX_EDGE);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        Self::cut(reader.decode().ok()?)
    }

    fn cut(picture: DynamicImage) -> Option<Self> {
        let picture = picture.to_rgb8();
        let (width, height) = picture.dimensions();
        let edge = width.min(height);
        if edge == 0 {
            return None;
        }
        let left = busiest(&picture, edge);
        // In a tall one the face is nearer the top.
        let top = (height - edge) / 6;
        let square = imageops::crop_imm(&picture, left, top, edge, edge);
        let filter = imageops::FilterType::CatmullRom;
        let square = imageops::resize(&square.to_image(), SIDE, SIDE, filter);
        let part = |from: u32, to: u32| {
            let mut sum = [0f32; 3];
            let mut count = 0f32;
            for y in (from..to).step_by(8) {
                for x in (0..SIDE).step_by(8) {
                    for (sum, tone) in sum.iter_mut().zip(square.get_pixel(x, y).0) {
                        *sum += f32::from(tone);
                    }
                    count += 1.;
                }
            }
            deep(sum.map(|sum| sum / count))
        };
        Some(Self {
            sharp: edge >= SHARP_FROM,
            ground: part(SIDE * 5 / 9, SIDE),
            upper: part(0, SIDE * 5 / 9),
            square,
        })
    }

    /// The card's colours before the photograph is over them, or instead of a small one.
    pub(super) fn paints(&self) -> [Paint; 4] {
        let less = |paint: Paint, part: f32| paint.map(|tone| (tone * part).round());
        [
            less(self.ground, 1.),
            less(self.upper, 1.),
            less(self.ground, 0.6),
            less(self.upper, 0.7),
        ]
    }

    /// What is under the words, for words that begin at `top`: the photograph whole over them,
    /// and then blurred more and more until only its colour is left. In GPUI's order.
    pub(super) fn behind(&self, top: f32) -> Vec<u8> {
        let (width, height) = (WIDTH as usize, HEIGHT as usize);
        let blurs = self.blurs();
        let (from, to) = (top - 250., top + 230.);
        let mut out = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let at = y as f32 + 0.5;
            let melted = smooth((at - from) / (to - from));
            let blur = smooth((at - from + 90.) / (to - from)) * BLURS.len() as f32;
            // It darkens as evenly as that is seen, whatever is there, and is dark before the
            // first letter.
            let darkened = smooth((at - from + 120.) / (top - from + 100.));
            for x in 0..width {
                let sharp = || {
                    let y = (y as u32).min(SIDE - 1);
                    self.square.get_pixel(x as u32, y).0.map(f32::from)
                };
                let level = |at: usize| match at {
                    0 => sharp(),
                    at => sample(&blurs[at - 1], x, y),
                };
                let under = (blur as usize).min(BLURS.len() - 1);
                let mut paint = level(under);
                let part = blur - under as f32;
                if part > 0. {
                    paint = mix(paint, level(under + 1), part);
                }
                paint = mix(paint, self.ground, melted);
                let light = luminance(paint);
                if light > DARK {
                    // A little under the curve that screens have, so that it is never too light.
                    let less = (DARK / light).powf(darkened / 2.1);
                    paint = paint.map(|tone| tone * less);
                }
                // A slow ramp in whole steps shows its edges. Noise under half a step hides them.
                let noise = (((x * 113 + y * 197) ^ (x * y)) % 61) as f32 / 61. - 0.5;
                let [r, g, b] = paint.map(|tone| (tone + noise).round().clamp(0., 255.) as u8);
                out.extend([b, g, r, 255]);
            }
        }
        out
    }

    /// The photograph and its last row carried on to the card's foot, blurred by each of these.
    fn blurs(&self) -> [Vec<Paint>; BLURS.len()] {
        let (across, down) = small();
        let less = SIDE / LESS as u32;
        let picture = imageops::resize(&self.square, less, less, imageops::FilterType::Triangle);
        let whole: Vec<Paint> = (0..across * down)
            .map(|at| {
                let (x, y) = ((at % across) as u32, (at / across) as u32);
                picture.get_pixel(x, y.min(less - 1)).0.map(f32::from)
            })
            .collect();
        BLURS.map(|sigma| blurred(&whole, sigma / LESS as f32))
    }
}

fn small() -> (usize, usize) {
    (WIDTH as usize / LESS, (HEIGHT as usize).div_ceil(LESS))
}

fn blurred(picture: &[Paint], sigma: f32) -> Vec<Paint> {
    let (across, down) = small();
    let reach = (sigma * 2.6).ceil() as isize;
    let weights: Vec<f32> = (-reach..=reach)
        .map(|d| (-((d * d) as f32) / (2. * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    let pass = |from: &[Paint], (right, below): (isize, isize)| -> Vec<Paint> {
        (0..across * down)
            .map(|at| {
                let (x, y) = ((at % across) as isize, (at / across) as isize);
                let mut sum = [0f32; 3];
                for (weight, d) in weights.iter().zip(-reach..=reach) {
                    let x = (x + d * right).clamp(0, across as isize - 1) as usize;
                    let y = (y + d * below).clamp(0, down as isize - 1) as usize;
                    for (sum, tone) in sum.iter_mut().zip(from[y * across + x]) {
                        *sum += tone * weight / total;
                    }
                }
                sum
            })
            .collect()
    };
    pass(&pass(picture, (1, 0)), (0, 1))
}

/// A small picture's colour at a pixel of the card, between its own pixels.
fn sample(picture: &[Paint], x: usize, y: usize) -> Paint {
    let (across, down) = small();
    let place = |at: usize, most: usize| {
        let at = ((at as f32 + 0.5) / LESS as f32 - 0.5).clamp(0., most as f32 - 1.);
        (at as usize, (at as usize + 1).min(most - 1), at.fract())
    };
    let ((left, right, over), (above, below, down)) = (place(x, across), place(y, down));
    let row = |y: usize| {
        mix(
            picture[y * across + left],
            picture[y * across + right],
            over,
        )
    };
    mix(row(above), row(below), down)
}

/// Where a square of a wide photograph begins, so that it holds most of what there is to see: a
/// person stands out from what is behind them. Even photographs keep their middle.
fn busiest(picture: &RgbImage, edge: u32) -> u32 {
    let (width, height) = picture.dimensions();
    if width <= edge {
        return 0;
    }
    const DOWN: u32 = 48;
    let across = (width * DOWN / height).max(DOWN + 1);
    let small = imageops::thumbnail(picture, across, DOWN);
    let tone = |x: u32, y: u32| {
        let [r, g, b] = small.get_pixel(x, y).0.map(f32::from);
        (r + g + b) / 3.
    };
    let detail: Vec<f32> = (0..across - 1)
        .map(|x| {
            let step =
                |y| (tone(x + 1, y) - tone(x, y)).abs() + (tone(x, y + 1) - tone(x, y)).abs();
            (0..DOWN - 1).map(step).sum()
        })
        .collect();
    let room = across - DOWN;
    let middle = room as f32 / 2.;
    let worth = |left: u32| {
        // What is in the middle of the square counts for more than what is at its edge.
        let inside = detail[left as usize..]
            .iter()
            .take(DOWN as usize)
            .enumerate();
        let held: f32 = inside
            .map(|(at, detail)| {
                let off = (at as f32 / (DOWN - 1) as f32 - 0.5).abs() * 2.;
                (detail + 1.) * (1. - off * off * 0.8)
            })
            .sum();
        held * (1. - 0.25 * (left as f32 - middle).abs() / middle)
    };
    let best = (0..=room).max_by(|a, b| worth(*a).total_cmp(&worth(*b)));
    let best = best.unwrap_or(room / 2);
    (best as f32 / room as f32 * (width - edge) as f32).round() as u32
}

/// A colour of the photograph, a little richer and dark enough for the words.
fn deep(paint: Paint) -> Paint {
    let grey = (paint[0] + paint[1] + paint[2]) / 3.;
    let mut paint = paint.map(|tone| (grey + (tone - grey) * 1.3).clamp(0., 255.));
    while luminance(paint) > DARK * 0.8 {
        paint = paint.map(|tone| tone * 0.97);
    }
    paint
}

fn mix(from: Paint, to: Paint, part: f32) -> Paint {
    std::array::from_fn(|at| from[at] + (to[at] - from[at]) * part)
}

fn smooth(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// Relative luminance, as WCAG has it.
pub(super) fn luminance(paint: Paint) -> f32 {
    static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
        std::array::from_fn(|tone| {
            let part = tone as f32 / 255.;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [r, g, b] = paint.map(|tone| LINEAR[tone.round().clamp(0., 255.) as usize]);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use image::Rgb;

    pub(in super::super) fn photo(
        (width, height): (u32, u32),
        at: impl Fn(u32, u32) -> [u8; 3],
    ) -> Photo {
        let picture = RgbImage::from_fn(width, height, |x, y| Rgb(at(x, y)));
        Photo::cut(picture.into()).unwrap()
    }

    #[test]
    fn words_can_be_read_over_the_brightest_and_the_busiest_photograph() {
        let white = photo((1080, 1080), |_, _| [255; 3]);
        let busy = photo((1080, 1080), |x, y| {
            [[255; 3], [0; 3]][((x / 20 + y / 20) % 2) as usize]
        });
        let yellow = photo((600, 600), |_, _| [255, 240, 0]);
        for photo in [white, busy, yellow] {
            for top in [190., 560., 1000.] {
                let behind = photo.behind(top);
                let row = WIDTH as usize * 4;
                assert_eq!(behind.len(), row * HEIGHT as usize);
                for pixel in behind[row * top as usize..].as_chunks::<4>().0 {
                    let paint = [pixel[2], pixel[1], pixel[0]].map(f32::from);
                    let contrast =
                        |words: Paint| (luminance(words) + 0.05) / (luminance(paint) + 0.05);
                    assert!(contrast([255.; 3]) >= 6.5, "{paint:?}");
                    assert!(contrast(mix(paint, [255.; 3], 0.8)) >= 4.5, "{paint:?}");
                }
            }
        }
    }

    #[test]
    fn the_photograph_is_untouched_well_over_the_words() {
        let at = |x: u32, y: u32| [(x % 256) as u8, (y % 256) as u8, 90];
        let behind = photo((1080, 1080), at).behind(800.);
        for (x, y) in [(0, 0), (540, 200), (1079, 380)] {
            let from = (y * WIDTH + x) as usize * 4;
            let [r, g, b] = at(x, y);
            for (shown, tone) in behind[from..].iter().zip([b, g, r]) {
                assert!(shown.abs_diff(tone) <= 1);
            }
        }
    }

    #[test]
    fn a_wide_photograph_keeps_whoever_is_in_it() {
        // Someone stands on one side of an even wall.
        for middle in [260u32, 700, 1180] {
            let picture = RgbImage::from_fn(1440, 600, |x, y| {
                let there = x.abs_diff(middle) < 90 && y > 120;
                Rgb(if there && (x / 12 + y / 12) % 2 == 0 {
                    [220; 3]
                } else {
                    [70; 3]
                })
            });
            let left = busiest(&picture, 600);
            assert!(left <= 1440 - 600);
            let inside = left + 90 <= middle && middle + 90 <= left + 600;
            assert!(inside, "{middle} from {left}");
        }
        let plain = RgbImage::from_pixel(1440, 600, Rgb([70; 3]));
        assert!(busiest(&plain, 600).abs_diff(420) < 30);
    }

    #[test]
    fn a_small_photograph_gives_only_colours_and_a_broken_one_nothing() {
        let small = photo((160, 160), |_, _| [200, 60, 60]);
        assert!(!small.sharp);
        let [r, g, _] = small.paints()[0];
        assert!(r > g * 1.5);
        assert!(small.paints().iter().all(|paint| luminance(*paint) <= DARK));
        assert!(photo((800, 640), |_, _| [0; 3]).sharp);
        assert!(Photo::read(b"not a picture").is_none());
        assert!(Photo::read(&[]).is_none());
    }
}
