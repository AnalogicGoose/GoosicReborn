//! One line of a song's words, drawn a letter at a time as the Mac's text renderer draws it
//! (`NativeMacLyricSweepRenderer`): light passes through each word with a soft edge, the word
//! rises as it is sung, and a held word's letters swell and glow in turn. A line that is not being
//! sung is softened with its distance.
//!
//! The letters are laid out once and drawn where the layout put them, so nothing here wraps a line
//! differently or moves its neighbours.

use std::cell::RefCell;
use std::f32::consts::FRAC_PI_4;
use std::ops::Range;
use std::rc::Rc;

use goosic_protocol::LyricsLine;
use goosic_shell_support::lyrics_motion::{
    edge_opacity, sweeps, Held, Sweep, FEATHER_EM, LIFT_EM, UNSUNG_OPACITY,
};
use gpui::{
    point, px, size, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, FontId,
    GlobalElementId, GlyphId, Hsla, InspectorElementId, LayoutId, Pixels, Point, SharedString,
    Style, TransformationMatrix, Window, WrapBoundary, WrappedLine,
};

/// How wide a step of the light's soft edge is, in points.
const STEP: f32 = 2.;

/// How a line looks at this moment.
#[derive(Clone, Copy)]
pub struct Look {
    pub color: Hsla,
    pub shade: f32,
    /// How far out of focus it is, in points.
    pub blur: f32,
    /// How far the light around the sung line has come, from 0 to 1.
    pub glow: f32,
    /// How far the line is into being swept, from 0 to 1. It eases, or a line would drop to its
    /// unsung brightness while it was still coming up to be sung.
    pub level: f32,
    pub position_ms: f64,
}

/// The column the line is in, which fades towards both of its ends.
#[derive(Clone, Copy)]
pub struct Column {
    pub bounds: Bounds<Pixels>,
    pub immersive: bool,
}

struct Word {
    range: Range<usize>,
    sweep: Sweep,
    held: Option<Held>,
}

struct Glyph {
    font: FontId,
    id: GlyphId,
    emoji: bool,
    index: usize,
    /// Where it is in the line before the line is wrapped, and how wide it is.
    along: f32,
    width: f32,
    /// The left end of its baseline, from the text's corner.
    at: Point<Pixels>,
}

pub struct LyricText {
    text: SharedString,
    words: Vec<Word>,
    look: Look,
    column: Option<Column>,
    laid_out: Rc<RefCell<Option<WrappedLine>>>,
}

/// Byte-exact concatenation equality, without allocating a temporary copy of the line.
/// Strip whole UTF-8 words; an empty final remainder catches both prefixes and suffixes.
fn matches_timed_text<'a>(mut remaining: &str, words: impl Iterator<Item = &'a str>) -> bool {
    for word in words {
        let Some(rest) = remaining.strip_prefix(word) else {
            return false;
        };
        remaining = rest;
    }
    remaining.is_empty()
}

impl LyricText {
    pub fn new(line: &LyricsLine, look: Look, column: Option<Column>) -> Self {
        let mut at = 0;
        let words = if look.level > 0.
            && matches_timed_text(&line.text, line.words.iter().map(|word| word.text.as_str()))
        {
            line.words
                .iter()
                .zip(sweeps(line))
                .map(|(word, sweep)| {
                    let range = at..at + word.text.len();
                    at = range.end;
                    // The last letter settles within two fifths of the word's length of its end.
                    let settled = sweep.end_ms + sweep.duration_ms() * 0.4;
                    let moving = look.position_ms > sweep.start_ms && look.position_ms < settled;
                    let held = moving
                        .then(|| sweep.held(word.text.trim().chars().count()))
                        .flatten();
                    Word { range, sweep, held }
                })
                .collect()
        } else {
            Vec::new()
        };
        let text = if line.text.trim().is_empty() {
            "♪".into()
        } else {
            line.text.clone().into()
        };
        Self {
            text,
            words,
            look,
            column,
            laid_out: Rc::default(),
        }
    }
}

/// How brightly the light falls at `x` along a word whose lit edge has reached `edge`.
fn lit(x: f32, edge: f32, feather: f32) -> f32 {
    ((edge - x) / feather).clamp(0., 1.)
}

