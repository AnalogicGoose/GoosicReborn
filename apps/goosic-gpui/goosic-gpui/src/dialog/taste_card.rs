//! A session-only taste card. The in-app draft is discarded on close or scope change;
//! an explicit copy is controlled by the system clipboard, not Goosic.
//!
//! The card itself is on one side, drawn again as the picks change, and what it is made from on
//! the other. It is always the exact thing that would be shared: the picture, or the text.
#[path = "taste_poster.rs"]
mod poster;
use std::sync::Arc;

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    Button, ButtonStyle, Heading, Icon, IconButton, Radius, Segmented, Size, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::{
    bridge::GUEST_PROFILE_ID,
    taste_card::{reference, Draft, Pick, MAX_ITEMS},
};
use gpui::{
    div, prelude::*, px, App, ClipboardItem, Context, Div, Entity, FocusHandle, Pixels,
    RenderImage, Role, SharedString, Subscription, Window,
};
use uuid::Uuid;

/// How wide the card is beside what it is made from, and over it in a narrow window.
const CARD: Pixels = px(264.);
const CARD_NARROW: Pixels = px(176.);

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

/// The two things that can be shared, one shown at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Image,
    Text,
}

pub(super) struct Pane {
    state: Entity<ShellState>,
    draft: Draft,
    link: Entity<TextField>,
    label: Entity<TextField>,
    form: Form,
    /// What was wrong with a pick, said beside the fields.
    problem: &'static str,
    /// What came of the draft, or of saving or copying it.
    status: &'static str,
    /// The current card, and the only one that can be saved.
    poster: Option<poster::Poster>,
    /// The picture on screen. After an edit it is the last card, faded until the new one is drawn.
    shown: Option<Arc<RenderImage>>,
    revision: u64,
    drawing: bool,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl Pane {
    pub(super) fn new(
        owner: Uuid,
        state: Entity<ShellState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let invalidated = scope(state.read(cx)) != Some(owner);
        let link = cx.new(|cx| {
            TextField::new(
                cx,
                "Public YouTube Music link",
                "Link to a song or artist on YouTube Music",
            )
            .tab_stop()
        });
        let label = cx
            .new(|cx| TextField::new(cx, "Your label", "What it is, in your own words").tab_stop());
        let subscriptions = vec![
            cx.observe(&state, |this, _, cx| {
                this.current_scope(cx);
            }),
            // Return goes on to the words, and from them adds the pick.
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted(_) if this.label.read(cx).text().trim().is_empty() => {
                    window.focus(&this.label.read(cx).focus_handle(), cx);
                }
                TextFieldEvent::Submitted(_) => this.add(window, cx),
                // The button says whether this link is already on the card.
                _ => cx.notify(),
            }),
            cx.subscribe_in(&label, window, |this, _, event, window, cx| {
                if matches!(event, TextFieldEvent::Submitted(_)) {
                    this.add(window, cx);
                }
            }),
            cx.on_release(|this, cx| {
                if let Some(shown) = this.shown.take() {
                    cx.drop_image(shown, None);
                }
            }),
        ];
        let draft = Draft::new(owner, scope(state.read(cx)));
        Self {
            state,
            draft,
            link,
            label,
            form: Form::Image,
            problem: "",
            status: if invalidated {
                "Account changed. Reopen to start a new draft."
            } else {
                ""
            },
            poster: None,
            shown: None,
            revision: 0,
            drawing: false,
            saving: false,
            _subscriptions: subscriptions,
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
            self.show(None, cx);
            for field in [&self.link, &self.label] {
                field.update(cx, |field, cx| field.set_text("", cx));
            }
            self.problem = "";
            self.status = "Draft discarded because the account changed or became unavailable. Earlier copies and saved images stay outside Goosic. Reopen to start a new draft.";
            cx.notify();
        }
        current.filter(|_| self.draft.active(current))
    }
    /// Whether the link in the field is on the card already, so that adding it changes its words.
    fn updates(&self, cx: &App) -> bool {
        let current = scope(self.state.read(cx));
        reference(self.link.read(cx).text())
            .is_some_and(|link| self.draft.picks(current).iter().any(|p| p.link == link))
    }
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                self.problem = "";
                for field in [&self.link, &self.label] {
                    field.update(cx, |field, cx| field.set_text("", cx));
                }
                window.focus(&self.link.read(cx).focus_handle(), cx);
                self.draw(owner, window, cx);
            }
            Err(message) => self.problem = message,
        }
        cx.notify();
    }
    /// Puts a pick back in the fields, where its words can be changed.
    fn edit(&mut self, pick: &Pick, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_scope(cx).is_none() {
            return;
        }
        self.problem = "";
        for (field, text) in [(&self.link, &pick.link), (&self.label, &pick.label)] {
            field.update(cx, |field, cx| field.set_text(text.clone(), cx));
        }
        window.focus(&self.label.read(cx).focus_handle(), cx);
        cx.notify();
    }
    fn remove(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        self.draft.remove(Some(owner), link);
        self.problem = "";
        // The button that had the keyboard is gone with its row.
        window.focus(&self.link.read(cx).focus_handle(), cx);
        self.draw(owner, window, cx);
        cx.notify();
    }
    /// Nothing drawn or chosen before this can be saved any more.
    fn forget_image(&mut self) {
        self.poster = None;
        self.drawing = false;
        self.saving = false;
        self.revision = self.revision.wrapping_add(1);
    }
    fn show(&mut self, picture: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.shown, picture) {
            cx.drop_image(old, None);
        }
    }

    /// Previews the draft as it now is: its text at once, and its picture as soon as it is drawn.
    fn draw(&mut self, owner: Uuid, window: &Window, cx: &mut Context<Self>) {
        self.forget_image();
        self.status = "";
        self.draft.show_preview(Some(owner));
        let Some(labels) = self.draft.preview_labels(Some(owner)) else {
            self.show(None, cx);
            return;
        };
        self.drawing = true;
        let revision = self.revision;
        let across = (f32::from(CARD) * window.scale_factor()).round() as u32;
        let job = cx
            .background_executor()
            .spawn(async move { poster::render(&labels, across) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.current_scope(cx) != Some(owner) || this.revision != revision {
                    return;
                }
                this.drawing = false;
                this.show(result.as_ref().map(|poster| poster.preview.clone()), cx);
                if result.is_none() {
                    this.status = "Couldn't draw this image. You can still copy the text.";
                }
                this.poster = result;
                cx.notify();
            });
        })
        .detach();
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
                    .unwrap_or("Image saved. It holds only the words you see on it.");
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

