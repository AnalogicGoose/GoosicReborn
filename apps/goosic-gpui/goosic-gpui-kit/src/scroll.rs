//! A scroll container for pages and shelves, with edge fades.
//!
//! Every scroller here and in the shell is locked to its axis. Without that GPUI gives a shelf the
//! up and down of a wheel or a trackpad as sideways movement, and it slides while the page scrolls.
//!
//! Content that has scrolled away from an edge fades out under a gradient from the page
//! background, so it does not stop at a hard line. Under increased contrast the fades are
//! dropped, as UI_DESIGN.md asks. The container is a pure presentation: it keeps no state of the
//! shell's, only a [`ScrollHandle`] that the caller may share to read or set the position.

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, App, ElementId, Pixels,
    Point, Role, ScrollHandle, SharedString, Window,
};

use crate::motion::page_slides;
use crate::tokens::{Size, Space, Theme};

/// Height of a vertical fade, and width of a horizontal one.
pub const VERTICAL_FADE: Pixels = px(24.);
pub const HORIZONTAL_FADE: Pixels = px(32.);
/// How far down the title bar what has scrolled under it stays hidden, before it fades in over the
/// rest. The window's buttons and the shell's own stand above this, and no words may run through
/// them.
pub const TITLE_FADE_FROM: Pixels = px(36.);

/// Which edges have content hidden beyond them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fades {
    pub start: bool,
    pub end: bool,
}

/// Which edges fade for a scroll position along one axis. `offset` is GPUI's: zero at rest and
/// negative once scrolled; `max_offset` is how far the content can scroll (positive).
pub fn fades_for(offset: f32, max_offset: f32) -> Fades {
    // Half a point of slack so sub-pixel rests do not flicker a fade on.
    const EPS: f32 = 0.5;
    // A wheel turned past the end is only brought back as that frame is laid out, after this is
    // asked, and a page left alone since would keep the fade of a place it never scrolled to.
    let scrolled = (-offset).min(max_offset).max(0.);
    Fades {
        start: scrolled > EPS,
        end: max_offset > EPS && scrolled < max_offset - EPS,
    }
}

/// The default room under the content for the player pill floating over it.
pub fn default_bottom_inset() -> Pixels {
    player_bottom_inset(Size::PLAYER_SINGLE_ROW_MINIMUM)
}

/// Content scrolls clear of either player height plus its bottom margin and normal gap.
pub fn player_bottom_inset(available: Pixels) -> Pixels {
    Size::player_height(available) + Size::PLAYER_BOTTOM_CLEARANCE + Space::L
}

#[derive(IntoElement)]
pub struct ScrollView {
    id: ElementId,
    label: SharedString,
    horizontal: bool,
    track: Option<ScrollHandle>,
    fade_edges: bool,
    under_title_bar: bool,
    top: Pixels,
    bottom: Pixels,
    children: Vec<AnyElement>,
}

impl ScrollView {
    /// `label` names the region for a screen reader ("Home", "Search results").
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            horizontal: false,
            track: None,
            fade_edges: true,
            under_title_bar: false,
            top: px(0.),
            bottom: default_bottom_inset(),
            children: Vec::new(),
        }
    }

    /// Scroll sideways instead, for a shelf. Content insets do not apply.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self.bottom = px(0.);
        self
    }

    /// Share a handle to read or set the scroll position. Without one the view keeps its own.
    pub fn track(mut self, handle: ScrollHandle) -> Self {
        self.track = Some(handle);
        self
    }

    pub fn fade_edges(mut self, fade: bool) -> Self {
        self.fade_edges = fade;
        self
    }

    /// The page of the window: it runs up under the title bar, where whatever has scrolled there
    /// fades out before it reaches the buttons there, and it runs off the bottom edge without a fade.
    pub fn under_title_bar(mut self) -> Self {
        self.under_title_bar = true;
        self
    }

    /// Padding so the first content clears floating chrome above it (the search pill) and the
    /// last clears the player pill below. The bottom defaults to the player's height, its
    /// clearance and one step of space.
    pub fn content_insets(mut self, top: Pixels, bottom: Pixels) -> Self {
        self.top = top;
        self.bottom = bottom;
        self
    }
}

