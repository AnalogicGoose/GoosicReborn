//! The local inbox is a small form, not a read of the remote library.
use goosic_gpui::{
    local_inbox::{EditError, Store},
    state::ShellState,
};
use goosic_gpui_kit::{Button, ButtonStyle, Space, TextField, TextRole, Theme};
use goosic_shell_support::listening_inbox::{Bookmark, Inbox};
use gpui::{div, prelude::*, px, App, Context, Entity, FocusHandle, Subscription, Window};
use uuid::Uuid;

pub(super) struct Pane {
    state: Entity<ShellState>,
    scope: Uuid,
    invalidated: bool,
    store: Option<Store>,
    inbox: Option<Inbox>,
    link: Entity<TextField>,
    label: Entity<TextField>,
    note: Entity<TextField>,
    message: &'static str,
    _watch: Subscription,
}

impl Pane {
    pub(super) fn new(
        scope: Uuid,
        prefilled: Option<String>,
        state: Entity<ShellState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let current = state.read(cx).inbox_profile() == Some(scope);
        let link = cx.new(|cx| {
            TextField::new(
                cx,
                "YouTube Music link",
                "Paste a song, album or playlist link",
            )
        });
        if current {
            if let Some(prefilled) = prefilled {
                link.update(cx, |field, cx| field.set_text(prefilled, cx));
            }
        }
        let label = cx.new(|cx| TextField::new(cx, "Your label", "Your label (required)"));
        let note = cx.new(|cx| TextField::new(cx, "Your note", "Optional note"));
        let store = current.then(|| Store::profile(scope)).flatten();
        let inbox = store.as_ref().and_then(|store| store.load().ok());
        let message = if !current {
            "Account changed. Close and reopen the inbox."
        } else if inbox.is_none() {
            "Listening Inbox storage could not be read."
        } else {
            ""
        };
        let watch = cx.observe(&state, |this, state, cx| {
            if !this.invalidated && state.read(cx).inbox_profile() != Some(this.scope) {
                this.invalidated = true;
                this.store = None;
                this.inbox = None;
                this.message = "Account changed or is unavailable. Close and reopen the inbox.";
                for field in [&this.link, &this.label, &this.note] {
                    field.update(cx, |field, cx| field.set_text("", cx));
                }
                cx.notify();
            }
        });
        Self {
            state,
            scope,
            invalidated: !current,
            store,
            inbox,
            link,
            label,
            note,
            message,
            _watch: watch,
        }
    }
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.link.read(cx).focus_handle()
    }
    fn active(&self, cx: &App) -> bool {
        !self.invalidated && self.state.read(cx).inbox_profile() == Some(self.scope)
    }
    fn update_items(
        &mut self,
        edit: impl FnOnce(&mut Inbox) -> Result<(), &'static str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.active(cx) {
            return false;
        }
        let Some(store) = &self.store else {
            return false;
        };
        let next = match store.edit(edit) {
            Ok(next) => next,
            Err(EditError::Read(error)) => {
                self.message = if error.kind() == std::io::ErrorKind::WouldBlock {
                    "Another Goosic copy is using the inbox. Close and reopen to retry."
                } else {
                    "Listening Inbox storage could not be read."
                };
                self.inbox = None;
                cx.notify();
                return false;
            }
            Err(EditError::Rejected(message)) => {
                self.message = message;
                cx.notify();
                return false;
            }
            Err(EditError::Write(_)) => {
                self.message = "Listening Inbox could not be saved.";
                cx.notify();
                return false;
            }
        };
        self.inbox = Some(next);
        self.message = "";
        cx.notify();
        true
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.active(cx) {
            return;
        }
        match Bookmark::new(
            self.link.read(cx).text(),
            self.label.read(cx).text(),
            self.note.read(cx).text(),
        ) {
            Ok(item) => {
                if self.update_items(move |inbox| inbox.save(item), cx) {
                    for field in [&self.link, &self.label, &self.note] {
                        field.update(cx, |field, cx| field.set_text("", cx));
                    }
                    self.message = "Saved on this device.";
                    cx.notify();
                }
            }
            Err(message) => {
                self.message = message;
                cx.notify();
            }
        }
    }
    fn open(&self, link: &str, cx: &mut Context<Self>) {
        if self.active(cx)
            && self
                .store
                .as_ref()
                .and_then(|store| store.load().ok())
                .is_some_and(|inbox| inbox.items().iter().any(|item| item.link == link))
        {
            // Explicit user action. The default browser handles its own sign-in; this copies no
            // account or credentials and does not load or play anything in the background.
            cx.open_url(link);
        }
    }
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let title = theme.text(TextRole::ShelfTitle);
        let muted = theme.colors.text_secondary;
        let active = self.active(cx) && self.inbox.is_some();
        let items = if active {
            self.inbox.as_ref().unwrap().items().to_vec()
        } else {
            Vec::new()
        };
        let mut pane = div().flex().flex_col().gap(Space::S)
            .child(div().text_size(title.size).font_weight(title.weight).child("Listening Inbox"))
            .child(div().text_color(muted).child("Keep a music link and your own note here. Only this device and profile keep your inbox."));
        if active {
            pane = pane
                .child(self.link.clone())
                .child(self.label.clone())
                .child(self.note.clone())
                .child(
                    Button::new("inbox-save", "Save or update")
                        .style(ButtonStyle::Primary)
                        .on_click(cx.listener(|pane, _, _, cx| pane.save(cx))),
                )
                .child(
                    div()
                        .id("inbox-list")
                        .max_h(px(210.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(Space::S)
                        .when(items.is_empty(), |list| {
                            list.child(div().text_color(muted).child("Nothing saved yet."))
                        })
                        .children(items.into_iter().enumerate().map(|(index, item)| {
                            let open = item.link.clone();
                            let remove = item.link.clone();
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::S)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(div().truncate().child(item.label))
                                        .when(!item.note.is_empty(), |d| {
                                            d.child(
                                                div().text_color(muted).truncate().child(item.note),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(muted)
                                                .truncate()
                                                .child(item.link),
                                        ),
                                )
                                .child(
                                    Button::new(("inbox-open", index), "Open in browser").on_click(
                                        cx.listener(move |pane, _, _, cx| pane.open(&open, cx)),
                                    ),
                                )
                                .child(Button::new(("inbox-remove", index), "Remove").on_click(
                                    cx.listener(move |pane, _, _, cx| {
                                        pane.update_items(
                                            |inbox| {
                                                inbox.remove(&remove);
                                                Ok(())
                                            },
                                            cx,
                                        );
                                    }),
                                ))
                        })),
                );
        }
        pane.when(!self.message.is_empty(), |d| {
            d.child(div().text_color(muted).child(self.message))
        })
    }
}