/// Words under or beside a control, a line for each thought.
fn quiet(theme: &Theme, words: impl Into<SharedString>) -> Div {
    let style = theme.text(TextRole::Secondary);
    div()
        .text_size(style.size)
        .line_height(px(16.))
        .text_color(style.color)
        .child(words.into())
}

impl Pane {
    /// Exactly what would be shared, in the card's own shape.
    fn card(&self, width: Pixels, text: Option<String>, theme: &Theme) -> gpui::AnyElement {
        let sheet = div()
            .flex_none()
            .w(width)
            .h(width * (poster::HEIGHT as f32 / poster::WIDTH as f32))
            .rounded(Radius::COVER);
        let Some(text) = text else {
            return sheet
                .p(Space::L)
                .bg(theme.colors.fill)
                .flex()
                .items_end()
                .child(quiet(theme, "Your card appears here with your first pick.").w_full())
                .into_any_element();
        };
        let body = theme.text(TextRole::Secondary);
        match (self.form, &self.shown) {
            (Form::Text, _) => sheet
                .id("taste-text")
                .role(Role::Group)
                .aria_label(text.clone())
                .p(Space::L)
                .bg(theme.colors.fill)
                .overflow_y_scroll()
                .text_size(body.size)
                .line_height(px(17.))
                .child(text)
                .into_any_element(),
            (Form::Image, Some(picture)) => sheet
                .id("taste-image")
                .role(Role::Image)
                .aria_label(self.poster.as_ref().map_or_else(
                    || "Drawing your Taste Card".into(),
                    |poster| SharedString::from(poster.alt.clone()),
                ))
                .shadow_lg()
                .opacity(if self.poster.is_some() { 1. } else { 0.5 })
                .child(
                    gpui::img(picture.clone())
                        .size_full()
                        .rounded(Radius::COVER),
                )
                .into_any_element(),
            (Form::Image, None) => sheet
                .p(Space::L)
                .bg(theme.colors.fill)
                .flex()
                .items_end()
                .when(self.drawing, |sheet| {
                    sheet.child(quiet(theme, "Drawing your card…").w_full())
                })
                .into_any_element(),
        }
    }

    /// Which form to share, the one action that shares it, and what that takes with it.
    fn share(&self, empty: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let pane = cx.entity().downgrade();
        let forms = Segmented::new(
            "taste-form",
            "What to share",
            vec!["Image".into(), "Text".into()],
            (self.form == Form::Text) as usize,
        )
        .on_select(move |at, _, cx| {
            let _ = pane.update(cx, |pane, cx| {
                pane.form = [Form::Image, Form::Text][at.min(1)];
                pane.status = "";
                cx.notify();
            });
        });
        let (action, note) = match self.form {
            Form::Image => (
                Button::new("taste-image-save", "Save Image…")
                    .disabled(self.poster.is_none() || self.saving)
                    .on_click(cx.listener(|pane, _, _, cx| pane.save_image(cx))),
                "Holds only your words. The links are left out.",
            ),
            Form::Text => (
                Button::new("taste-card-copy", "Copy Text")
                    .disabled(empty)
                    .on_click(cx.listener(|pane, _, _, cx| pane.copy(cx))),
                "Holds your words and the links. Goosic doesn't check that a link is public.",
            ),
        };
        let note = if self.status.is_empty() {
            note
        } else {
            self.status
        };
        div()
            .flex()
            .flex_col()
            .gap(Space::M)
            .child(div().flex().child(forms))
            .child(action.style(ButtonStyle::Primary))
            .child(quiet(theme, note))
    }

