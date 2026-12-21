//! What Goosic asks before a change it cannot take back, and for a playlist's name.

use std::rc::Rc;

use goosic_gpui::state::ShellState;
use goosic_gpui::web_host::protocol::Privacy;
use goosic_gpui_kit::motion::appear;
use goosic_gpui_kit::{
    glass_surface, Button, ButtonStyle, Glass, Motion, Radius, Segmented, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::catalog::Track;
use gpui::{
    deferred, div, prelude::*, px, Context, Entity, FocusHandle, SharedString, Subscription, Window,
};

/// What to ask, with the id and the name it is about.
#[derive(Clone)]
pub enum Ask {
    /// The song it starts with, if one was chosen.
    NewPlaylist(Option<Box<Track>>),
    Rename(String, String),
    Delete(String, String),
    SignOut(String, String),
}

const PRIVACIES: [(Privacy, &str); 3] = [
    (Privacy::Private, "Private"),
    (Privacy::Unlisted, "Unlisted"),
    (Privacy::Public, "Public"),
];

pub struct Dialog {
    ask: Ask,
    state: Entity<ShellState>,
    field: Option<Entity<TextField>>,
    privacy: usize,
    focus: FocusHandle,
    focused: bool,
    on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    _field: Option<Subscription>,
}

impl Dialog {
    pub fn new(
        ask: Ask,
        state: Entity<ShellState>,
        on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = match &ask {
            Ask::NewPlaylist(_) => Some(String::new()),
            Ask::Rename(_, name) => Some(name.clone()),
            _ => None,
        };
        let field = name.map(|name| {
            let field = cx.new(|cx| TextField::new(cx, "Name", "Playlist name"));
            field.update(cx, |field, cx| field.set_text(name, cx));
            field
        });
        let events = field.as_ref().map(|field| {
            cx.subscribe_in(field, window, |dialog, _, event, window, cx| match event {
                TextFieldEvent::Changed(_) => cx.notify(),
                TextFieldEvent::Submitted(_) => dialog.accept(window, cx),
                TextFieldEvent::Cancelled => dialog.close(window, cx),
            })
        });
        Self {
            ask,
            state,
            field,
            privacy: 0,
            focus: cx.focus_handle(),
            focused: false,
            on_close,
            _field: events,
        }
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let close = self.on_close.clone();
        window.defer(cx, move |window, cx| close(window, cx));
    }

    fn name(&self, cx: &gpui::App) -> String {
        let field = self.field.as_ref();
        field.map_or(String::new(), |field| {
            field.read(cx).text().trim().to_owned()
        })
    }

    fn ready(&self, cx: &gpui::App) -> bool {
        self.field.is_none() || !self.name(cx).is_empty()
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let name = self.name(cx);
        let privacy = PRIVACIES[self.privacy].0;
        self.state.update(cx, |state, cx| {
            // A refusal is said by the state itself.
            let _ = match &self.ask {
                Ask::NewPlaylist(first) => state.create_playlist(&name, privacy, first.as_deref()),
                Ask::Rename(id, old) if *old == name => {
                    let _ = id;
                    Ok(())
                }
                Ask::Rename(id, _) => state.rename_playlist(id, &name),
                Ask::Delete(id, title) => state.delete_playlist(id, title),
                Ask::SignOut(id, _) => state.remove_account(id),
            };
            cx.notify();
        });
        self.close(window, cx);
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            let focus = match &self.field {
                Some(field) => field.read(cx).focus_handle(),
                None => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let (title, detail, accept): (SharedString, Option<String>, &str) = match &self.ask {
            Ask::NewPlaylist(first) => (
                "New Playlist".into(),
                first
                    .as_ref()
                    .map(|track| format!("It starts with “{}”.", track.title)),
                "Create",
            ),
            Ask::Rename(..) => ("Rename Playlist".into(), None, "Rename"),
            Ask::Delete(_, title) => (
                format!("Delete “{title}”?").into(),
                Some("It is deleted from YouTube Music too, and can't be brought back.".into()),
                "Delete",
            ),
            Ask::SignOut(_, name) => (
                format!("Sign out of {name}?").into(),
                Some(
                    "Its sign-in is deleted from this computer. Your library on YouTube Music \
                     stays as it is."
                        .into(),
                ),
                "Sign Out",
            ),
        };
        let (large, small) = (theme.text(TextRole::ShelfTitle), theme.text(TextRole::Body));
        let dialog = cx.entity().downgrade();
        let shown = appear("dialog-shown", Motion::Popup, window, cx);
        let card = div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .when_some(detail.clone(), |card, detail| card.aria_description(detail))
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(380.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, &theme))
            .child(
                div()
                    .relative()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(large.weight)
                    .child(title),
            )
            .children(detail.map(|detail| {
                div()
                    .relative()
                    .text_size(small.size)
                    .line_height(px(18.))
                    .text_color(theme.colors.text_secondary)
                    .child(detail)
            }))
            .children(
                self.field
                    .clone()
                    .map(|field| div().relative().child(field)),
            )
            .when(matches!(self.ask, Ask::NewPlaylist(_)), |card| {
                let names = PRIVACIES.iter().map(|(_, name)| (*name).into()).collect();
                card.child(
                    div().relative().flex().child(
                        Segmented::new("privacy", "Who can see this playlist", names, self.privacy)
                            .on_select(move |index, _, cx| {
                                let _ = dialog.update(cx, |dialog, cx| {
                                    dialog.privacy = index;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_end()
                    .gap(Space::S)
                    .child(
                        Button::new("cancel", "Cancel").on_click(
                            cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                        ),
                    )
                    .child(
                        Button::new("accept", accept)
                            .style(ButtonStyle::Primary)
                            .disabled(!self.ready(cx))
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.accept(window, cx)),
                            ),
                    ),
            );
        deferred(
            div()
                .id("dialog-scrim")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .opacity(shown)
                .bg(gpui::black().opacity(0.28))
                .on_key_down(
                    cx.listener(|dialog, event: &gpui::KeyDownEvent, window, cx| {
                        // Nothing under a question hears the keyboard.
                        match event.keystroke.key.as_str() {
                            "escape" => dialog.close(window, cx),
                            "enter" if dialog.focus.is_focused(window) => dialog.accept(window, cx),
                            _ => {}
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(card),
        )
        .priority(2)
    }
}