impl ParentElement for ScrollView {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let handle = match self.track {
            Some(handle) => handle,
            None => window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone(),
        };
        let background = theme.colors.background;
        let clear = background.opacity(0.);
        // Under the title bar it is not decoration: it keeps the words off the buttons.
        let show = self.fade_edges && (self.under_title_bar || !theme.increase_contrast);
        let offset: Point<Pixels> = handle.offset();
        let max = handle.max_offset();

        let content = div()
            .id(self.id)
            .role(Role::ScrollView)
            .aria_label(self.label)
            .size_full()
            .track_scroll(&handle)
            .when(self.horizontal, |d| {
                d.flex()
                    .flex_row()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
            })
            .when(!self.horizontal, |d| {
                d.overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .on_scroll(|_, _, _| page_slides())
                    .pt(self.top)
                    .pb(self.bottom)
            })
            .children(self.children);

        let mut root = div().relative().size_full().child(content);
        if show {
            if self.horizontal {
                let f = fades_for(f32::from(offset.x), f32::from(max.x));
                if f.start {
                    root = root.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(HORIZONTAL_FADE)
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(background, 0.),
                                linear_color_stop(clear, 1.),
                            )),
                    );
                }
                if f.end {
                    root = root.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(HORIZONTAL_FADE)
                            .bg(linear_gradient(
                                270.,
                                linear_color_stop(background, 0.),
                                linear_color_stop(clear, 1.),
                            )),
                    );
                }
            } else {
                let f = fades_for(f32::from(offset.y), f32::from(max.y));
                let (fade, from) = if self.under_title_bar {
                    (Size::TITLE_BAR, TITLE_FADE_FROM / Size::TITLE_BAR)
                } else {
                    (VERTICAL_FADE, 0.)
                };
                if f.start {
                    root = root.child(div().absolute().left_0().right_0().top_0().h(fade).bg(
                        linear_gradient(
                            180.,
                            linear_color_stop(background, from),
                            linear_color_stop(clear, 1.),
                        ),
                    ));
                }
                if f.end && !self.under_title_bar {
                    root = root.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(VERTICAL_FADE)
                            .bg(linear_gradient(
                                0.,
                                linear_color_stop(background, 0.),
                                linear_color_stop(clear, 1.),
                            )),
                    );
                }
            }
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        point, size, Context, Render, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
        VisualTestContext,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn at_rest_only_the_end_fades() {
        assert_eq!(
            fades_for(0., 500.),
            Fades {
                start: false,
                end: true
            }
        );
    }

    #[test]
    fn in_the_middle_both_fade() {
        assert_eq!(
            fades_for(-200., 500.),
            Fades {
                start: true,
                end: true
            }
        );
    }

    #[test]
    fn at_the_end_only_the_start_fades() {
        assert_eq!(
            fades_for(-500., 500.),
            Fades {
                start: true,
                end: false
            }
        );
    }

    #[test]
    fn content_that_fits_fades_nowhere() {
        assert_eq!(fades_for(0., 0.), Fades::default());
    }

    #[test]
    fn a_wheel_turned_past_the_end_fades_no_more_than_the_end_does() {
        assert_eq!(fades_for(-120., 0.), Fades::default());
        assert_eq!(fades_for(-620., 500.), fades_for(-500., 500.));
    }

    #[test]
    fn subpixel_rest_does_not_fade() {
        assert_eq!(fades_for(-0.2, 500.).start, false);
        assert_eq!(fades_for(-499.8, 500.).end, false);
    }

    #[test]
    fn default_bottom_inset_clears_the_player() {
        assert_eq!(f32::from(default_bottom_inset()), 64. + 12. + 16.);
    }

    #[test]
    fn bottom_inset_follows_the_player_at_its_layout_breakpoint() {
        assert_eq!(player_bottom_inset(px(539.)), px(130.));
        assert_eq!(player_bottom_inset(px(540.)), px(92.));
        for available in [452., 400., 436.] {
            assert_eq!(player_bottom_inset(px(available)), px(130.));
        }
    }

    struct Long(ScrollHandle);

    impl Render for Long {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .id("long")
                    .size_full()
                    .track_scroll(&self.0)
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .child(div().h(px(4000.))),
            )
        }
    }

    /// A page 800 points high, and a way to move two fingers on it.
    fn long(cx: &mut TestAppContext) -> (ScrollHandle, &mut VisualTestContext) {
        let handle = ScrollHandle::new();
        let kept = handle.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Long(kept));
        cx.simulate_resize(size(px(500.), px(800.)));
        (handle, cx)
    }

    fn fingers(by: f32, touch_phase: TouchPhase, cx: &mut VisualTestContext) {
        cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(200.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            touch_phase,
            ..Default::default()
        });
        std::thread::sleep(Duration::from_millis(8));
    }

    /// The numbers are an `NSScrollView`'s, 800 points high and given the same movements.
    #[gpui::test]
    fn fingers_pull_a_page_past_its_end_and_it_springs_back(cx: &mut TestAppContext) {
        let (handle, cx) = long(cx);
        fingers(0., TouchPhase::Started, cx);
        for _ in 0..31 {
            fingers(20., TouchPhase::Moved, cx);
        }
        let pulled = f32::from(handle.stretch().y);
        assert!((pulled - 42.).abs() < 2., "{pulled}");
        assert_eq!(handle.offset().y, px(0.), "the place itself never leaves");

        // Lifted over something else, it still comes back.
        std::thread::sleep(Duration::from_millis(60));
        cx.simulate_event(ScrollEvent {
            position: point(px(-50.), px(-50.)),
            touch_phase: TouchPhase::Ended,
            ..Default::default()
        });
        let lifted = Instant::now();
        let mut way = vec![pulled];
        while way.last() != Some(&0.) && lifted.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(8));
            way.push(handle.stretch().y.into());
        }
        assert!(way.is_sorted_by(|a, b| a >= b), "{way:?}");
        assert!(way.len() > 3, "it went back at once: {way:?}");
        assert_eq!(way.last(), Some(&0.));
    }

    #[gpui::test]
    fn a_fling_bounces_once_and_turns_round_freely(cx: &mut TestAppContext) {
        let (handle, cx) = long(cx);
        fingers(0., TouchPhase::Started, cx);
        fingers(-100., TouchPhase::Moved, cx);
        fingers(0., TouchPhase::Ended, cx);
        let mut furthest: f32 = 0.;
        // As far as the time since the last step makes it, so a slow machine flings as fast.
        let (thrown, mut last) = (Instant::now(), Instant::now());
        while thrown.elapsed() < Duration::from_millis(1200) {
            let now = Instant::now();
            let by = 6000. * (now - last).as_secs_f32().max(0.004);
            last = now;
            fingers(by, TouchPhase::Moved, cx);
            furthest = furthest.max(handle.stretch().y.into());
        }
        assert!((20. ..70.).contains(&furthest), "{furthest}");
        assert_eq!(handle.offset().y, px(0.));
        assert_eq!(handle.stretch().y, px(0.), "what is left of it is spent");
        fingers(-30., TouchPhase::Moved, cx);
        assert_eq!(handle.offset().y, px(-30.));
    }

    #[gpui::test]
    fn a_wheel_stops_at_the_end(cx: &mut TestAppContext) {
        let (handle, cx) = long(cx);
        cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(200.)),
            delta: ScrollDelta::Lines(point(0., 5.)),
            ..Default::default()
        });
        assert_eq!((handle.offset().y, handle.stretch().y), (px(0.), px(0.)));
    }

    /// Reduce Motion, from the system or the app, also ends a bounce that is under way.
    #[gpui::test]
    fn with_less_motion_a_page_stops_at_its_end(cx: &mut TestAppContext) {
        let theme = |less| {
            let mut theme = crate::Theme::new(true);
            theme.reduce_motion = less;
            theme
        };
        cx.update(|cx| {
            crate::init(cx);
            cx.set_global(theme(false));
        });
        let (handle, cx) = long(cx);
        fingers(0., TouchPhase::Started, cx);
        fingers(400., TouchPhase::Moved, cx);
        assert!(handle.stretch().y > px(0.));
        fingers(0., TouchPhase::Ended, cx);
        cx.update(|window, cx| {
            cx.set_global(theme(true));
            window.refresh();
        });
        cx.run_until_parked();
        assert_eq!(handle.stretch().y, px(0.), "the bounce under way");

        fingers(0., TouchPhase::Started, cx);
        fingers(-100., TouchPhase::Moved, cx);
        assert_eq!(handle.offset().y, px(-100.), "it still scrolls");
        for _ in 0..20 {
            fingers(60., TouchPhase::Moved, cx);
            assert_eq!(handle.stretch().y, px(0.));
        }
        fingers(0., TouchPhase::Ended, cx);
        fingers(60., TouchPhase::Moved, cx);
        assert_eq!((handle.offset().y, handle.stretch().y), (px(0.), px(0.)));
    }
}