/// Eight places around a circle.
fn ring(radius: f32) -> impl Iterator<Item = (f32, f32)> {
    (0..8).map(move |step| {
        let (sin, cos) = (step as f32 * FRAC_PI_4).sin_cos();
        (cos * radius, sin * radius)
    })
}

fn glyphs(line: &WrappedLine, height: Pixels) -> Vec<Glyph> {
    let layout = &line.unwrapped_layout;
    let drop = (height - layout.ascent - layout.descent) / 2. + layout.ascent;
    let mut wraps = line.wrap_boundaries.iter().peekable();
    let (mut start, mut row) = (px(0.), 0.);
    let mut out: Vec<Glyph> = Vec::new();
    for (run_ix, run) in layout.runs.iter().enumerate() {
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            if wraps.peek() == Some(&&WrapBoundary { run_ix, glyph_ix }) {
                wraps.next();
                (start, row) = (glyph.position.x, row + 1.);
            }
            let along = f32::from(glyph.position.x);
            if let Some(last) = out.last_mut() {
                last.width = along - last.along;
            }
            out.push(Glyph {
                font: run.font_id,
                id: glyph.id,
                emoji: glyph.is_emoji,
                index: glyph.index,
                along,
                width: f32::from(layout.width) - along,
                at: point(
                    glyph.position.x - start,
                    height * row + drop + glyph.position.y,
                ),
            });
        }
    }
    out
}

/// A letter's place on the screen: its own, moved by `by` and scaled about its middle.
#[derive(Clone, Copy)]
struct Pose {
    by: (f32, f32),
    scale: f32,
}

struct Pen<'a> {
    window: &'a mut Window,
    origin: Point<Pixels>,
    size: Pixels,
    line_height: f32,
    color: Hsla,
}

impl Pen<'_> {
    fn middle(&self, glyph: &Glyph) -> (f32, f32) {
        let at = self.origin + glyph.at;
        (
            f32::from(at.x) + glyph.width / 2.,
            f32::from(at.y) - f32::from(self.size) * 0.35,
        )
    }

    fn draw(&mut self, glyph: &Glyph, alpha: f32, pose: Pose) {
        if alpha < 0.004 {
            return;
        }
        let at = self.origin + glyph.at;
        if glyph.emoji {
            // Its colours are its own; it is dimmed no further than the row around it.
            if pose.by == (0., 0.) {
                let _ = self.window.paint_emoji(at, glyph.font, glyph.id, self.size);
            }
            return;
        }
        let pixels = self.window.scale_factor();
        let (x, y) = self.middle(glyph);
        let keep = 1. - pose.scale;
        let transformation = TransformationMatrix {
            rotation_scale: [[pose.scale, 0.], [0., pose.scale]],
            translation: [
                (x * keep + pose.by.0) * pixels,
                (y * keep + pose.by.1) * pixels,
            ],
        };
        let _ = self.window.paint_transformed_glyph(
            at,
            glyph.font,
            glyph.id,
            self.size,
            self.color.opacity(alpha),
            transformation,
        );
    }

    /// A letter as the light passes through it: lit behind the edge, dim ahead of it, and in fine
    /// steps between.
    fn swept(&mut self, glyph: &Glyph, start: f32, sweep: (f32, f32, f32), alpha: f32, pose: Pose) {
        let (edge, feather, unsung) = sweep;
        let from = glyph.along - start;
        let to = from + glyph.width;
        let shade = |x: f32| alpha * (unsung + (1. - unsung) * lit(x, edge, feather));
        let (soft_from, soft_to) = (from.max(edge - feather), to.min(edge));
        if soft_from >= soft_to {
            return self.draw(glyph, shade((from + to) / 2.), pose);
        }
        let steps = ((soft_to - soft_from) / STEP).ceil().max(1.) as usize;
        let left = f32::from(self.origin.x + glyph.at.x) + pose.by.0;
        let middle = left + glyph.width / 2.;
        // On whole pixels, so no strip overlaps the next.
        let pixels = self.window.scale_factor();
        let onto =
            |x: f32| ((middle + (left + x - from - middle) * pose.scale) * pixels).round() / pixels;
        let top = f32::from(self.origin.y + glyph.at.y) - self.line_height * 1.5;
        // The first and the last step reach past the letter, whose ink may pass its own width.
        let mut cut = onto(from) - self.line_height.round();
        let mut slice = |pen: &mut Self, until: f32, alpha: f32| {
            // A mask is widened to whole pixels, so it starts a little inside its own.
            let hair = 0.25 / pixels;
            let bounds = Bounds::new(
                point(px(cut + hair), px(top)),
                size(px(until - cut - hair * 2.), px(pen.line_height * 3.)),
            );
            if until <= cut {
                return;
            }
            cut = until;
            let mask = pen.window.content_mask().intersect(&ContentMask { bounds });
            // Drawn within the mask in force, one strip at a time.
            let (origin, size, line_height, color) =
                (pen.origin, pen.size, pen.line_height, pen.color);
            pen.window.with_content_mask(Some(mask), |window| {
                Pen {
                    window,
                    origin,
                    size,
                    line_height,
                    color,
                }
                .draw(glyph, alpha, pose)
            });
        };
        if soft_from > from {
            slice(self, onto(soft_from), shade(from));
        }
        for step in 0..steps {
            let width = (soft_to - soft_from) / steps as f32;
            let x = soft_from + width * step as f32;
            let last = step + 1 == steps && soft_to >= to;
            let until = onto(x + width) + if last { self.line_height.round() } else { 0. };
            slice(self, until, shade(x + width / 2.));
        }
        if soft_to < to {
            slice(self, onto(to) + self.line_height.round(), shade(to));
        }
    }
}

