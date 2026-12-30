//! What Goosic asks before a change it cannot take back, and for a playlist's name.

mod announcement;
mod archive;
mod changelog;
mod christmas;
mod stage;
pub(crate) mod taste_card;
mod who;

use std::cell::Cell;
use std::rc::Rc;

use goosic_gpui::state::{PlaylistIntent, ShellState};
use goosic_gpui::web_host::protocol::Privacy;
use goosic_gpui_kit::keys::{FocusNext, FocusPrevious};
use goosic_gpui_kit::motion::passed_by;
use goosic_gpui_kit::{
    themed, Button, ButtonStyle, Opening, Radius, Segmented, Size, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::catalog::Track;
#[cfg(target_os = "macos")]
use goosic_shell_support::update_feed::releases_page;
#[cfg(not(target_os = "macos"))]
use goosic_shell_support::update_feed::{releases_page, FeedOffer};
use goosic_shell_support::updates::UpdateChannel;
use gpui::{
    deferred, div, prelude::*, px, Bounds, Context, Entity, FocusHandle, Pixels, ScrollHandle,
    SharedString, Subscription, Window,
};

use crate::whats_new::{self, Block, ChangelogFilter, ReleaseChannel, ReleaseNotes, Section};

/// What to ask, with the id and the name it is about.
#[derive(Clone)]
pub enum Ask {
    /// The song it starts with, if one was chosen.
    NewPlaylist(
        Option<Box<Track>>,
        Option<goosic_gpui::state::PlaylistIntent>,
    ),
    Rename(String, String),
    Delete(String, String),
    SignOut(String, String),
    WhatsNew,
    Changelog,
    /// Goosic's own greeting, over the whole window.
    Christmas,
    /// Something the owner has to say (announcements.rs).
    Announcement(Box<goosic_shell_support::announcements::Announcement>),
    TasteCard(uuid::Uuid),
    /// Which account to listen with.
    Who,
    #[cfg(not(target_os = "macos"))]
    Update(FeedOffer),
}

#[cfg(test)]
mod playlist_intent_tests {
    use super::*;
    use goosic_gpui::state::Order;
    use goosic_gpui::web_host::protocol::{Change, Command, Engine, Event};
    use goosic_protocol::{AccountSummary, AccountsSnapshot};
    use gpui::TestAppContext;

    fn account(renewed: bool) -> AccountsSnapshot {
        let id = if renewed { "second" } else { "first" };
        AccountsSnapshot {
            active_account_id: Some(id.into()),
            epoch: if renewed { 2 } else { 1 },
            accounts: vec![AccountSummary {
                id: id.into(),
                webkit_profile_id: if renewed {
                    "33333333-3333-4333-8333-333333333333".into()
                } else {
                    "22222222-2222-4222-8222-222222222222".into()
                },
                display_name: id.into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        }
    }

    #[gpui::test]
    fn playlist_intent_dialog_stale_account_refuses_the_text_entry_submit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            state.accounts = Some(account(false));
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
        });
        let intent = state
            .read_with(cx, |state, _| state.playlist_intent())
            .unwrap();
        let (dialog, cx) = cx.add_window_view(|window, cx| {
            Dialog::new(
                Ask::NewPlaylist(None, Some(intent)),
                state.clone(),
                Rc::new(|_, _| {}),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("m i n e");
        cx.run_until_parked();
        assert!(dialog.read_with(cx, |dialog, cx| dialog.ready(cx)));
        state.update(cx, |state, cx| {
            state.accounts = Some(account(true));
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!dialog.read_with(cx, |dialog, cx| dialog.ready(cx)));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!state.update(cx, |state, _| state.take_orders().iter().any(
            |order| matches!(
                order,
                Order::Host(Command::Change {
                    change: Change::CreatePlaylist { .. },
                    ..
                })
            )
        )));
    }
    #[gpui::test]
    fn rename_and_delete_require_the_original_owned_playlist_account(cx: &mut TestAppContext) {
        use goosic_gpui::state::Playlists;
        use goosic_gpui::web_host::protocol::OwnPlaylist;
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let playlist = || OwnPlaylist {
            id: "PL_fixture".into(),
            title: "Mine".into(),
            subtitle: String::new(),
            thumbnail: None,
        };
        for rename in [true, false] {
            for changed in [true, false] {
                let state = cx.new(|_| ShellState::default());
                state.update(cx, |state, _| {
                    state.accounts = Some(account(false));
                    state.hear(Event::Ready {
                        engine: Engine::WKWebView,
                    });
                    state.library.playlists_are = Playlists::Known;
                    state.library.playlists = vec![playlist()];
                    state.take_orders();
                });
                let ask = if rename {
                    Ask::Rename("PL_fixture".into(), "Mine".into())
                } else {
                    Ask::Delete("PL_fixture".into(), "Mine".into())
                };
                let (dialog, view) = cx.add_window_view(|window, cx| {
                    Dialog::new(ask, state.clone(), Rc::new(|_, _| {}), window, cx)
                });
                view.run_until_parked();
                dialog.update(view, |dialog, cx| {
                    if let Some(field) = &dialog.field {
                        field.update(cx, |field, cx| field.set_text("Renamed", cx));
                    }
                });
                assert!(dialog.read_with(view, |dialog, cx| dialog.edit_ready(state.read(cx))));
                if changed {
                    state.update(view, |state, cx| {
                        state.accounts = Some(account(true));
                        state.hear(Event::Ready {
                            engine: Engine::WKWebView,
                        });
                        // Even if the new scope still offers this same playlist ID,
                        // the earlier confirmation must not authorize it.
                        state.library.playlists_are = Playlists::Known;
                        state.library.playlists = vec![playlist()];
                        state.take_orders();
                        cx.notify();
                    });
                    view.run_until_parked();
                    assert!(state.read_with(view, |state, _| {
                        state.playlist_intent().is_some()
                            && crate::sidebar::own(state, "PL_fixture")
                    }));
                    assert!(!dialog.read_with(view, |dialog, cx| dialog.edit_ready(state.read(cx))));
                }

                // Invoke the dialog's real confirmation path; this fixture has no web host.
                dialog.update_in(view, |dialog, window, cx| dialog.accept(window, cx));
                view.run_until_parked();
                let commands = state.update(view, |state, _| {
                    state
                        .take_orders()
                        .into_iter()
                        .filter_map(|order| match order {
                            Order::Host(Command::Change { change, .. }) => Some(change),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                });
                if changed {
                    assert!(commands.is_empty(), "a stale mutation was sent");
                } else if rename {
                    assert!(matches!(
                        commands.as_slice(),
                        [Change::RenamePlaylist { playlist_id, title }]
                            if playlist_id == "PL_fixture" && title == "Renamed"
                    ));
                } else {
                    assert!(matches!(
                        commands.as_slice(),
                        [Change::DeletePlaylist { playlist_id }] if playlist_id == "PL_fixture"
                    ));
                }
                view.update(|window, _| window.remove_window());
            }
        }
    }
}

const PRIVACIES: [(Privacy, &str); 3] = [
    (Privacy::Private, "Private"),
    (Privacy::Unlisted, "Unlisted"),
    (Privacy::Public, "Public"),
];

pub struct Dialog {
    ask: Ask,
    /// A destructive/editing question belongs to the verified owner that opened it.
    edit_intent: Option<PlaylistIntent>,
    state: Entity<ShellState>,
    field: Option<Entity<TextField>>,
    privacy: usize,
    scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    archive: Option<archive::Archive>,
    taste_card: Option<Entity<taste_card::Pane>>,
    stage: crate::bleed::Bleed,
    greeting: Option<christmas::Greeting>,
    /// The notes the greeting was opened from, which come back after it.
    notes_after: Option<Ask>,
    /// Where the notes' own button is, once it has been drawn.
    offer: Rc<Cell<Option<Bounds<Pixels>>>>,
    archive_nav_focus: FocusHandle,
    archive_filter_focus: FocusHandle,
    archive_reader_focus: FocusHandle,
    focus: FocusHandle,
    focused: bool,
    /// Where it was asked for with the pointer, which it opens out of.
    from: Option<gpui::Point<Pixels>>,
    /// It has been closed, and is seen leaving.
    left: bool,
    /// It was given the keyboard back, in the middle of whatever was being typed.
    handed_back: bool,
    on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    _subscriptions: Vec<Subscription>,
}

fn default_channel(state: &ShellState) -> UpdateChannel {
    state
        .settings
        .as_ref()
        .map(|s| UpdateChannel::parse(&s.update_channel))
        .unwrap_or_else(|| {
            if option_env!("GOOSIC_VERSION").is_some_and(|v| v.contains("-beta.")) {
                UpdateChannel::Experimental
            } else {
                UpdateChannel::Stable
            }
        })
}

fn channel_badge(channel: ReleaseChannel, theme: &Theme) -> impl IntoElement {
    let (bg, fg) = match channel {
        ReleaseChannel::Experimental => (theme.colors.fill_strong, theme.colors.text_primary),
        ReleaseChannel::Stable => (theme.colors.fill, theme.colors.text_secondary),
    };
    div()
        .flex_none()
        .px(px(10.))
        .py(px(3.))
        .rounded_full()
        .bg(bg)
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(channel.label())
}

fn note_block(index: usize, block: &Block, theme: &Theme) -> gpui::Div {
    let body = theme.text(TextRole::Body);
    let text =
        div()
            .text_size(body.size)
            .line_height(px(20.))
            .text_color(if theme.increase_contrast {
                theme.colors.text_primary
            } else {
                theme.colors.text_secondary
            });
    match block {
        Block::Paragraph(paragraph) => {
            text.child(gpui::text!(id = ("release-body", index), paragraph.clone()))
        }
        // A hanging bullet, so a wrapped line lines up with the words above it.
        Block::Bullet(item) => div()
            .flex()
            .gap(Space::S)
            .child(
                div()
                    .flex_none()
                    .w(px(10.))
                    .text_size(body.size)
                    .line_height(px(20.))
                    .text_color(theme.colors.text_secondary)
                    .child("•"),
            )
            .child(
                text.flex_1()
                    .min_w_0()
                    .child(gpui::text!(id = ("release-body", index), item.clone())),
            ),
    }
}

/// What a change offers to show, under its notes.
type Offer<'a> = &'a dyn Fn(&Section) -> Option<gpui::Div>;

fn release_sections(
    notes: &ReleaseNotes,
    offer: Offer,
    theme: &Theme,
) -> Vec<gpui::Stateful<gpui::Div>> {
    let body = theme.text(TextRole::Body);
    let line = px(20.);
    notes
        .sections
        .iter()
        .enumerate()
        .map(|(section_index, section)| {
            div()
                .id(("release-section", section_index))
                .flex()
                .flex_col()
                .gap(Space::XS)
                .child(
                    div()
                        .text_size(body.size)
                        .line_height(line)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.colors.text_primary)
                        .child(gpui::text!(
                            id = "release-section-heading",
                            section.title.clone()
                        )),
                )
                .children(
                    section
                        .blocks
                        .iter()
                        .enumerate()
                        .map(|(index, block)| note_block(index, block, theme)),
                )
                .children(offer(section))
        })
        .collect()
}

impl Dialog {
    pub fn new(
        ask: Ask,
        state: Entity<ShellState>,
        on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ask = match ask {
            // A create-from-Library has no song menu to supply its originating account.
            Ask::NewPlaylist(None, None) => {
                Ask::NewPlaylist(None, state.read(cx).playlist_intent())
            }
            ask => ask,
        };
        let edit_intent = match &ask {
            Ask::Rename(id, _) | Ask::Delete(id, _)
                if state.read(cx).sidebar_pin_scope().is_some()
                    && crate::sidebar::own(state.read(cx), id) =>
            {
                state.read(cx).playlist_intent()
            }
            _ => None,
        };
        let name = match &ask {
            Ask::NewPlaylist(..) => Some(String::new()),
            Ask::Rename(_, name) => Some(name.clone()),
            _ => None,
        };
        let field = name.map(|name| {
            let field = cx.new(|cx| TextField::new(cx, "Name", "Playlist name"));
            field.update(cx, |field, cx| field.set_text(name, cx));
            field
        });
        let mut subscriptions = Vec::new();
        if matches!(ask, Ask::NewPlaylist(..) | Ask::Who) {
            subscriptions.push(cx.observe(&state, |_, _, cx| cx.notify()));
        }
        if matches!(ask, Ask::Rename(..) | Ask::Delete(..)) {
            subscriptions.push(cx.observe(&state, |dialog, state, cx| {
                if !dialog.edit_ready(state.read(cx)) {
                    // A later return to this account must not revive the old confirmation.
                    dialog.edit_intent = None;
                }
            }));
        }
        if let Some(field) = &field {
            subscriptions.push(
                cx.subscribe_in(field, window, |dialog, _, event, window, cx| match event {
                    TextFieldEvent::Changed(_) => cx.notify(),
                    TextFieldEvent::Submitted(_) => dialog.accept(window, cx),
                    TextFieldEvent::Cancelled => dialog.close(window, cx),
                }),
            );
        }
        if matches!(ask, Ask::WhatsNew | Ask::Changelog) && state.read(cx).settings.is_none() {
            // Apply the saved channel once when it first arrives. Playback updates must not
            // reset the release a person is reading or override a filter they picked meanwhile.
            let mut waiting = true;
            subscriptions.push(cx.observe(&state, move |dialog, state, cx| {
                if !waiting {
                    return;
                }
                if let Some(settings) = state.read(cx).settings.as_ref() {
                    waiting = false;
                    if let Some(archive) = &mut dialog.archive {
                        let filter = ChangelogFilter::default_for(UpdateChannel::parse(
                            &settings.update_channel,
                        ));
                        if archive.channel_arrived(filter) {
                            dialog.reset_archive_scroll();
                        }
                    }
                    cx.notify();
                }
            }));
        }
        #[cfg(not(target_os = "macos"))]
        if matches!(ask, Ask::Update(_)) {
            subscriptions.push(cx.observe_global::<crate::updater::Updates>(|_, cx| cx.notify()));
        }
        let archive = matches!(ask, Ask::Changelog).then(|| {
            archive::Archive::new(
                ChangelogFilter::default_for(default_channel(state.read(cx))),
                None,
            )
        });
        let greeting = matches!(ask, Ask::Christmas).then(Default::default);
        let taste_card = if let Ask::TasteCard(owner) = &ask {
            Some(cx.new(|cx| taste_card::Pane::new(*owner, state.clone(), window, cx)))
        } else {
            None
        };
        let nav_scroll = ScrollHandle::new();
        if let Some(a) = &archive {
            nav_scroll.scroll_to_item(changelog::row_of(a.selected));
        }
        Self {
            ask,
            edit_intent,
            state,
            field,
            privacy: 0,
            scroll: ScrollHandle::new(),
            nav_scroll,
            archive,
            taste_card,
            stage: Default::default(),
            greeting,
            notes_after: None,
            offer: Default::default(),
            archive_nav_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            archive_filter_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            archive_reader_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            focus: cx.focus_handle(),
            focused: false,
            from: None,
            left: false,
            handed_back: false,
            on_close,
            _subscriptions: subscriptions,
        }
    }

    /// Gives the keyboard to the question itself, when what had it inside is gone.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.handed_back = true;
        window.focus(&self.focus, cx);
    }

    /// A modal shares the window's tab map, but only its own live controls may receive Tab.
    /// Step within the map until a descendant is found; if there are none, keep the dialog root.
    /// GPUI renders after this dispatch, so no underlying control is acted upon en route.
    fn move_focus(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut seen = Vec::new();
        loop {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if self.focus.contains_focused(window, cx) {
                return;
            }
            let Some(at) = window.focused(cx) else {
                break;
            };
            if seen.contains(&at) {
                break;
            }
            seen.push(at);
        }
        window.focus(&self.focus, cx);
    }

    #[cfg(test)]
    pub(crate) fn taste_picks(&self, cx: &gpui::App) -> Vec<String> {
        let pane = self.taste_card.as_ref().expect("a Taste Card");
        pane.read(cx).links(cx)
    }

    #[cfg(test)]
    pub(crate) fn ask(&self) -> &Ask {
        &self.ask
    }

    /// The Changelog, open on one release.
    #[cfg(test)]
    pub(crate) fn read_release(&mut self, version: &str, cx: &mut Context<Self>) {
        self.archive = Some(archive::Archive::new(ChangelogFilter::All, Some(version)));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn contains_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Whether Return with nothing in focus answers yes. What takes something away stops
    /// listening for it once the keyboard was handed back: that Return may have been meant for
    /// what is gone. Its buttons and Escape still answer.
    fn takes_return(&self) -> bool {
        !(self.handed_back && matches!(self.ask, Ask::Delete(..) | Ask::SignOut(..)))
    }

    pub fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.left {
            return;
        }
        let close = self.on_close.clone();
        window.defer(cx, move |window, cx| close(window, cx));
    }

    /// Whether it is seen leaving once it is closed. The greeting has left by then in its own way.
    pub fn sinks(&self) -> bool {
        !matches!(self.ask, Ask::Christmas)
    }

    /// Where it was asked for with the pointer. Without that it opens out of its own middle.
    pub fn opens_from(&mut self, at: Option<gpui::Point<Pixels>>) {
        self.from = at;
    }

    /// Nothing in it answers any more, and it goes back into where it came from.
    pub fn sink(&mut self, cx: &mut Context<Self>) {
        self.left = true;
        cx.notify();
    }

    /// Lets go of its pictures, which would stay in the window's memory after it.
    pub fn rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.rest(window, cx);
        if let Some(greeting) = &mut self.greeting {
            greeting.rest(window, cx);
        }
    }

    fn name(&self, cx: &gpui::App) -> String {
        let field = self.field.as_ref();
        field.map_or(String::new(), |field| {
            field.read(cx).text().trim().to_owned()
        })
    }

    fn ready(&self, cx: &gpui::App) -> bool {
        (self.field.is_none() || !self.name(cx).is_empty()) && self.playlist_ready(cx)
    }

    fn playlist_ready(&self, cx: &gpui::App) -> bool {
        match &self.ask {
            Ask::NewPlaylist(_, intent) => intent
                .as_ref()
                .is_some_and(|intent| self.state.read(cx).playlist_intent_live(intent)),
            _ => true,
        }
    }

    fn edit_ready(&self, state: &ShellState) -> bool {
        match &self.ask {
            Ask::Rename(id, _) | Ask::Delete(id, _) => {
                self.edit_intent
                    .as_ref()
                    .is_some_and(|intent| state.playlist_intent_live(intent))
                    && state.sidebar_pin_scope().is_some()
                    && crate::sidebar::own(state, id)
            }
            _ => true,
        }
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) || self.leave(cx) {
            return;
        }
        if !self.edit_ready(self.state.read(cx)) {
            self.state.update(cx, |state, cx| {
                state.say("The account or playlist changed. Open the playlist action again.");
                cx.notify();
            });
            self.close(window, cx);
            return;
        }
        let name = self.name(cx);
        let privacy = PRIVACIES[self.privacy].0;
        match &self.ask {
            Ask::WhatsNew
            | Ask::Changelog
            | Ask::Christmas
            | Ask::Announcement(..)
            | Ask::TasteCard(..)
            | Ask::Who => {}
            #[cfg(not(target_os = "macos"))]
            Ask::Update(_) => {}
            _ => {
                self.state.update(cx, |state, cx| {
                    // A refusal is said by the state itself.
                    let _ = match &self.ask {
                        Ask::NewPlaylist(first, intent) => state.create_playlist_for(
                            intent.as_ref(),
                            &name,
                            privacy,
                            first.as_deref(),
                        ),
                        Ask::Rename(id, old) if *old == name => {
                            let _ = id;
                            Ok(())
                        }
                        Ask::Rename(id, _) => state.rename_playlist(id, &name),
                        Ask::Delete(id, title) => state.delete_playlist(id, title),
                        Ask::SignOut(id, _) => state.remove_account(id),
                        Ask::WhatsNew
                        | Ask::Changelog
                        | Ask::Christmas
                        | Ask::Announcement(..)
                        | Ask::TasteCard(..)
                        | Ask::Who => Ok(()),
                        #[cfg(not(target_os = "macos"))]
                        Ask::Update(_) => Ok(()),
                    };
                    cx.notify();
                });
            }
        }
        self.close(window, cx);
    }

    /// The greeting fades before it goes. Every other question is gone at once.
    fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(greeting) = &mut self.greeting else {
            return false;
        };
        greeting.leave();
        cx.notify();
        true
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave(cx) {
            return;
        }
        #[cfg(not(target_os = "macos"))]
        if let Ask::Update(offer) = &self.ask {
            crate::updater::Updates::dismiss_prompt(offer.build, cx);
        }
        self.close(window, cx);
    }

    /// The button under a change that can be seen from its notes.
    fn offer(&self, cx: &Context<Self>) -> impl Fn(&Section) -> Option<gpui::Div> {
        let dialog = cx.entity().downgrade();
        let at = self.offer.clone();
        at.set(None);
        move |section| {
            let (dialog, at) = (dialog.clone(), at.clone());
            section.shows_greeting.then(|| {
                div()
                    .flex()
                    .pt(Space::S)
                    .on_children_prepainted(move |bounds, _, _| at.set(bounds.first().copied()))
                    .child(div().debug_selector(|| "notes-greeting".to_owned()).child(
                        Button::new("notes-greeting", "View Greeting").on_click(move |_, _, cx| {
                            let _ = dialog.update(cx, |dialog, cx| dialog.greet(cx));
                        }),
                    ))
            })
        }
    }

    /// Shows the greeting in place of the notes, for as long as it is up.
    fn greet(&mut self, cx: &mut Context<Self>) {
        // Seen here, it need not open by itself as soon as the notes are closed.
        crate::christmas::wish(cx);
        self.notes_after = Some(std::mem::replace(&mut self.ask, Ask::Christmas));
        self.greeting = Some(Default::default());
        self.focused = false;
        cx.notify();
    }

    /// Ends the greeting: the notes it was opened from come back as they were left.
    fn greeted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notes) = self.notes_after.take() else {
            return self.close(window, cx);
        };
        let dialog = cx.entity();
        window.defer(cx, move |window, cx| {
            dialog.update(cx, |dialog, cx| {
                if let Some(mut greeting) = dialog.greeting.take() {
                    greeting.rest(window, cx);
                }
                let reading = matches!(notes, Ask::Changelog);
                dialog.ask = notes;
                let focus = if reading {
                    &dialog.archive_reader_focus
                } else {
                    &dialog.focus
                };
                window.focus(focus, cx);
                cx.notify();
            });
        });
    }

    fn open_changelog(&mut self, cx: &mut Context<Self>) {
        let channel = default_channel(self.state.read(cx));
        let current = whats_new::current_for(option_env!("GOOSIC_VERSION"), channel);
        self.archive = Some(archive::Archive::new(
            ChangelogFilter::default_for(channel),
            Some(&current.version),
        ));
        self.ask = Ask::Changelog;
        // Full Changelog's originating button is no longer in the tree.
        self.focused = false;
        self.reset_archive_scroll();
        cx.notify();
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            let focus = match &self.field {
                Some(field) => field.read(cx).focus_handle(),
                None if matches!(self.ask, Ask::Changelog) => self.archive_nav_focus.clone(),
                None if self.taste_card.is_some() => {
                    self.taste_card.as_ref().unwrap().read(cx).focus()
                }
                None => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let left = self.left;
        let whole = window.viewport_size();
        let middle = gpui::point(whole.width / 2., whole.height / 2.);
        let from = (self.from, middle);
        let opens = &Opening::new("dialog-opens", !left, from, window, cx).trailing();
        let card = match &self.ask {
            Ask::TasteCard(..) => self
                .render_taste_card(opens, &theme, window, cx)
                .into_any_element(),
            Ask::Who => self
                .render_who(opens, &theme, window, cx)
                .into_any_element(),
            Ask::WhatsNew => self
                .render_whats_new(opens, &theme, window, cx)
                .into_any_element(),
            Ask::Changelog => self
                .render_changelog(opens, &theme, window, cx)
                .into_any_element(),
            Ask::Christmas => self.render_christmas(&theme, window, cx).into_any_element(),
            Ask::Announcement(news) => self
                .render_announcement((**news).clone(), opens, &theme, cx)
                .into_any_element(),
            #[cfg(not(target_os = "macos"))]
            Ask::Update(offer) => self
                .render_update(offer.clone(), opens, &theme, cx)
                .into_any_element(),
            _ => self.render_standard(opens, &theme, cx).into_any_element(),
        };
        // The Changelog covers most of the page, so the page steps further back. The greeting
        // covers all of it, and comes and goes in its own time.
        let scrim = match self.ask {
            Ask::Christmas => 0.,
            Ask::Changelog => 0.4,
            _ => 0.28,
        } * opens.part();
        deferred(themed(
            theme.clone(),
            passed_by(
                left,
                div()
                    .id("dialog-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .flex()
                    .items_center()
                    .bg(gpui::black().opacity(scrim))
                    .justify_center()
                    .on_action(cx.listener(|dialog, _: &FocusNext, window, cx| {
                        dialog.move_focus(true, window, cx);
                        cx.stop_propagation();
                    }))
                    .on_action(cx.listener(|dialog, _: &FocusPrevious, window, cx| {
                        dialog.move_focus(false, window, cx);
                        cx.stop_propagation();
                    }))
                    .on_key_down(
                        cx.listener(|dialog, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => dialog.dismiss(window, cx),
                                "enter"
                                    if dialog.focus.is_focused(window) && dialog.takes_return() =>
                                {
                                    dialog.accept(window, cx)
                                }
                                // Ordinary character events must reach GPUI's input handler. The
                                // underlying shell declines window shortcuts while the modal is open.
                                _ => return,
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .map(|scrim| match self.sinks() {
                        true => {
                            let raised = matches!(self.ask, Ask::Changelog);
                            scrim
                                .children(opens.glass(raised, &theme))
                                .child(opens.within(card))
                        }
                        false => scrim.child(card),
                    }),
            ),
        ))
        .priority(2)
    }
}

impl Dialog {
    fn render_standard(
        &self,
        opens: &Opening,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, detail, accept): (SharedString, Option<String>, &str) = match &self.ask {
            Ask::NewPlaylist(first, _) => {
                (
                    "New Playlist".into(),
                    if self.playlist_ready(cx) {
                        first
                            .as_ref()
                            .map(|track| format!("It starts with “{}”.", track.title))
                    } else {
                        Some("The account changed or is unavailable. Close this dialog and try again.".into())
                    },
                    "Create",
                )
            }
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
            Ask::WhatsNew => ("What's New".into(), None, "Done"),
            Ask::Changelog => ("Changelog".into(), None, "Done"),
            Ask::Christmas => ("Merry Christmas".into(), None, "Done"),
            Ask::Announcement(news) => (news.title.clone().into(), None, "Done"),
            Ask::TasteCard(..) => ("Taste Card".into(), None, "Done"),
            Ask::Who => ("Who's listening?".into(), None, "Done"),
            #[cfg(not(target_os = "macos"))]
            Ask::Update(_) => ("Update".into(), None, "Install"),
        };
        let (large, small) = (theme.text(TextRole::ShelfTitle), theme.text(TextRole::Body));
        let dialog = cx.entity().downgrade();
        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .when_some(detail.clone(), |card, detail| card.aria_description(detail))
            .track_focus(&self.focus)
            .relative()
            .map(|card| opens.held(card))
            .occlude()
            .w(px(380.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(opens.surface_to_read(theme))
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
            .when(matches!(self.ask, Ask::NewPlaylist(..)), |card| {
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
                        div()
                            .flex_none()
                            .debug_selector(|| "dialog-cancel".into())
                            .child(Button::new("cancel", "Cancel").on_click(
                                cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                            )),
                    )
                    .child(
                        Button::new("accept", accept)
                            .style(ButtonStyle::Primary)
                            .disabled(!self.ready(cx))
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.accept(window, cx)),
                            ),
                    ),
            )
    }

    fn render_taste_card(
        &self,
        opens: &Opening,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Room for the card beside what it is made from, or for one over the other.
        let narrow = window.viewport_size().width < Size::NARROW_BELOW;
        let width = if narrow { px(520.) } else { px(780.) };
        div()
            .id("taste-card-dialog")
            .role(gpui::Role::Dialog)
            .aria_label("Taste Card")
            .track_focus(&self.focus)
            .relative()
            .map(|card| opens.held(card))
            .occlude()
            .w(width)
            .max_w_full()
            // The page still shows round it when there are more picks than fit.
            .max_h(window.viewport_size().height - Space::L * 2.)
            .p(Space::XL)
            .flex()
            .flex_col()
            .gap(Space::L)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(opens.surface(theme))
            .children(self.taste_card.clone().map(|pane| {
                div()
                    .id("taste-card-content")
                    .relative()
                    // What scrolls is cut off at its edge, so focus rings need room inside it.
                    .m(-Space::M)
                    .p(Space::M)
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(pane)
            }))
            .child(
                div().relative().flex().justify_end().child(
                    Button::new("taste-card-done", "Done")
                        .on_click(cx.listener(|dialog, _, window, cx| dialog.close(window, cx))),
                ),
            )
    }

    fn render_whats_new(
        &self,
        opens: &Opening,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let channel = default_channel(self.state.read(cx));
        let notes = whats_new::current_for(option_env!("GOOSIC_VERSION"), channel);
        let releases = releases_page(channel);
        let large = theme.text(TextRole::ShelfTitle);
        let secondary = theme.text(TextRole::Secondary);
        let is_current = option_env!("GOOSIC_VERSION") == Some(notes.version.as_str());
        let sections = release_sections(&notes, &self.offer(cx), theme);

        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(notes.headline.clone())
            .track_focus(&self.focus)
            .relative()
            .map(|card| opens.held(card))
            .occlude()
            .debug_selector(|| "whats-new".into())
            .w(px(540.))
            .max_w(window.viewport_size().width - Space::L * 2.)
            // In a short window the notes scroll sooner, so the headline and the buttons stay in it.
            .max_h(window.viewport_size().height - Space::L * 2.)
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(opens.surface_to_read(theme))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::S)
                            .child(channel_badge(notes.channel, theme))
                            .when(is_current, |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.colors.text_tertiary)
                                        .child("Current"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(large.size)
                            .line_height(large.line_height)
                            .font_weight(large.weight)
                            .child(notes.headline),
                    )
                    .children(notes.intro.into_iter().map(|paragraph| {
                        div()
                            .text_size(secondary.size)
                            .line_height(px(18.))
                            .text_color(secondary.color)
                            .child(paragraph)
                    })),
            )
            .when(!sections.is_empty(), |card| {
                card.child(
                    div()
                        .id("whats-new-scroll")
                        .relative()
                        .max_h(px(380.))
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .pr(Space::S)
                        .flex()
                        .flex_col()
                        .gap(Space::M)
                        .children(sections),
                )
            })
            .child(
                div()
                    .debug_selector(|| "whats-new-buttons".into())
                    .relative()
                    .flex_none()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("whats-new-all", "Full Changelog").on_click(
                                cx.listener(|dialog, _, _, cx| dialog.open_changelog(cx)),
                            ))
                            .child(
                                Button::new("whats-new-github", "View on GitHub")
                                    .on_click(move |_, _, cx| cx.open_url(releases)),
                            ),
                    )
                    .child(
                        Button::new("whats-new-done", "Done")
                            .style(ButtonStyle::Primary)
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                            ),
                    ),
            )
    }

    #[cfg(not(target_os = "macos"))]
    fn render_update(
        &self,
        offer: FeedOffer,
        opens: &Opening,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use crate::updater::{self, Status, Updates};

        let status = cx.global::<Updates>().status.clone();
        let can_install = updater::updates_itself();
        let large = theme.text(TextRole::ShelfTitle);
        let body = theme.text(TextRole::Body);

        let (title, detail, progress) = match &status {
            Status::Downloading(active, percent) => (
                format!("Updating to Goosic {}", active.title),
                format!("Downloading update… {percent}%"),
                Some(*percent),
            ),
            Status::Failed(why) => (
                format!("Update to Goosic {} failed", offer.title),
                (*why).to_owned(),
                None,
            ),
            _ => (
                format!("Goosic {} is available", offer.title),
                if can_install {
                    "Installing closes Goosic and reopens it once the update finishes.".into()
                } else {
                    "This copy cannot update itself automatically. Download the new release from GitHub."
                        .into()
                },
                None,
            ),
        };

        let page_url = offer.page.clone();
        let footer = match &status {
            Status::Downloading(..) => div().relative().flex().justify_end().gap(Space::S).child(
                Button::new("update-hide", "Hide")
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.close(window, cx))),
            ),
            Status::Failed(_) => {
                let retry_offer = offer.clone();
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        Button::new("update-notes", "Release Notes")
                            .on_click(move |_, _, cx| cx.open_url(&page_url)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("update-close", "Close").on_click(
                                cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)),
                            ))
                            .when(can_install, |row| {
                                row.child(
                                    Button::new("update-retry", "Try Again")
                                        .style(ButtonStyle::Primary)
                                        .on_click(move |_, _, cx| {
                                            updater::install_offer(retry_offer.clone(), cx);
                                        }),
                                )
                            }),
                    )
            }
            _ => {
                let install_offer = offer.clone();
                let download_url = offer.page.clone();
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        Button::new("update-notes", "Release Notes")
                            .on_click(move |_, _, cx| cx.open_url(&page_url)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("update-later", "Not Now").on_click(
                                cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)),
                            ))
                            .child(if can_install {
                                Button::new("update-install", "Install & Restart")
                                    .style(ButtonStyle::Primary)
                                    .on_click(move |_, _, cx| {
                                        updater::install_offer(install_offer.clone(), cx);
                                    })
                            } else {
                                Button::new("update-download", "Download…")
                                    .style(ButtonStyle::Primary)
                                    .on_click(cx.listener(move |dialog, _, window, cx| {
                                        cx.open_url(&download_url);
                                        dialog.dismiss(window, cx);
                                    }))
                            }),
                    )
            }
        };

        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .aria_description(detail.clone())
            .track_focus(&self.focus)
            .relative()
            .map(|card| opens.held(card))
            .occlude()
            .w(px(440.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(opens.surface_to_read(theme))
            .child(
                div()
                    .relative()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(large.weight)
                    .child(title),
            )
            .child(
                div()
                    .relative()
                    .text_size(body.size)
                    .line_height(px(18.))
                    .text_color(theme.colors.text_secondary)
                    .child(detail),
            )
            .children(progress.map(|percent| {
                div()
                    .relative()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(theme.colors.fill_strong)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(f32::from(percent) / 100.))
                            .rounded_full()
                            .bg(theme.colors.accent),
                    )
            }))
            .child(footer)
    }
}
