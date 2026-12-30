//! One part of a window in another theme than the rest: an artist's page is dark over the
//! artist's own colour whatever the window's appearance (UI_DESIGN.md, the artist page).

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

use crate::tokens::Theme;

/// `child`, whose components read `theme` where they would read the window's.
pub fn themed(theme: Theme, child: impl IntoElement) -> Themed {
    Themed {
        theme,
        child: child.into_any_element(),
    }
}

pub struct Themed {
    theme: Theme,
    child: AnyElement,
}

impl Themed {
    /// Components read the global while they are drawn, so it is swapped for as long as that takes.
    fn within<R>(&mut self, cx: &mut App, draw: impl FnOnce(&mut AnyElement, &mut App) -> R) -> R {
        // Whoever asked for less motion, or less work, asked for it everywhere.
        self.theme.reduce_motion = cx.global::<Theme>().reduce_motion;
        self.theme.performance = cx.global::<Theme>().performance;
        std::mem::swap(cx.global_mut::<Theme>(), &mut self.theme);
        let result = draw(&mut self.child, cx);
        std::mem::swap(cx.global_mut::<Theme>(), &mut self.theme);
        result
    }
}

impl Element for Themed {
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
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.within(cx, |child, cx| child.request_layout(window, cx));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(cx, |child, cx| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let shade = self.theme.words_shade.clone();
        window.with_text_shade(shade, |window| {
            self.within(cx, |child, cx| child.paint(window, cx));
        });
    }
}