impl Element for LyricText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let height = window.line_height();
        let (text, laid_out) = (self.text.clone(), self.laid_out.clone());
        let runs = [style.to_run(text.len())];
        let measure = move |known: gpui::Size<Option<Pixels>>,
                            room: gpui::Size<AvailableSpace>,
                            window: &mut Window,
                            _: &mut App| {
            let width = known.width.or(match room.width {
                AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let lines = window
                .text_system()
                .shape_text(text.clone(), size, &runs, width, None);
            // A line of a song is one line of text.
            let line = lines.ok().and_then(|lines| lines.into_iter().next());
            let taken = line.as_ref().map(|line| line.size(height));
            *laid_out.borrow_mut() = line;
            taken.unwrap_or_default()
        };
        let layout = window.request_measured_layout(Style::default(), measure);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let line = self.laid_out.borrow();
        let Some(line) = line.as_ref() else { return };
        let visible = window.content_mask().bounds;
        let height = window.line_height();
        if bounds.bottom() + height < visible.top() || bounds.top() - height > visible.bottom() {
            return;
        }
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        let look = self.look;
        let column = self.column;
        // How much of a letter is seen, for where its row is in the column.
        let seen = |glyph: &Glyph| {
            let y = bounds.top() + glyph.at.y - size * 0.35;
            column.map_or(1., |column| {
                let part = (y - column.bounds.top()) / column.bounds.size.height.max(px(1.));
                edge_opacity(part.into(), column.immersive) as f32
            }) * look.shade
        };
        let glyphs = glyphs(line, height);
        let still = Pose {
            by: (0., 0.),
            scale: 1.,
        };
        window.paint_layer(|window| {
            let mut pen = Pen {
                window,
                origin: bounds.origin,
                size,
                line_height: height.into(),
                color: look.color,
            };
            if look.glow > 0.01 {
                for glyph in glyphs.iter().filter(|glyph| !glyph.emoji) {
                    for (radius, weight) in [(2., 0.022), (4.5, 0.017), (8., 0.009)] {
                        for by in ring(radius) {
                            let alpha = weight * look.glow * seen(glyph);
                            pen.draw(glyph, alpha, Pose { by, scale: 1. });
                        }
                    }
                }
            }
            if look.blur >= 0.15 || self.words.is_empty() {
                let unsung = 1. - (1. - UNSUNG_OPACITY as f32) * look.level;
                let dim = if self.words.is_empty() { 1. } else { unsung };
                for glyph in &glyphs {
                    let alpha = seen(glyph) * dim;
                    pen.draw(glyph, softened(alpha, look.blur), still);
                    if look.blur >= 0.15 && !glyph.emoji {
                        for by in ring(look.blur * 0.75) {
                            pen.draw(glyph, softened(alpha, look.blur), Pose { by, scale: 1. });
                        }
                    }
                }
                return;
            }
            for word in &self.words {
                let word_glyphs: Vec<&Glyph> = glyphs
                    .iter()
                    .filter(|glyph| word.range.contains(&glyph.index))
                    .collect();
                pen.word(word, &word_glyphs, look, &seen);
            }
        });
    }
}

