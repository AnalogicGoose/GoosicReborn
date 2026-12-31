//! The bar that adjusts the page's background, over the page itself, so that each choice is seen
//! where it will stay. It opens from Home, and when a picture is dropped on the window.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    glass_surface, Button, ButtonStyle, Glass, Icon, IconButton, Segmented, Slider, Space,
    TextRole, Theme,
};
use gpui::{div, prelude::*, px, AnyElement, App, Entity, Pixels, Role};

use crate::backgrounds::{solid_for_accessibility, Backgrounds, PhotoFraming, MOST_DIM};
use crate::preferences::Preferences;

/// What may lie behind the pages, in the order the bar offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behind {
    Artwork,
    Solid,
    Photo,
}

impl Behind {
    const ALL: [Self; 3] = [Self::Artwork, Self::Solid, Self::Photo];

    fn label(self) -> &'static str {
        match self {
            Self::Artwork => "Artwork",
            Self::Solid => "Solid",
            Self::Photo => "Photo",
        }
    }

    fn now(state: &ShellState, photo: bool) -> Self {
        let artwork = state
            .settings
            .as_ref()
            .is_none_or(|settings| settings.artwork_background);
        match (photo, artwork) {
            (true, _) => Self::Photo,
            (false, true) => Self::Artwork,
            (false, false) => Self::Solid,
        }
    }
}

fn keep(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    Preferences::change(cx, change);
    cx.refresh_windows();
}

fn choose(
    behind: Behind,
    state: &Entity<ShellState>,
    backgrounds: &Entity<Backgrounds>,
    cx: &mut App,
) {
    if behind == Behind::Photo {
        if backgrounds.read(cx).has_photo() {
            keep(cx, |kept| kept.photo_background = true);
        } else {
            backgrounds.update(cx, |backgrounds, cx| backgrounds.choose(cx));
        }
        return;
    }
    // The photo is only put aside, so it can be compared with the others and come back.
    keep(cx, |kept| kept.photo_background = false);
    state.update(cx, |state, cx| {
        state.set_artwork_background(behind == Behind::Artwork);
        cx.notify();
    });
}

/// `width` is the room there is over the page, the player's own.
pub fn bar(
    state: &Entity<ShellState>,
    backgrounds: &Entity<Backgrounds>,
    width: Pixels,
    theme: &Theme,
    cx: &App,
) -> AnyElement {
    let kept = backgrounds.read(cx);
    let preferences = Preferences::get(cx);
    let photo = kept.has_photo() && preferences.photo_background;
    let now = Behind::now(state.read(cx), photo);
    let busy = kept.busy();
    let detail = theme.text(TextRole::Secondary);

    let pick = {
        let (state, backgrounds) = (state.clone(), backgrounds.clone());
        Segmented::new(
            "background-kind",
            "Background",
            Behind::ALL.map(|one| one.label().into()).to_vec(),
            Behind::ALL.iter().position(|one| *one == now).unwrap_or(0),
        )
        .on_select(move |index, _, cx| choose(Behind::ALL[index], &state, &backgrounds, cx))
    };
    let act = |run: fn(&mut Backgrounds, &mut gpui::Context<Backgrounds>)| {
        let backgrounds = backgrounds.clone();
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut App| {
            backgrounds.update(cx, |backgrounds, cx| run(backgrounds, cx))
        }
    };
    let says = kept
        .error()
        .or_else(|| busy.filter(|_| kept.adjusting()))
        .or_else(|| {
            (photo && solid_for_accessibility(theme)).then_some(
                "Your photo is hidden while Reduce transparency or Increase contrast is on.",
            )
        });

    div()
        .id("background-bar")
        .debug_selector(|| "background-bar".into())
        .role(Role::Group)
        .aria_label("Background")
        .occlude()
        .relative()
        .max_w(width)
        .p(Space::M)
        .flex()
        .flex_col()
        .gap(Space::S)
        .text_color(theme.colors.text_primary)
        .child(glass_surface(Glass::Card, theme))
        .child(
            div()
                .relative()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(Space::M)
                .child(pick)
                .when(photo, |bar| {
                    let framing = preferences.photo_framing;
                    bar.child(
                        Segmented::new(
                            "photo-framing",
                            "Photo framing",
                            vec!["Fill".into(), "Fit".into()],
                            usize::from(framing == PhotoFraming::Fit),
                        )
                        .on_select(|index, _, cx| {
                            keep(cx, |kept| {
                                kept.photo_framing = if index == 1 {
                                    PhotoFraming::Fit
                                } else {
                                    PhotoFraming::Fill
                                }
                            })
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::S)
                            .child(
                                div()
                                    .text_size(detail.size)
                                    .text_color(detail.color)
                                    .child("Dim"),
                            )
                            .child(
                                div().w(px(110.)).child(
                                    Slider::new("photo-dim", "Dim photo", kept.dim(cx) / MOST_DIM)
                                        .on_change(|to, _, cx| {
                                            keep(cx, |kept| kept.photo_dim = Some(to * MOST_DIM))
                                        }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::S)
                            .child(
                                div()
                                    .text_size(detail.size)
                                    .text_color(detail.color)
                                    .child("Blur"),
                            )
                            .child(div().w(px(110.)).child({
                                let backgrounds = backgrounds.clone();
                                Slider::new("photo-blur", "Blur photo", preferences.photo_blur)
                                    .on_change(move |to, _, cx| {
                                        keep(cx, |kept| kept.photo_blur = to);
                                        backgrounds.update(cx, |all, cx| all.soften(cx));
                                    })
                            })),
                    )
                    .child(
                        Button::new("change-photo", "Change…")
                            .disabled(busy.is_some())
                            .on_click(act(Backgrounds::choose)),
                    )
                    .child(
                        IconButton::new("remove-photo", Icon::Trash, "Remove photo")
                            .disabled(busy.is_some())
                            .on_click(act(Backgrounds::remove)),
                    )
                })
                .child(
                    Button::new("background-done", "Done")
                        .style(ButtonStyle::Primary)
                        .on_click(act(|backgrounds, cx| backgrounds.adjust(false, cx))),
                ),
        )
        .children(says.map(|says| {
            div()
                .id("background-status")
                .role(Role::Status)
                .aria_label(says)
                .relative()
                .text_center()
                .text_size(detail.size)
                .text_color(detail.color)
                .child(says)
        }))
        .into_any_element()
}
