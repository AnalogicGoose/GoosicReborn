//! A session-only taste card. The in-app draft is discarded on close or scope change;
//! an explicit copy is controlled by the system clipboard, not Goosic.
#[path = "taste_poster.rs"]
mod poster;
use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{Button, ButtonStyle, Space, TextField, TextRole, Theme};
use goosic_shell_support::{bridge::GUEST_PROFILE_ID, taste_card::Draft};
use gpui::{
    div, prelude::*, px, App, ClipboardItem, Context, Entity, FocusHandle, Subscription, Window,
};
use uuid::Uuid;

/// Require known account metadata and a stable active WebView profile. No identity is ever written
/// to the preview. A re-login that replaces the profile does not inherit the earlier draft.
pub(crate) fn scope(state: &ShellState) -> Option<Uuid> {
    if !state.account_metadata_available()
        || state.accounts_refreshing()
        || state.account_busy()
        || state.session_expired
        || !state.host_is_ready()
    {
        return None;
    }
    let snapshot = state.accounts.as_ref()?;
    match state.account() {
        Some(account) => {
            let id = Uuid::parse_str(&account.webkit_profile_id).ok()?;
            (id != GUEST_PROFILE_ID && id.to_string() == account.webkit_profile_id).then_some(id)
        }
        None if snapshot.active_account_id.is_none() => Some(GUEST_PROFILE_ID),
        _ => None,
    }
}

pub(super) struct Pane {
    state: Entity<ShellState>,
    draft: Draft,
    link: Entity<TextField>,
    label: Entity<TextField>,
    status: &'static str,
    poster: Option<poster::Poster>,
    revision: u64,
    preparing: bool,
    saving: bool,
    _watch: Subscription,
}

