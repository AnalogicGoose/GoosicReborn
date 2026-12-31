//! What a moving piece of glass holds, drawn as if the glass carried it.
//!
//! No system bends an app's own drawing in its glass, so the bend is drawn here, the same on all
//! three: everything grows and shrinks about the glass's middle, and what comes near its edge is
//! pressed along the edge and fades there, so nothing is ever cut off in a straight line.

use std::f32::consts::FRAC_PI_4;

use gpui::{
    canvas, font, point, prelude::*, px, Font, IntoElement, Pixels, Point, SharedString, TextRun,
    TransformationMatrix, TruncateFrom,
};

use crate::tokens::TextStyle;

/// How deep the glass's edge reaches in, in points, and where in it nothing is left to see.
pub(crate) const RIM: f32 = 20.;
const GONE: f32 = 3.;
/// How far inside the edge something larger than a letter stays, as a part of that.
const INSIDE: f32 = 0.3;

/// Eight places around a circle.
pub fn ring(radius: f32) -> impl Iterator<Item = (f32, f32)> {
    (0..8).map(move |step| {
        let (sin, cos) = (step as f32 * FRAC_PI_4).sin_cos();
        (cos * radius, sin * radius)
    })
}

/// How opaque each of the nine copies of a softened letter is. Drawn over one another they come to
/// `alpha`, however few of them overlap.
pub fn softened(alpha: f32, blur: f32) -> f32 {
    if blur < 0.15 {
        alpha
    } else {
        1. - (1. - alpha.min(0.98)).powf(1. / 9.)
    }
}

/// The glass, seen from its middle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lens {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// How large what it holds is drawn.
    pub scale: f32,
    /// How far it is softened, in points, and how much of it is seen.
    pub blur: f32,
    pub alpha: f32,
    /// How deep its edge reaches in: [`RIM`], or less as it lands with something close to it.
    pub rim: f32,
}

/// Where the glass shows something.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub at: Point<f32>,
    pub alpha: f32,
    /// Its size and how it is pressed along the edge.
    pub shape: [[f32; 2]; 2],
}

impl Lens {
    /// How far inside the edge a point is, and the way out from it.
    fn depth(&self, at: Point<f32>) -> (f32, Point<f32>) {
        let side = |of: f32| if of < 0. { -1. } else { 1. };
        let x = at.x.abs() - (self.width / 2. - self.radius);
        let y = at.y.abs() - (self.height / 2. - self.radius);
        let (depth, x, y) = if x > 0. && y > 0. {
            let far = x.hypot(y);
            (self.radius - far, x / far, y / far)
        } else if x > y {
            (self.radius - x, 1., 0.)
        } else {
            (self.radius - y, 0., 1.)
        };
        (depth, point(x * side(at.x), y * side(at.y)))
    }

    /// Where something that rests at `at`, from the middle, and reaches `half` around it is seen.
    pub fn see(&self, at: Point<f32>, half: f32) -> Seen {
        let at = point(at.x * self.scale, at.y * self.scale);
        let half = half * self.scale;
        let (middle, out) = self.depth(at);
        // Something large is all in the rim as soon as its own edge is, and shrinks whole.
        let (rim, gone) = if half > 0. {
            (half + self.rim * INSIDE, half * 0.5)
        } else {
            (self.rim, GONE)
        };
        if middle >= rim {
            return Seen {
                at,
                alpha: self.alpha,
                shape: [[self.scale, 0.], [0., self.scale]],
            };
        }
        // The edge takes in all there is beyond it, ever closer together.
        let kept = rim * ((middle - rim) / rim).exp();
        let pressed = kept / rim - 1.;
        let moved = middle - kept;
        let clear = rim * if half > 0. { 0.85 } else { 0.6 };
        let lit = ((kept - gone) / (clear - gone)).clamp(0., 1.);
        let shape = if half > 0. {
            [[1. + pressed, 0.], [0., 1. + pressed]]
        } else {
            [
                [1. + pressed * out.x * out.x, pressed * out.x * out.y],
                [pressed * out.x * out.y, 1. + pressed * out.y * out.y],
            ]
        };
        Seen {
            at: point(at.x + out.x * moved, at.y + out.y * moved),
            alpha: self.alpha * lit * lit * (3. - 2. * lit),
            shape: shape.map(|row| row.map(|part| part * self.scale)),
        }
    }
}

/// A line of text in the glass, which the element it is put in is as large as.
pub(crate) struct Line {
    pub words: SharedString,
    pub style: TextStyle,
    /// Where its box begins, from the middle of the glass, and how wide it may be.
    pub at: Point<f32>,
    pub room: Pixels,
}

