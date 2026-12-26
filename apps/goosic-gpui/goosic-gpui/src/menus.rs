//! Every menu of actions: a song's, a card's, a page's, the player's More and the account's
//! (UI_DESIGN.md, menus). A song offers the same things wherever it is pressed.
//!
//! The kit's menus have no submenus, so an entry that leads to more replaces the menu with another
//! in the same place. Each window holds one [`Menus`].

use std::rc::Rc;
use std::time::Duration;

use goosic_gpui::state::{PageRow, Playlists, ShellState};
use goosic_gpui::web_host::protocol::{Privacy, Rating};
use goosic_gpui_kit::{Icon, Menu, MenuItem, Theme};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::EntityReference;
use goosic_shell_support::track_order::TrackOrder;
use gpui::popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions};
use gpui::{
    canvas, div, prelude::*, px, AnyWindowHandle, App, Bounds, ClipboardItem, Context, Div, Entity,
    FocusHandle, HitboxBehavior, LongPressEvent, MouseButton, Pixels, Point, Subscription,
    TouchPhase, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};

use crate::dialog::Ask;
use crate::page::{Choice, OnChoose};
use crate::player::Player;
use crate::preferences::Preferences;

/// Where a song was pressed, for what only makes sense there.
#[derive(Clone)]
pub enum From {
    List,
    /// A row of the page, by its song: the rows can move while the menu is open.
    Row(PageRow),
    Queue(u64),
    Player,
}

#[derive(Clone)]
pub enum Kind {
    Song(Box<Track>, From),
    /// The song at this place in the page's own list. Its menu opens as a [`Kind::Song`].
    Row(Box<Track>, usize),
    Card(EntityReference, String),
    /// The album, playlist or artist on screen.
    Page,
    Player,
    /// The now-playing subtitle opens just the album and artist of the song it showed.
    TrackNavigation(Box<Track>),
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
    // Freeze the song at menu opening, not whichever one happens to be playing on a redraw.
    player_song: Option<Box<Track>>,
    /// Freeze both the verified profile and the owned playlist when opening the menu.
    /// A state refresh may redraw the menu over a completely different page/account.
    pin_target: Option<(uuid::Uuid, String)>,
}

pub struct Menus {
    state: Entity<ShellState>,
    player: Entity<Player>,
    choose: OnChoose,
    /// Whether these are the mini player's, whose More also leads back to the main window.
    mini: bool,
    open: Option<Open>,
    /// How many were opened. A right click elsewhere closes one menu and opens the next before
    /// anything is drawn, and only its number tells the next from the one that had the keyboard.
    opened: usize,
    /// What replaces the menu that is closing.
    next: Option<Kind>,
    /// The open menu's own hold on the keyboard, the same for one that replaces it.
    keyboard: FocusHandle,
    /// Where the keyboard was, to go back to.
    focus: Option<FocusHandle>,
    /// The mini player's menu has a window of its own, which can reach past the mini player's edge.
    apart: Option<Apart>,
    /// The system would not open one, and the menu is drawn in the mini player's window.
    inside: bool,
    _state: Subscription,
}

