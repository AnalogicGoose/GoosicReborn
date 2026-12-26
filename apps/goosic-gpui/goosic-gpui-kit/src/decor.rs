//! Loading placeholders and the artist page's hero header.
//!
//! Both are decoration in the sense that they carry no state of their own: a [`Skeleton`] stands
//! in for content that has not arrived, and a [`HeroHeader`] frames an artist's picture, name and
//! actions. The rules that vary with the user's settings (how strong the scrim is, whether the
//! shimmer runs) are small pure functions so they are tested without a window.

use std::time::Duration;

use gpui::{
    div, prelude::*, pulsating_between, px, Animation, AnimationExt as _, AnyElement, App,
    ElementId, Pixels, Role, SharedString, Window,
};

use crate::components::text;
use crate::tokens::{Radius, Size, Space, TextRole, Theme};

// ── Skeleton ────────────────────────────────────────────────────────────────────────────────

/// One full pulse of the shimmer.
pub const SHIMMER_PERIOD: Duration = Duration::from_millis(1200);
/// The dimmest the placeholder gets in a pulse.
pub const SHIMMER_MIN_OPACITY: f32 = 0.6;
/// The brightest the placeholder gets in a pulse.
pub const SHIMMER_MAX_OPACITY: f32 = 1.0;

/// Whether the placeholder pulses. Reduced motion leaves it as a still block.
pub fn shimmer_enabled(reduce_motion: bool) -> bool {
    !reduce_motion
}

/// The opacity of the shimmer a fraction `phase` (0 to 1) of the way through its period.
pub fn shimmer_opacity(phase: f32) -> f32 {
    pulsating_between(SHIMMER_MIN_OPACITY, SHIMMER_MAX_OPACITY)(phase)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SkeletonKind {
    Card(Pixels),
    Row,
    Text(Pixels),
    Shelf(usize),
    Cover(Pixels),
}

/// A placeholder for content that is still loading. It is announced once, as "Loading"; the
/// blocks inside it are plain shapes that assistive technology never sees.
#[derive(IntoElement)]
pub struct Skeleton {
    id: ElementId,
    kind: SkeletonKind,
}

impl Skeleton {
    /// An artwork square with a title and a subtitle line under it, at [`Size::CARD`].
    pub fn card() -> Self {
        Self::card_at(Size::CARD)
    }

    /// The same placeholder at the current workspace's card size.
    pub fn card_at(size: Pixels) -> Self {
        Self::of("skeleton-card", SkeletonKind::Card(size))
    }

    /// A list row: artwork at [`Size::ROW_ARTWORK`] and two text lines, [`Size::ROW_HEIGHT`] high.
    pub fn row() -> Self {
        Self::of("skeleton-row", SkeletonKind::Row)
    }

    /// One line of text of the given width.
    pub fn text(width: Pixels) -> Self {
        Self::of("skeleton-text", SkeletonKind::Text(width))
    }

    /// A shelf: a title bar over `count` cards.
    pub fn shelf(count: usize) -> Self {
        Self::of("skeleton-shelf", SkeletonKind::Shelf(count))
    }

    /// A page's large cover, `size` square.
    pub fn cover(size: Pixels) -> Self {
        Self::of("skeleton-cover", SkeletonKind::Cover(size))
    }

    /// Gives this placeholder a distinct identity, needed when several of one kind share a parent.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    fn of(name: &'static str, kind: SkeletonKind) -> Self {
        Self {
            id: name.into(),
            kind,
        }
    }
}

fn bar(width: Pixels, height: Pixels, theme: &Theme) -> gpui::Div {
    div()
        .w(width)
        .h(height)
        .flex_none()
        .rounded(px(4.))
        .bg(theme.colors.fill)
}

fn card_blocks(size: Pixels, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(Space::CARD_STACK_GAP)
        .w(size)
        .child(
            div()
                .size(size)
                .flex_none()
                .rounded(Radius::ARTWORK)
                .bg(theme.colors.fill),
        )
        .child(bar(size * 0.8, px(14.), theme))
        .child(bar(size * 0.5, px(12.), theme))
}