/// How opaque each of the nine copies of a softened letter is. Drawn over one another they come to
/// `alpha`, however few of them overlap.
fn softened(alpha: f32, blur: f32) -> f32 {
    if blur < 0.15 {
        alpha
    } else {
        1. - (1. - alpha.min(0.98)).powf(1. / 9.)
    }
}

impl Pen<'_> {
    fn word(&mut self, word: &Word, glyphs: &[&Glyph], look: Look, seen: &dyn Fn(&Glyph) -> f32) {
        let (Some(first), Some(last)) = (glyphs.first(), glyphs.last()) else {
            return;
        };
        let em = f32::from(self.size);
        let (now, level) = (look.position_ms, look.level);
        let progress = word.sweep.progress(now) as f32;
        let unsung = 1. - (1. - UNSUNG_OPACITY as f32) * level;
        let feather = em * FEATHER_EM as f32;
        let start = first.along;
        let width = last.along + last.width - start;
        // The light starts a feather before the word and ends one after it, so the word is wholly
        // lit exactly at its end.
        let edge = progress * (width + feather);
        let rise = em * (LIFT_EM * word.sweep.lift(now)) as f32 * level;
        // An edge moving to the right would light the last letters of a word read to the left first.
        let leftward = first.index > last.index;
        let poses: Vec<(Pose, f32)> = (0..glyphs.len())
            .map(|index| {
                let letter = word
                    .held
                    .filter(|_| !leftward)
                    .map(|held| held.letter(index, glyphs.len(), word.sweep, now));
                let (scale, more, glow) = letter.map_or((1., 0., 0.), |letter| {
                    (
                        letter.scale as f32,
                        letter.rise_em as f32,
                        letter.glow as f32,
                    )
                });
                let pose = Pose {
                    by: (0., -rise - em * more * level),
                    scale: 1. + (scale - 1.) * level,
                };
                (pose, glow * level)
            })
            .collect();
        if let Some(held) = word.held {
            // Rings that thin out as they widen, which is what a blur of the letter would be.
            let reach = em * (held.glow as f32 * 0.3 + 0.08).min(0.3);
            for (glyph, (pose, glow)) in glyphs.iter().zip(&poses) {
                for (part, weight) in [(0.25, 0.07), (0.55, 0.045), (0.9, 0.022)] {
                    for (x, y) in ring(reach * part) {
                        let by = (pose.by.0 + x, pose.by.1 + y);
                        self.draw(glyph, weight * glow * seen(glyph), Pose { by, ..*pose });
                    }
                }
            }
        }
        for (glyph, (pose, _)) in glyphs.iter().zip(&poses) {
            let alpha = seen(glyph);
            if leftward {
                self.draw(glyph, alpha * (unsung + (1. - unsung) * progress), *pose);
            } else {
                self.swept(glyph, start, (edge, feather, unsung), alpha, *pose);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_dark_before_the_light_and_wholly_lit_at_its_end() {
        let (width, feather) = (100., 24.);
        let edge = |progress: f32| progress * (width + feather);
        assert_eq!(lit(0., edge(0.), feather), 0.);
        assert_eq!(lit(width, edge(1.), feather), 1.);
        assert!(lit(20., edge(0.4), feather) > lit(40., edge(0.4), feather));
    }

    #[test]
    fn soft_copies_come_to_the_shade_asked_for() {
        assert_eq!(softened(0.3, 0.), 0.3);
        let each = softened(0.3, 2.);
        assert!((1. - (1. - each).powi(9) - 0.3).abs() < 1e-4);
    }
}

#[cfg(test)]
mod timed_text_equivalence {
    use super::matches_timed_text;
    #[test]
    fn streaming_word_match_is_exact_for_whitespace_unicode_and_split_clusters() {
        let parts = [
            "", " ", "abc", "e", "\u{301}", "א", "ع", "👩", "\u{200d}", "🚀", "🌊",
        ];
        for a in parts {
            for b in parts {
                for c in parts {
                    let words = [a, b, c];
                    let joined = words.concat();
                    for text in [
                        joined.clone(),
                        format!("{joined} "),
                        format!(" {joined}"),
                        format!("{a}{c}{b}"),
                        String::new(),
                    ] {
                        assert_eq!(matches_timed_text(&text, words.into_iter()), joined == text);
                    }
                }
            }
        }
    }
}