    /// The two fields and what they add.
    fn fields(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let add = if self.updates(cx) { "Update" } else { "Add" };
        div()
            .flex()
            .flex_col()
            .gap(Space::S)
            .child(self.link.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .child(div().flex_1().min_w_0().child(self.label.clone()))
                    .child(
                        div().flex_none().child(
                            Button::new("taste-card-add", add)
                                .on_click(cx.listener(|pane, _, window, cx| pane.add(window, cx))),
                        ),
                    ),
            )
            .when(!self.problem.is_empty(), |fields| {
                fields.child(
                    quiet(theme, self.problem)
                        .id("taste-problem")
                        .role(Role::Alert)
                        .text_color(theme.colors.text_primary),
                )
            })
    }

    fn picks(&self, picks: Vec<Pick>, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let count = picks.len();
        let label = theme.text(TextRole::Body);
        div()
            .flex()
            .flex_col()
            .gap(Space::XS)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(Heading::new("taste-picks-title", "Your picks", 2))
                    .child(quiet(theme, format!("{count} of {MAX_ITEMS}"))),
            )
            .when(count == 0, |list| {
                list.child(quiet(theme, "Add up to eight songs or artists."))
            })
            .children(picks.into_iter().enumerate().map(|(index, pick)| {
                let link = pick.link.clone();
                let (name, kind) = (
                    SharedString::from(pick.label.clone()),
                    if pick.is_artist() { "Artist" } else { "Song" },
                );
                div()
                    .id(("taste-pick", index))
                    .role(Role::ListItem)
                    .aria_label(format!("{name}, {kind}"))
                    .aria_position_in_set(index + 1)
                    .aria_size_of_set(count)
                    .flex()
                    .items_center()
                    .min_h(Size::ROW_HEIGHT)
                    // The last glyph, not its button, ends where the fields do.
                    .mr(-Space::S)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(label.size)
                                    .line_height(label.line_height)
                                    .child(name.clone()),
                            )
                            .child(quiet(theme, kind)),
                    )
                    .child(
                        IconButton::new(("taste-edit", index), Icon::Edit, format!("Edit {name}"))
                            .on_click(
                                cx.listener(move |pane, _, window, cx| {
                                    pane.edit(&pick, window, cx)
                                }),
                            ),
                    )
                    .child(
                        IconButton::new(
                            ("taste-remove", index),
                            Icon::Trash,
                            format!("Remove {name}"),
                        )
                        .on_click(
                            cx.listener(move |pane, _, window, cx| pane.remove(&link, window, cx)),
                        ),
                    )
            }))
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let current = scope(self.state.read(cx));
        let narrow = window.viewport_size().width < Size::NARROW_BELOW;
        let head = div().flex().flex_col().gap(Space::XS).child(Heading::new(
            "taste-card-title",
            "Taste Card",
            1,
        ));
        if !self.active(cx) {
            return head.child(quiet(&theme, self.status));
        }
        let head = head.child(quiet(
            &theme,
            "The music you'd like to be known for. Goosic doesn't save or upload this draft, and closing it discards it.",
        ));
        let picks = self.draft.picks(current).to_vec();
        let text = self.draft.preview_text(current).map(str::to_owned);
        let empty = text.is_none();
        let card = self.card(if narrow { CARD_NARROW } else { CARD }, text, &theme);
        let share = self.share(empty, &theme, cx);
        let fields = self.fields(&theme, cx);
        let picks = self.picks(picks, &theme, cx);
        if narrow {
            // The card keeps its actions beside it, and what it is made from goes under both.
            return div()
                .flex()
                .flex_col()
                .gap(Space::XL)
                .child(head)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(Space::XL)
                        .child(card)
                        .child(share.flex_1().min_w_0()),
                )
                .child(fields)
                .child(picks);
        }
        div()
            .flex()
            .items_start()
            .gap(px(32.))
            .child(
                div()
                    .flex_none()
                    .w(CARD)
                    .flex()
                    .flex_col()
                    .gap(Space::L)
                    .child(card)
                    .child(share),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(Space::XL)
                    .child(head)
                    .child(fields)
                    .child(picks),
            )
    }
}
