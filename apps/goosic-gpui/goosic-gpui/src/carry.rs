//! What a listener is dragging from a page to the sidebar, or along it: a song, an album, an artist
//! or a playlist. The sidebar decides what a drop means, by where it lands.

use goosic_gpui_kit::{Size, Space, Theme};
use goosic_shell_support::listen_later::Item;
use goosic_shell_support::navigation::EntityReference;
use goosic_shell_support::sidebar_pins::{Pin, PinKey, PinScope};
use gpui::{div, prelude::*, px, Context, Div, ElementId, Render, SharedString, Stateful, Window};

#[derive(Clone)]
pub struct Carried {
    pub title: SharedString,
    /// What it opens, for anything but a song.
    pub entity: Option<EntityReference>,
    /// What pinning it adds, for the account whose page it was on.
    pub pin: Option<(PinScope, Pin)>,
    pub later: Option<Item>,
    /// It was picked up from the pins, so letting go of it over a page takes it out of them.
    pub pinned: bool,
}

impl Carried {
    pub fn song(item: Item, title: &str) -> Self {
        Self {
            title: title.to_owned().into(),
            entity: None,
            pin: None,
            later: Some(item),
            pinned: false,
        }
    }

    pub fn entity(
        entity: &EntityReference,
        title: &str,
        picture: Option<&str>,
        scope: Option<&PinScope>,
        later: Option<Item>,
    ) -> Self {
        let pin = PinKey::entity(entity)
            .and_then(|key| Pin::new(key, title))
            .map(|pin| pin.with_picture(picture));
        Self {
            title: title.to_owned().into(),
            entity: Some(entity.clone()),
            pin: scope.cloned().zip(pin),
            later,
            pinned: false,
        }
    }
}

/// Where in the sidebar something was let go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landing {
    ListenLater,
    /// In a pin's place, or after the last one.
    Pins(Option<PinKey>),
}

/// Lets `element` be dragged.
pub fn carries(element: Div, id: impl Into<ElementId>, carried: Carried) -> Stateful<Div> {
    element
        .id(id.into())
        .on_drag(carried, |carried, _, _, cx| cx.new(|_| carried.clone()))
}

impl Render for Carried {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let leaves = self.pinned && window.mouse_position().x > Size::SIDEBAR_WIDTH;
        div()
            .px(Space::M)
            .py(Space::S)
            .max_w(px(240.))
            .rounded(px(8.))
            .bg(theme.colors.glass_solid)
            .border_1()
            .border_color(theme.colors.glass_border)
            .text_size(px(12.))
            .text_color(theme.colors.text_primary)
            .truncate()
            .child(if leaves {
                format!("Unpin {}", self.title).into()
            } else {
                self.title.clone()
            })
    }
}
