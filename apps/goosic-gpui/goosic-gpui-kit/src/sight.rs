//! What of a page is near the window. A long page builds only that much of itself: the rest is
//! empty space of the same size, so nothing moves as it comes and goes. It is what keeps a page's
//! cost, and the pictures it holds, from growing with its length.
//!
//! The kit's own list, GPUI's `uniform_list`, is a scroller of its own; these sections lie inside
//! the page's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{canvas, prelude::*, px, Bounds, IntoElement, Pixels, ScrollHandle, SharedString};

/// How far outside the window things are built, so they are there before they are seen. It is
/// also room for how far one frame scrolls, since places are known from the frame before.
const AHEAD: Pixels = px(320.);

#[derive(Default)]
struct Seen {
    page: SharedString,
    window: Pixels,
    places: HashMap<SharedString, Bounds<Pixels>>,
    shelves: HashMap<SharedString, ScrollHandle>,
}

/// How much of a section was built for this frame.
#[derive(Clone, Debug)]
pub enum Built {
    Whole,
    /// Only the room it takes.
    Nothing,
    /// These of a list's `count` lines, each `step` high.
    Lines(Range<usize>, usize, Pixels),
}

/// Remembers where a page's sections were last drawn, in the window's own coordinates.
#[derive(Clone, Default)]
pub struct Sight(Rc<RefCell<Seen>>);

impl Sight {
    /// Called for each frame. Another page forgets the last one's places.
    pub fn show(&self, page: &str, window_height: Pixels) {
        let mut seen = self.0.borrow_mut();
        if seen.page != page {
            *seen = Seen {
                page: page.to_owned().into(),
                ..Default::default()
            };
        }
        seen.window = window_height;
    }

    /// Density changed within the same page. Forget stale row heights but keep shelf
    /// scroll handles (and the main scroll handle lives in the shell).
    pub fn invalidate_measurements(&self) {
        self.0.borrow_mut().places.clear();
    }

    /// How far a shelf has scrolled, which outlives the shelf leaving the window.
    pub fn shelf(&self, key: &str) -> ScrollHandle {
        let mut seen = self.0.borrow_mut();
        seen.shelves
            .entry(key.to_owned().into())
            .or_default()
            .clone()
    }

    /// The height a section has, or had when it was last built.
    pub fn height(&self, key: &str) -> Option<Pixels> {
        let seen = self.0.borrow();
        seen.places.get(key).map(|place| place.size.height)
    }

    /// Whether to build the section `key`. One never drawn is built only if it is among the
    /// `first`, which a window opens on.
    pub fn near(&self, key: &str, first: bool) -> bool {
        let seen = self.0.borrow();
        seen.places.get(key).map_or(first, |place| {
            place.bottom() > -AHEAD && place.top() < seen.window + AHEAD
        })
    }

    /// Which of a list's `count` lines, each `step` high, to build.
    pub fn lines(&self, key: &str, count: usize, step: Pixels) -> Range<usize> {
        let seen = self.0.borrow();
        let top = seen.places.get(key).map_or(px(0.), |place| place.top());
        span(-top - AHEAD, seen.window + AHEAD * 2., count, step)
    }

    /// The first child of a section, which is `relative`: it notes where the section is. A window
    /// that sees more of it than was built is drawn again at once.
    pub fn watch(&self, key: &str, built: Built) -> impl IntoElement {
        let (sight, key) = (self.0.clone(), SharedString::from(key.to_owned()));
        canvas(
            move |bounds, window, _| {
                let mut seen = sight.borrow_mut();
                let sees = bounds.bottom() > px(0.) && bounds.top() < seen.window;
                let missing = match built {
                    Built::Lines(built, count, step) => {
                        let wanted = span(-bounds.top(), seen.window, count, step);
                        wanted.start < built.start || wanted.end > built.end
                    }
                    Built::Whole => false,
                    Built::Nothing => true,
                };
                seen.places.insert(key, bounds);
                if sees && missing {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The items, each `step` long, that the stretch of `length` from `from` touches.
pub fn span(from: Pixels, length: Pixels, count: usize, step: Pixels) -> Range<usize> {
    let step = f32::from(step).max(1.);
    let from = f32::from(from);
    let start = (from / step).floor().max(0.) as usize;
    let end = ((from + f32::from(length)) / step).ceil().max(0.) as usize;
    start.min(count)..end.clamp(start.min(count), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_window_touches_is_built() {
        // Rows of 53 in a window of 794, from the top and from row 100.
        assert_eq!(span(px(0.), px(794.), 200, px(53.)), 0..15);
        assert_eq!(span(px(5300.), px(794.), 200, px(53.)), 100..115);
        // Above the list, past its end, and a list shorter than the window.
        assert_eq!(span(px(-300.), px(400.), 200, px(53.)), 0..2);
        assert_eq!(span(px(20_000.), px(794.), 200, px(53.)), 200..200);
        assert_eq!(span(px(-900.), px(100.), 200, px(53.)), 0..0);
        assert_eq!(span(px(0.), px(794.), 4, px(53.)), 0..4);
    }

    #[test]
    fn a_page_opens_on_its_first_sections_and_then_goes_by_where_they_are() {
        let sight = Sight::default();
        sight.show("home", px(800.));
        assert!(sight.near("a", true));
        assert!(!sight.near("b", false));
        let place =
            |top: f32| Bounds::new(gpui::point(px(0.), px(top)), gpui::size(px(9.), px(200.)));
        let put =
            |key: &'static str, top| sight.0.borrow_mut().places.insert(key.into(), place(top));
        put("a", -600.);
        put("b", 1100.);
        assert!(!sight.near("a", true));
        assert!(sight.near("b", false));
        put("b", 1130.);
        assert!(!sight.near("b", false));
        assert_eq!(sight.height("b"), Some(px(200.)));
        sight.show("explore", px(800.));
        assert_eq!(sight.height("b"), None);
    }
}