impl Pane {
    pub(super) fn new(owner: Uuid, state: Entity<ShellState>, cx: &mut Context<Self>) -> Self {
        let invalidated = scope(state.read(cx)) != Some(owner);
        let link = cx.new(|cx| {
            TextField::new(
                cx,
                "Public YouTube Music link",
                "Paste a public song or artist link",
            )
        });
        let label = cx.new(|cx| TextField::new(cx, "Your label", "Your own description"));
        let watch = cx.observe(&state, |this, _, cx| {
            this.current_scope(cx);
        });
        let draft = Draft::new(owner, scope(state.read(cx)));
        Self {
            state,
            draft,
            link,
            label,
            status: if invalidated {
                "Account changed. Reopen to start a new draft."
            } else {
                ""
            },
            poster: None,
            revision: 0,
            preparing: false,
            saving: false,
            _watch: watch,
        }
    }
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.link.read(cx).focus_handle()
    }
    fn active(&self, cx: &App) -> bool {
        self.draft.active(scope(self.state.read(cx)))
    }
    fn current_scope(&mut self, cx: &mut Context<Self>) -> Option<Uuid> {
        let current = scope(self.state.read(cx));
        if self.draft.restrict(current) {
            self.forget_image();
            for field in [&self.link, &self.label] {
                field.update(cx, |field, cx| field.set_text("", cx));
            }
            self.status = "Draft discarded because the account changed or became unavailable. Earlier copies and saved images stay outside Goosic. Reopen to start a new draft.";
            cx.notify();
        }
        current.filter(|_| self.draft.active(current))
    }
    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        let current = Some(owner);
        match self.draft.keep(
            current,
            self.link.read(cx).text(),
            self.label.read(cx).text(),
        ) {
            Ok(()) => {
                self.forget_image();
                self.status = "";
                for field in [&self.link, &self.label] {
                    field.update(cx, |field, cx| field.set_text("", cx));
                }
            }
            Err(message) => self.status = message,
        }
        cx.notify();
    }
    fn remove(&mut self, link: &str, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        self.draft.remove(Some(owner), link);
        self.forget_image();
        self.status = "";
        cx.notify();
    }
    fn show_preview(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        self.draft.show_preview(Some(owner));
        self.forget_image();
        self.status = "";
        cx.notify();
    }
    fn forget_image(&mut self) {
        self.poster = None;
        self.preparing = false;
        self.saving = false;
        self.revision = self.revision.wrapping_add(1);
    }

    fn show_image(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.preparing || self.saving || self.poster.is_some() {
            return;
        }
        let Some(labels) = self.draft.preview_labels(Some(owner)) else {
            return;
        };
        self.forget_image();
        let revision = self.revision;
        self.preparing = true;
        self.status = "Preparing your image…";
        let renderer = cx.svg_renderer();
        let job = cx
            .background_executor()
            .spawn(async move { poster::render(renderer, &labels) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.current_scope(cx) != Some(owner) || this.revision != revision {
                    return;
                }
                this.preparing = false;
                this.poster = result;
                this.status = if this.poster.is_some() {
                    ""
                } else {
                    "Couldn't draw this image. You can still copy the text card."
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_image(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.saving || self.poster.is_none() || self.draft.preview_text(Some(owner)).is_none() {
            return;
        }
        let revision = self.revision;
        let folder = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| ".".into());
        self.saving = true;
        self.status = "";
        let choice = cx.prompt_for_new_path(&folder, Some("Goosic Taste Card.png"));
        cx.spawn(async move |this, cx| {
            let destination = choice.await;
            let committed = this
                .update(cx, |this, cx| {
                    // A chooser may outlive the preview, account, or the dialog. Nothing may
                    // reach disk until the user names a file and the same preview is still present.
                    if this.current_scope(cx) != Some(owner)
                        || this.revision != revision
                        || !this.saving
                    {
                        return None;
                    }
                    match destination {
                        Ok(Ok(Some(path))) => this.poster.as_ref().map(|p| (path, p.png.clone())),
                        other => {
                            this.saving = false;
                            this.status = if matches!(other, Ok(Ok(None))) {
                                ""
                            } else {
                                "The save dialog couldn't open."
                            };
                            cx.notify();
                            None
                        }
                    }
                })
                .ok()
                .flatten();
            let Some((path, bytes)) = committed else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { poster::save_new(&path, &bytes) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.current_scope(cx) != Some(owner) || this.revision != revision {
                    return;
                }
                this.saving = false;
                this.status = result
                    .err()
                    .unwrap_or("PNG saved. Only the labels in your image preview were included.");
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if let Some(preview) = self.draft.preview_text(Some(owner)) {
            cx.write_to_clipboard(ClipboardItem::new_string(preview.into()));
            self.status = "Copied. Your system may keep or sync this text. Paste only where you want to share it.";
            cx.notify();
        }
    }
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let title = theme.text(TextRole::ShelfTitle);
        let muted = theme.colors.text_secondary;
        let active = self.active(cx);
        let current = scope(self.state.read(cx));
        let items = self.draft.picks(current).to_vec();
        let empty = items.is_empty();
        let preview = self.draft.preview_text(current).map(str::to_owned);
        let image = self.poster.as_ref().filter(|_| preview.is_some());
        div().flex().flex_col().gap(Space::S)
            .child(div().text_size(title.size).font_weight(title.weight).child("Taste Card"))
            .child(div().text_color(muted).child("Choose up to eight links you know are public and add your own descriptions. Link visibility is not checked. Goosic does not save or upload this draft; closing it discards the in-app draft."))
            .when(active, |pane| {
                pane.child(self.link.clone()).child(self.label.clone())
                    .child(Button::new("taste-card-add", "Add or update pick").style(ButtonStyle::Primary)
                        .on_click(cx.listener(|pane, _, _, cx| pane.add(cx))))
                    .child(div().id("taste-card-picks").max_h(px(135.)).overflow_y_scroll().flex().flex_col().gap(Space::S)
                        .when(items.is_empty(), |list| list.child(div().text_color(muted).child("No picks yet.")))
                        .children(items.into_iter().enumerate().map(|(index, pick)| {
                            let link = pick.link.clone();
                            div().flex().items_center().gap(Space::S)
                                .child(div().flex_1().min_w_0().flex().flex_col()
                                    .child(div().child(pick.label))
                                    .child(div().text_size(px(11.)).text_color(muted).child(pick.link)))
                                .child(Button::new(("taste-remove", index), "Remove").on_click(cx.listener(move |pane, _, _, cx| pane.remove(&link, cx))))
                        })))
                    .child(Button::new("taste-card-preview", "Preview card").disabled(empty)
                        .on_click(cx.listener(|pane, _, _, cx| pane.show_preview(cx))))
                    .when_some(preview, |pane, text| pane
                        .child(div().text_color(muted).child("Exact text to copy:"))
                        .child(div().id("taste-preview-text").max_h(px(160.)).overflow_y_scroll().text_size(px(13.)).child(text))
                        .child(div().text_color(muted).child("Your system clipboard may keep or sync copied text. Closing or changing accounts does not remove copies."))
                        .child(Button::new("taste-card-copy", "Copy card").on_click(cx.listener(|pane, _, _, cx| pane.copy(cx))))
                        .child(div().text_color(muted).child("Want an image instead? It shows only the labels you wrote, without adding the links."))
                        .when(image.is_none(), |pane| pane.child(Button::new("taste-image-preview", "Preview image")
                            .disabled(self.preparing).on_click(cx.listener(|pane, _, _, cx| pane.show_image(cx)))))
                        .when_some(image, |pane, image| pane
                            .child(div().id("taste-image-view").role(gpui::Role::Image).aria_label(image.alt.clone())
                                .child(gpui::img(image.frame.clone()).w_full().h(px((image.height as f32 / 2.1).min(260.)))))
                            .child(div().text_color(muted).child("This is the exact image to save. Closing Goosic won't remove saved files."))
                            .child(Button::new("taste-image-save", "Save PNG…").disabled(self.saving)
                                .on_click(cx.listener(|pane, _, _, cx| pane.save_image(cx))))))
            })
            .when(!self.status.is_empty(), |pane| pane.child(div().text_color(muted).child(self.status)))
    }
}