struct Apart {
    window: WindowHandle<MenuWindow>,
    /// Which menu it is for (`Menus::opened`).
    of: usize,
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

/// Album first, then artist. The catalog supplies a single authoritative artist browse ID
/// (the first linked artist on a multi-artist row); its display names are never searched as IDs.
fn track_navigation(track: &Track) -> [Option<(EntityReference, String)>; 2] {
    let usable = |id: &Option<String>| {
        id.as_ref()
            .filter(|id| !id.trim().is_empty() && id.trim() == id.as_str())
            .cloned()
    };
    [
        usable(&track.album_id).map(|id| (EntityReference::Album(id), track.album.clone())),
        usable(&track.artist_id).map(|id| (EntityReference::Artist(id), track.artist.clone())),
    ]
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
            mini: false,
            open: None,
            opened: 0,
            next: None,
            keyboard: cx.focus_handle(),
            focus: None,
            apart: None,
            inside: false,
            _state: changed,
        }
    }

    /// For the mini player's window.
    pub fn mini(mut self) -> Self {
        self.mini = true;
        self
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(
        &mut self,
        kind: Kind,
        at: Point<Pixels>,
        above: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = match kind {
            Kind::Row(track, place) => match self.state.read(cx).page_row(place, &track) {
                Some(row) => Kind::Song(track, From::Row(row)),
                // The rows moved in the moment since they were drawn.
                None => return,
            },
            kind => kind,
        };
        if self.open.is_none() {
            self.focus = window.focused(cx);
        }
        self.next = None;
        let player_song = if matches!(&kind, Kind::Player) {
            self.player.read(cx).song.clone().map(Box::new)
        } else {
            None
        };
        let pin_target = match &kind {
            Kind::Card(EntityReference::Playlist(id), _) => Some(id.clone()),
            Kind::Page => match goosic_gpui::state::Place::parse(&self.state.read(cx).route) {
                Some(goosic_gpui::state::Place::Entity {
                    entity: EntityReference::Playlist(id),
                    ..
                }) => Some(id),
                _ => None,
            },
            _ => None,
        }
        .and_then(|id| {
            let state = self.state.read(cx);
            let owner = crate::sidebar::pin_scope(state)?;
            crate::sidebar::own(state, &id).then_some(())?;
            Some((
                owner,
                goosic_shell_support::sidebar_pins::playlist_key(&id)?.to_owned(),
            ))
        });
        self.open = Some(Open {
            pin_target,
            kind,
            at,
            above,
            player_song,
        });
        self.opened += 1;
        if self.mini {
            self.open_apart(window, cx);
        }
        cx.notify();
    }

    /// Opens the menu in a window of its own, over the mini player's `window`.
    fn open_apart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_apart(cx);
        self.inside = false;
        let theme = cx.global::<Theme>().clone();
        let Some((open, size)) = self.open.as_ref().and_then(|open| {
            let size = self.build(open, cx)?.size(window, &theme);
            Some((open, size))
        }) else {
            return;
        };
        // Its shadow and round corners need a desktop that mixes windows.
        let clear = crate::mini_player::shows_through(window, &theme);
        let margin = if clear { SHADOW } else { px(0.) };
        let owner = window.window_handle();
        let screen = window.display(cx);
        let room = screen.as_ref().map(|screen| screen.visible_bounds());
        let corner = window.bounds().origin + open.at;
        let menu = placed(corner, open.above, size, room);
        let bounds = menu.dilate(margin);
        let of = self.opened;
        // Wayland places a window only beside another. Everywhere else it has a place of its own.
        let at = menu.origin - window.bounds().origin;
        let beside = WindowKind::AnchoredPopup(PopupOptions {
            parent: owner,
            anchor_rect: Bounds::new(at, gpui::size(px(1.), px(1.))),
            anchor: PopupAnchor::TopLeft,
            gravity: PopupGravity::BottomRight,
            constraint_adjustment: PopupConstraintAdjustment::SLIDE_X
                | PopupConstraintAdjustment::SLIDE_Y,
            offset: gpui::point(-margin, -margin),
            grab: false,
        });
        let kinds = cfg!(target_os = "linux")
            .then_some(beside)
            .into_iter()
            .chain([WindowKind::PopUp]);
        let screen = screen.map(|screen| screen.id());
        cx.spawn_in(window, async move |menus, cx| {
            for kind in kinds {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    kind,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    display_id: screen,
                    app_id: Some(crate::session::APP_ID.into()),
                    window_background: if clear {
                        WindowBackgroundAppearance::Transparent
                    } else {
                        WindowBackgroundAppearance::Opaque
                    },
                    window_decorations: Some(gpui::WindowDecorations::Client),
                    ..Default::default()
                };
                let shown = menus.clone();
                let opening = cx.update(|_, cx| {
                    cx.open_window(options, move |window, cx| {
                        cx.new(|cx| MenuWindow::new(shown, owner, (size, margin), window, cx))
                    })
                });
                let Ok(opening) = opening else { return };
                match opening.await {
                    Ok(window) => {
                        let kept = menus.update(cx, |menus, cx| {
                            // Closed, or replaced, while it was opening.
                            let wanted = menus.opened == of && menus.open.is_some();
                            if wanted {
                                menus.apart = Some(Apart { window, of });
                                cx.notify();
                            }
                            wanted
                        });
                        if !kept.unwrap_or_default() {
                            let _ = window.update(cx, |_, window, _| window.remove_window());
                        }
                        return;
                    }
                    Err(error) => log::info!("a menu got no window of its own: {error}"),
                }
            }
            let _ = menus.update(cx, |menus, cx| {
                menus.inside = menus.opened == of;
                cx.notify();
            });
        })
        .detach();
    }

    fn close_apart(&mut self, cx: &mut App) {
        if let Some(apart) = self.apart.take() {
            // It may be the one that asks.
            cx.defer(move |cx| {
                let _ = apart
                    .window
                    .update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// Closes the mini player's menu for a press outside it, and says whether one was open.
    pub fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        if self.inside || self.open.is_none() {
            return false;
        }
        self.close_apart(cx);
        (self.open, self.next, self.focus) = (None, None, None);
        // One that is still opening is not for this any more.
        self.opened += 1;
        cx.notify();
        true
    }

    /// Closes it once neither its window nor the mini player's `window` is the one in use.
    pub fn leave_with(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(of) = self.apart.as_ref().map(|apart| apart.of) else {
            return;
        };
        cx.spawn_in(window, async move |menus, cx| {
            // One of them hands over to the other in two steps.
            cx.background_executor().timer(HANDOVER).await;
            let _ = menus.update_in(cx, |menus, window, cx| {
                let Some(apart) = menus.apart.as_ref().filter(|apart| apart.of == of) else {
                    return;
                };
                let used = window.is_window_active()
                    || apart
                        .window
                        .update(cx, |_, window, _| window.is_window_active())
                        .unwrap_or_default();
                if !used {
                    menus.leave(cx);
                }
            });
        })
        .detach();
    }

    /// Gives a key pressed in the mini player to its menu, where the menu's window cannot have the
    /// keyboard (X11, Wayland), and says whether it was for the menu.
    pub fn hear(&self, key: &gpui::Keystroke, cx: &mut App) -> bool {
        let Some(apart) = self.apart.as_ref().filter(|_| self.open.is_some()) else {
            return false;
        };
        if key.modifiers.modified()
            || !matches!(key.key.as_str(), "up" | "down" | "enter" | "escape")
        {
            return false;
        }
        let (menu, key) = (AnyWindowHandle::from(apart.window), key.clone());
        cx.defer(move |cx| {
            let _ = menu.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx));
        });
        true
    }

    /// A dialog opened by a menu item must return to the menu's original trigger, not to the
    /// menu's own keyboard handle (the menu disappears when that item is chosen).
    pub fn focus_before_dialog(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        if self.open.is_some() && self.keyboard.is_focused(window) {
            self.focus.clone()
        } else {
            window.focused(cx)
        }
    }

    fn closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.open.take();
        self.close_apart(cx);
        // A choice that gave the keyboard to something else, as the full player does, has moved on
        // from where it was.
        let kept = self.keyboard.is_focused(window);
        if let (Some(kind), Some(was)) = (self.next.take(), was) {
            self.open = Some(Open { kind, ..was });
            if self.mini && !self.inside {
                self.opened += 1;
                self.open_apart(window, cx);
            }
        } else if let Some(focus) = self.focus.take().filter(|_| kept) {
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

    fn song(&self, menu: Menu, track: &Track, from: &From, cx: &Context<Self>) -> Menu {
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
            From::Row(row) => {
                let row = row.clone();
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    asks(&self.state, move |state| state.play_row(&row)),
                ));
            }
            From::Queue(entry) => {
                let entry = *entry;
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    asks(&self.state, move |state| state.jump_to(entry)),
                ));
            }
            From::Player => {}
        }
        if matches!(from, From::List | From::Row(_)) {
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
        if matches!(from, From::List | From::Row(_) | From::Queue(_)) && !state.detour_pending() {
            let available = self.player.read(cx).offers_detour(track, cx);
            let (player, track) = (self.player.clone(), track.clone());
            menu = menu.item(
                item(
                    "take-detour",
                    "Play as Detour",
                    Icon::Forward,
                    Rc::new(move |_, cx| player.update(cx, |p, cx| p.start_detour(&track, cx))),
                )
                .disabled(!available),
            );
        }
        if matches!(from, From::Player) && state.detour_pending() {
            let player = self.player.clone();
            let available = player.read(cx).offers_detour_return(cx);
            menu = menu
                .item(
                    item(
                        "return-detour",
                        "Return to My Queue",
                        Icon::Back,
                        Rc::new(move |_, cx| {
                            player.update(cx, |p, cx| {
                                p.return_from_detour(false, cx);
                            })
                        }),
                    )
                    .disabled(!available),
                )
                .item(item(
                    "keep-detour",
                    "Keep This Song in Queue",
                    Icon::Queue,
                    asks(&self.state, |s| {
                        s.keep_detour();
                        s.say("Return cancelled. Your current queue is kept.");
                    }),
                ));
        }
        let seed = track.clone();
        menu = menu.item(item(
            "start-radio",
            "Start Radio",
            Icon::Radio,
            asks(&self.state, move |state| state.start_station(seed.clone())),
        ));
        if let From::Queue(entry) = *from {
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
            if let From::Row(row) = from {
                if state.can_edit_page() {
                    if !state.is_reordered() {
                        // A vanished row, missing target identity or incomplete end cannot be moved.
                        let place = state.place_of(row);
                        let shift = |up: bool| {
                            let row = row.clone();
                            asks(&self.state, move |state| {
                                state.at_row(&row, |state, place| {
                                    let _ = state.move_in_page_playlist(place, up);
                                })
                            })
                        };
                        menu = menu
                            .item(
                                item("row-up", "Move Up", Icon::ChevronUpDown, shift(true))
                                    .disabled(!place.is_some_and(|place| {
                                        state.can_move_in_page_playlist(place, true)
                                    })),
                            )
                            .item(
                                item("row-down", "Move Down", Icon::ChevronDown, shift(false))
                                    .disabled(!place.is_some_and(|place| {
                                        state.can_move_in_page_playlist(place, false)
                                    })),
                            );
                    }
                    let row = row.clone();
                    menu = menu.item(item(
                        "remove-from-playlist",
                        "Remove from Playlist",
                        Icon::Trash,
                        asks(&self.state, move |state| {
                            state.at_row(&row, |state, place| {
                                let _ = state.remove_from_page_playlist(place);
                            })
                        }),
                    ));
                }
            }
        }
        menu = self.navigation(menu.item(MenuItem::separator()), track);
        let link = ShellState::link_for(track);
        if let (Some(scope), Some(kept)) = (
            state.inbox_profile(),
            goosic_shell_support::listening_inbox::link(&link),
        ) {
            menu = menu.item(item(
                "save-to-inbox",
                "Save to Listening Inbox…",
                Icon::Library,
                chooses(&self.choose, move || {
                    Choice::Ask(Ask::Inbox(scope, Some(kept.clone())))
                }),
            ));
        }
        menu.item(item(
            "copy-link",
            "Copy Link",
            Icon::Link,
            copies(&self.state, link),
        ))
    }

    /// Both actions are always present, in the same order and with the same icons. A missing
    /// browse ID is not a route: announce the item as disabled instead of guessing from text.
    fn navigation(&self, mut menu: Menu, track: &Track) -> Menu {
        let items = [
            ("go-to-album", "Go to Album", Icon::Albums),
            ("go-to-artist", "Go to Artist", Icon::Artists),
        ];
        for ((id, label, icon), target) in items.into_iter().zip(track_navigation(track)) {
            let entry = match target {
                Some((entity, title)) => item(
                    id,
                    label,
                    icon,
                    chooses(&self.choose, move || {
                        Choice::Open(entity.clone(), title.clone())
                    }),
                ),
                None => MenuItem::new(id, label).icon(icon).disabled(true),
            };
            menu = menu.item(entry);
        }
        menu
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
        if let EntityReference::Playlist(id) = entity {
            if let Some(owner) = crate::sidebar::pin_scope(state).filter(|owner| {
                self.open
                    .as_ref()
                    .and_then(|o| o.pin_target.as_ref())
                    .is_some_and(|(original, key)| {
                        original == owner
                            && goosic_shell_support::sidebar_pins::playlist_key(id)
                                == Some(key.as_str())
                    })
                    && crate::sidebar::own(state, id)
            }) {
                let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
                let pinned = pins.contains(owner, id);
                let full =
                    !pinned && pins.list(owner).len() >= goosic_shell_support::sidebar_pins::LIMIT;
                let target = self.state.clone();
                let action = crate::sidebar::PinEdit::Set(id.clone(), !pinned);
                menu = menu.item(
                    item(
                        "sidebar-pin-playlist",
                        if pinned {
                            "Unpin from sidebar"
                        } else if full {
                            "Sidebar pin limit reached (30)"
                        } else {
                            "Pin to sidebar"
                        },
                        if pinned { Icon::Check } else { Icon::Sidebar },
                        Rc::new(move |_, cx| {
                            crate::sidebar::edit_pins(&target, owner, &action, cx)
                        }),
                    )
                    .disabled(full),
                );
            }
        }
        match ShellState::link_for_entity(entity) {
            Some(link) => {
                if let (Some(scope), Some(kept)) = (
                    state.inbox_profile(),
                    goosic_shell_support::listening_inbox::link(&link),
                ) {
                    menu = menu.item(item(
                        "save-to-inbox",
                        "Save to Listening Inbox…",
                        Icon::Library,
                        chooses(&self.choose, move || {
                            Choice::Ask(Ask::Inbox(scope, Some(kept.clone())))
                        }),
                    ));
                }
                menu.item(item(
                    "copy-link",
                    "Copy Link",
                    Icon::Link,
                    copies(&self.state, link),
                ))
            }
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

    fn player(&self, menu: Menu, song: Option<&Track>, cx: &Context<Self>) -> Menu {
        let player = self.player.read(cx);
        let mut menu = menu;
        if self.mini {
            menu = menu
                .item(item(
                    "show-main",
                    "Show in Goosic",
                    Icon::FullPlayer,
                    chooses(&self.choose, || Choice::ShowMain),
                ))
                .item(MenuItem::separator());
        }
        if let Some(song) = song {
            menu = self
                .song(menu, song, &From::Player, cx)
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
        if self.mini {
            let large = Preferences::get(cx).mini_large_artwork;
            menu = menu.item(item(
                "large-artwork",
                if large {
                    "Hide Large Artwork"
                } else {
                    "Show Large Artwork"
                },
                Icon::Albums,
                Rc::new(move |_, cx| {
                    Preferences::change(cx, |kept| kept.mini_large_artwork = !large)
                }),
            ));
        }
        menu.item(
            item(
                "quick-actions",
                "Quick Actions…",
                Icon::Search,
                panel(|| Choice::Shortcut(crate::shortcuts::Shortcut::QuickActions)),
            )
            .shortcut(crate::shortcuts::hint("K")),
        )
        .item(item(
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
            "listening-room",
            "Listening Room",
            Icon::FullPlayer,
            panel(|| Choice::ListeningRoom),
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
        if let Some(scope) = state.inbox_profile() {
            menu = menu.item(item(
                "listening-inbox",
                "Listening Inbox…",
                Icon::Library,
                chooses(&self.choose, move || Choice::Ask(Ask::Inbox(scope, None))),
            ));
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
                crate::quick_actions::set_sleep(
                    crate::quick_actions::Sleep::from_parts(minutes, at_end),
                    &state,
                    &player,
                    cx,
                );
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
            Kind::Song(track, from) => self.song(menu("song-menu", &track.title), track, from, cx),
            Kind::Row(..) => return None,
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
            Kind::Player => {
                self.player(menu("player-menu", "More"), open.player_song.as_deref(), cx)
            }
            Kind::TrackNavigation(track) => {
                self.navigation(menu("track-navigation-menu", &track.title), track)
            }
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
        let here = self.open.as_ref().filter(|_| !self.mini || self.inside);
        let built = here.and_then(|open| {
            let menu = self.build(open, cx)?;
            let menu = menu.anchor(open.at).track_focus(&self.keyboard);
            Some(if open.above { menu.above() } else { menu })
        });
        div().id(("menus", self.opened)).children(built.map(|menu| {
            menu.on_dismiss(move |window, cx| {
                let _ = menus.update(cx, |menus, cx| menus.closed(window, cx));
            })
        }))
    }
}

/// The room round a menu's window where its shadow falls.
const SHADOW: Pixels = px(20.);
/// How long one window of the two may take to hand over to the other.
const HANDOVER: Duration = Duration::from_millis(80);
/// What is left between a menu and the edge of the screen.
const FROM_THE_EDGE: Pixels = px(6.);

/// Where a menu of `size` goes on the screen when it opens at `corner`. It stays in `room`, what the
/// screen has beside its bars, where the system says what that is.
fn placed(
    corner: Point<Pixels>,
    above: bool,
    size: gpui::Size<Pixels>,
    room: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let mut at = corner;
    if above {
        at.y -= size.height;
    }
    let mut size = size;
    if let Some(room) = room.filter(|room| room.size.width > size.width) {
        let room = room.inset(FROM_THE_EDGE);
        size.height = size.height.min(room.size.height);
        at.x = at.x.min(room.right() - size.width).max(room.left());
        at.y = at.y.min(room.bottom() - size.height).max(room.top());
    }
    Bounds::new(at, size)
}

/// The mini player's menu, in the window it has to itself.
pub struct MenuWindow {
    menus: WeakEntity<Menus>,
    owner: AnyWindowHandle,
    /// How large the menu was when the window was made for it, and the room round it.
    fits: (gpui::Size<Pixels>, Pixels),
    _subscriptions: [Subscription; 3],
}

impl MenuWindow {
    fn new(
        menus: WeakEntity<Menus>,
        owner: AnyWindowHandle,
        fits: (gpui::Size<Pixels>, Pixels),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        goosic_gpui_kit::set_see_through(window, true, cx);
        let gone =
            |_: &mut Self, window: &mut Window, _: &mut Context<Self>| window.remove_window();
        let subscriptions = [
            cx.observe_window_activation(window, |menu, window, cx| {
                if !window.is_window_active() {
                    menu.ask(cx, |menus, window, cx| menus.leave_with(window, cx));
                }
            }),
            menus.upgrade().map_or_else(
                || Subscription::new(|| {}),
                |menus| cx.observe(&menus, |_, _, cx| cx.notify()),
            ),
            // The mini player was closed under it.
            menus.upgrade().map_or_else(
                || Subscription::new(|| {}),
                |menus| {
                    cx.observe_release_in(&menus, window, move |menu, _, window, cx| {
                        gone(menu, window, cx)
                    })
                },
            ),
        ];
        Self {
            menus,
            owner,
            fits,
            _subscriptions: subscriptions,
        }
    }

    /// Asks something of the menus in the mini player's window.
    fn ask(
        &self,
        cx: &mut App,
        ask: impl FnOnce(&mut Menus, &mut Window, &mut Context<Menus>) + 'static,
    ) {
        let (menus, owner) = (self.menus.clone(), self.owner);
        cx.defer(move |cx| {
            let _ = owner.update(cx, |_, window, cx| {
                let _ = menus.update(cx, |menus, cx| ask(menus, window, cx));
            });
        });
    }
}

impl Render for MenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (size, margin) = self.fits;
        let menu = self
            .menus
            .update(cx, |menus, cx| {
                let menu = menus.build(menus.open.as_ref()?, cx)?;
                Some(menu.track_focus(&menus.keyboard))
            })
            .ok()
            .flatten();
        // Playlists that arrive while they are looked at need more room.
        if menu
            .as_ref()
            .is_some_and(|menu| menu.size(window, &theme) != size)
        {
            self.ask(cx, |menus, window, cx| {
                menus.opened += 1;
                menus.open_apart(window, cx);
            });
        }
        let menus = self.menus.clone();
        div()
            .size_full()
            .p(margin)
            .font_family(".SystemUIFont")
            .text_color(theme.colors.text_primary)
            .when(margin == px(0.), |all| all.bg(theme.colors.background))
            .children(menu.map(|menu| {
                menu.apart(self.owner, margin)
                    .on_dismiss(move |window, cx| {
                        let _ = menus.update(cx, |menus, cx| menus.closed(window, cx));
                    })
            }))
    }
}

#[cfg(test)]
mod tests {
    use goosic_gpui::state::Order;
    use goosic_gpui::web_host::protocol::{Change, Command, Engine, Event, OwnPlaylist};
    use goosic_protocol::{
        AccountSummary, AccountsSnapshot, CatalogItem, CatalogItemKind, CatalogPage,
    };
    use gpui::{point, TestAppContext, VisualTestContext};

    use super::*;

    // Where each is in the menu of a song in the listener's own playlist, and in Up Next.
    const PLAY: usize = 0;
    const MOVE_UP: usize = 7;
    const MOVE_DOWN: usize = 8;
    const REMOVE: usize = 9;
    const QUEUE_PLAY: usize = 0;
    const QUEUE_UP: usize = 2;
    const QUEUE_REMOVE: usize = 4;

    fn page(names: &str) -> Box<CatalogPage> {
        let song = |name: char| CatalogItem {
            kind: CatalogItemKind::Song,
            id: name.into(),
            title: name.into(),
            subtitle: String::new(),
            artist: None,
            artist_id: None,
            album: None,
            album_id: None,
            duration: None,
            thumbnail: None,
            video_id: Some(name.into()),
            explicit: false,
            color: None,
        };
        Box::new(CatalogPage {
            tracks: names.chars().map(song).collect(),
            ..Default::default()
        })
    }

    fn navigation_fixture(name: &str) -> Track {
        let mut track = Track::from_catalog(&page("a").tracks[0]).unwrap();
        track.id = name.into();
        track.video_id = name.into();
        track.title = name.into();
        track.album = format!("Album {name}");
        track.album_id = Some(format!("MPRE_{name}"));
        track.artist = format!("Artist {name}, Another artist");
        track.artist_id = Some(format!("UC_{name}"));
        track
    }

    #[test]
    fn album_then_artist_uses_the_catalog_browse_ids_or_none() {
        let mut track = navigation_fixture("one");
        assert_eq!(
            track_navigation(&track),
            [
                Some((
                    EntityReference::Album("MPRE_one".into()),
                    "Album one".into()
                )),
                Some((
                    EntityReference::Artist("UC_one".into()),
                    "Artist one, Another artist".into()
                )),
            ],
        );
        track.album_id = None;
        assert_eq!(track_navigation(&track)[0], None, "album text is not an ID");
        track.artist_id = Some(" ".into());
        assert_eq!(track_navigation(&track), [None, None]);
    }

    #[gpui::test]
    fn both_player_menus_navigate_the_clicked_song_not_the_next_song(cx: &mut TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let choices = Rc::new(std::cell::RefCell::new(Vec::new()));
        let chosen = choices.clone();
        let choose: OnChoose = Rc::new(move |choice, _, _| {
            if let Choice::Open(entity, title) = choice {
                chosen.borrow_mut().push((entity, title));
            }
        });
        let menus_state = state.clone();
        let menus_player = player.clone();
        let (menus, cx) =
            cx.add_window_view(|_, cx| Menus::new(menus_state, menus_player, choose, cx));
        let first = navigation_fixture("one");
        let second = navigation_fixture("two");
        let mut missing = first.clone();
        missing.album_id = None;
        // The short popup first/second actions, missing album skipped, and both actions
        // in the full player/row context menu after Start Radio.
        for (kind, downs, expected) in [
            (
                Kind::TrackNavigation(Box::new(first.clone())),
                1,
                EntityReference::Album("MPRE_one".into()),
            ),
            (
                Kind::TrackNavigation(Box::new(first.clone())),
                2,
                EntityReference::Artist("UC_one".into()),
            ),
            (
                Kind::TrackNavigation(Box::new(missing)),
                1,
                EntityReference::Artist("UC_one".into()),
            ),
            (Kind::Player, 2, EntityReference::Album("MPRE_one".into())),
            (Kind::Player, 3, EntityReference::Artist("UC_one".into())),
            (
                Kind::Song(Box::new(first.clone()), From::Player),
                2,
                EntityReference::Album("MPRE_one".into()),
            ),
        ] {
            choices.borrow_mut().clear();
            player.update(cx, |player, cx| player.show(Some(&first), cx));
            menus.update_in(cx, |menus, window, cx| {
                menus.open(kind, point(px(9.), px(9.)), false, window, cx);
            });
            cx.run_until_parked();
            player.update(cx, |player, cx| player.show(Some(&second), cx));
            state.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            for _ in 0..downs {
                cx.simulate_keystrokes("down");
            }
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert_eq!(choices.borrow().len(), 1);
            assert_eq!(choices.borrow()[0].0, expected);
            assert!(menus.read_with(cx, |menus, _| menus.open.is_none()));
        }
    }

    /// The last thing asked of the web host.
    fn asked(state: &mut ShellState) -> Option<Command> {
        let orders = state.take_orders().into_iter();
        let mut asked = orders.filter_map(|order| match order {
            Order::Host(command) => Some(command),
            _ => None,
        });
        asked.next_back()
    }

    /// Answers a read of the playlist with these songs, each an entry named after it.
    fn answer(state: &mut ShellState, songs: &str) {
        let Some(Command::Read { request_id, .. }) = asked(state) else {
            panic!("the playlist was not read");
        };
        state.hear(Event::Page {
            request_id,
            page: page(songs),
            entries: songs.chars().map(|name| Some(format!("{name}1"))).collect(),
            cursor: None,
        });
    }

    fn read(state: &mut ShellState) {
        let playlist = EntityReference::Playlist("PL1".into());
        assert!(state.open_entity(playlist, "Mine".into()).is_ok());
    }

    /// The menus alone, over a playlist of the listener's own that holds a to e.
    fn open(cx: &mut TestAppContext) -> (Entity<ShellState>, &mut VisualTestContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        state.update(cx, |state, _| {
            state.accounts = Some(AccountsSnapshot {
                active_account_id: Some("1".into()),
                epoch: 1,
                accounts: vec![AccountSummary {
                    id: "1".into(),
                    webkit_profile_id: "2".into(),
                    display_name: "Example".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            state.library.playlists = vec![OwnPlaylist {
                id: "PL1".into(),
                title: "Mine".into(),
                subtitle: String::new(),
                thumbnail: None,
            }];
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            read(state);
            answer(state, "abcde");
            assert!(state.can_edit_page());
        });
        let choose: OnChoose = Rc::new(|_, _, _| {});
        let menus = state.clone();
        let (_, cx) = cx.add_window_view(|_, cx| Menus::new(menus, player, choose, cx));
        (state, cx)
    }

    /// Opens a song's menu, lets `meanwhile` happen, and chooses one of its items.
    fn choose(
        kind: Kind,
        item: usize,
        meanwhile: impl FnOnce(&mut ShellState),
        state: &Entity<ShellState>,
        cx: &mut VisualTestContext,
    ) {
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        menus.update_in(cx, |menus, window, cx| {
            menus.open(kind, point(px(9.), px(9.)), false, window, cx)
        });
        cx.run_until_parked();
        state.update(cx, |state, cx| {
            meanwhile(state);
            cx.notify();
        });
        cx.run_until_parked();
        for _ in 0..=item {
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| menus.open.is_none()));
    }

    fn row(state: &ShellState, place: usize) -> Kind {
        let (_, track) = state.rows().swap_remove(place);
        Kind::Row(Box::new(track), place)
    }

    /// The account takes the first song out, as it was asked to before the menu opened.
    fn first_goes(state: &mut ShellState) {
        let Some(Command::Change { request_id, .. }) = asked(state) else {
            panic!("nothing was to be removed");
        };
        state.hear(Event::Changed {
            request_id,
            playlist_id: None,
            playlists: Vec::new(),
        });
        assert_eq!(state.rows().len(), 4);
    }

    /// The entry that was asked to be removed or moved, and what it was to go before.
    fn changed(state: &mut ShellState) -> Option<(String, Option<String>)> {
        match asked(state)? {
            Command::Change { change, .. } => match change {
                Change::RemoveFromPlaylist { set_video_id, .. } => Some((set_video_id, None)),
                Change::MovePlaylistItem {
                    set_video_id,
                    successor_set_video_id,
                    ..
                } => Some((set_video_id, successor_set_video_id)),
                other => panic!("{other:?}"),
            },
            _ => None,
        }
    }

    #[gpui::test]
    fn a_menu_removes_its_song_once_the_row_above_has_gone(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let c = state.update(cx, |state, _| {
            assert!(state.remove_from_page_playlist(0).is_ok());
            row(state, 2)
        });
        choose(c, REMOVE, first_goes, &state, cx);
        assert_eq!(
            state.update(cx, |state, _| changed(state)),
            Some(("c1".into(), None))
        );
    }

    #[gpui::test]
    fn a_menu_moves_its_song_up_from_where_it_is(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let c = state.update(cx, |state, _| {
            assert!(state.remove_from_page_playlist(0).is_ok());
            row(state, 2)
        });
        choose(c, MOVE_UP, first_goes, &state, cx);
        let asked = state.update(cx, |state, _| changed(state));
        assert_eq!(asked, Some(("c1".into(), Some("b1".into()))));
    }

    #[gpui::test]
    fn a_menu_moves_its_song_down_from_where_it_is(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let c = state.update(cx, |state, _| {
            assert!(state.remove_from_page_playlist(0).is_ok());
            row(state, 2)
        });
        choose(c, MOVE_DOWN, first_goes, &state, cx);
        let asked = state.update(cx, |state, _| changed(state));
        assert_eq!(asked, Some(("c1".into(), Some("e1".into()))));
    }

    #[gpui::test]
    fn a_menu_plays_its_song_once_the_page_was_read_again(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let b = state.update(cx, |state, _| {
            read(state);
            row(state, 1)
        });
        choose(b, PLAY, |state| answer(state, "zabcde"), &state, cx);
        state.read_with(cx, |state, _| {
            assert_eq!(state.current_track().unwrap().video_id, "b");
        });
    }

    #[gpui::test]
    fn a_menu_in_up_next_follows_its_song(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        for item in [QUEUE_PLAY, QUEUE_UP, QUEUE_REMOVE] {
            let (c, first) = state.update(cx, |state, _| {
                state.play_from_page(1);
                let queue = state.queue().entries;
                let song = state.queue_track(queue[2]).unwrap().clone();
                (Kind::Song(Box::new(song), From::Queue(queue[2])), queue[0])
            });
            // The first song leaves the queue and another starts.
            let shift = |state: &mut ShellState| {
                state.remove_from_queue(first);
                state.move_track(true, true, 0.);
                state.move_track(true, true, 0.);
            };
            choose(c, item, shift, &state, cx);
            state.read_with(cx, |state, _| {
                let queue = state.queue();
                let name = |entry: &u64| state.queue_track(*entry).unwrap().video_id.clone();
                let songs: String = queue.entries.iter().map(name).collect();
                let playing = state.current_track().unwrap().video_id.clone();
                match item {
                    QUEUE_PLAY => assert_eq!((&*songs, &*playing), ("bcde", "c")),
                    QUEUE_UP => assert_eq!(songs, "cbde"),
                    _ => assert_eq!(songs, "bde"),
                }
            });
        }
    }

    #[test]
    fn a_menu_with_its_own_window_stays_on_the_screen() {
        let screen = Bounds::new(point(px(0.), px(25.)), gpui::size(px(1000.), px(700.)));
        let size = gpui::size(px(200.), px(300.));
        let at =
            |x: f32, y: f32, above| placed(point(px(x), px(y)), above, size, Some(screen)).origin;
        assert_eq!(at(100., 100., false), point(px(100.), px(100.)));
        assert_eq!(at(100., 500., true), point(px(100.), px(200.)));
        assert_eq!(at(990., 700., false), point(px(794.), px(419.)));
        assert_eq!(at(100., 100., true).y, px(31.));
        let tall = gpui::size(px(200.), px(900.));
        let held = placed(point(px(0.), px(0.)), false, tall, Some(screen));
        assert_eq!(held.size.height, px(688.));
    }
}
