//! What a menu comes out of: the artwork or the button that was pressed.
//!
//! An [`Origin`] is shared by a control and by whoever opens a menu from it. The control marks where
//! it is each time it is drawn, and [`Origin::spot`] hands that on with the menu's place.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use gpui::{canvas, prelude::*, px, AnyElement, Bounds, Pixels, Point};

use crate::components::Artwork;

/// Where a surface is in its window, and how round its corners are.
pub type Outline = (Bounds<Pixels>, Pixels);

/// What a menu comes out of: where it is, and the picture it shows if it is one.
#[derive(Clone)]
pub struct Source {
    pub outline: Outline,
    pub picture: Option<Artwork>,
    drawn: Option<Weak<Drawn>>,
}

/// Where something is in the window now, or nothing while it is out of sight. The window holds it for
/// as long as it draws that thing, so when this is gone the thing is.
type Drawn = RefCell<Option<Source>>;

impl Source {
    /// Something at `outline` that is not asked about again.
    pub fn at(outline: Outline, picture: Option<Artwork>) -> Self {
        Self {
            outline,
            picture,
            drawn: None,
        }
    }

    /// Where it is by now, for what folds back into it: its page may have scrolled. Nothing once it is
    /// not drawn any more, or shows another picture or only a part of it.
    pub fn now(&self) -> Option<Self> {
        let Some(drawn) = &self.drawn else {
            return Some(self.clone());
        };
        let now = drawn.upgrade()?.borrow().clone()?;
        let same = match (&self.picture, &now.picture) {
            (Some(was), Some(is)) => was.is_same(is),
            (Some(_), None) => false,
            (None, _) => true,
        };
        same.then_some(now)
    }
}

impl From<Outline> for Source {
    fn from(outline: Outline) -> Self {
        Self::at(outline, None)
    }
}

/// Where something that opens a menu was last drawn.
#[derive(Clone, Default)]
pub struct Origin(Rc<RefCell<Option<Source>>>);

impl Origin {
    /// Marks the element this is put in, whose corners are `radius`. It draws nothing.
    pub fn mark(&self, radius: Pixels) -> AnyElement {
        self.mark_as(radius, None)
    }

    /// The same for an element that is all `picture`, which the menu's glass then carries.
    pub fn mark_picture(&self, picture: Artwork, radius: Pixels) -> AnyElement {
        self.mark_as(radius, Some(picture))
    }

    fn mark_as(&self, radius: Pixels, mut picture: Option<Artwork>) -> AnyElement {
        let place = self.0.clone();
        canvas(
            move |bounds, window, cx| {
                // Only what is seen of it: a cover may be half under the end of its shelf.
                let seen = bounds.intersect(&window.content_mask().bounds);
                let shown = seen.size.width > Pixels::ZERO && seen.size.height > Pixels::ZERO;
                let round = radius.min(seen.size.width / 2.).min(seen.size.height / 2.);
                let hidden = bounds.size - seen.size;
                let whole = hidden.width < px(1.) && hidden.height < px(1.);
                let source =
                    shown.then(|| Source::at((seen, round), picture.take().filter(|_| whole)));
                // Kept under the ids of the control it is in, so it is the same from frame to frame.
                let drawn = window.use_keyed_state("origin", cx, |_, _| Rc::<Drawn>::default());
                let drawn = drawn.read(cx);
                drawn.replace(source.clone());
                *place.borrow_mut() = source.map(|source| Source {
                    drawn: Some(Rc::downgrade(drawn)),
                    ..source
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    pub fn outline(&self) -> Option<Outline> {
        self.0.borrow().as_ref().map(|source| source.outline)
    }

    /// A menu's place at `at`, coming out of this.
    pub fn spot(&self, at: Point<Pixels>) -> Spot {
        Spot {
            at,
            from: self.0.borrow().clone(),
        }
    }
}

/// Where a menu opens, and what its glass comes out of. Without that, it comes out of the point.
#[derive(Clone)]
pub struct Spot {
    pub at: Point<Pixels>,
    pub from: Option<Source>,
}

impl From<Point<Pixels>> for Spot {
    fn from(at: Point<Pixels>) -> Self {
        Self { at, from: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{div, Context, Render, Window};

    struct Page {
        origin: Origin,
        top: f32,
        cover: Option<&'static str>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // As a page does: each drawing makes new ones, and an open menu has the first.
            self.origin = Origin::default();
            let cover = self.cover.map(|cover| {
                let picture = Artwork::Image(cover.into());
                div()
                    .id("card")
                    .absolute()
                    .top(px(self.top))
                    .size(px(100.))
                    .child(self.origin.mark_picture(picture, px(8.)))
            });
            div()
                .relative()
                .size(px(300.))
                .overflow_hidden()
                .children(cover)
        }
    }

    #[gpui::test]
    fn a_menu_knows_where_its_cover_is_and_when_it_has_gone(cx: &mut gpui::TestAppContext) {
        const COVER: &str = "https://example.com/a.jpg";
        let (page, cx) = cx.add_window_view(|_, _| Page {
            origin: Origin::default(),
            top: 20.,
            cover: Some(COVER),
        });
        let from = page.read_with(cx, |page, _| page.origin.spot(Point::default()).from);
        let from = from.expect("a cover");
        let mut now = |top: f32, cover: Option<&'static str>| {
            page.update(cx, |page, cx| {
                (page.top, page.cover) = (top, cover);
                cx.notify();
            });
            cx.run_until_parked();
            // A window lets go of what it no longer draws once it has drawn again.
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            from.now().map(|now| f32::from(now.outline.0.top()))
        };
        assert_eq!(now(20., Some(COVER)), Some(20.));
        assert_eq!(now(70., Some(COVER)), Some(70.), "scrolled");
        assert_eq!(now(250., Some(COVER)), None, "half out of sight");
        assert_eq!(now(900., Some(COVER)), None, "out of sight");
        assert_eq!(now(20., Some("https://example.com/b.jpg")), None, "another");
        assert_eq!(now(20., Some(COVER)), Some(20.));
        assert_eq!(now(20., None), None, "gone");
    }
}