fn row_blocks(theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(Space::M)
        .w_full()
        .h(Size::ROW_HEIGHT)
        .flex_none()
        .child(
            div()
                .size(Size::ROW_ARTWORK)
                .flex_none()
                .rounded(Radius::ROW_ARTWORK)
                .bg(theme.colors.fill),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(Space::XS)
                .child(bar(px(180.), px(14.), theme))
                .child(bar(px(110.), px(12.), theme)),
        )
}

impl RenderOnce for Skeleton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let body: AnyElement = match self.kind {
            SkeletonKind::Card(size) => card_blocks(size, &theme).into_any_element(),
            SkeletonKind::Row => row_blocks(&theme).into_any_element(),
            SkeletonKind::Text(width) => bar(width, px(14.), &theme).into_any_element(),
            SkeletonKind::Cover(size) => div()
                .size(size)
                .flex_none()
                .rounded(px(10.))
                .bg(theme.colors.fill)
                .into_any_element(),
            SkeletonKind::Shelf(count) => div()
                .flex()
                .flex_col()
                .gap(Space::SHELF_TITLE_GAP)
                .child(bar(px(160.), px(20.), &theme))
                .child(
                    div()
                        .flex()
                        .gap(Space::CARD_GAP)
                        .children((0..count).map(|_| card_blocks(Size::CARD, &theme))),
                )
                .into_any_element(),
        };
        let root = div()
            .id(self.id.clone())
            .role(Role::ProgressIndicator)
            .aria_label("Loading")
            .child(body);
        if shimmer_enabled(theme.reduce_motion) {
            // Synced, so every placeholder on screen breathes together instead of out of step.
            root.with_animation(
                self.id,
                Animation::new(SHIMMER_PERIOD).repeat_synced(),
                |el, phase| el.opacity(shimmer_opacity(phase)),
            )
            .into_any_element()
        } else {
            root.into_any_element()
        }
    }
}

// ── HeroHeader ──────────────────────────────────────────────────────────────────────────────

/// An artist page's header: the name, an optional line under it and the actions, over the foot of
/// a picture that stays in place while this scrolls. Actions are added as children.
#[derive(IntoElement)]
pub struct HeroHeader {
    id: ElementId,
    name: SharedString,
    subtitle: Option<SharedString>,
    height: Pixels,
    actions: Vec<AnyElement>,
}

impl HeroHeader {
    /// `name` is both the visible heading and the header's accessible name. `height` comes from
    /// the shared rule the shell computes from the window's width.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, height: Pixels) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            subtitle: None,
            height,
            actions: Vec::new(),
        }
    }

    /// A line under the name, such as the monthly audience.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

impl ParentElement for HeroHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

impl RenderOnce for HeroHeader {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let name = self.name.clone();
        // UI_DESIGN.md: the page is drawn in the dark appearance over the artist's colour,
        // whatever the app's theme, so the hero's text is always the dark theme's.
        let on_hero = Theme::new(true);

        // The name is centred near the foot, the audience line under it, and the round
        // buttons centred under those (UI_DESIGN.md, the artist page).
        let mut content = div()
            .absolute()
            .left(px(32.))
            .right(px(32.))
            .bottom(px(30.))
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(px(10.))
            .child(
                text(TextRole::ArtistName, &on_hero)
                    .id((self.id.clone(), "name"))
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(self.name)
                    .line_clamp(2)
                    .child(name.clone()),
            );
        if let Some(subtitle) = self.subtitle {
            content = content.child(
                text(TextRole::Secondary, &on_hero)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(gpui::white().opacity(0.8))
                    .child(subtitle),
            );
        }
        if !self.actions.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(26.))
                    .pt(px(14.))
                    .children(self.actions),
            );
        }
        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(self.height)
            .flex_none()
            .role(Role::Banner)
            .aria_label(name)
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shimmer_is_off_under_reduced_motion() {
        assert!(shimmer_enabled(false));
        assert!(!shimmer_enabled(true));
    }

    #[test]
    fn shimmer_stays_between_its_bounds() {
        for step in 0..=100 {
            let opacity = shimmer_opacity(step as f32 / 100.);
            assert!(
                (SHIMMER_MIN_OPACITY - 1e-4..=SHIMMER_MAX_OPACITY + 1e-4).contains(&opacity),
                "{opacity} at step {step}"
            );
        }
    }
}
