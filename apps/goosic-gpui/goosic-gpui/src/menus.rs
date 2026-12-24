//! Every menu of actions: a song's, a card's, a page's, the player's More and the account's
//! (UI_DESIGN.md, menus). A song offers the same things wherever it is pressed.
//!
//! The kit's menus have no submenus, so an entry that leads to more replaces the menu with another
//! in the same place. Each window holds one [`Menus`].

use std::rc::Rc;

use goosic_gpui::state::{Playlists, ShellState};
use goosic_gpui::web_host::protocol::{Privacy, Rating};
use goosic_gpui_kit::{Icon, Menu, MenuItem};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::EntityReference;
use goosic_shell_support::track_order::TrackOrder;
use gpui::{
    canvas, div, prelude::*, App, ClipboardItem, Context, Div, Entity, FocusHandle, HitboxBehavior,
    LongPressEvent, MouseButton, Pixels, Point, Subscription, TouchPhase, Window,
};

use crate::dialog::Ask;
use crate::page::{Choice, OnChoose};
use crate::player::Player;

/// Where a song was pressed, for what only makes sense there.
#[derive(Clone, Copy, PartialEq)]
pub enum From {
    List,
    /// A row of the page: as it is shown, and in the page's own list.
    Row {
        shown: usize,
        place: usize,
    },
    Queue(u64),
    Player,
}

#[derive(Clone)]
pub enum Kind {
    Song(Box<Track>, From),
    Card(EntityReference, String),
    /// The album, playlist or artist on screen.
    Page,
    Player,
    Account,
    /// One of the accounts in Settings.
    Manage(String),
    AddTo(Box<Track>),
    /// Who can see a playlist.
    Privacy(String),
    Sleep,
    Order,
}

struct Open {
    kind: Kind,
    at: Point<Pixels>,
    above: bool,
}

pub struct Menus {
    state: Entity<ShellState>,
    player: Entity<Player>,
    choose: OnChoose,
    open: Option<Open>,
    /// What replaces the menu that is closing.
    next: Option<Kind>,
    /// Where the keyboard was, to go back to.
    focus: Option<FocusHandle>,
    _state: Subscription,
}

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// Asks something of the state.
fn asks(state: &Entity<ShellState>, ask: impl Fn(&mut ShellState) + 'static) -> Act {
    let state = state.clone();
    Rc::new(move |_, cx| {
        state.update(cx, |state, cx| {
            ask(state);
            cx.notify();
        })
    })
}

fn chooses(choose: &OnChoose, choice: impl Fn() -> Choice + 'static) -> Act {
    let choose = choose.clone();
    Rc::new(move |window, cx| choose(choice(), window, cx))
}

fn item(id: &'static str, label: impl Into<gpui::SharedString>, icon: Icon, act: Act) -> MenuItem {
    MenuItem::new(id, label)
        .icon(icon)
        .on_click(move |window, cx| act(window, cx))
}

fn copies(state: &Entity<ShellState>, link: String) -> Act {
    let state = state.clone();
    Rc::new(move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
        state.update(cx, |state, cx| {
            state.say("Link copied.");
            cx.notify();
        });
    })
}

/// Opens `kind` with the right button, a long press, Shift+F10 or the menu key anywhere on `element`.
pub fn with_menu(element: impl IntoElement, kind: Kind, choose: &OnChoose) -> Div {
    let (pressed, typed, touched) = (choose.clone(), choose.clone(), choose.clone());
    let (again, held) = (kind.clone(), kind.clone());
    // What a finger does instead of a right click: hold still.
    let long_press = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                let over = phase.bubble() && hitbox.is_hovered(window);
                if event.phase == TouchPhase::Started && over {
                    window.prevent_default();
                    cx.stop_propagation();
                    let menu = Choice::Menu(held.clone(), event.start_position, false);
                    touched(menu, window, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    div()
        .relative()
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            pressed(
                Choice::Menu(kind.clone(), event.position, false),
                window,
                cx,
            );
            cx.stop_propagation();
        })
        .on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if key.key == "menu" || key.key == "f10" && key.modifiers.shift {
                let at = window.mouse_position();
                typed(Choice::Menu(again.clone(), at, false), window, cx);
                cx.stop_propagation();
            }
        })
        .child(element)
        .child(long_press)
}