/// Lines of text as the glass shows them.
pub(crate) fn lines(lens: Lens, lines: Vec<Line>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let pixels = window.scale_factor();
            let middle = bounds.center();
            window.paint_layer(|window| {
                for line in lines {
                    let style = line.style;
                    let face = Font {
                        weight: style.weight,
                        ..font(style.family)
                    };
                    let run = |len: usize| TextRun {
                        len,
                        font: face.clone(),
                        color: style.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let whole = [run(line.words.len())];
                    let (words, _) = window
                        .text_system()
                        .line_wrapper(face.clone(), style.size)
                        .truncate_line(line.words, line.room, "…", &whole, TruncateFrom::End);
                    let runs = [run(words.len())];
                    let shaped = window
                        .text_system()
                        .shape_line(words, style.size, &runs, None);
                    let base =
                        (style.line_height - shaped.ascent - shaped.descent) / 2. + shaped.ascent;
                    let glyphs: Vec<_> = shaped
                        .runs
                        .iter()
                        .flat_map(|run| run.glyphs.iter().map(move |glyph| (run.font_id, glyph)))
                        .collect();
                    for (ix, (font_id, glyph)) in glyphs.iter().enumerate() {
                        let end = glyphs
                            .get(ix + 1)
                            .map_or(shaped.width, |(_, next)| next.position.x);
                        let foot = point(
                            line.at.x + f32::from(glyph.position.x),
                            line.at.y + f32::from(base + glyph.position.y),
                        );
                        let heart = point(
                            foot.x + f32::from(end - glyph.position.x) / 2.,
                            foot.y - f32::from(style.size) * 0.35,
                        );
                        let seen = lens.see(heart, 0.);
                        if seen.alpha < 0.004 {
                            continue;
                        }
                        let onto = |at: Point<f32>| middle + at.map(px);
                        if glyph.is_emoji {
                            // It keeps its own colours and size.
                            if seen.alpha > 0.5 {
                                let at = onto(seen.at + (foot - heart));
                                let _ = window.paint_emoji(at, *font_id, glyph.id, style.size);
                            }
                            continue;
                        }
                        let color = style.color.opacity(softened(seen.alpha, lens.blur));
                        let mut draw = |by: (f32, f32)| {
                            let from = onto(heart);
                            let to = onto(seen.at) + point(px(by.0), px(by.1));
                            let (x, y) = (f32::from(from.x), f32::from(from.y));
                            let [[a, b], [c, d]] = seen.shape;
                            let turned = TransformationMatrix {
                                rotation_scale: seen.shape,
                                translation: [
                                    (f32::from(to.x) - a * x - b * y) * pixels,
                                    (f32::from(to.y) - c * x - d * y) * pixels,
                                ],
                            };
                            let _ = window.paint_transformed_glyph(
                                onto(foot),
                                *font_id,
                                glyph.id,
                                style.size,
                                color,
                                turned,
                            );
                        };
                        draw((0., 0.));
                        if lens.blur >= 0.15 {
                            ring(lens.blur * 0.75).for_each(draw);
                        }
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENS: Lens = Lens {
        width: 160.,
        height: 100.,
        radius: 50.,
        scale: 1.1,
        blur: 0.,
        alpha: 1.,
        rim: RIM,
    };

    #[test]
    fn nothing_it_holds_is_seen_outside_it_or_cut_off() {
        for y in [-40., -10., 0., 25.] {
            let across: Vec<_> = (-300..=300)
                .map(|x| LENS.see(point(x as f32 / 2., y), 0.))
                .collect();
            assert!(across.iter().all(|seen| LENS.depth(seen.at).0 > 0.));
            for pair in across.windows(2) {
                assert!((pair[0].alpha - pair[1].alpha).abs() < 0.12, "{pair:?}");
            }
            assert_eq!(across[0].alpha, 0.);
        }
    }

    #[test]
    fn it_leaves_alone_what_rests_well_inside() {
        let still = Lens { scale: 1., ..LENS }.see(point(20., -10.), 0.);
        assert_eq!(still.at, point(20., -10.));
        assert_eq!((still.alpha, still.shape), (1., [[1., 0.], [0., 1.]]));
    }

    #[test]
    fn soft_copies_come_to_the_shade_asked_for() {
        assert_eq!(softened(0.3, 0.), 0.3);
        let each = softened(0.3, 2.);
        assert!((1. - (1. - each).powi(9) - 0.3).abs() < 1e-4);
    }
}
