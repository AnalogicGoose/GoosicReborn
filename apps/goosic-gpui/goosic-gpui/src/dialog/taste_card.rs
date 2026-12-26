//! A session-only taste card, filled from the listener's Liked Music and History as it opens.
//! They swap, remove or add picks, and nothing they do not save or copy leaves the device. The in-app draft is discarded on close or scope change;
//! an explicit copy is controlled by the system clipboard, not Goosic.
//!
//! The card itself is on one side, drawn again as the picks change, and what it is made from on
//! the other. It is always the exact thing that would be shared: the picture, or the text.
#[path = "taste_poster.rs"]
mod poster;
use std::{sync::Arc, time::Duration};

use goosic_gpui::state::{Heard, ShellState};
use goosic_gpui_kit::{
    Button, ButtonStyle, Heading, Icon, IconButton, Radius, Segmented, Size, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::{
    bridge::GUEST_PROFILE_ID,
    taste_card::{reference, Draft, Pick, MAX_ITEMS},
    taste_picks,
};
use gpui::{
    div, prelude::*, px, App, ClipboardItem, Context, Div, Entity, FocusHandle, Pixels,
    RenderImage, Role, SharedString, Subscription, Window,
};
use uuid::Uuid;

/// How wide the card is beside what it is made from, and over it in a narrow window.
const CARD: Pixels = px(264.);
const CARD_NARROW: Pixels = px(176.);
/// How long the first of the two lists to arrive waits for the other. The later one still adds to
/// what can be swapped in, but it never rearranges a card that is already on screen.
const PATIENCE: Duration = Duration::from_secs(3);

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

/// How far filling the card by itself has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filling {
    Reading,
    /// Filled, with what it was made from.
    Filled(&'static str),
    /// Both lists were read, and hold nothing that can go on a card.
    Nothing,
    Failed,
    Guest,
}

/// What two lists come to. `patient` while one of them may still wait for the other.
fn filling(heard: &[Heard; 2], found: usize, patient: bool) -> Filling {
    let reading = |list: &Heard| matches!(list, Heard::Reading);
    let songs = |list: &Heard| matches!(list, Heard::Known(songs) if !songs.is_empty());
    let [liked, recent] = heard;
    if (reading(liked) || reading(recent)) && (patient || found == 0) {
        return Filling::Reading;
    }
    match (songs(liked), songs(recent)) {
        _ if found == 0 && heard.contains(&Heard::Failed) => Filling::Failed,
        _ if found == 0 => Filling::Nothing,
        (true, true) => Filling::Filled("Made from your latest likes and recent listening."),
        (true, false) => Filling::Filled("Made from your latest likes."),
        _ => Filling::Filled("Made from your recent listening."),
    }
}

fn found(heard: &[Heard; 2]) -> Vec<Pick> {
    let songs = |list: &Heard| match list {
        Heard::Known(songs) => songs.clone(),
        _ => Vec::new(),
    };
    taste_picks::choose(&songs(&heard[0]), &songs(&heard[1]))
}

pub(super) struct Pane {
    state: Entity<ShellState>,
    draft: Draft,
    filling: Filling,
    /// The first list to arrive still waits for the other.
    patient: bool,
    waiting: bool,
    /// One list is still being read after the card was filled from the other.
    unfinished: bool,
    /// The fields for adding a pick by its link are open.
    by_link: bool,
    /// Holds the keyboard when the control that had it is gone.
    rest: FocusHandle,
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
            cx.observe_in(&state, window, |this, _, window, cx| {
                if this.current_scope(cx).is_some() {
                    this.listen(window, cx);
                }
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
                this.state.update(cx, |state, _| state.forget_taste());
            }),
        ];
        let draft = Draft::new(owner, scope(state.read(cx)));
        let mut pane = Self {
            state,
            draft,
            filling: Filling::Guest,
            patient: true,
            waiting: false,
            unfinished: false,
            by_link: false,
            rest: cx.focus_handle(),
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
        };
        if !invalidated {
            pane.read(cx);
        }
        pane
    }
    pub(super) fn focus(&self) -> FocusHandle {
        self.rest.clone()
    }

    /// Asks for the listener's own music. The answer arrives through the state.
    fn read(&mut self, cx: &mut Context<Self>) {
        let asked = self.state.update(cx, |state, cx| {
            let asked = state.read_taste();
            cx.notify();
            asked
        });
        self.patient = true;
        self.waiting = false;
        self.unfinished = false;
        self.filling = if asked {
            Filling::Reading
        } else {
            Filling::Guest
        };
        cx.notify();
    }

    /// Fills the card once there is enough to fill it from.
    fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let heard = self.state.read(cx).taste();
        let reading = heard.contains(&Heard::Reading);
        if self.filling != Filling::Reading {
            if self.unfinished && !reading {
                self.unfinished = false;
                let picks = found(heard);
                let current = scope(self.state.read(cx));
                self.draft.offer(current, picks, false);
                cx.notify();
            }
            return;
        }
        let picks = found(heard);
        self.filling = filling(heard, picks.len(), self.patient);
        if self.filling == Filling::Reading {
            // Something is here to fill it from, so the other list gets only so long.
            if !picks.is_empty() && !std::mem::replace(&mut self.waiting, true) {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(PATIENCE).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.waiting && this.current_scope(cx).is_some() {
                            this.patient = false;
                            this.listen(window, cx);
                        }
                    });
                })
                .detach();
            }
            return;
        }
        self.waiting = false;
        self.unfinished = reading;
        if let Some(owner) = self.current_scope(cx) {
            if !picks.is_empty() {
                self.draft.offer(Some(owner), picks, true);
                self.draw(owner, window, cx);
            }
        }
        cx.notify();
    }

    /// Puts the next of the listener's music where this pick is.
    fn swap(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.draft.swap(Some(owner), link) {
            self.problem = "";
            self.draw(owner, window, cx);
            cx.notify();
        }
    }

    fn add_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.draft.add_next(Some(owner)) {
            self.problem = "";
            self.draw(owner, window, cx);
        }
        if !self.draft.has_more(Some(owner)) || self.draft.picks(Some(owner)).len() == MAX_ITEMS {
            window.focus(&self.rest, cx);
        }
        cx.notify();
    }

    fn open_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.by_link = true;
        window.focus(&self.link.read(cx).focus_handle(), cx);
        cx.notify();
    }

    /// Whether the fields show: they were asked for, or are the only way to a card.
    fn shows_fields(&self) -> bool {
        self.by_link || !matches!(self.filling, Filling::Reading | Filling::Filled(_))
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
        self.by_link = true;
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
        window.focus(&self.rest, cx);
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
        let Some(labels) = self.draft.preview_lines(Some(owner)) else {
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
                    .unwrap_or("Image saved. It holds only the names you see on it.");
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
                .child(
                    quiet(
                        theme,
                        if self.filling == Filling::Reading {
                            "Making your card…"
                        } else {
                            "Your card appears here with your first pick."
                        },
                    )
                    .w_full(),
                )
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
                "Holds only the names. The links are left out.",
            ),
            Form::Text => (
                Button::new("taste-card-copy", "Copy Text")
                    .disabled(empty)
                    .on_click(cx.listener(|pane, _, _, cx| pane.copy(cx))),
                "Holds the names and their links. Goosic doesn't check that a link is public.",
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

    /// What there is to say, and to do, when the card did not fill itself.
    fn filled(&self, count: usize, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let words = match self.filling {
            Filling::Reading => "Looking through your likes and recent listening…",
            Filling::Failed => "Goosic couldn't read your music. Try again, or add picks by link.",
            Filling::Guest => "Sign in to YouTube Music and Goosic makes this card from your own music. Until then, add picks by link.",
            Filling::Nothing => "There isn't enough in your Liked Music and History yet. Add songs or artists by link.",
            Filling::Filled(_) if count == 0 => "Add up to eight songs or artists.",
            Filling::Filled(_) => return div(),
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(Space::M)
            .child(
                quiet(theme, words)
                    .id("taste-filling")
                    .role(Role::Status)
                    .aria_label(words),
            )
            .when(self.filling == Filling::Failed, |part| {
                part.child(
                    Button::new("taste-again", "Try Again").on_click(cx.listener(
                        |pane, _, window, cx| {
                            if pane.current_scope(cx).is_some() {
                                window.focus(&pane.rest, cx);
                                pane.read(cx);
                            }
                        },
                    )),
                )
            })
    }

    /// The two ways to put more on the card, under what is on it.
    fn more(&self, current: Option<Uuid>, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let full = self.draft.picks(current).len() == MAX_ITEMS;
        let next = !full && self.draft.has_more(current);
        div()
            .flex()
            .flex_col()
            .gap(Space::M)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(Space::S)
                    .when(next, |row| {
                        row.child(
                            Button::new("taste-next", "Add Another")
                                .icon(Icon::Plus)
                                .on_click(
                                    cx.listener(|pane, _, window, cx| pane.add_next(window, cx)),
                                ),
                        )
                    })
                    .when(!full && !self.shows_fields(), |row| {
                        row.child(
                            Button::new("taste-by-link", "Add by Link")
                                .icon(Icon::Link)
                                .on_click(
                                    cx.listener(|pane, _, window, cx| pane.open_fields(window, cx)),
                                ),
                        )
                    }),
            )
            .when(self.shows_fields(), |part| {
                part.child(self.fields(theme, cx))
            })
    }

    fn picks(&self, picks: Vec<Pick>, more: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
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
                    .when(count > 0, |head| {
                        head.child(quiet(theme, format!("{count} of {MAX_ITEMS}")))
                    }),
            )
            .child(self.filled(count, theme, cx))
            .children(picks.into_iter().enumerate().map(|(index, pick)| {
                let (link, other) = (pick.link.clone(), pick.link.clone());
                let name = SharedString::from(pick.label.clone());
                let kind = if pick.is_artist() { "Artist" } else { "Song" };
                let kind = match &pick.by {
                    Some(by) => SharedString::from(format!("{kind} · {by}")),
                    None => kind.into(),
                };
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
                            .child(quiet(theme, kind).truncate()),
                    )
                    .when(more && !pick.own, |row| {
                        row.child(
                            IconButton::new(
                                ("taste-swap", index),
                                Icon::Swap,
                                format!("Swap {name} for another"),
                            )
                            .on_click(
                                cx.listener(move |pane, _, window, cx| {
                                    pane.swap(&other, window, cx)
                                }),
                            ),
                        )
                    })
                    .when(pick.own, |row| {
                        row.child(
                            IconButton::new(
                                ("taste-edit", index),
                                Icon::Edit,
                                format!("Edit {name}"),
                            )
                            .on_click(
                                cx.listener(move |pane, _, window, cx| {
                                    pane.edit(&pick, window, cx)
                                }),
                            ),
                        )
                    })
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
        let from = match self.filling {
            Filling::Filled(from) => from,
            _ => "The music you'd like to be known for.",
        };
        let head = head.child(quiet(
            &theme,
            format!("{from} Goosic doesn't save or upload it, and closing this discards it."),
        ));
        let picks = self.draft.picks(current).to_vec();
        let text = self.draft.preview_text(current).map(str::to_owned);
        let empty = text.is_none();
        let card = self.card(if narrow { CARD_NARROW } else { CARD }, text, &theme);
        let share = self.share(empty, &theme, cx);
        let more = self.draft.has_more(current);
        let picks = self.picks(picks, more, &theme, cx).track_focus(&self.rest);
        let more = self.more(current, &theme, cx);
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
                .child(picks)
                .child(more);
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
                    .child(picks)
                    .child(more),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_shell_support::catalog::Track;

    fn songs(count: usize) -> Heard {
        let song = |at: usize| Track {
            id: format!("{at:011}"),
            title: format!("Song {at}"),
            subtitle: String::new(),
            artist: format!("Artist {at}"),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: format!("{at:011}"),
            explicit: false,
            is_video: false,
            thumbnail: None,
        };
        Heard::Known((0..count).map(song).collect())
    }

    fn after(liked: Heard, recent: Heard, patient: bool) -> Filling {
        let heard = [liked, recent];
        filling(&heard, found(&heard).len(), patient)
    }

    #[test]
    fn a_card_says_only_what_it_was_made_from() {
        let from = |filling| match filling {
            Filling::Filled(from) => from,
            other => panic!("{other:?}"),
        };
        let both = from(after(songs(2), songs(3), true));
        assert_eq!(both, "Made from your latest likes and recent listening.");
        for recent in [Heard::Failed, songs(0)] {
            let likes = from(after(songs(2), recent, true));
            assert_eq!(likes, "Made from your latest likes.");
        }
        let played = from(after(Heard::Failed, songs(2), true));
        assert_eq!(played, "Made from your recent listening.");
    }

    #[test]
    fn the_first_list_waits_only_so_long_for_the_other() {
        assert_eq!(
            after(Heard::Reading, Heard::Reading, false),
            Filling::Reading
        );
        assert_eq!(after(songs(2), Heard::Reading, true), Filling::Reading);
        assert_eq!(
            after(songs(2), Heard::Reading, false),
            Filling::Filled("Made from your latest likes.")
        );
        // With nothing yet to show, there is still something to wait for.
        assert_eq!(after(songs(0), Heard::Reading, false), Filling::Reading);
        assert_eq!(
            after(Heard::Failed, Heard::Reading, false),
            Filling::Reading
        );
    }

    #[test]
    fn no_music_is_not_the_same_as_music_that_could_not_be_read() {
        assert_eq!(after(songs(0), songs(0), true), Filling::Nothing);
        assert_eq!(after(Heard::Failed, Heard::Failed, true), Filling::Failed);
        assert_eq!(after(songs(0), Heard::Failed, true), Filling::Failed);
    }
}
