//! Loading placeholders and the artist page's hero header.
//!
//! Both are decoration in the sense that they carry no state of their own: a [`Skeleton`] stands
//! in for content that has not arrived, and a [`HeroHeader`] frames an artist's picture, name and
//! actions. The rules that vary with the user's settings (how strong the scrim is, whether the
//! shimmer runs) are small pure functions so they are tested without a window.

use std::time::Duration;

use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, pulsating_between, px, relative,
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, ImageSource, ObjectFit, Pixels,
    Role, SharedString, Window,
};

use crate::components::{text, Artwork};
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
    Card,
    Row,
    Text(Pixels),
    Shelf(usize),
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
        Self::of("skeleton-card", SkeletonKind::Card)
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

fn card_blocks(theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(Space::CARD_STACK_GAP)
        .w(Size::CARD)
        .child(
            div()
                .size(Size::CARD)
                .flex_none()
                .rounded(Radius::ARTWORK)
                .bg(theme.colors.fill),
        )
        .child(bar(Size::CARD * 0.8, px(14.), theme))
        .child(bar(Size::CARD * 0.5, px(12.), theme))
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
            SkeletonKind::Card => card_blocks(&theme).into_any_element(),
            SkeletonKind::Row => row_blocks(&theme).into_any_element(),
            SkeletonKind::Text(width) => bar(width, px(14.), &theme).into_any_element(),
            SkeletonKind::Shelf(count) => div()
                .flex()
                .flex_col()
                .gap(Space::SHELF_TITLE_GAP)
                .child(bar(px(160.), px(20.), &theme))
                .child(
                    div()
                        .flex()
                        .gap(Space::CARD_GAP)
                        .children((0..count).map(|_| card_blocks(&theme))),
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

/// How the scrim over the picture's foot is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrimSpec {
    /// The fraction of the hero's height, from the bottom, that the dissolve covers.
    pub coverage: f32,
    /// Opacity of the page colour at the very bottom. 1.0 means the picture ends in the page.
    pub bottom_alpha: f32,
    /// A uniform black wash over the whole picture, 0 for none.
    pub wash_alpha: f32,
}

/// The scrim for the user's settings. The WinUI hero fades the foot to the page colour from about
/// its midpoint; reduced transparency replaces that with an opaque band over its lower half and increased contrast covers
/// more of the picture and darkens the rest, so the name reads over any banner.
pub fn scrim_spec(increase_contrast: bool, reduce_transparency: bool) -> ScrimSpec {
    match (increase_contrast, reduce_transparency) {
        (_, true) => ScrimSpec {
            coverage: 0.5,
            bottom_alpha: 1.0,
            wash_alpha: 0.0,
        },
        (true, false) => ScrimSpec {
            coverage: 0.85,
            bottom_alpha: 1.0,
            wash_alpha: 0.3,
        },
        (false, false) => ScrimSpec {
            coverage: 0.6,
            bottom_alpha: 1.0,
            wash_alpha: 0.0,
        },
    }
}

/// An artist page's header: the artist's picture across the full width with the name, an optional
/// subtitle and the actions over its foot. Actions are added as children.
#[derive(IntoElement)]
pub struct HeroHeader {
    id: ElementId,
    name: SharedString,
    art: Artwork,
    subtitle: Option<SharedString>,
    height: Pixels,
    tint: Option<Hsla>,
    actions: Vec<AnyElement>,
}

impl HeroHeader {
    /// `name` is both the visible heading and the header's accessible name.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, art: Artwork) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            art,
            subtitle: None,
            height: px(400.),
            tint: None,
            actions: Vec::new(),
        }
    }

    /// A line under the name, such as the monthly audience.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// The hero's height, from the shared rule the shell computes from the window's width. The
    /// kit applies no limits of its own; the default only keeps an unconfigured hero visible.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = height;
        self
    }

    /// The colour the picture's foot dissolves into, which the shell samples from the banner. It
    /// replaces the theme's page colour under the scrim and behind the picture.
    pub fn tint(mut self, tint: Hsla) -> Self {
        self.tint = Some(tint);
        self
    }
}

impl ParentElement for HeroHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.actions.extend(elements);
    }
}

fn transparent(color: Hsla) -> Hsla {
    Hsla { a: 0., ..color }
}

fn picture(art: Artwork, theme: &Theme) -> AnyElement {
    let fill = div().absolute().top_0().left_0().size_full();
    match art {
        Artwork::Image(source) => picture_image(source),
        Artwork::Gradient { from, to, angle } => fill
            .bg(linear_gradient(
                angle,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ))
            .into_any_element(),
        Artwork::Empty => fill.bg(theme.colors.fill).into_any_element(),
    }
}

fn picture_image(source: ImageSource) -> AnyElement {
    img(source)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

impl RenderOnce for HeroHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let scrim = scrim_spec(theme.increase_contrast, theme.reduce_transparency);
        let page = self.tint.unwrap_or(theme.colors.background);
        let name = self.name.clone();
        // UI_DESIGN.md: the page is drawn in the dark appearance over the artist's colour,
        // whatever the app's theme, so the hero's text is always the dark theme's.
        let on_hero = Theme::new(true);

        // The name is centred near the foot, the audience line under it, and the round
        // buttons centred under those (UI_DESIGN.md, the artist page).
        let mut content = div()
            .absolute()
            .left(Space::GUTTER)
            .right(Space::GUTTER)
            .bottom(Space::GUTTER)
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .gap(Space::S)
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
            content = content.child(text(TextRole::PageSubtitle, &on_hero).child(subtitle));
        }
        if !self.actions.is_empty() {
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::M)
                    .mt(Space::S)
                    .children(self.actions),
            );
        }

        let mut hero = div()
            .id(self.id)
            .role(Role::Banner)
            .aria_label(name)
            .relative()
            .w_full()
            .h(self.height)
            .flex_none()
            .overflow_hidden()
            .bg(page)
            .child(picture(self.art, &theme));
        if scrim.wash_alpha > 0. {
            hero = hero.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui::black().opacity(scrim.wash_alpha)),
            );
        }
        hero.child(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .w_full()
                .h(relative(scrim.coverage))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(transparent(page), 0.),
                    linear_color_stop(page.opacity(scrim.bottom_alpha), 1.),
                )),
        )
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

    #[test]
    fn increased_contrast_scrim_is_stronger() {
        let normal = scrim_spec(false, false);
        let strong = scrim_spec(true, false);
        assert!(strong.coverage > normal.coverage);
        assert!(strong.wash_alpha > normal.wash_alpha);
        assert_eq!(normal.bottom_alpha, 1.0);
        assert_eq!(strong.bottom_alpha, 1.0);
    }

    #[test]
    fn reduced_transparency_is_an_opaque_band_without_a_wash() {
        let band = scrim_spec(false, true);
        assert_eq!(band.coverage, 0.5);
        assert_eq!(band.wash_alpha, 0.0);
        assert_eq!(scrim_spec(true, true), band);
    }

    #[test]
    fn transparent_keeps_the_hue() {
        let c = gpui::hsla(0.5, 0.4, 0.2, 1.);
        let t = transparent(c);
        assert_eq!((t.h, t.s, t.l, t.a), (0.5, 0.4, 0.2, 0.));
    }
}