impl Menus {
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        choose: OnChoose,
        cx: &mut Context<Self>,
    ) -> Self {
        // The playlists of an open menu arrive while it is open.
        let changed = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            player,
            choose,
            open: None,
            next: None,
            focus: None,
            _state: changed,
        }
    }

    pub fn open(
        &mut self,
        kind: Kind,
        at: Point<Pixels>,
        above: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.open.is_none() {
            self.focus = window.focused(cx);
        }
        self.next = None;
        self.open = Some(Open { kind, at, above });
        cx.notify();
    }

    fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.open.take();
        if let (Some(kind), Some(was)) = (self.next.take(), was) {
            self.open = Some(Open { kind, ..was });
        } else if let Some(focus) = self.focus.take() {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn then(&self, kind: Kind, cx: &Context<Self>) -> Act {
        let menus = cx.entity().downgrade();
        Rc::new(move |_, cx| {
            let _ = menus.update(cx, |menus, _| menus.next = Some(kind.clone()));
        })
    }

    fn song(&self, menu: Menu, track: &Track, from: From, cx: &Context<Self>) -> Menu {
        let state = self.state.read(cx);
        let queue = state.queue();
        let mut menu = menu;
        let song = track.clone();
        match from {
            From::List => {
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    chooses(&self.choose, move || {
                        Choice::Station(Box::new(song.clone()))
                    }),
                ));
            }
            From::Row { shown, .. } => {
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    chooses(&self.choose, move || Choice::Row(shown)),
                ));
            }
            From::Queue(entry) => {
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    asks(&self.state, move |state| state.jump_to(entry)),
                ));
            }
            From::Player => {}
        }
        if matches!(from, From::List | From::Row { .. }) {
            let (next, last) = (track.clone(), track.clone());
            menu = menu
                .item(item(
                    "play-next",
                    "Play Next",
                    Icon::Next,
                    asks(&self.state, move |state| state.enqueue(next.clone(), true)),
                ))
                .item(item(
                    "add-to-queue",
                    "Add to Queue",
                    Icon::Queue,
                    asks(&self.state, move |state| state.enqueue(last.clone(), false)),
                ));
        }
        let seed = track.clone();
        menu = menu.item(item(
            "start-radio",
            "Start Radio",
            Icon::Radio,
            asks(&self.state, move |state| state.start_station(seed.clone())),
        ));
        if let From::Queue(entry) = from {
            if let Some(place) = queue.entries.iter().position(|one| *one == entry) {
                let last = place + 1 == queue.entries.len();
                menu = menu
                    .item(MenuItem::separator())
                    .item(
                        item(
                            "move-up",
                            "Move Up",
                            Icon::ChevronUpDown,
                            asks(&self.state, move |state| {
                                state.move_in_queue(entry, place.saturating_sub(1))
                            }),
                        )
                        .shortcut("Alt+Up")
                        .disabled(place == 0),
                    )
                    .item(
                        item(
                            "move-down",
                            "Move Down",
                            Icon::ChevronDown,
                            asks(&self.state, move |state| {
                                state.move_in_queue(entry, place + 1)
                            }),
                        )
                        .shortcut("Alt+Down")
                        .disabled(last),
                    )
                    .item(
                        item(
                            "remove-from-queue",
                            "Remove from Queue",
                            Icon::Trash,
                            asks(&self.state, move |state| state.remove_from_queue(entry)),
                        )
                        .disabled(queue.current == Some(place)),
                    );
            }
        }
        if state.signed_in() {
            let rating = state.rating_of(&track.video_id);
            let rate = |status: Rating| {
                let track = track.clone();
                asks(&self.state, move |state| {
                    let _ = state.toggle_rating(&track, status);
                })
            };
            let (heart, like) = if rating == Rating::Like {
                (Icon::HeartFilled, "Remove from Liked Music")
            } else {
                (Icon::Heart, "Like")
            };
            let dislike = if rating == Rating::Dislike {
                "Remove Dislike"
            } else {
                "Dislike"
            };
            menu = menu
                .item(MenuItem::separator())
                .item(item("like", like, heart, rate(Rating::Like)))
                .item(item(
                    "dislike",
                    dislike,
                    Icon::Dislike,
                    rate(Rating::Dislike),
                ))
                .item(item(
                    "add-to-playlist",
                    "Add to Playlist…",
                    Icon::Plus,
                    self.then(Kind::AddTo(Box::new(track.clone())), cx),
                ));
            if let From::Row { place, .. } = from {
                if state.can_edit_page() {
                    if !state.is_reordered() {
                        let count = state.page.as_ref().map_or(0, |page| page.tracks.len());
                        let shift = |up: bool| {
                            asks(&self.state, move |state| {
                                let _ = state.move_in_page_playlist(place, up);
                            })
                        };
                        menu = menu
                            .item(
                                item("row-up", "Move Up", Icon::ChevronUpDown, shift(true))
                                    .disabled(place == 0),
                            )
                            .item(
                                item("row-down", "Move Down", Icon::ChevronDown, shift(false))
                                    .disabled(place + 1 >= count),
                            );
                    }
                    menu = menu.item(item(
                        "remove-from-playlist",
                        "Remove from Playlist",
                        Icon::Trash,
                        asks(&self.state, move |state| {
                            let _ = state.remove_from_page_playlist(place);
                        }),
                    ));
                }
            }
        }
        menu = menu.item(MenuItem::separator());
        if let Some(id) = track.album_id.clone() {
            let title = track.album.clone();
            menu = menu.item(item(
                "go-to-album",
                "Go to Album",
                Icon::Albums,
                chooses(&self.choose, move || {
                    Choice::Open(EntityReference::Album(id.clone()), title.clone())
                }),
            ));
        }
        if let Some(id) = track.artist_id.clone() {
            let name = track.artist.clone();
            menu = menu.item(item(
                "go-to-artist",
                "Go to Artist",
                Icon::Artists,
                chooses(&self.choose, move || {
                    Choice::Open(EntityReference::Artist(id.clone()), name.clone())
                }),
            ));
        }
        menu.item(item(
            "copy-link",
            "Copy Link",
            Icon::Link,
            copies(&self.state, ShellState::link_for(track)),
        ))
    }

    /// Save, Subscribe and the link of an album, a playlist or an artist.
    fn entity(
        &self,
        menu: Menu,
        entity: &EntityReference,
        title: &str,
        cx: &Context<Self>,
    ) -> Menu {
        let state = self.state.read(cx);
        let mut menu = menu;
        let name = title.to_owned();
        match entity {
            EntityReference::Playlist(id) if state.signed_in() && !state.owns_playlist(id) => {
                let saved = state.is_saved(id);
                let liked = state.is_liked_playlist(id);
                let id = id.clone();
                menu = menu.item(
                    item(
                        "save",
                        if saved {
                            "Remove from Library"
                        } else {
                            "Save to Library"
                        },
                        if saved { Icon::Check } else { Icon::Library },
                        asks(&self.state, move |state| {
                            let _ = state.save_playlist(&id, &name, !saved);
                        }),
                    )
                    .disabled(liked),
                );
            }
            EntityReference::Artist(id) if state.signed_in() => {
                let on = state.is_subscribed(id);
                let id = id.clone();
                menu = menu.item(item(
                    "subscribe",
                    if on { "Unsubscribe" } else { "Subscribe" },
                    if on { Icon::Check } else { Icon::Plus },
                    asks(&self.state, move |state| {
                        let _ = state.follow_artist(&id, &name, !on);
                    }),
                ));
            }
            _ => {}
        }
        match ShellState::link_for_entity(entity) {
            Some(link) => menu.item(item(
                "copy-link",
                "Copy Link",
                Icon::Link,
                copies(&self.state, link),
            )),
            None => menu,
        }
    }

    fn page(&self, menu: Menu, cx: &Context<Self>) -> Option<Menu> {
        use goosic_gpui::state::Place;
        let state = self.state.read(cx);
        let page = state.page.as_ref()?;
        let Some(Place::Entity { entity, .. }) = Place::parse(&state.route) else {
            return None;
        };
        let mut menu = menu;
        if matches!(entity, EntityReference::Playlist(_)) {
            menu = menu
                .item(item(
                    "sort",
                    format!("Sort by: {}", state.track_order.label()),
                    Icon::Sort,
                    self.then(Kind::Order, cx),
                ))
                .item(MenuItem::separator());
        }
        let songs: Vec<Track> = state.rows().into_iter().map(|(_, song)| song).collect();
        if let Some(first) = songs.first().cloned() {
            let playing = state.queue().current.is_some();
            if !matches!(entity, EntityReference::Artist(_)) {
                menu = menu.item(
                    item(
                        "page-next",
                        "Play Next",
                        Icon::Next,
                        asks(&self.state, move |state| {
                            state.enqueue_next(songs.clone());
                        }),
                    )
                    .disabled(!playing),
                );
            }
            menu = menu.item(item(
                "page-radio",
                "Start Radio",
                Icon::Radio,
                asks(&self.state, move |state| state.start_station(first.clone())),
            ));
        }
        if let EntityReference::Playlist(id) = &entity {
            if state.owns_playlist(id) {
                let (rename, delete) = (id.clone(), id.clone());
                let (old, gone) = (page.title.clone(), page.title.clone());
                menu = menu
                    .item(MenuItem::separator())
                    .item(item(
                        "rename",
                        "Rename…",
                        Icon::Edit,
                        chooses(&self.choose, move || {
                            Choice::Ask(Ask::Rename(rename.clone(), old.clone()))
                        }),
                    ))
                    .item(item(
                        "privacy",
                        "Who Can See This…",
                        Icon::Account,
                        self.then(Kind::Privacy(id.clone()), cx),
                    ))
                    .item(item(
                        "delete",
                        "Delete Playlist…",
                        Icon::Trash,
                        chooses(&self.choose, move || {
                            Choice::Ask(Ask::Delete(delete.clone(), gone.clone()))
                        }),
                    ));
            }
        }
        menu = menu.item(MenuItem::separator());
        Some(self.entity(menu, &entity, &page.title, cx))
    }

    fn player(&self, menu: Menu, cx: &Context<Self>) -> Menu {
        let player = self.player.read(cx);
        let mut menu = menu;
        if let Some(song) = &player.song {
            menu = self
                .song(menu, song, From::Player, cx)
                .item(MenuItem::separator());
        }
        let (timer, _) = player.sleep_timer(cx);
        let silent = player.volume_position() == 0.;
        let mute = self.player.clone();
        let panel = |choice: fn() -> Choice| chooses(&self.choose, choice);
        menu = menu
            .item(item(
                "sleep",
                timer,
                Icon::Timer,
                self.then(Kind::Sleep, cx),
            ))
            .item(item(
                "mute",
                if silent { "Unmute" } else { "Mute" },
                if silent {
                    Icon::VolumeHigh
                } else {
                    Icon::VolumeOff
                },
                Rc::new(move |_, cx| mute.update(cx, |player, cx| player.toggle_mute(cx))),
            ))
            .item(MenuItem::separator());
        if player.song.is_some() {
            menu = menu.item(item(
                "import-lyrics",
                "Import Timed Lyrics…",
                Icon::Lyrics,
                panel(|| Choice::ImportLyrics),
            ));
        }
        menu.item(item(
            "show-lyrics",
            "Lyrics",
            Icon::Lyrics,
            panel(|| Choice::Lyrics),
        ))
        .item(item(
            "show-queue",
            "Up Next",
            Icon::Queue,
            panel(|| Choice::UpNext),
        ))
        .item(item(
            "mini-player",
            "Mini Player",
            Icon::MiniPlayer,
            panel(|| Choice::MiniPlayer),
        ))
        .item(item(
            "full-player",
            "Full-Screen Player",
            Icon::FullPlayer,
            panel(|| Choice::FullPlayer),
        ))
    }

    fn account(&self, menu: Menu, cx: &Context<Self>) -> Menu {
        let state = self.state.read(cx);
        let busy = state.account_busy();
        let active = state.account().cloned();
        let mut menu = menu;
        if !state.account_metadata_available() {
            menu = menu.item(
                item(
                    "retry-accounts",
                    if state.accounts_failed {
                        "Accounts unavailable — Retry"
                    } else {
                        "Checking accounts…"
                    },
                    Icon::Info,
                    asks(&self.state, |state| state.retry_accounts()),
                )
                .disabled(state.accounts_refreshing() || busy),
            );
        } else {
            for account in state.accounts.iter().flat_map(|all| &all.accounts) {
                let on = active.as_ref().is_some_and(|one| one.id == account.id);
                let id = account.id.clone();
                menu = menu.item(
                    MenuItem::new(
                        gpui::SharedString::from(format!("account-{id}")),
                        account.display_name.clone(),
                    )
                    .icon(if on { Icon::Check } else { Icon::Account })
                    .disabled(busy)
                    .on_click({
                        let act = asks(&self.state, move |state| {
                            let _ = state.switch_account(Some(id.clone()));
                        });
                        move |window, cx| act(window, cx)
                    }),
                );
            }
            if state.session_expired {
                menu = menu.item(
                    item(
                        "sign-in-again",
                        "Sign In Again…",
                        Icon::Account,
                        asks(&self.state, |state| {
                            let _ = state.sign_in_again();
                        }),
                    )
                    .disabled(busy),
                );
            }
            if active.is_some() {
                menu = menu.item(
                    item(
                        "guest",
                        "Browse as a Guest",
                        Icon::Account,
                        asks(&self.state, |state| {
                            let _ = state.switch_account(None);
                        }),
                    )
                    .disabled(busy),
                );
            }
            let known = state
                .accounts
                .as_ref()
                .is_some_and(|all| !all.accounts.is_empty());
            menu = menu.item(
                item(
                    "sign-in",
                    if known {
                        "Add Another Account…"
                    } else {
                        "Sign In with Google…"
                    },
                    if known { Icon::Plus } else { Icon::Account },
                    asks(&self.state, |state| {
                        let _ = state.sign_in();
                    }),
                )
                .disabled(busy),
            );
            menu = menu.item(MenuItem::separator());
            if let Some(account) = active {
                menu = menu.item(
                    item(
                        "sign-out",
                        "Sign Out…",
                        Icon::SignOut,
                        chooses(&self.choose, move || {
                            Choice::Ask(Ask::SignOut(
                                account.id.clone(),
                                account.display_name.clone(),
                            ))
                        }),
                    )
                    .disabled(busy),
                );
            }
        }
        #[cfg_attr(target_os = "macos", allow(unused_mut))]
        let mut menu = menu.item(
            item(
                "settings",
                "Settings…",
                Icon::Settings,
                chooses(&self.choose, || Choice::Settings),
            )
            .shortcut(crate::shortcuts::hint(",")),
        );
        #[cfg(not(target_os = "macos"))]
        {
            menu = menu.item(MenuItem::separator()).item(item(
                "quit",
                "Quit Goosic",
                Icon::Close,
                chooses(&self.choose, || Choice::Quit),
            ));
        }
        menu
    }

    fn manage(&self, menu: Menu, id: &str, cx: &Context<Self>) -> Option<Menu> {
        let state = self.state.read(cx);
        if !state.account_metadata_available() {
            return None;
        }
        let account = state
            .accounts
            .iter()
            .flat_map(|all| &all.accounts)
            .find(|one| one.id == id)?
            .clone();
        let on = state.account().is_some_and(|one| one.id == id);
        let menu = if on {
            menu.item(item(
                "guest",
                "Browse as a Guest",
                Icon::Account,
                asks(&self.state, |state| {
                    let _ = state.switch_account(None);
                }),
            ))
        } else {
            menu
        };
        Some(menu.item(item(
            "remove-account",
            if on {
                "Sign Out…"
            } else {
                "Remove Account…"
            },
            Icon::SignOut,
            chooses(&self.choose, move || {
                Choice::Ask(Ask::SignOut(
                    account.id.clone(),
                    account.display_name.clone(),
                ))
            }),
        )))
    }

    fn add_to(&self, menu: Menu, track: &Track, cx: &Context<Self>) -> Menu {
        let library = &self.state.read(cx).library;
        let first = track.clone();
        let mut menu = menu.item(item(
            "new-playlist",
            "New Playlist…",
            Icon::Plus,
            chooses(&self.choose, move || {
                Choice::Ask(Ask::NewPlaylist(Some(Box::new(first.clone()))))
            }),
        ));
        menu = menu.item(MenuItem::separator());
        let quiet = |label: &'static str| {
            MenuItem::new("playlists-state", label)
                .icon(Icon::Playlist)
                .disabled(true)
        };
        match library.playlists_are {
            _ if !library.playlists.is_empty() => {
                for playlist in &library.playlists {
                    let (to, song) = (playlist.clone(), track.clone());
                    let act = asks(&self.state, move |state| {
                        let _ = state.add_to_playlist(&to, &song);
                    });
                    menu = menu.item(
                        MenuItem::new(
                            gpui::SharedString::from(format!("to-{}", playlist.id)),
                            playlist.title.clone(),
                        )
                        .icon(Icon::Playlist)
                        .on_click(move |window, cx| act(window, cx)),
                    );
                }
                menu
            }
            Playlists::Known => menu.item(quiet("You have no playlists yet")),
            Playlists::Failed => menu.item(quiet("Your playlists didn't load")).item(item(
                "retry-playlists",
                "Try Again",
                Icon::Repeat,
                {
                    let ask = asks(&self.state, ShellState::load_user_playlists);
                    let again = self.then(Kind::AddTo(Box::new(track.clone())), cx);
                    Rc::new(move |window, cx| {
                        ask(window, cx);
                        again(window, cx);
                    })
                },
            )),
            _ => menu.item(quiet("Loading your playlists…")),
        }
    }

    fn sleep(&self, menu: Menu, cx: &Context<Self>) -> Menu {
        let (_, on) = self.player.read(cx).sleep_timer(cx);
        let at_end = self.state.read(cx).queue().sleep_at_end;
        let set = |minutes: Option<u64>, at_end: bool| -> Act {
            let (state, player) = (self.state.clone(), self.player.clone());
            Rc::new(move |_, cx| {
                state.update(cx, |state, cx| {
                    state.set_sleep_at_end_of_song(at_end);
                    cx.notify();
                });
                player.update(cx, |player, cx| player.set_sleep_timer(minutes, cx));
            })
        };
        let mut menu = menu;
        for (id, label, minutes) in [
            ("sleep-15", "15 minutes", 15),
            ("sleep-30", "30 minutes", 30),
            ("sleep-45", "45 minutes", 45),
            ("sleep-60", "1 hour", 60),
        ] {
            menu = menu.item(item(id, label, Icon::Timer, set(Some(minutes), false)));
        }
        menu = menu.item(item(
            "sleep-end",
            "End of this song",
            if at_end { Icon::Check } else { Icon::Timer },
            set(None, true),
        ));
        if on {
            menu = menu.item(MenuItem::separator()).item(item(
                "sleep-off",
                "Turn Off",
                Icon::Close,
                set(None, false),
            ));
        }
        menu
    }

    fn build(&self, open: &Open, cx: &Context<Self>) -> Option<Menu> {
        let menu = |id: &'static str, label: &str| Menu::new(id, label.to_owned());
        Some(match &open.kind {
            Kind::Song(track, from) => self.song(menu("song-menu", &track.title), track, *from, cx),
            Kind::Card(entity, title) => {
                let (to, name) = (entity.clone(), title.clone());
                let mut built = menu("card-menu", title).item(item(
                    "open",
                    "Open",
                    Icon::Forward,
                    chooses(&self.choose, move || Choice::Open(to.clone(), name.clone())),
                ));
                if matches!(
                    entity,
                    EntityReference::Album(_) | EntityReference::Playlist(_)
                ) {
                    for (id, label, icon, shuffle) in [
                        ("play", "Play", Icon::Play, false),
                        ("shuffle", "Shuffle", Icon::Shuffle, true),
                    ] {
                        let (to, name) = (entity.clone(), title.clone());
                        built = built.item(item(
                            id,
                            label,
                            icon,
                            asks(&self.state, move |state| {
                                state.play_entity(to.clone(), name.clone(), shuffle)
                            }),
                        ));
                    }
                }
                self.entity(built.item(MenuItem::separator()), entity, title, cx)
            }
            Kind::Page => self.page(menu("page-menu", "More"), cx)?,
            Kind::Player => self.player(menu("player-menu", "More"), cx),
            Kind::Account => self.account(menu("account-menu", "Account"), cx),
            Kind::Manage(id) => self.manage(menu("manage-menu", "Account"), id, cx)?,
            Kind::AddTo(track) => self.add_to(menu("add-to-menu", "Add to Playlist"), track, cx),
            Kind::Privacy(id) => {
                let mut built = menu("privacy-menu", "Who can see this playlist");
                for (name, label, privacy) in [
                    ("private", "Private: only you", Privacy::Private),
                    (
                        "unlisted",
                        "Unlisted: anyone with the link",
                        Privacy::Unlisted,
                    ),
                    ("public", "Public: everyone", Privacy::Public),
                ] {
                    let id = id.clone();
                    built = built.item(item(
                        name,
                        label,
                        Icon::Account,
                        asks(&self.state, move |state| {
                            let _ = state.set_playlist_privacy(&id, privacy);
                        }),
                    ));
                }
                built
            }
            Kind::Sleep => self.sleep(menu("sleep-menu", "Sleep timer"), cx),
            Kind::Order => {
                let chosen = self.state.read(cx).track_order;
                let mut built = menu("order-menu", "Sort by");
                for order in TrackOrder::ALL {
                    built = built.item(item(
                        order.label(),
                        order.label(),
                        if order == chosen {
                            Icon::Check
                        } else {
                            Icon::Sort
                        },
                        asks(&self.state, move |state| state.track_order = order),
                    ));
                }
                built
            }
        })
    }
}

impl Render for Menus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menus = cx.entity().downgrade();
        let built = self.open.as_ref().and_then(|open| {
            let menu = self.build(open, cx)?.anchor(open.at);
            Some(if open.above { menu.above() } else { menu })
        });
        div().children(built.map(|menu| {
            menu.on_dismiss(move |window, cx| {
                let _ = menus.update(cx, |menus, cx| menus.closed(window, cx));
            })
        }))
    }
}
