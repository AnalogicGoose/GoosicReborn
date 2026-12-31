//! Glass that opens out of what was pressed and folds back into it, and one shape of glass becoming
//! another.
//!
//! There are no stages in it. A card of glass is always some part of the way from what was pressed
//! to where it rests, and its place, its size, its corners and all it holds are that same part of
//! the way: artwork dissolves into the menu while the one's shape becomes the other's. Folding, it
//! is the same way back. The glass itself is never faded, because AppKit's cannot be: short of
//! fully opaque it does not blur, and it seems to pop out as it gets there. What it carries is.
//!
//! All of this is geometry, given how far along a spring is. What a menu holds moves with it
//! (`lens.rs`). What the pointer and the keyboard find is laid out at rest from the first frame.

use gpui::{point, px, size, Bounds, Pixels, Point};

use crate::origin::{Outline, Source};

/// How large the glass begins where there is no picture for it to begin as: too small to be seen
/// to appear.
const SEED: f32 = 4.;

/// The part of `at` between `from` and `to`, eased at both ends.
pub fn stage(at: f32, from: f32, to: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

fn between(from: Pixels, to: Pixels, at: f32) -> Pixels {
    from + (to - from) * at
}

/// What a card that rests at `rest` begins as: the picture that was pressed, or next to nothing in the
/// middle of a button, or at `point` for want of either.
pub fn begins(from: Option<&Source>, at: Point<Pixels>, rest: Bounds<Pixels>) -> Outline {
    let seed = px(SEED);
    let middle = match from {
        Some(source) if source.picture.is_some() => return source.outline,
        Some(source) => source.outline.0.center(),
        // Inside the card, however far the window's edge pushed that from the point.
        None => point(
            at.x.clamp(rest.left() + seed, rest.right() - seed),
            at.y.clamp(rest.top() + seed, rest.bottom() - seed),
        ),
    };
    (Bounds::centered_at(middle, size(seed, seed)), seed / 2.)
}

/// How far a card is from what opened it, 0, to where it rests, 1. It runs a little past that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way(pub f32);

impl Way {
    /// Whether it lies in its place and nothing of it moves.
    pub fn still(self) -> bool {
        self.0 == 1.
    }

    /// Whether a card that folds back into `from` has. A spring is long over its last points. Artwork
    /// lies still on itself for them, but a bead of glass would linger on a button.
    pub fn is_back(self, from: Option<&Source>) -> bool {
        let pictured = from.is_some_and(|from| from.picture.is_some());
        self.0 <= if pictured { 0. } else { 0.02 }
    }

    /// The part of the way, never more than all of it.
    pub fn part(self) -> f32 {
        self.0.clamp(0., 1.)
    }

    /// Where a card that rests at `rest` with corners of `radius` is on its way from `first`, and how
    /// round it is. It stays `within` the window, where it fits.
    pub fn glass(
        self,
        rest: Bounds<Pixels>,
        radius: Pixels,
        first: Outline,
        within: Bounds<Pixels>,
    ) -> Outline {
        if self.still() {
            return (rest, radius);
        }
        let ((from, corner), at) = (first, self.0.max(0.));
        let extent = size(
            between(from.size.width, rest.size.width, at),
            between(from.size.height, rest.size.height, at),
        );
        let (start, end) = (from.center(), rest.center());
        let inside = |middle: Pixels, extent: Pixels, from: Pixels, to: Pixels| {
            (middle - extent / 2.).min(to - extent).max(from)
        };
        let corners = point(
            inside(
                between(start.x, end.x, at),
                extent.width,
                within.left(),
                within.right(),
            ),
            inside(
                between(start.y, end.y, at),
                extent.height,
                within.top(),
                within.bottom(),
            ),
        );
        // How round it is, rather than its radius: a circle gives up its ends little by little.
        let share = |corner: Pixels, of: Bounds<Pixels>| {
            let half = f32::from(of.size.width.min(of.size.height)) / 2.;
            (f32::from(corner) / half.max(0.5)).min(1.)
        };
        let (first, last) = (share(corner, from), share(radius, rest));
        let round = first + (last - first) * self.part();
        (
            Bounds::new(corners, extent),
            extent.width.min(extent.height) / 2. * round,
        )
    }
}

/// One shape of glass on its way to being another: `at` of the way from the first to the second.
pub fn morphed(from: Outline, to: Outline, at: f32) -> Outline {
    let ((from, round), (to, rounded)) = (from, to);
    let origin = point(
        between(from.left(), to.left(), at),
        between(from.top(), to.top(), at),
    );
    let extent = size(
        between(from.size.width, to.size.width, at).max(px(0.)),
        between(from.size.height, to.size.height, at).max(px(0.)),
    );
    let widest = extent.width.min(extent.height) / 2.;
    let radius = between(round, rounded, at.clamp(0., 1.)).min(widest);
    (Bounds::new(origin, extent), radius)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Artwork;
    use crate::tokens::Motion;

    const RADIUS: Pixels = px(12.);

    fn rest() -> Bounds<Pixels> {
        Bounds::new(point(px(100.), px(200.)), size(px(240.), px(330.)))
    }

    fn window() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(800.)))
    }

    /// Every hundred and twentieth of a second, opening and then closing.
    fn film(first: Outline) -> Vec<(Way, Outline)> {
        let part = |motion: Motion, frame: u64| {
            let elapsed = std::time::Duration::from_micros(frame * 8_333);
            motion.progress(elapsed).unwrap_or(1.)
        };
        let opening = (0..=100).map(|frame| Way(part(Motion::Unfold, frame)));
        let closing = (0..=60).map(|frame| Way(1. - part(Motion::Fold, frame)));
        opening
            .chain(closing)
            .map(|way| (way, way.glass(rest(), RADIUS, first, window())))
            .collect()
    }

    fn beginnings() -> [Outline; 4] {
        let cover = Bounds::new(point(px(60.), px(120.)), size(px(180.), px(180.)));
        let button = Bounds::new(point(px(400.), px(560.)), size(px(40.), px(40.)));
        let picture = |radius| Source::at((cover, radius), Some(Artwork::Empty));
        let at = rest().origin;
        [
            begins(Some(&picture(px(8.))), at, rest()),
            begins(Some(&picture(px(90.))), at, rest()),
            begins(Some(&(button, px(20.)).into()), at, rest()),
            begins(None, at, rest()),
        ]
    }

    #[test]
    fn it_begins_as_the_picture_and_rests_exactly_in_its_place() {
        for first in beginnings() {
            let film = film(first);
            for at in [film[0].1, film[film.len() - 1].1] {
                assert!((at.0.left() - first.0.left()).abs() < px(0.01));
                assert!((at.0.bottom() - first.0.bottom()).abs() < px(0.01));
                assert!((at.1 - first.1).abs() < px(0.01));
            }
            let mut rested = film.iter().filter(|(way, _)| way.still()).peekable();
            assert!(rested.peek().is_some());
            assert!(rested.all(|(_, at)| *at == (rest(), RADIUS)));
        }
    }

    #[test]
    fn a_button_and_a_point_begin_as_next_to_nothing_where_they_are() {
        let [_, _, button, point_] = beginnings();
        assert_eq!(button.0.center(), point(px(420.), px(580.)));
        assert!(button.0.size.width <= px(SEED));
        for at in [
            point(px(0.), px(0.)),
            point(px(900.), px(900.)),
            rest().origin,
        ] {
            let (seed, _) = begins(None, at, rest());
            assert_eq!(seed.intersect(&rest()), seed);
        }
        assert!(rest().contains(&point_.0.center()));
    }

    #[test]
    fn no_bead_of_glass_is_left_on_a_button() {
        let cover = Source::at(beginnings()[0], Some(Artwork::Empty));
        let button = Source::from(beginnings()[2]);
        assert!(!Way(0.015).is_back(Some(&cover)) && Way(0.).is_back(Some(&cover)));
        for from in [Some(&button), None] {
            assert!(Way(0.015).is_back(from) && !Way(0.05).is_back(from));
        }
    }

    #[test]
    fn everything_is_the_same_part_of_the_way_there() {
        let first = beginnings()[0];
        let part =
            |from: Pixels, to: Pixels, at: Pixels| f32::from(at - from) / f32::from(to - from);
        for way in [0.1, 0.25, 0.5, 0.75, 0.9, 1.04].map(Way) {
            let (at, _) = way.glass(rest(), RADIUS, first, window());
            let (from, to) = (first.0, rest());
            for (from, to, at) in [
                (from.center().x, to.center().x, at.center().x),
                (from.center().y, to.center().y, at.center().y),
                (from.size.width, to.size.width, at.size.width),
                (from.size.height, to.size.height, at.size.height),
            ] {
                assert!((part(from, to, at) - way.0).abs() < 0.001);
            }
        }
    }

    #[test]
    fn it_never_jumps_leaves_the_window_or_grows_corners_it_has_no_room_for() {
        for first in beginnings() {
            let film = film(first);
            for pair in film.windows(2) {
                let ((_, (a, _)), (_, (b, _))) = (pair[0], pair[1]);
                assert!((a.left() - b.left()).abs() < px(24.), "{a:?} to {b:?}");
                assert!((a.bottom() - b.bottom()).abs() < px(24.), "{a:?} to {b:?}");
            }
            for (_, (at, round)) in film {
                assert!(at.left() >= px(-0.01) && at.right() <= window().right() + px(0.01));
                assert!(at.top() >= px(-0.01) && at.bottom() <= window().bottom() + px(0.01));
                assert!(round <= at.size.width.min(at.size.height) / 2. + px(0.01));
            }
        }
    }

    #[test]
    fn it_runs_a_little_past_its_place_and_no_further() {
        let widest = film(beginnings()[2])
            .iter()
            .map(|(_, at)| at.0.size.width)
            .max();
        let past = widest.unwrap() - rest().size.width;
        assert!(past > px(0.5) && past < px(8.), "{past:?}");
    }

    #[test]
    fn one_shape_becomes_the_other_and_back_along_the_same_way() {
        let capsule = (
            Bounds::new(point(px(8.), px(52.)), size(px(52.), px(500.))),
            px(26.),
        );
        let panel = (
            Bounds::new(point(px(8.), px(44.)), size(px(212.), px(760.))),
            px(14.),
        );
        assert_eq!(morphed(capsule, panel, 0.), capsule);
        assert_eq!(morphed(capsule, panel, 1.), panel);
        for step in -4..=104 {
            let at = step as f32 / 100.;
            let (out, back) = (
                morphed(capsule, panel, at),
                morphed(panel, capsule, 1. - at),
            );
            assert!((out.0.right() - back.0.right()).abs() < px(0.01));
            assert!((out.1 - back.1).abs() < px(0.01));
            assert!(out.1 <= out.0.size.width / 2.);
        }
    }
}
