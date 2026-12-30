//! Every menu of actions: a song's, a card's, a page's, the player's More and the account's
//! (UI_DESIGN.md, menus). A song offers the same things wherever it is pressed.
//!
//! The kit's menus have no submenus, so an entry that leads to more replaces the menu with another
//! in the same place. Each window holds one [`Menus`].

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use goosic_gpui::state::{PageRow, Place, PlaylistIntent, Playlists, ShellState};
use goosic_gpui::web_host::protocol::{Privacy, Rating};
use goosic_gpui_kit::{
    glass_surface_rounded, themed, Glass, Icon, Menu, MenuItem, Origin, Radius, Source, Spot, Theme,
};
use goosic_shell_support::catalog::{Card, CardAction, Track};
use goosic_shell_support::listen_later::Item;
use goosic_shell_support::navigation::EntityReference;
use goosic_shell_support::queue::PlayNext;
use goosic_shell_support::sidebar_pins::{Pin, PinKey, PinScope, LIMIT};
use goosic_shell_support::track_order::TrackOrder;
use gpui::popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions};
use gpui::{
    canvas, div, img, prelude::*, px, AnyWindowHandle, App, Bounds, ClipboardItem, Context, Div,
    Entity, FocusHandle, HitboxBehavior, LongPressEvent, MouseButton, Pixels, Point, RenderImage,
    Subscription, TouchPhase, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};

use crate::desktop::{Desktop, Live, LINGERS};
use crate::dialog::Ask;
use crate::mini_player::{Backing, Form};
use crate::page::{cover, Choice, OnChoose};
use crate::player::Player;
use crate::preferences::Preferences;
use crate::queue_panel::QueuePanel;

/// Where a song was pressed, for what only makes sense there.
#[derive(Clone)]
pub enum From {
    List,
    /// A row of the page, by its song: the rows can move while the menu is open.
    Row(PageRow),
    Queue(u64, Option<WeakEntity<QueuePanel>>),
    Player,
}

#[derive(Clone)]
pub enum Kind {
    Song(Box<Track>, From),
    /// The song at this place in the page's own list. Its menu opens as a [`Kind::Song`].
    Row(Box<Track>, usize),
    Card(EntityReference, String),
    PublicCard(EntityReference, String, PublicPinTarget),
    /// The album, playlist or artist on screen.
    Page,
    PublicAlbumPage(PublicPinTarget),
    /// A toolbar More button must never retarget to the next artist or account.
    ArtistPage(ArtistPageTarget),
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
    /// How the Library is sorted.
    LibraryOrder,
}

/// One confirmed Library/account context shared by the cards drawn on a settled page.
#[derive(Clone, PartialEq, Eq)]
pub struct PinContext {
    scope: PinScope,
    route: String,
}

impl PinContext {
    pub fn capture(state: &ShellState) -> Option<Rc<Self>> {
        let scope = state.sidebar_pin_scope()?;
        (state.page.is_some() && state.loading().is_none() && state.failed().is_none()).then(|| {
            Rc::new(Self {
                scope,
                route: state.route.clone(),
            })
        })
    }

    pub fn scope(&self) -> &PinScope {
        &self.scope
    }

    fn valid(&self, state: &ShellState) -> bool {
        state.sidebar_pin_scope().as_ref() == Some(&self.scope)
            && state.route == self.route
            && state.page.is_some()
            && state.loading().is_none()
            && state.failed().is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PinSource {
    Card,
    Detail,
}

/// Pin intent from a catalog CardAction::Show or the settled detail route, never a
/// song/video id, a title search, or a saved-tracks browse alias.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicPinTarget {
    context: Rc<PinContext>,
    pin: Pin,
    source: PinSource,
}

impl PublicPinTarget {
    fn new(
        context: &Rc<PinContext>,
        entity: &EntityReference,
        title: &str,
        source: PinSource,
    ) -> Option<Self> {
        if !matches!(
            entity,
            EntityReference::Album(_) | EntityReference::Artist(_)
        ) {
            return None;
        }
        let key = PinKey::entity(entity)?;
        let pin = Pin::new(key, title)?;
        Some(Self {
            context: Rc::clone(context),
            pin,
            source,
        })
    }

    pub fn card(context: &Rc<PinContext>, entity: &EntityReference, title: &str) -> Option<Self> {
        Self::new(context, entity, title, PinSource::Card)
    }

    pub fn detail(context: &Rc<PinContext>, entity: &EntityReference, title: &str) -> Option<Self> {
        Self::new(context, entity, title, PinSource::Detail)
    }

    /// With the cover beside the title it was chosen by.
    pub fn pictured(mut self, picture: Option<&str>) -> Self {
        self.pin = self.pin.with_picture(picture);
        self
    }

    fn valid(&self, state: &ShellState) -> bool {
        if !self.context.valid(state) {
            return false;
        }
        let Some(page) = state.page.as_ref() else {
            return false;
        };
        let same = |entity: &EntityReference, title: &str| {
            PinKey::entity(entity)
                .and_then(|key| Pin::new(key, title))
                .is_some_and(|pin| (&pin.key, &pin.title) == (&self.pin.key, &self.pin.title))
        };
        match self.source {
            PinSource::Card => page.shelves.iter().any(|shelf| {
                shelf.cards.iter().any(|card|
                matches!(&card.action, Some(CardAction::Show(entity)) if same(entity, &card.title))
            )
            }),
            PinSource::Detail => matches!(goosic_gpui::state::Place::parse(&state.route),
                Some(goosic_gpui::state::Place::Entity { entity, .. }) if same(&entity, &page.title)),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ArtistPageTarget {
    route: String,
    scope: Option<uuid::Uuid>,
    epoch: Option<u64>,
    account: Option<String>,
    signed_in: bool,
    pin: Option<PublicPinTarget>,
}

impl ArtistPageTarget {
    pub fn capture(state: &ShellState) -> Option<Self> {
        let Some(goosic_gpui::state::Place::Entity {
            entity: entity @ EntityReference::Artist(_),
            ..
        }) = goosic_gpui::state::Place::parse(&state.route)
        else {
            return None;
        };
        let pin = PinContext::capture(state).and_then(|context| {
            let page = state.page.as_ref()?;
            PublicPinTarget::detail(&context, &entity, &page.title)
        });
        let target = Self {
            route: state.route.clone(),
            scope: state.inbox_profile(),
            epoch: state.accounts.as_ref().map(|a| a.epoch),
            account: state
                .accounts
                .as_ref()
                .and_then(|a| a.active_account_id.clone()),
            signed_in: state.signed_in(),
            pin,
        };
        target.valid(state).then_some(target)
    }

    fn valid(&self, state: &ShellState) -> bool {
        state.route == self.route
            && state.page.is_some()
            && state.loading().is_none()
            && state.failed().is_none()
            && self.signed_in == state.signed_in()
            && !state.account_busy()
            && !state.changing_account()
            && !state.accounts_refreshing()
            && !state.session_expired
            && (!self.signed_in || self.scope.is_some())
            && self.scope == state.inbox_profile()
            && self.epoch == state.accounts.as_ref().map(|a| a.epoch)
            && self.account.as_ref()
                == state
                    .accounts
                    .as_ref()
                    .and_then(|a| a.active_account_id.as_ref())
    }
}

#[derive(Clone)]
struct PlaylistPinTarget {
    owner: PinScope,
    key: String,
    /// A page menu must stay on the particular detail route it opened from.
    /// A card's named target is independent of which page is showing.
    route: Option<String>,
}

impl PlaylistPinTarget {
    fn capture(state: &ShellState, kind: &Kind) -> Option<Self> {
        use goosic_gpui::state::Place;
        let (id, route) = match kind {
            Kind::Card(EntityReference::Playlist(id), _) => (id.clone(), None),
            Kind::Page => match Place::parse(&state.route)? {
                Place::Entity {
                    entity: EntityReference::Playlist(id),
                    ..
                } => (id, Some(state.route.clone())),
                _ => return None,
            },
            _ => return None,
        };
        let target = Self {
            owner: crate::sidebar::pin_scope(state)?,
            key: goosic_shell_support::sidebar_pins::playlist_key(&id)?.to_owned(),
            route,
        };
        target.valid(state).then_some(target)
    }

    fn valid(&self, state: &ShellState) -> bool {
        use goosic_gpui::state::Place;
        state.sidebar_pin_scope().as_ref() == Some(&self.owner)
            && crate::sidebar::own(state, &self.key)
            && self.route.as_ref().is_none_or(|route| {
                route == &state.route && state.loading().is_none() && state.failed().is_none()
                    && matches!(Place::parse(route), Some(Place::Entity {
                        entity: EntityReference::Playlist(id), ..
                    }) if goosic_shell_support::sidebar_pins::playlist_key(&id) == Some(self.key.as_str()))
            })
    }
}

/// What must stay as it was for the picture a menu came out of to be where it was.
#[derive(Clone)]
enum Stands {
    /// It is in the page with this route.
    Page(String),
    /// It is this row of the page with this route, at this place.
    Row(String, PageRow, Option<usize>),
    /// It is the row of this queue entry, at this place.
    Queue(u64, Option<usize>),
}

impl Stands {
    fn of(kind: &Kind, state: &ShellState) -> Option<Self> {
        match kind {
            Kind::Song(_, From::Queue(entry, _)) => {
                Some(Self::Queue(*entry, Self::queued(*entry, state)))
            }
            Kind::Song(_, From::Row(row)) => {
                let place = state.place_of(row);
                Some(Self::Row(state.at().to_owned(), row.clone(), place))
            }
            _ => None,
        }
    }

    fn queued(entry: u64, state: &ShellState) -> Option<usize> {
        state.queue().entries.iter().position(|id| *id == entry)
    }

    fn still(&self, state: &ShellState) -> bool {
        match self {
            Self::Page(route) => route == state.at(),
            Self::Row(route, row, place) => route == state.at() && *place == state.place_of(row),
            Self::Queue(entry, place) => *place == Self::queued(*entry, state),
        }
    }
}

/// A menu that has closed and folds away.
#[derive(Clone)]
struct Folding {
    menu: Menu,
    of: usize,
    since: Instant,
    stands: Option<Stands>,
    /// What it came out of has gone, and it folds into nothing instead.
    gone: bool,
}

struct Open {
    kind: Kind,
    at: Point<Pixels>,
    /// What it comes out of and folds back into.
    from: Option<Source>,
    stands: Option<Stands>,
    above: bool,
    // Freeze the song at menu opening, not whichever one happens to be playing on a redraw.
    player_song: Option<Box<Track>>,
    /// Freeze both the verified profile and the owned playlist when opening the menu.
    /// A state refresh may redraw the menu over a completely different page/account.
    pin_target: Option<PlaylistPinTarget>,
    /// Queue indices, and even entry IDs after a profile change, are not durable targets.
    move_next: Option<MoveNext>,
    playlist_intent: Option<PlaylistIntent>,
    signed_in: bool,
    playlist_stale: bool,
    /// Freeze destination identity/order once this submenu receives its first known listing.
    /// No private playlist names are retained: resolve those again from the current library.
    add_to_ids: Option<Vec<String>>,
}

/// One offer to play an occurrence next, bound to the account it was made for. The queue
/// rules are `goosic_shell_support::queue::PlayNext`.
#[derive(Clone, PartialEq, Eq)]
struct MoveNext {
    offer: PlayNext,
    epoch: u64,
    profile: Option<(String, String)>,
}

impl MoveNext {
    fn capture(state: &ShellState, entry: u64) -> Option<Self> {
        if !state.account_metadata_available()
            || state.accounts_refreshing()
            || state.changing_account()
        {
            return None;
        }
        let offer = PlayNext::capture(&state.queue(), entry)?;
        let accounts = state.accounts.as_ref()?;
        let account = state.account();
        if accounts.active_account_id.as_deref() != account.map(|a| a.id.as_str()) {
            return None;
        }
        Some(Self {
            offer,
            epoch: accounts.epoch,
            profile: account.map(|a| (a.id.clone(), a.webkit_profile_id.clone())),
        })
    }

    fn available(&self, state: &ShellState) -> bool {
        Self::capture(state, self.offer.entry).as_ref() == Some(self)
    }

    fn apply(&self, state: &mut ShellState) -> bool {
        if self.available(state) {
            state.move_in_queue(self.offer.entry, self.offer.next);
            state.say("Moved to play next.");
            true
        } else {
            state.say("The queue changed. Open the song’s menu again.");
            false
        }
    }
}

pub struct Menus {
    state: Entity<ShellState>,
    player: Entity<Player>,
    choose: OnChoose,
    /// Whether these are the mini player's, whose More also leads back to the main window.
    mini: bool,
    /// The full player is open under them.
    pub in_full: bool,
    open: Option<Open>,
    /// How many were opened. A right click elsewhere closes one menu and opens the next before
    /// anything is drawn, and only its number tells the next from the one that had the keyboard.
    opened: usize,
    /// What replaces the menu that is closing.
    next: Option<Kind>,
    /// The open menu's own hold on the keyboard, the same for one that replaces it.
    keyboard: FocusHandle,
    /// The menu as it was last drawn here, and one that has closed and folds away: when that began,
    /// and which it was.
    drawn: Option<(Menu, Option<Stands>)>,
    drawn_of: usize,
    folding: Option<Folding>,
    /// Where the keyboard was, to go back to.
    focus: Option<FocusHandle>,
    /// The mini player's menu has a window of its own, which can reach past the mini player's edge.
    apart: Option<Apart>,
    /// The system would not open one, and the menu is drawn in the mini player's window.
    inside: bool,
    /// The screen from before the mini player's menu opened, for its glass.
    desktop: Option<Desktop>,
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

fn item(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    icon: Icon,
    act: Act,
) -> MenuItem {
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
        usable(&track.album_id).map(|id| {
            // An album read from a menu comes without its name.
            let name = match track.album.as_str() {
                "" => "Album",
                name => name,
            };
            (EntityReference::Album(id), name.to_owned())
        }),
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
/// It comes out of what `origin` marks there.
pub fn with_menu(element: impl IntoElement, kind: Kind, origin: &Origin, choose: &OnChoose) -> Div {
    let (pressed, typed, touched) = (choose.clone(), choose.clone(), choose.clone());
    // All three handlers show the same captured menu. Keep one owned snapshot across
    // them, rather than copying the track/card metadata twice for every visible row.
    let kind = Rc::new(kind);
    let (again, held) = (kind.clone(), kind.clone());
    let (from_press, from_key, from_touch) = (origin.clone(), origin.clone(), origin.clone());
    // What a finger does instead of a right click: hold still.
    let long_press = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let origin = from_touch.clone();
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                let over = phase.bubble() && hitbox.is_hovered(window);
                if event.phase == TouchPhase::Started && over {
                    window.prevent_default();
                    cx.stop_propagation();
                    let spot = origin.spot(event.start_position);
                    let menu = Choice::Menu(held.as_ref().clone(), spot, false);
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
                Choice::Menu(
                    kind.as_ref().clone(),
                    from_press.spot(event.position),
                    false,
                ),
                window,
                cx,
            );
            cx.stop_propagation();
        })
        .on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if key.key == "menu" || key.key == "f10" && key.modifiers.shift {
                // The pointer may be anywhere. What has the keyboard is here.
                let at = from_key
                    .outline()
                    .map_or_else(|| window.mouse_position(), |(place, _)| place.center());
                let spot = from_key.spot(at);
                typed(
                    Choice::Menu(again.as_ref().clone(), spot, false),
                    window,
                    cx,
                );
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
            in_full: false,
            open: None,
            opened: 0,
            next: None,
            drawn: None,
            drawn_of: 0,
            folding: None,
            keyboard: cx.focus_handle(),
            focus: None,
            apart: None,
            inside: false,
            desktop: None,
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
        spot: impl Into<Spot>,
        above: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spot = spot.into();
        let kind = match kind {
            Kind::ArtistPage(ref target) if !target.valid(self.state.read(cx)) => return,
            Kind::PublicCard(_, _, ref target) | Kind::PublicAlbumPage(ref target)
                if !target.valid(self.state.read(cx)) =>
            {
                return
            }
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
        let pin_target = PlaylistPinTarget::capture(self.state.read(cx), &kind);
        let song = match &kind {
            Kind::Song(track, _) | Kind::TrackNavigation(track) => Some(track.as_ref()),
            _ => player_song.as_deref(),
        };
        if let Some(song) = song {
            self.state.update(cx, |state, _| state.ask_album(song));
        }
        let move_next = match &kind {
            Kind::Song(_, From::Queue(entry, _)) => MoveNext::capture(self.state.read(cx), *entry),
            _ => None,
        };
        let stands = Stands::of(&kind, self.state.read(cx));
        self.open = Some(Open {
            playlist_intent: self.state.read(cx).playlist_intent(),
            signed_in: self.state.read(cx).signed_in(),
            playlist_stale: false,
            add_to_ids: None,
            move_next,
            pin_target,
            kind,
            at: spot.at,
            from: spot.from,
            stands,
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
        self.refresh_open(cx);
        let theme = cx.global::<Theme>().clone();
        let Some((open, size)) = self.open.as_ref().and_then(|open| {
            let size = self
                .build(open, window.scale_factor(), cx)?
                .size(window, &theme);
            Some((open, size))
        }) else {
            return;
        };
        let mut surface = Surface::of(window, &theme);
        let owner = window.window_handle();
        let screen = window.display(cx);
        let room = screen.as_ref().map(|screen| screen.visible_bounds());
        let corner = window.bounds().origin + open.at;
        let menu = placed(corner, open.above, size, room);
        let mut under = None;
        if surface == Surface::Window(Backing::Blurred) {
            let scale = window.scale_factor();
            if let Some(desktop) = self.desktop.as_mut().filter(|desktop| desktop.holds()) {
                desktop.stay();
            } else {
                self.desktop = screen
                    .as_ref()
                    .and_then(|screen| Desktop::see(screen.bounds(), scale));
            }
            under = self
                .desktop
                .as_ref()
                .and_then(|desktop| desktop.under(menu, scale));
            if under.is_some() {
                surface = Surface::Spark;
            }
        }
        let margin = surface.margin();
        let bounds = menu.dilate(margin);
        // The same place, seen from the menu's window, which cuts off what is past its edge.
        let from = self.open.as_ref().and_then(|open| open.from.clone());
        let from = from.and_then(|from| {
            let (place, round) = from.outline;
            let shift = window.bounds().origin - bounds.origin;
            let whole = Bounds::new(Point::default(), bounds.size);
            let seen = Bounds::new(place.origin + shift, place.size).intersect(&whole);
            let least = seen.size.width.min(seen.size.height);
            (least > px(0.)).then(|| {
                let picture = from.picture.filter(|_| seen.size == place.size);
                Source::at((seen, round.min(least / 2.)), picture)
            })
        });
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
                    window_background: surface.background(),
                    window_decorations: Some(gpui::WindowDecorations::Client),
                    ..Default::default()
                };
                let shown = menus.clone();
                let under = under.clone();
                let from = from.clone();
                let opening = cx.update(|_, cx| {
                    cx.open_window(options, move |window, cx| {
                        cx.new(|cx| {
                            let fits = (size, surface);
                            let mut menu =
                                MenuWindow::new(shown, owner, of, fits, under, window, cx);
                            menu.from = from;
                            menu
                        })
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
                    .update(cx, |menu, window, cx| menu.fold(window, cx));
            });
        }
    }

    /// The next menu looks at the screen again, unless it opens at once. The picture is let go of.
    fn leave_desktop(&mut self, cx: &mut Context<Self>) {
        let Some(desktop) = &mut self.desktop else {
            return;
        };
        desktop.leave();
        cx.spawn(async move |menus, cx| {
            cx.background_executor().timer(LINGERS).await;
            let _ = menus.update(cx, |menus, _| {
                if !menus.desktop.as_ref().is_some_and(Desktop::holds) {
                    menus.desktop = None;
                }
            });
        })
        .detach();
    }

    /// Closes the mini player's menu for a press outside it, and says whether one was open.
    pub fn leave(&mut self, cx: &mut Context<Self>) -> bool {
        if self.inside || self.open.is_none() {
            return false;
        }
        self.close_apart(cx);
        self.leave_desktop(cx);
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
        } else {
            self.leave_desktop(cx);
            if let Some(focus) = self.focus.take().filter(|_| kept) {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    fn then(&self, kind: Kind, cx: &Context<Self>) -> Act {
        let menus = cx.entity().downgrade();
        Rc::new(move |_, cx| {
            let _ = menus.update(cx, |menus, _| menus.next = Some(kind.clone()));
        })
    }

    /// An earlier rendered row can still have an event callback. Never transfer its
    /// track or action to an independently opened menu's account.
    fn playlist_action(&self, action: Act, cx: &Context<Self>) -> Act {
        let intent = self
            .open
            .as_ref()
            .and_then(|open| open.playlist_intent.clone());
        self.playlist_action_for(action, intent, cx)
    }

    fn playlist_action_for<I: std::borrow::Borrow<PlaylistIntent> + 'static>(
        &self,
        action: Act,
        intent: Option<I>,
        cx: &Context<Self>,
    ) -> Act {
        let menus = cx.entity().downgrade();
        let opened = self.opened;
        Rc::new(move |window, cx| {
            let Some(menus) = menus.upgrade() else { return };
            let current = menus.read(cx);
            let still_open = current.opened == opened
                && intent.as_ref().is_some_and(|intent| {
                    let intent: &PlaylistIntent = std::borrow::Borrow::borrow(intent);
                    current
                        .open
                        .as_ref()
                        .filter(|open| !open.playlist_stale)
                        .and_then(|open| open.playlist_intent.as_ref())
                        == Some(intent)
                        && current.state.read(cx).playlist_intent_live(intent)
                });
            if still_open {
                action(window, cx);
            }
        })
    }

    fn owned_playlist_target(&self, id: &str, cx: &App) -> Option<PlaylistPinTarget> {
        let open = self.open.as_ref().filter(|open| !open.playlist_stale)?;
        let target = open.pin_target.as_ref()?;
        (goosic_shell_support::sidebar_pins::playlist_key(id) == Some(target.key.as_str())
            && target.valid(self.state.read(cx)))
        .then(|| target.clone())
    }

    /// Edit actions may outlive the row that offered them; do not let a delayed click
    /// retarget an independently changed page, account or owned-list snapshot.
    fn owned_playlist_action(&self, id: &str, action: Act, cx: &Context<Self>) -> Act {
        let Some(target) = self.owned_playlist_target(id, cx) else {
            return Rc::new(|_, _| {});
        };
        let state = self.state.clone();
        self.playlist_action(
            Rc::new(move |window, cx| {
                if target.valid(state.read(cx)) {
                    action(window, cx);
                }
            }),
            cx,
        )
    }

    fn then_playlist(&self, track: &Track, refresh: bool, cx: &Context<Self>) -> Act {
        let again = self.then(Kind::AddTo(Box::new(track.clone())), cx);
        let action = if refresh {
            let state = self.state.clone();
            let ask = asks(&self.state, ShellState::load_user_playlists);
            Rc::new(move |window: &mut Window, cx: &mut App| {
                // A retained Retry callback cannot restart a request that has already recovered.
                if state.read(cx).library.playlists_are == Playlists::Failed {
                    ask(window, cx);
                    again(window, cx);
                }
            }) as Act
        } else {
            again
        };
        self.playlist_action(action, cx)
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
            From::Queue(entry, panel) => {
                let entry = *entry;
                menu = menu.item(item(
                    "play",
                    "Play",
                    Icon::Play,
                    asks(&self.state, move |state| state.jump_to(entry)),
                ));
                if let Some(target) = self.open.as_ref().and_then(|open| open.move_next.clone()) {
                    let enabled = target.available(state);
                    let panel = panel.clone();
                    let state = self.state.clone();
                    menu = menu.item(
                        item(
                            "move-to-play-next",
                            "Move to Play Next",
                            Icon::Next,
                            Rc::new(move |_, cx| {
                                let moved = state.update(cx, |state, cx| {
                                    let moved = target.apply(state);
                                    cx.notify();
                                    moved
                                });
                                if moved {
                                    if let Some(panel) = &panel {
                                        let _ = panel.update(cx, |panel, cx| {
                                            panel.reveal_entry(target.offer.entry, cx)
                                        });
                                    }
                                }
                            }),
                        )
                        .disabled(!enabled),
                    );
                }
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
        let seed = track.clone();
        menu = menu.item(item(
            "start-radio",
            "Start Radio",
            Icon::Radio,
            asks(&self.state, move |state| state.start_station(seed.clone())),
        ));
        if let From::Queue(entry, _) = *from {
            if let Some(place) = queue.entries.iter().position(|one| *one == entry) {
                let last = place + 1 == queue.entries.len();
                menu = menu
                    .item(MenuItem::separator())
                    .item(
                        item(
                            "move-up",
                            "Move Up",
                            Icon::ChevronUp,
                            asks(&self.state, move |state| {
                                state.move_in_queue(entry, place.saturating_sub(1))
                            }),
                        )
                        .shortcut(crate::shortcuts::alt_hint(true))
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
                        .shortcut(crate::shortcuts::alt_hint(false))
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
            let can_act = self
                .open
                .as_ref()
                .and_then(|open| open.playlist_intent.as_ref())
                .is_some_and(|intent| state.playlist_intent_live(intent));
            let rate = |status: Rating| {
                let track = track.clone();
                self.playlist_action(
                    asks(&self.state, move |state| {
                        let _ = state.toggle_rating(&track, status);
                    }),
                    cx,
                )
            };
            let rating_item = |id, label, icon, status| {
                if can_act {
                    item(id, label, icon, rate(status))
                } else {
                    MenuItem::new(id, label).icon(icon).disabled(true)
                }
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
                .item(rating_item("like", like, heart, Rating::Like))
                .item(rating_item(
                    "dislike",
                    dislike,
                    Icon::Dislike,
                    Rating::Dislike,
                ))
                .item(if can_act {
                    item(
                        "add-to-playlist",
                        "Add to Playlist…",
                        Icon::Plus,
                        self.then_playlist(track, false, cx),
                    )
                } else {
                    MenuItem::new("add-to-playlist", "Add to Playlist…")
                        .icon(Icon::Plus)
                        .disabled(true)
                });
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
                                item("row-up", "Move Up", Icon::ChevronUp, shift(true)).disabled(
                                    !place.is_some_and(|place| {
                                        state.can_move_in_page_playlist(place, true)
                                    }),
                                ),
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
        menu = self.navigation(menu.item(MenuItem::separator()), track, cx);
        if matches!(from, From::Player) {
            menu = self.song_pins(menu, track, cx);
        }
        let link = ShellState::link_for(track);
        menu = menu.item(self.later_item(Item::Song(Box::new(track.clone())), state, cx));
        menu.item(item(
            "copy-link",
            "Copy Link",
            Icon::Link,
            copies(&self.state, link),
        ))
    }

    /// One press either way: what is kept needs no name and no window.
    fn later_item(&self, kept: Item, state: &ShellState, cx: &Context<Self>) -> MenuItem {
        let saved = state.later().has(&kept.key());
        item(
            "listen-later",
            if saved {
                "Remove from Listen Later"
            } else {
                "Listen Later"
            },
            Icon::Clock,
            self.entity_action(
                asks(&self.state, move |state| state.toggle_later(kept.clone())),
                cx,
            ),
        )
    }

    /// An album or a playlist with the cover it is shown with, from the card or the page.
    fn later_entity(
        &self,
        entity: &EntityReference,
        title: &str,
        state: &ShellState,
    ) -> Option<Item> {
        let page = state.page.as_ref()?;
        let shows = CardAction::Show(entity.clone());
        let card = page
            .shelves
            .iter()
            .flat_map(|shelf| &shelf.cards)
            .find(|card| card.action.as_ref() == Some(&shows))
            .cloned()
            .unwrap_or_else(|| {
                let own = matches!(Place::parse(&state.route),
                    Some(Place::Entity { entity: shown, .. }) if shown == *entity);
                Card {
                    id: String::new(),
                    title: title.to_owned(),
                    subtitle: String::new(),
                    action: None,
                    thumbnail: page.cover().filter(|_| own).map(str::to_owned),
                    color: None,
                }
            });
        goosic_gpui::state::later_item(&shows, &card)
    }

    /// The album and the artist of the song that plays, for the sidebar. The full player covers the
    /// pages they could be pinned from.
    fn song_pins(&self, mut menu: Menu, track: &Track, cx: &Context<Self>) -> Menu {
        let state = self.state.read(cx);
        let Some(owner) = state.sidebar_pin_scope() else {
            return menu;
        };
        let track = &state.with_album(track);
        let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
        let full = pins.list(owner.profile).len() >= LIMIT;
        let [album, artist] = track_navigation(track);
        for (id, what, target, picture) in [
            ("pin-album", "Album", album, track.thumbnail.as_deref()),
            ("pin-artist", "Artist", artist, None),
        ] {
            let pin = target.and_then(|(entity, title)| {
                Some(Pin::new(PinKey::entity(&entity)?, &title)?.with_picture(picture))
            });
            let Some(pin) = pin else { continue };
            let pinned = pins.contains_key(owner.profile, &pin.key);
            let (label, icon, edit) = if pinned {
                let remove = crate::sidebar::PinEdit::Remove(pin.key);
                (format!("Unpin {what} from Sidebar"), Icon::Check, remove)
            } else {
                let insert = crate::sidebar::PinEdit::Insert(pin);
                (format!("Pin {what} to Sidebar"), Icon::Sidebar, insert)
            };
            let (state, owner) = (self.state.clone(), owner.clone());
            let act = move |_: &mut Window, cx: &mut App| {
                crate::sidebar::edit_pins(&state, &owner, &edit, cx);
                // The sidebar may be out of sight.
                let said = match &edit {
                    crate::sidebar::PinEdit::Remove(_) => format!("{what} unpinned."),
                    _ => format!("{what} pinned to the sidebar."),
                };
                state.update(cx, |state, cx| {
                    state.say(said);
                    cx.notify();
                });
            };
            menu = menu.item(item(id, label, icon, Rc::new(act)).disabled(full && !pinned));
        }
        menu
    }

    /// Both actions are always present, in the same order and with the same icons. A missing
    /// browse ID is not a route: announce the item as disabled instead of guessing from text.
    fn navigation(&self, mut menu: Menu, track: &Track, cx: &Context<Self>) -> Menu {
        // Filled in when the lookup asked for as the menu opened answers.
        let track = &self.state.read(cx).with_album(track);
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

    fn public_pin(&self) -> Option<&PublicPinTarget> {
        match &self.open.as_ref()?.kind {
            Kind::PublicCard(_, _, pin) | Kind::PublicAlbumPage(pin) => Some(pin),
            Kind::ArtistPage(target) => target.pin.as_ref(),
            _ => None,
        }
    }

    // Render-time validity alone is not sufficient for a click already queued when the
    // account or route changes. These are the existing page actions with a narrow guard.
    fn entity_action(&self, action: Act, cx: &Context<Self>) -> Act {
        let Some(open) = self.open.as_ref() else {
            return action;
        };
        let artist = match &open.kind {
            Kind::ArtistPage(target) => Some(target.clone()),
            _ => None,
        };
        let pin = self.public_pin().cloned();
        if artist.is_none() && pin.is_none() {
            return action;
        }
        let opened = self.opened;
        let menus = cx.entity().downgrade();
        Rc::new(move |window, cx| {
            let Some(menus) = menus.upgrade() else {
                return;
            };
            let live = menus.read(cx);
            let state = live.state.read(cx);
            if live.opened == opened
                && live.open.as_ref().is_some_and(|open| !open.playlist_stale)
                && artist.as_ref().is_none_or(|target| target.valid(state))
                && pin.as_ref().is_none_or(|target| target.valid(state))
            {
                action(window, cx);
            }
        })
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
            EntityReference::Artist(id)
                if state.signed_in()
                    // The settled hero already offers Subscribe. Keep the toolbar menu
                    // for the other existing actions rather than duplicating the primary control.
                    && !(matches!(self.open.as_ref().map(|o| &o.kind), Some(Kind::ArtistPage(_)))
                         && state.page.as_ref().is_some_and(|p| p.artist.is_some())) =>
            {
                let on = state.is_subscribed(id);
                let id = id.clone();
                menu = menu.item(item(
                    "subscribe",
                    if on { "Unsubscribe" } else { "Subscribe" },
                    if on { Icon::Check } else { Icon::Plus },
                    self.entity_action(
                        asks(&self.state, move |state| {
                            let _ = state.follow_artist(&id, &name, !on);
                        }),
                        cx,
                    ),
                ));
            }
            _ => {}
        }
        if let EntityReference::Playlist(id) = entity {
            if let Some(origin) = self
                .open
                .as_ref()
                .and_then(|o| o.pin_target.as_ref())
                .filter(|origin| {
                    origin.valid(state)
                        && goosic_shell_support::sidebar_pins::playlist_key(id)
                            == Some(origin.key.as_str())
                })
            {
                let owner = origin.owner.clone();
                let frozen = origin.clone();
                let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
                let pinned = pins.contains(owner.profile, id);
                let full = !pinned
                    && pins.list(owner.profile).len() >= goosic_shell_support::sidebar_pins::LIMIT;
                let target = self.state.clone();
                let key = PinKey::playlist(id).expect("checked owned playlist");
                let action = if pinned {
                    crate::sidebar::PinEdit::Remove(key)
                } else {
                    crate::sidebar::PinEdit::Insert(
                        Pin::new(key, "").expect("playlist title unused"),
                    )
                };
                menu = menu.item(if full {
                    MenuItem::new("sidebar-pin-playlist", "Sidebar pin limit reached (30)")
                        .icon(Icon::Sidebar)
                        .disabled(true)
                } else {
                    item(
                        "sidebar-pin-playlist",
                        if pinned {
                            "Unpin from sidebar"
                        } else {
                            "Pin to sidebar"
                        },
                        if pinned { Icon::Check } else { Icon::Sidebar },
                        self.playlist_action(
                            Rc::new(move |_, cx| {
                                if frozen.valid(target.read(cx)) {
                                    crate::sidebar::edit_pins(&target, &owner, &action, cx)
                                }
                            }),
                            cx,
                        ),
                    )
                });
            }
        }
        if let Some(target) = self.public_pin().filter(|target| {
            target.valid(state) && PinKey::entity(entity).as_ref() == Some(&target.pin.key)
        }) {
            let owner = target.context.scope.clone();
            let pin = target.pin.clone();
            let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
            let pinned = pins.contains_key(owner.profile, &pin.key);
            let full = !pinned && pins.list(owner.profile).len() >= LIMIT;
            let action = if pinned {
                crate::sidebar::PinEdit::Remove(pin.key.clone())
            } else {
                crate::sidebar::PinEdit::Insert(pin)
            };
            let state = self.state.clone();
            menu = menu.item(if full {
                MenuItem::new("sidebar-pin-public", "Sidebar pin limit reached (30)")
                    .icon(Icon::Sidebar)
                    .disabled(true)
            } else {
                item(
                    "sidebar-pin-public",
                    if pinned {
                        "Unpin from sidebar"
                    } else {
                        "Pin to sidebar"
                    },
                    if pinned { Icon::Check } else { Icon::Sidebar },
                    self.entity_action(
                        Rc::new(move |_, cx| {
                            crate::sidebar::edit_pins(&state, &owner, &action, cx);
                        }),
                        cx,
                    ),
                )
            });
        }
        match ShellState::link_for_entity(entity) {
            Some(link) => {
                if let Some(kept) = self.later_entity(entity, title, state) {
                    menu = menu.item(self.later_item(kept, state, cx));
                }
                menu.item(item(
                    "copy-link",
                    "Copy Link",
                    Icon::Link,
                    self.entity_action(copies(&self.state, link), cx),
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
            let playing = state.queue_controls().current.is_some();
            if !matches!(entity, EntityReference::Artist(_)) {
                menu = menu.item(
                    item(
                        "page-next",
                        "Play Next",
                        Icon::Next,
                        self.entity_action(
                            asks(&self.state, move |state| {
                                state.enqueue_next(songs.clone());
                            }),
                            cx,
                        ),
                    )
                    .disabled(!playing),
                );
            }
            menu = menu.item(item(
                "page-radio",
                "Start Radio",
                Icon::Radio,
                self.entity_action(
                    asks(&self.state, move |state| state.start_station(first.clone())),
                    cx,
                ),
            ));
        }
        if let EntityReference::Playlist(id) = &entity {
            if state.owns_playlist(id) {
                let available = self.owned_playlist_target(id, cx).is_some();
                let (rename, delete) = (id.clone(), id.clone());
                let (old, gone) = (page.title.clone(), page.title.clone());
                menu = menu
                    .item(MenuItem::separator())
                    .item(
                        item(
                            "rename",
                            "Rename…",
                            Icon::Edit,
                            self.owned_playlist_action(
                                id,
                                chooses(&self.choose, move || {
                                    Choice::Ask(Ask::Rename(rename.clone(), old.clone()))
                                }),
                                cx,
                            ),
                        )
                        .disabled(!available),
                    )
                    .item(
                        item(
                            "privacy",
                            "Who Can See This…",
                            Icon::Account,
                            self.owned_playlist_action(
                                id,
                                self.then(Kind::Privacy(id.clone()), cx),
                                cx,
                            ),
                        )
                        .disabled(!available),
                    )
                    .item(
                        item(
                            "delete",
                            "Delete Playlist…",
                            Icon::Trash,
                            self.owned_playlist_action(
                                id,
                                chooses(&self.choose, move || {
                                    Choice::Ask(Ask::Delete(delete.clone(), gone.clone()))
                                }),
                                cx,
                            ),
                        )
                        .disabled(!available),
                    );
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
        if self.mini {
            // Dragging a corner does the same; these are for the keyboard.
            for (id, label, icon, form) in [
                ("mini-card", "Small Card", Icon::MiniPlayer, Form::Card),
                ("mini-cover", "Large Cover", Icon::Albums, Form::Cover),
                ("mini-room", "Cover and Lyrics", Icon::Lyrics, Form::Room),
            ] {
                menu = menu.item(item(
                    id,
                    label,
                    icon,
                    chooses(&self.choose, move || Choice::MiniForm(form)),
                ));
            }
            menu = menu.item(MenuItem::separator());
        }
        menu.item(
            item(
                "quick-actions",
                "Quick Search…",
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
        .when(!self.mini, |menu| {
            menu.item(item(
                "mini-player",
                "Mini Player",
                Icon::MiniPlayer,
                panel(|| Choice::MiniPlayer),
            ))
        })
        .item(item(
            "full-player",
            if self.in_full {
                "Close Full-Screen Player"
            } else {
                "Full-Screen Player"
            },
            Icon::FullPlayer,
            panel(|| Choice::FullPlayer),
        ))
    }

    fn account(&self, menu: Menu, scale: f32, cx: &Context<Self>) -> Menu {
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
                    .picture(cover(
                        account.avatar_url.as_deref(),
                        MenuItem::PICTURE,
                        scale,
                    ))
                    .checked(on)
                    .detail(match (on, state.session_expired) {
                        (true, true) => "Session ended",
                        (true, false) => "In use",
                        _ => "",
                    })
                    .disabled(busy)
                    .on_click({
                        let act = asks(&self.state, move |state| {
                            let _ = state.switch_account(Some(id.clone()));
                        });
                        move |window, cx| act(window, cx)
                    }),
                );
            }
            let guest = active.is_none();
            menu = menu.item(
                MenuItem::new("guest", "Guest")
                    .round_icon(Icon::Account)
                    .checked(guest)
                    .detail(if guest {
                        "In use"
                    } else {
                        "Listen without an account"
                    })
                    .disabled(busy)
                    .on_click({
                        let act = asks(&self.state, |state| {
                            let _ = state.switch_account(None);
                        });
                        move |window, cx| act(window, cx)
                    }),
            );
            let known = state
                .accounts
                .as_ref()
                .is_some_and(|all| !all.accounts.is_empty());
            menu = menu.item(
                item(
                    "sign-in",
                    if known {
                        "Add Account…"
                    } else {
                        "Sign In with Google…"
                    },
                    Icon::Plus,
                    asks(&self.state, |state| {
                        let _ = state.sign_in();
                    }),
                )
                .round_icon(Icon::Plus)
                .disabled(busy),
            );
            menu = menu.item(MenuItem::separator());
            if state.session_expired {
                menu = menu.item(
                    item(
                        format!(
                            "sign-in-again:{}",
                            active.as_ref().map_or("", |a| a.id.as_str())
                        ),
                        "Sign In Again…",
                        Icon::Account,
                        asks(&self.state, |state| {
                            let _ = state.sign_in_again();
                        }),
                    )
                    .disabled(busy),
                );
            }
            if let Some(account) = active {
                menu = menu.item(
                    item(
                        format!("sign-out:{}", account.id),
                        format!("Sign Out of {}…", account.display_name),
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
        // Settings stays last, where the Mac has it. Quit is in Settings and in the tray, so a press
        // meant for Settings never ends the music.
        menu.item(
            item(
                "settings",
                "Settings…",
                Icon::Settings,
                chooses(&self.choose, || Choice::Settings),
            )
            .shortcut(crate::shortcuts::hint(",")),
        )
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
        let state = self.state.read(cx);
        let Some(intent) = self
            .open
            .as_ref()
            .and_then(|open| open.playlist_intent.clone())
            .filter(|intent| state.playlist_intent_live(intent))
        else {
            return menu.item(
                MenuItem::new("stale-account", "Account unavailable or changed").disabled(true),
            );
        };
        let library = &state.library;
        // Every destination refers to this exact opening's song and account. Share
        // the immutable snapshot across callbacks instead of copying its metadata per row.
        let song = Rc::new(track.clone());
        let intent = Rc::new(intent);
        let first = Rc::clone(&song);
        let owner = Rc::clone(&intent);
        let state_entity = self.state.clone();
        let choose = self.choose.clone();
        let mut menu = menu.item(item(
            "new-playlist",
            "New Playlist…",
            Icon::Plus,
            self.playlist_action_for(
                Rc::new(move |window, cx| {
                    if state_entity.read(cx).playlist_intent_live(owner.as_ref()) {
                        choose(
                            Choice::Ask(Ask::NewPlaylist(
                                Some(Box::new(first.as_ref().clone())),
                                Some(owner.as_ref().clone()),
                            )),
                            window,
                            cx,
                        );
                    } else {
                        state_entity.update(cx, |state, cx| {
                            state.say("The account changed or is unavailable. Open the playlist action again.");
                            cx.notify();
                        });
                    }
                }),
                Some(Rc::clone(&intent)),
                cx,
            ),
        ));
        menu = menu.item(MenuItem::separator());
        let quiet = |label: &'static str| {
            MenuItem::new("playlists-state", label)
                .icon(Icon::Playlist)
                .disabled(true)
        };
        let destinations = self.open.as_ref().and_then(|open| open.add_to_ids.as_ref());
        if let Some(ids) = destinations {
            if ids.is_empty() {
                // A known-empty opening is not a pending read. Newly created playlists
                // appear the next time the listener opens the menu.
                return menu.item(quiet(
                    if library.playlists_are == Playlists::Known && library.playlists.is_empty() {
                        "You have no playlists yet"
                    } else {
                        "Playlists changed. Reopen menu."
                    },
                ));
            }
            for (id, live) in state.known_owned_playlist_rows(ids) {
                let row_id = gpui::SharedString::from(format!("to-{id}"));
                let Some(playlist) = live else {
                    // Keep this exact position inert; a different playlist must not
                    // inherit an existing highlight or an already-drawn click handler.
                    menu = menu.item(
                        MenuItem::new(row_id, "Playlist unavailable")
                            .icon(Icon::Playlist)
                            .disabled(true),
                    );
                    continue;
                };
                let (to, song) = (id.to_owned(), Rc::clone(&song));
                let owner = Rc::clone(&intent);
                let act = self.playlist_action_for(
                    asks(&self.state, move |state| {
                        if state.library.playlists_are == Playlists::Known {
                            let _ = state.add_to_playlist_for(owner.as_ref(), &to, song.as_ref());
                        } else {
                            state.say("Playlists changed. Open the playlist action again.");
                        }
                    }),
                    Some(Rc::clone(&intent)),
                    cx,
                );
                menu = menu.item(
                    MenuItem::new(row_id, playlist.title.clone())
                        .icon(Icon::Playlist)
                        .on_click(move |window, cx| act(window, cx)),
                );
            }
            return menu;
        }
        match library.playlists_are {
            Playlists::Failed => menu.item(quiet("Your playlists didn't load")).item(item(
                "retry-playlists",
                "Try Again",
                Icon::Repeat,
                self.then_playlist(track, true, cx),
            )),
            _ => menu.item(quiet("Loading your playlists…")),
        }
    }

    fn sleep(&self, menu: Menu, cx: &Context<Self>) -> Menu {
        let (_, on) = self.player.read(cx).sleep_timer(cx);
        let at_end = self.state.read(cx).queue_controls().sleep_at_end;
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

    fn build(&self, open: &Open, scale: f32, cx: &Context<Self>) -> Option<Menu> {
        let menu = |id: &'static str, label: &str| Menu::new(id, label.to_owned());
        // Losing (or gaining) a confirmed scope can remove or shift the account rows
        // under an existing keyboard highlight. Replace the entire song menu with a
        // callback-free notice rather than letting an old index select another action.
        if open.playlist_stale {
            let label = if self.public_pin().is_some()
                || open
                    .pin_target
                    .as_ref()
                    .is_some_and(|target| target.route.is_some())
            {
                "Page or account changed"
            } else {
                "Account unavailable or changed"
            };
            return Some(
                menu("stale-account-menu", "Reopen menu")
                    .item(MenuItem::new("stale-account", label).disabled(true)),
            );
        }
        Some(match &open.kind {
            Kind::Song(track, from) => self.song(menu("song-menu", &track.title), track, from, cx),
            Kind::Row(..) => return None,
            Kind::Card(entity, title) | Kind::PublicCard(entity, title, _) => {
                let (to, name) = (entity.clone(), title.clone());
                let mut built = menu("card-menu", title).item(item(
                    "open",
                    "Open",
                    Icon::Forward,
                    self.entity_action(
                        chooses(&self.choose, move || Choice::Open(to.clone(), name.clone())),
                        cx,
                    ),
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
                            self.entity_action(
                                asks(&self.state, move |state| {
                                    state.play_entity(to.clone(), name.clone(), shuffle)
                                }),
                                cx,
                            ),
                        ));
                    }
                }
                self.entity(built.item(MenuItem::separator()), entity, title, cx)
            }
            Kind::Page => self.page(menu("page-menu", "More"), cx)?,
            Kind::PublicAlbumPage(target) => {
                target.valid(self.state.read(cx)).then_some(())?;
                self.page(menu("page-menu", "More"), cx)?
            }
            Kind::ArtistPage(target) => {
                target.valid(self.state.read(cx)).then_some(())?;
                self.page(menu("page-menu", "More"), cx)?
            }
            Kind::Player => {
                self.player(menu("player-menu", "More"), open.player_song.as_deref(), cx)
            }
            Kind::TrackNavigation(track) => {
                self.navigation(menu("track-navigation-menu", &track.title), track, cx)
            }
            Kind::Account => self.account(menu("account-menu", "Account"), scale, cx),
            Kind::Manage(id) => self.manage(menu("manage-menu", "Account"), id, cx)?,
            Kind::AddTo(track) => {
                // A first listing or recovery changes the number of status rows. A
                // fresh keyed overlay resets its numeric highlight before any lands
                // on a destination (in particular, the old Retry index).
                let id = if open.add_to_ids.is_some() {
                    "add-to-menu"
                } else if self.state.read(cx).library.playlists_are == Playlists::Failed {
                    "add-to-failed-menu"
                } else {
                    "add-to-loading-menu"
                };
                self.add_to(menu(id, "Add to Playlist"), track, cx)
            }
            Kind::Privacy(id) => {
                let available = self.owned_playlist_target(id, cx).is_some();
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
                    let playlist = id.clone();
                    built = built.item(
                        item(
                            name,
                            label,
                            Icon::Account,
                            self.owned_playlist_action(
                                id,
                                asks(&self.state, move |state| {
                                    let _ = state.set_playlist_privacy(&playlist, privacy);
                                }),
                                cx,
                            ),
                        )
                        .disabled(!available),
                    );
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
            Kind::LibraryOrder => {
                let chosen = Preferences::get(cx).library_by_title;
                let mut built = menu("library-order-menu", "Sort by");
                for by_title in [false, true] {
                    let label = crate::library_order::label(by_title);
                    built = built.item(item(
                        label,
                        label,
                        if by_title == chosen {
                            Icon::Check
                        } else {
                            Icon::Sort
                        },
                        chooses(&self.choose, move || Choice::LibraryByTitle(by_title)),
                    ));
                }
                built
            }
        })
    }
}

impl Menus {
    /// Both the inline and detached menu validate their targets against the same current state.
    fn refresh_open(&mut self, cx: &mut Context<Self>) {
        if self.open.as_ref().is_some_and(|open| {
            matches!(&open.kind, Kind::ArtistPage(target) if !target.valid(self.state.read(cx)))
        }) {
            // The original toolbar control might itself be gone. Never restore focus to
            // that stale trigger while silently retargeting the menu.
            self.close_apart(cx);
            self.open = None;
            self.next = None;
            self.focus = None;
        }
        if let Some(open) = &mut self.open {
            let state = self.state.read(cx);
            let pin = match &open.kind {
                Kind::PublicCard(_, _, pin) | Kind::PublicAlbumPage(pin) => Some(pin),
                Kind::ArtistPage(target) => target.pin.as_ref(),
                _ => None,
            };
            if pin.is_some_and(|pin| !pin.valid(state))
                || open
                    .pin_target
                    .as_ref()
                    .is_some_and(|target| !target.valid(state))
            {
                open.playlist_stale = true;
            }
            if matches!(&open.kind, Kind::Song(..) | Kind::Player | Kind::AddTo(..))
                && (open.playlist_intent != state.playlist_intent()
                    || open.signed_in != state.signed_in())
            {
                // Even if the account becomes available again, this old highlighted
                // menu must be reopened deliberately.
                open.playlist_stale = true;
            }
            if matches!(&open.kind, Kind::AddTo(..))
                && !open.playlist_stale
                && open.add_to_ids.is_none()
                && state.library.playlists_are == Playlists::Known
                && open
                    .playlist_intent
                    .as_ref()
                    .is_some_and(|intent| state.playlist_intent_live(intent))
            {
                let mut seen = std::collections::HashSet::new();
                open.add_to_ids = Some(
                    state
                        .library
                        .playlists
                        .iter()
                        .filter_map(|playlist| {
                            let id = playlist.id.strip_prefix("VL").unwrap_or(&playlist.id);
                            (!id.is_empty() && seen.insert(id)).then(|| id.to_owned())
                        })
                        .collect(),
                );
            }
        }
    }

    /// What the open menu came out of is part of the page, and goes with it.
    pub fn opened_on_page(&mut self, cx: &App) {
        let page = Stands::Page(self.state.read(cx).at().to_owned());
        if let Some(open) = &mut self.open {
            open.stands.get_or_insert(page);
        }
    }

    fn is_open_generation(&self, opened: usize) -> bool {
        self.open.is_some() && self.opened == opened
    }

    fn dismiss_generation(&mut self, opened: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open_generation(opened) {
            self.closed(window, cx);
        }
    }
}

impl Render for Menus {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_open(cx);
        let scale = window.scale_factor();
        let menus = cx.entity().downgrade();
        let opened = self.opened;
        let here = self.open.as_ref().filter(|_| !self.mini || self.inside);
        let built = here.and_then(|open| {
            let menu = self.build(open, scale, cx)?;
            let menu = menu
                .anchor(open.at)
                .opens_from(open.from.clone())
                .track_focus(&self.keyboard);
            Some(if open.above { menu.above() } else { menu })
        });
        // One that was here and is not now has closed, or another has taken its place. It folds back into where it came from.
        let stands = self.open.as_ref().and_then(|open| open.stands.clone());
        let now = built.clone().map(|menu| (menu.leaving(), stands));
        let before = std::mem::replace(&mut self.drawn, now);
        if let Some((menu, stands)) = before.filter(|_| built.is_none() || self.drawn_of != opened)
        {
            let still = cx.global::<Theme>().reduce_motion;
            self.folding = (!still).then(|| Folding {
                menu,
                of: self.drawn_of,
                since: Instant::now(),
                stands,
                gone: false,
            });
        }
        self.folding
            .take_if(|folding| folding.since.elapsed() >= goosic_gpui_kit::Motion::Fold.settles());
        // A choice may have taken away what it came out of, at once or only while it folds.
        if let Some(folding) = &mut self.folding {
            let state = self.state.read(cx);
            let stands = folding.stands.as_ref();
            let there = stands.is_none_or(|stands| stands.still(state));
            // Whatever the reason, it is not folded into something that is no longer drawn.
            if !folding.gone && !(folding.menu.finds_its_way() && there) {
                (folding.gone, folding.since) = (true, Instant::now());
            }
        }
        if built.is_some() {
            self.drawn_of = opened;
        }
        let folding = self.folding.clone().map(|folding| {
            // The same place in the window's tree, so that it goes on from as far as it had opened.
            div()
                .id(("menus", folding.of))
                .child(folding.menu.gone(folding.gone))
        });
        div()
            .children(folding)
            .child(div().id(("menus", opened)).children(built.map(|menu| {
                menu.on_dismiss(move |window, cx| {
                    let _ =
                        menus.update(cx, |menus, cx| menus.dismiss_generation(opened, window, cx));
                })
            })))
    }
}

/// The room round a menu's window where its shadow falls.
const SHADOW: Pixels = px(20.);
/// The shadow of AppKit's glass reaches further, and was cut off in a straight line at 20 points.
const GLASS_SHADOW: Pixels = px(48.);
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

/// What the mini player's menu is drawn on. No window can read the desktop beneath it, which is what
/// glass bends, so the system has to supply the glass or at least the blur.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    /// The system's own glass, which takes in the desktop, with room round it for its shadow.
    Glass,
    /// SparkGlass over a picture of the screen beneath the menu. The window is exactly the menu, and
    /// the system rounds and shades it.
    Spark,
    /// The window is exactly the menu, tinted as the mini player's card is, over the desktop the
    /// system blurs. The system rounds and shades the window.
    Window(Backing),
    /// The desktop shows through unblurred: a nearly solid menu, with a shadow of its own.
    Drawn,
}

impl Surface {
    fn of(window: &Window, theme: &Theme) -> Self {
        Self::on(
            Backing::of(window, theme),
            crate::mini_player::system_glass(),
        )
    }

    fn on(backing: Backing, system_glass: bool) -> Self {
        match backing {
            Backing::Solid => Surface::Window(backing),
            _ if system_glass => Surface::Glass,
            Backing::Blurred => Surface::Window(backing),
            Backing::Clear => Surface::Drawn,
        }
    }

    fn margin(self) -> Pixels {
        match self {
            Surface::Spark | Surface::Window(_) => px(0.),
            Surface::Glass => GLASS_SHADOW,
            Surface::Drawn => SHADOW,
        }
    }

    fn background(self) -> WindowBackgroundAppearance {
        match self {
            Surface::Spark => WindowBackgroundAppearance::Opaque,
            Surface::Window(backing) => backing.appearance(),
            Surface::Glass | Surface::Drawn => WindowBackgroundAppearance::Transparent,
        }
    }
}

/// How round the menu's window is. Windows and macOS cut a window to their own corner, so the rim
/// follows it; on Linux the corner is the menu's.
const WINDOW_CORNER: Pixels = if cfg!(target_os = "linux") {
    Radius::POPOVER
} else {
    Radius::CONTROL
};

/// The mini player's menu, in the window it has to itself.
pub struct MenuWindow {
    menus: WeakEntity<Menus>,
    owner: AnyWindowHandle,
    opened: usize,
    /// How large the menu was when the window was made for it, and what it is drawn on.
    fits: (gpui::Size<Pixels>, Surface),
    /// The button that opened it, in this window.
    from: Option<Source>,
    /// The menu as it was last drawn, and whether it is folding back into that button.
    drawn: Option<Menu>,
    folds: bool,
    /// The screen beneath it, for [`Surface::Spark`].
    under: Option<Arc<RenderImage>>,
    /// Keeps that as the screen is while the menu is open.
    live: Option<Live>,
    _subscriptions: [Subscription; 3],
}

impl MenuWindow {
    fn new(
        menus: WeakEntity<Menus>,
        owner: AnyWindowHandle,
        opened: usize,
        fits: (gpui::Size<Pixels>, Surface),
        under: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        goosic_gpui_kit::set_see_through(window, fits.1 == Surface::Drawn, cx);
        goosic_gpui_kit::keep_glass_lit(window, true, cx);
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
        let live = (fits.1 == Surface::Spark)
            .then(|| Live::follow(window, Bounds::new(window.bounds().origin, fits.0)))
            .flatten()
            .map(|(live, mut pictures)| {
                cx.spawn_in(window, async move |menu, cx| {
                    while let Some(picture) = pictures.next().await {
                        let shown = menu.update_in(cx, |menu, window, cx| {
                            menu.lies_over(picture, window, cx);
                        });
                        if shown.is_err() {
                            return;
                        }
                    }
                    // The screen cannot be read any more, and the last picture stays.
                    let _ = menu.update(cx, |menu, _| menu.live = None);
                })
                .detach();
                live
            });
        Self {
            menus,
            owner,
            opened,
            fits,
            from: None,
            drawn: None,
            folds: false,
            under,
            live,
            _subscriptions: subscriptions,
        }
    }

    /// Closes it. The menu folds back into its button first where the window is larger than it and
    /// clear around it; a window that is the menu itself goes at once, as the system's menus do.
    fn fold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let around = self.fits.1.margin() > px(0.);
        if !around || self.drawn.is_none() || cx.global::<Theme>().reduce_motion {
            return window.remove_window();
        }
        self.folds = true;
        // The mini player has the keyboard back at once, unless something else took it.
        if window.is_window_active() {
            let owner = self.owner;
            cx.defer(move |cx| {
                let _ = owner.update(cx, |_, window, _| window.activate_window());
            });
        }
        cx.spawn_in(window, async move |_, cx| {
            // What is left of it by then is no larger than its button.
            let folded = goosic_gpui_kit::Motion::Fold.settles() * 2 / 3;
            cx.background_executor().timer(folded).await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
        cx.notify();
    }

    /// The screen beneath the menu looks different now.
    fn lies_over(
        &mut self,
        picture: Arc<RenderImage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(before) = self.under.replace(picture) {
            // GPUI keeps a drawn picture on the graphics card until it is told otherwise.
            cx.drop_image(before, Some(window));
        }
        cx.notify();
    }

    /// Asks something of the menus in the mini player's window.
    fn ask(
        &self,
        cx: &mut App,
        ask: impl FnOnce(&mut Menus, &mut Window, &mut Context<Menus>) + 'static,
    ) {
        let (menus, owner, opened) = (self.menus.clone(), self.owner, self.opened);
        cx.defer(move |cx| {
            let _ = owner.update(cx, |_, window, cx| {
                let _ = menus.update(cx, |menus, cx| {
                    if menus.is_open_generation(opened) {
                        ask(menus, window, cx);
                    }
                });
            });
        });
    }
}

impl Render for MenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let (size, surface) = self.fits;
        let margin = surface.margin();
        let theme = match surface {
            Surface::Window(backing) => backing.theme(cx.global::<Theme>()),
            _ => cx.global::<Theme>().clone(),
        };
        let opened = self.opened;
        let menu = self
            .menus
            .update(cx, |menus, cx| {
                if !menus.is_open_generation(opened) {
                    return None;
                }
                menus.refresh_open(cx);
                let open = menus.open.as_ref()?;
                let menu = menus.build(open, scale, cx)?.track_focus(&menus.keyboard);
                Some(if open.above { menu.above() } else { menu })
            })
            .ok()
            .flatten();
        // Playlists that arrive while they are looked at need more room.
        if menu
            .as_ref()
            .is_some_and(|menu| menu.size(window, &theme) != size)
            && !self.folds
        {
            self.ask(cx, |menus, window, cx| {
                menus.opened += 1;
                menus.open_apart(window, cx);
            });
        }
        let menu = if self.folds {
            self.drawn.clone().map(Menu::leaving)
        } else {
            self.drawn.clone_from(&menu);
            menu
        };
        let menus = self.menus.clone();
        let backing = match surface {
            Surface::Window(backing) => Some(backing),
            _ => None,
        };
        let see_through = backing.is_some_and(|backing| backing != Backing::Solid);
        if see_through {
            // Where a compositor blurs behind the window, it follows the menu's shape.
            window.set_client_corner_radii(gpui::Corners::all(WINDOW_CORNER));
        }
        let all = div()
            .relative()
            .size_full()
            .p(margin)
            .font_family(goosic_gpui_kit::ui_font())
            .text_color(theme.colors.text_primary)
            .when_some(backing, |all, backing| {
                all.bg(backing.tint(&theme))
                    .when(see_through && cfg!(target_os = "linux"), |all| {
                        all.rounded(WINDOW_CORNER)
                    })
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .border_1()
                            .border_color(theme.colors.glass_border)
                            .when(see_through || !cfg!(target_os = "linux"), |rim| {
                                rim.rounded(WINDOW_CORNER)
                            }),
                    )
            })
            .children(self.under.clone().map(|under| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(img(under).size_full())
                    .child(glass_surface_rounded(Glass::Card, WINDOW_CORNER, &theme))
            }))
            .children(menu.map(|menu| {
                let menu = menu.apart(self.owner, margin).opens_from(self.from.clone());
                if margin == px(0.) { menu.bare() } else { menu }.on_dismiss(move |window, cx| {
                    let _ =
                        menus.update(cx, |menus, cx| menus.dismiss_generation(opened, window, cx));
                })
            }));
        themed(theme, all)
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
            unavailable: false,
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

    struct Covered(OnChoose);

    impl Render for Covered {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let origin = Origin::default();
            let artwork = goosic_gpui_kit::Artwork::Empty;
            let card = goosic_gpui_kit::Card::new("card", "Bachata Rosa", artwork)
                .size(px(180.))
                .origin(&origin)
                .on_click(|_, _, _| {});
            div()
                .pt(px(40.))
                .pl(px(30.))
                .child(with_menu(card, Kind::Page, &origin, &self.0).w(px(180.)))
        }
    }

    #[gpui::test]
    fn a_cards_menu_comes_out_of_its_artwork_wherever_it_was_pressed(cx: &mut TestAppContext) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(true));
        });
        let spots = Rc::new(std::cell::RefCell::new(Vec::new()));
        let kept = spots.clone();
        let choose: OnChoose = Rc::new(move |choice, _, _| {
            if let Choice::Menu(_, spot, _) = choice {
                kept.borrow_mut().push(spot);
            }
        });
        let (_, cx) = cx.add_window_view(|_, _| Covered(choose));
        cx.run_until_parked();
        let cover = Bounds::new(point(px(30.), px(40.)), gpui::size(px(180.), px(180.)));
        // On the title, under the artwork.
        let title = point(px(60.), px(232.));
        cx.simulate_mouse_down(title, MouseButton::Right, gpui::Modifiers::none());
        cx.simulate_mouse_up(title, MouseButton::Right, gpui::Modifiers::none());
        cx.run_until_parked();
        // By the keyboard the pointer has no say in where it opens.
        cx.simulate_mouse_move(point(px(500.), px(500.)), None, gpui::Modifiers::none());
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        let spots = spots.borrow();
        assert_eq!(spots.len(), 2);
        for (spot, at) in spots.iter().zip([title, cover.center()]) {
            assert_eq!(spot.at, at);
            let from = spot.from.as_ref().unwrap();
            assert_eq!(from.outline, (cover, Radius::ARTWORK));
            assert!(from.picture.is_some(), "the glass carries the cover itself");
        }
    }

    #[test]
    fn the_mini_players_menu_is_glass_or_blur_wherever_the_system_has_either() {
        use Backing::{Blurred, Clear, Solid};
        for (backing, system_glass, surface, margin, background) in [
            (
                Blurred,
                true,
                Surface::Glass,
                GLASS_SHADOW,
                WindowBackgroundAppearance::Transparent,
            ),
            // With no room round the menu there is no second panel for the desktop to outline.
            (
                Blurred,
                false,
                Surface::Window(Blurred),
                px(0.),
                WindowBackgroundAppearance::Blurred,
            ),
            (
                Clear,
                false,
                Surface::Drawn,
                SHADOW,
                WindowBackgroundAppearance::Transparent,
            ),
            (
                Solid,
                true,
                Surface::Window(Solid),
                px(0.),
                WindowBackgroundAppearance::Opaque,
            ),
        ] {
            let on = Surface::on(backing, system_glass);
            assert_eq!(on, surface);
            assert_eq!(on.margin(), margin);
            assert_eq!(on.background(), background);
        }
        // With a picture of the desktop, the blur gives way to SparkGlass in the same window.
        assert_eq!(Surface::Spark.margin(), px(0.));
        assert_eq!(
            Surface::Spark.background(),
            WindowBackgroundAppearance::Opaque
        );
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

    #[gpui::test]
    fn the_account_menu_ends_with_settings(cx: &mut TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let settings = Rc::new(std::cell::RefCell::new(Vec::new()));
        let chosen = settings.clone();
        let choose: OnChoose = Rc::new(move |choice, _, _| {
            chosen.borrow_mut().push(matches!(choice, Choice::Settings));
        });
        let (menus, cx) = cx.add_window_view(|_, cx| Menus::new(state, player, choose, cx));
        menus.update_in(cx, |menus, window, cx| {
            menus.open(Kind::Account, point(px(9.), px(9.)), false, window, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("up enter");
        cx.run_until_parked();
        assert_eq!(*settings.borrow(), [true]);
    }

    #[gpui::test]
    fn account_menu_highlight_survives_insertions_but_not_an_account_replacement(
        cx: &mut TestAppContext,
    ) {
        let (state, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        let show = |cx: &mut VisualTestContext| {
            menus.update_in(cx, |menus, window, cx| {
                menus.open(Kind::Account, point(px(9.), px(9.)), false, window, cx);
            });
            cx.run_until_parked();
        };
        let highlighted = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let json = window.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                tree["active_descendant_focus"].as_str().and_then(|node| {
                    tree["nodes"][node]["aria"]["label"]
                        .as_str()
                        .map(str::to_owned)
                })
            })
        };

        show(cx);
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        assert_eq!(highlighted(cx).as_deref(), Some("Settings…"));
        // The expired session inserts a renewal action directly before Sign Out and Settings.
        state.update(cx, |state, cx| {
            state.session_expired = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(highlighted(cx).as_deref(), Some("Settings…"));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!menus.read_with(cx, |menus, _| menus.is_open()));

        show(cx);
        cx.simulate_keystrokes("up up");
        cx.run_until_parked();
        assert_eq!(highlighted(cx).as_deref(), Some("Sign Out of Example…"));
        // A different active account has its own Sign Out action, not the previous account's.
        state.update(cx, |state, cx| {
            let accounts = state.accounts.as_mut().unwrap();
            let mut next = accounts.accounts[0].clone();
            next.id = "2".into();
            next.webkit_profile_id = "33333333-3333-4333-8333-333333333333".into();
            next.display_name = "Other".into();
            accounts.accounts.push(next);
            accounts.active_account_id = Some("2".into());
            accounts.epoch += 1;
            state.session_expired = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            highlighted(cx).is_none(),
            "the old account action disappeared"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| menus.is_open()));
        cx.simulate_keystrokes("up up");
        cx.run_until_parked();
        assert_eq!(highlighted(cx).as_deref(), Some("Sign Out of Other…"));
    }

    #[gpui::test]
    fn each_saved_account_shows_its_own_picture(cx: &mut TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let account = |id: &str, name: &str, picture: Option<&str>| AccountSummary {
            id: id.into(),
            webkit_profile_id: id.into(),
            display_name: name.into(),
            email: None,
            channel: None,
            avatar_url: picture.map(str::to_owned),
        };
        let state = cx.new(|_| {
            let mut state = ShellState::default();
            state.accounts = Some(AccountsSnapshot {
                epoch: 1,
                active_account_id: Some("a".into()),
                accounts: vec![
                    account("a", "Ada", Some("https://yt3.ggpht.com/ada=s88")),
                    account("b", "Grace", Some("https://yt3.ggpht.com/grace=s88")),
                    account("c", "Joan", None),
                ],
            });
            state.accounts_failed = false;
            state
        });
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let choose: OnChoose = Rc::new(|_, _, _| {});
        let (menus, cx) = cx.add_window_view(|_, cx| Menus::new(state, player, choose, cx));
        menus.update_in(cx, |menus, window, cx| {
            menus.open(Kind::Account, point(px(9.), px(9.)), false, window, cx);
        });
        cx.run_until_parked();
        for shown in [
            "picture-Ada",
            "picture-Grace",
            "initial-Joan",
            "checked-Ada",
            "icon-Guest",
        ] {
            assert!(cx.debug_bounds(shown).is_some(), "{shown}");
        }
        for absent in ["initial-Ada", "picture-Joan", "checked-Grace"] {
            assert!(cx.debug_bounds(absent).is_none(), "{absent}");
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
                    webkit_profile_id: "22222222-2222-4222-8222-222222222222".into(),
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
    fn privacy_submenu_keeps_the_verified_owner_from_the_playlist_page(cx: &mut TestAppContext) {
        use goosic_gpui::web_host::protocol::Privacy;

        for changed in [true, false] {
            let (state, view) = open(cx);
            view.update(|_, cx| Preferences::hold(cx));
            state.update(view, |state, cx| {
                state.library.playlists_are = Playlists::Known;
                state.take_orders();
                cx.notify();
            });
            let menus = view.update(|window, _| window.root::<Menus>().flatten().unwrap());
            menus.update_in(view, |menus, window, cx| {
                menus.open(Kind::Page, point(px(9.), px(9.)), false, window, cx);
            });
            view.simulate_accessibility_activation();
            view.run_until_parked();
            let highlight = |label: &str, view: &mut VisualTestContext| {
                for _ in 0..30 {
                    view.simulate_keystrokes("down");
                    view.run_until_parked();
                    let found = view.update(|window, _| {
                        let json = window.debug_a11y_tree_json().unwrap();
                        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                        tree["active_descendant_focus"]
                            .as_str()
                            .is_some_and(|node| tree["nodes"][node]["aria"]["label"] == label)
                    });
                    if found {
                        return;
                    }
                }
                panic!("menu did not offer {label}");
            };
            highlight("Who Can See This…", view);
            view.simulate_keystrokes("enter");
            view.run_until_parked();
            assert!(menus.read_with(view, |menus, _| matches!(
                menus.open.as_ref().map(|open| &open.kind),
                Some(Kind::Privacy(_))
            )));
            highlight("Public: everyone", view);
            if changed {
                state.update(view, |state, _| {
                    let mut new = state.accounts.clone().unwrap();
                    new.active_account_id = Some("2".into());
                    new.accounts[0].id = "2".into();
                    new.accounts[0].webkit_profile_id =
                        "33333333-3333-4333-8333-333333333333".into();
                    new.epoch += 1;
                    state.accounts = Some(new);
                    state.hear(Event::Ready {
                        engine: Engine::WKWebView,
                    });
                    state.library.playlists_are = Playlists::Known;
                    state.library.playlists = vec![OwnPlaylist {
                        id: "PL1".into(),
                        title: "Mine".into(),
                        subtitle: String::new(),
                        thumbnail: None,
                    }];
                    state.take_orders();
                    // Deliberately before repaint, so the old highlighted callback must refuse.
                });
                assert!(state.read_with(view, |state, _| {
                    state.playlist_intent().is_some() && crate::sidebar::own(state, "PL1")
                }));
            }
            view.simulate_keystrokes("enter");
            view.run_until_parked();
            let changes = state.update(view, |state, _| {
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
                assert!(changes.is_empty(), "the old privacy callback retargeted");
            } else {
                assert!(matches!(
                    changes.as_slice(),
                    [Change::SetPlaylistPrivacy { playlist_id, privacy: Privacy::Public }]
                        if playlist_id == "PL1"
                ));
            }
            view.update(|window, _| window.remove_window());
        }
    }

    #[gpui::test]
    fn owned_playlist_page_pin_cannot_retarget_after_the_detail_route_changes(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::state::Place;
        let (state, cx) = open(cx);
        cx.update(|_, cx| crate::preferences::Preferences::hold(cx));
        let owner = state.read_with(cx, |state, _| state.sidebar_pin_scope().unwrap().profile);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        state.update(cx, |s, cx| {
            s.library.playlists_are = Playlists::Known;
            s.library.playlists.push(OwnPlaylist {
                id: "PL2".into(),
                title: "Other list".into(),
                subtitle: String::new(),
                thumbnail: None,
            });
            cx.notify();
        });
        cx.simulate_accessibility_activation();
        menus.update_in(cx, |menus, window, cx| {
            menus.open(Kind::Page, point(px(9.), px(9.)), false, window, cx);
        });
        cx.run_until_parked();
        let choose_pin = |cx: &mut VisualTestContext| {
            for _ in 0..40 {
                let tree: serde_json::Value = serde_json::from_str(
                    &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
                )
                .unwrap();
                if tree["active_descendant_focus"]
                    .as_str()
                    .is_some_and(|id| tree["nodes"][id]["aria"]["label"] == "Pin to sidebar")
                {
                    return;
                }
                cx.simulate_keystrokes("down");
                cx.run_until_parked();
            }
            panic!("the owned playlist pin should be reachable");
        };
        choose_pin(cx);
        let original = menus.read_with(cx, |menus, _| {
            menus.open.as_ref().unwrap().pin_target.clone().unwrap()
        });
        let replacement = Place::Entity {
            entity: EntityReference::Playlist("PL2".into()),
            title: "Other list".into(),
        }
        .key();
        state.update(cx, |s, cx| {
            assert!(crate::sidebar::own(s, "PL1") && crate::sidebar::own(s, "PL2"));
            s.route = replacement.clone();
            s.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!state.read_with(cx, |s, _| original.valid(s)));
        assert!(menus.read_with(cx, |menus, _| menus.open.as_ref().unwrap().playlist_stale));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(crate::preferences::Preferences::get(cx)
                .sidebar_playlist_pins
                .list(owner)
                .is_empty());
        });
        assert!(state.update(cx, |s, _| s.take_orders().is_empty()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // A named card is still eligible when its playlist is owned, even on a different detail page.
        menus.update_in(cx, |menus, window, cx| {
            menus.open(
                Kind::Card(EntityReference::Playlist("PL1".into()), "Mine".into()),
                point(px(9.), px(9.)),
                false,
                window,
                cx,
            );
        });
        cx.run_until_parked();
        choose_pin(cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| {
            let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
            assert!(pins.contains(owner, "PL1") && !pins.contains(owner, "PL2"));
        });
        assert_eq!(state.read_with(cx, |s, _| s.route.clone()), replacement);
    }

    #[gpui::test]
    fn delayed_popup_dismissal_does_not_close_the_replacement_menu(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        menus.update_in(cx, |menus, window, cx| {
            let song = |id| Kind::Song(Box::new(navigation_fixture(id)), From::List);
            menus.open(song("first"), point(px(9.), px(9.)), false, window, cx);
            let first = menus.opened;
            menus.open(song("second"), point(px(12.), px(12.)), false, window, cx);
            let second = menus.opened;
            assert_ne!(first, second);
            // A detached window can deliver its dismissal after its replacement is already open.
            menus.dismiss_generation(first, window, cx);
            assert!(menus.is_open_generation(second));
            menus.dismiss_generation(second, window, cx);
            assert!(!menus.is_open());
        });
    }

    #[gpui::test]
    fn a_closed_menu_folds_away_and_is_let_go(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        let folds = |still: bool, cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.global_mut::<Theme>().reduce_motion = still);
            menus.update_in(cx, |menus, window, cx| {
                let song = Kind::Song(Box::new(navigation_fixture("one")), From::List);
                menus.open(song, point(px(9.), px(9.)), false, window, cx);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            menus.read_with(cx, |menus, _| {
                // The keyboard and the next press are free while it is still seen.
                assert!(!menus.is_open());
                menus.folding.is_some()
            })
        };
        assert!(!folds(true, cx), "reduced motion closes at once");
        assert!(folds(false, cx));
        std::thread::sleep(goosic_gpui_kit::Motion::Fold.settles());
        menus.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        menus.read_with(cx, |menus, _| assert!(menus.folding.is_none()));
    }

    #[gpui::test]
    fn a_menu_lets_go_of_artwork_that_left_with_its_page(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        cx.update(|_, cx| cx.global_mut::<Theme>().reduce_motion = false);
        let mut closed = |on_page: bool, leaves: bool| {
            menus.update_in(cx, |menus, window, cx| {
                let song = Kind::Song(Box::new(navigation_fixture("one")), From::List);
                menus.open(song, point(px(9.), px(9.)), false, window, cx);
                if on_page {
                    menus.opened_on_page(cx);
                }
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(!menus.read_with(cx, |menus, _| menus.folding.as_ref().unwrap().gone));
            // The next page may come only once the menu is folding.
            if leaves {
                state.update(cx, |state, cx| {
                    state.route.push('x');
                    cx.notify();
                });
            }
            menus.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            menus.read_with(cx, |menus, _| menus.folding.as_ref().unwrap().gone)
        };
        assert!(
            !closed(true, false),
            "it goes back into what is still there"
        );
        assert!(closed(true, true));
        assert!(
            !closed(false, true),
            "the player stays when the page changes"
        );
    }

    #[gpui::test]
    fn playlist_menu_transition_refuses_a_callback_from_a_replaced_popup(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        let old = navigation_fixture("old-song");
        let new = navigation_fixture("new-song");
        let (enter, retry) = menus.update_in(cx, |menus, window, cx| {
            menus.open(
                Kind::Song(Box::new(old.clone()), From::List),
                point(px(9.), px(9.)),
                false,
                window,
                cx,
            );
            (
                menus.then_playlist(&old, false, cx),
                menus.then_playlist(&old, true, cx),
            )
        });
        // Even another popup in the same account must not inherit an old track's transition.
        menus.update_in(cx, |menus, window, cx| {
            menus.open(
                Kind::Song(Box::new(new.clone()), From::List),
                point(px(9.), px(9.)),
                false,
                window,
                cx,
            );
        });
        state.update(cx, |state, _| {
            state.take_orders();
        });
        cx.update(|window, cx| {
            enter(window, cx);
            retry(window, cx);
        });
        assert!(menus.read_with(cx, |menus, _| menus.next.is_none()));
        assert!(state.update(cx, |state, _| state.take_orders().is_empty()));
        // Account B opens a different popup, giving the original callback a new scope to steal.
        state.update(cx, |state, cx| {
            let mut changed = state.accounts.clone().unwrap();
            changed.accounts[0].id = "second".into();
            changed.accounts[0].webkit_profile_id = "44444444-4444-4444-8444-444444444444".into();
            changed.active_account_id = Some("second".into());
            changed.epoch += 1;
            state.accounts = Some(changed);
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
            cx.notify();
        });
        let current = menus.update_in(cx, |menus, window, cx| {
            menus.open(
                Kind::Song(Box::new(new.clone()), From::List),
                point(px(9.), px(9.)),
                false,
                window,
                cx,
            );
            menus.then_playlist(&new, false, cx)
        });
        cx.update(|window, cx| {
            enter(window, cx);
            retry(window, cx);
        });
        assert!(menus.read_with(cx, |menus, _| menus.next.is_none()));
        assert!(state.update(cx, |state, _| state.take_orders().is_empty()));
        cx.update(|window, cx| current(window, cx));
        assert!(menus.read_with(cx, |menus, _| matches!(&menus.next,
            Some(Kind::AddTo(song)) if song.video_id == new.video_id)));
    }

    #[gpui::test]
    fn add_to_menu_keeps_same_account_destinations_stable_through_real_list_replies(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::web_host::protocol::Code;
        use goosic_protocol::{Owner, PlaybackState};
        let (state, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        cx.simulate_accessibility_activation();
        let playlist = |id: &str, name: &str| OwnPlaylist {
            id: id.into(),
            title: name.into(),
            subtitle: String::new(),
            thumbnail: None,
        };
        let start_listing = |cx: &mut VisualTestContext| {
            state.update(cx, |s, cx| {
                s.take_orders();
                s.load_user_playlists();
                let Some(Command::Change {
                    request_id,
                    change: Change::ListUserPlaylists {},
                }) = asked(s)
                else {
                    panic!("the fixture expected a playlist list request")
                };
                cx.notify();
                request_id
            })
        };
        let reply = |request_id, playlists, cx: &mut VisualTestContext| {
            state.update(cx, |s, cx| {
                s.hear(Event::Changed {
                    request_id,
                    playlist_id: None,
                    playlists,
                });
                cx.notify();
            });
            cx.run_until_parked();
        };
        // The standalone fixture has a seeded playlist, but make the menu's first
        // listing authoritative through the same accepted reply as a real refresh.
        state.update(cx, |s, cx| {
            s.library.playlists_are = Playlists::Unknown;
            cx.notify();
        });
        let initial = start_listing(cx);
        reply(
            initial,
            vec![playlist("PL1", "One"), playlist("PL2", "Two")],
            cx,
        );

        let highlighted = |cx: &mut VisualTestContext| -> Option<String> {
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            tree["active_descendant_focus"]
                .as_str()
                .and_then(|id| tree["nodes"][id]["aria"]["label"].as_str())
                .map(str::to_owned)
        };
        // Disabled rows keep their original position and accessible unavailable
        // description, but the kit no longer reports them as the active action.
        let assert_unavailable = |position: u64, cx: &mut VisualTestContext| -> accesskit::NodeId {
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let node = nodes
                .values()
                .find(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "MenuItem"
                        && aria["label"] == "Playlist unavailable"
                        && aria["position_in_set"].as_u64() == Some(position)
                })
                .expect("unavailable destination retains its original position");
            let row = &node["aria"];
            assert_eq!(row["description"], "Unavailable");
            assert!(
                !row["on_action"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "Click")),
                "unavailable destination must not advertise a click action"
            );
            assert_eq!(highlighted(cx), None);
            accesskit::NodeId(node["accesskit_id"].as_str().unwrap().parse().unwrap())
        };
        let assert_enter_inert = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert!(state.update(cx, |s, _| s.take_orders().is_empty()));
            assert!(menus.read_with(cx, |m, _| m.is_open()));
        };
        let highlight = |name: &str, cx: &mut VisualTestContext| {
            for _ in 0..30 {
                if highlighted(cx).as_deref() == Some(name) {
                    return;
                }
                cx.simulate_keystrokes("down");
                cx.run_until_parked();
            }
            panic!("{name} must be keyboard reachable");
        };
        let open_add = |name: &str, cx: &mut VisualTestContext| {
            menus.update_in(cx, |menus, window, cx| {
                menus.open(
                    Kind::Song(Box::new(navigation_fixture(name)), From::List),
                    point(px(9.), px(9.)),
                    false,
                    window,
                    cx,
                )
            });
            cx.run_until_parked();
            highlight("Add to Playlist…", cx);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert!(menus.read_with(cx, |menus, _| matches!(
                &menus.open.as_ref().unwrap().kind,
                Kind::AddTo(_)
            )));
        };
        let escape = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(!menus.read_with(cx, |menus, _| menus.is_open()));
        };

        open_add("first-selection", cx);
        highlight("Two", cx);
        let original = menus.read_with(cx, |menus, _| {
            menus.open.as_ref().unwrap().add_to_ids.clone().unwrap()
        });
        assert_eq!(original, ["PL1", "PL2"]);
        // Unchanged accepted playback samples redraw the actual open menu without changing focus.
        for sequence in 1..=3 {
            state.update(cx, |s, cx| {
                assert_eq!(
                    s.report_playback(PlaybackState {
                        account_id: Some("1".into()),
                        owner: Owner::OfficialWebView,
                        generation: 1,
                        sample_sequence: sequence,
                    }),
                    Ok(true)
                );
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(highlighted(cx).as_deref(), Some("Two"));
        }
        let refreshed = start_listing(cx);
        cx.run_until_parked();
        assert_unavailable(3, cx);
        assert_enter_inert(cx);
        // Same valid account, reorder, rename selected playlist and add a new one.
        reply(
            refreshed,
            vec![
                playlist("PL2", "Two renamed"),
                playlist("PL1", "One"),
                playlist("PL3", "Three"),
            ],
            cx,
        );
        assert_eq!(highlighted(cx).as_deref(), Some("Two renamed"));
        assert_eq!(
            menus.read_with(cx, |m, _| m
                .open
                .as_ref()
                .unwrap()
                .add_to_ids
                .clone()
                .unwrap()),
            original
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let orders = state.update(cx, |s, _| s.take_orders());
        assert_eq!(orders.len(), 1);
        assert!(matches!(&orders[0], Order::Host(Command::Change {
            change: Change::AddToPlaylist { playlist_id, video_id }, ..
        }) if playlist_id == "PL2" && video_id == "first-selection"));
        assert!(!menus.read_with(cx, |m, _| m.is_open()));

        // Removing the highlighted row must leave an inert placeholder in the same position.
        open_add("removed-selection", cx);
        highlight("Two renamed", cx);
        assert_eq!(
            menus.read_with(cx, |m, _| m
                .open
                .as_ref()
                .unwrap()
                .add_to_ids
                .clone()
                .unwrap()),
            ["PL2", "PL1", "PL3"]
        );
        let removed = start_listing(cx);
        reply(
            removed,
            vec![playlist("PL1", "One"), playlist("PL3", "Three")],
            cx,
        );
        let unavailable = assert_unavailable(2, cx);
        assert_enter_inert(cx);
        // A click requested via the real accessibility adapter must also be inert.
        cx.simulate_accessibility_action(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: unavailable,
            data: None,
        });
        cx.run_until_parked();
        assert!(state.update(cx, |s, _| s.take_orders().is_empty()));
        assert!(menus.read_with(cx, |m, _| m.is_open()));
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(highlighted(cx).as_deref(), Some("One"));
        escape(cx);

        // The initial failed Retry row has an index of its own. On a first known
        // listing the popup must reset the highlight, not redirect Enter to a playlist.
        state.update(cx, |s, cx| {
            s.library.playlists.clear();
            s.library.playlists_are = Playlists::Unknown;
            cx.notify();
        });
        let first = start_listing(cx);
        cx.run_until_parked();
        open_add("pending-selection", cx);
        assert!(menus.read_with(cx, |m, _| m.open.as_ref().unwrap().add_to_ids.is_none()));
        state.update(cx, |s, cx| {
            s.hear(Event::Error {
                code: Code::Unavailable,
                request_id: Some(first),
            });
            cx.notify();
        });
        cx.run_until_parked();
        highlight("Try Again", cx);
        let recovered = start_listing(cx);
        reply(
            recovered,
            vec![playlist("PL1", "One"), playlist("PL2", "Two")],
            cx,
        );
        assert_eq!(
            highlighted(cx),
            None,
            "a new menu layout cannot inherit Retry's position"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(state.update(cx, |s, _| s.take_orders().is_empty()));
        highlight("Two", cx);
        // Escape, even after a new listing and a highlighted destination, cancels without mutation.
        escape(cx);
        assert!(state.update(cx, |s, _| s.take_orders().is_empty()));
    }

    #[gpui::test]
    fn playlist_menu_stale_highlight_enter_after_sign_out_cannot_retarget(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        let track = navigation_fixture("selected-song");
        menus.update_in(cx, |menus, window, cx| {
            menus.open(
                Kind::Song(Box::new(track), From::List),
                point(px(9.), px(9.)),
                false,
                window,
                cx,
            );
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        // Use the actual menu highlight rather than assuming a positional index.
        let mut selected = false;
        for _ in 0..20 {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            selected = tree["active_descendant_focus"]
                .as_str()
                .is_some_and(|node| tree["nodes"][node]["aria"]["label"] == "Add to Playlist…");
            if selected {
                break;
            }
        }
        assert!(
            selected,
            "the actual Add to Playlist menu item was highlighted"
        );
        let old = state.update(cx, |state, cx| {
            let old = state.accounts.clone().unwrap();
            let mut guest = old.clone();
            guest.active_account_id = None;
            guest.epoch += 1;
            state.accounts = Some(guest);
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
            cx.notify();
            old
        });
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| menus.open.as_ref().unwrap().playlist_stale));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| matches!(
            &menus.open.as_ref().unwrap().kind,
            Kind::Song(..)
        )));
        assert!(state.update(cx, |state, _| state.take_orders().is_empty()));
        // A previously unavailable account returning does not reactivate the old popup.
        state.update(cx, |state, cx| {
            state.accounts = Some(old);
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| menus.open.as_ref().unwrap().playlist_stale));
        cx.simulate_keystrokes("enter");
        assert!(state.update(cx, |state, _| state.take_orders().is_empty()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!menus.read_with(cx, |menus, _| menus.is_open()));
    }

    #[gpui::test]
    fn add_to_playlist_menu_does_not_offer_a_new_accounts_library(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let track = navigation_fixture("synthetic");
        let menu = Kind::AddTo(Box::new(track.clone()));
        state.update(cx, |state, cx| {
            state.library.playlists_are = Playlists::Known;
            cx.notify();
        });
        // It works in the original account through the menu's real keyboard path.
        choose(menu.clone(), 1, |_| {}, &state, cx);
        assert!(matches!(state.update(cx, |state, _| asked(state)),
            Some(Command::Change { change: Change::AddToPlaylist { playlist_id, video_id }, .. })
            if playlist_id == "PL1" && video_id == track.video_id));
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        menus.update_in(cx, |menus, window, cx| {
            menus.open(menu, point(px(9.), px(9.)), false, window, cx)
        });
        cx.run_until_parked();
        // GPUI fixture projects the switched account's Ready state; the state test exercises
        // the real TakeSnapshot reset/bind path with these same scope checks.
        state.update(cx, |state, cx| {
            let mut newer = state.accounts.clone().unwrap();
            newer.epoch += 1;
            newer.accounts[0].id = "other".into();
            newer.accounts[0].webkit_profile_id = "33333333-3333-4333-8333-333333333333".into();
            newer.active_account_id = Some("other".into());
            state.accounts = Some(newer);
            state.library.playlists[0].id = "PL2".into();
            state.library.playlists[0].title = "Other account".into();
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            state.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert!(
            menus.read_with(cx, |menus, _| menus.is_open()),
            "stale menu offers no action"
        );
        assert!(state.update(cx, |state, _| state.take_orders().is_empty()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!menus.read_with(cx, |menus, _| menus.is_open()));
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
    fn move_to_play_next_via_queue_menu_moves_only_the_chosen_duplicate(cx: &mut TestAppContext) {
        let (state, cx) = open(cx);
        let (kind, before) = state.update(cx, |state, _| {
            state.play_from_page(1);
            let queue = state.queue();
            let duplicate = state.queue_track(queue.entries[2]).unwrap().clone();
            state.enqueue(duplicate.clone(), false);
            let before = state.queue().entries;
            let entry = *before.last().unwrap();
            assert_ne!(entry, before[2]);
            assert!(MoveNext::capture(state, before[0]).is_none(), "history");
            assert!(MoveNext::capture(state, before[1]).is_none(), "current");
            assert!(
                MoveNext::capture(state, before[2]).is_none(),
                "already next"
            );
            assert!(MoveNext::capture(state, entry).is_some());
            state.take_orders(); // Only count commands issued by the menu.
            (
                Kind::Song(Box::new(duplicate), From::Queue(entry, None)),
                before,
            )
        });
        // First enabled row is Play; second is Move to Play Next. Follow the real menu's keyboard path.
        choose(kind, 1, |_| {}, &state, cx);
        state.update(cx, |state, _| {
            let mut wanted = before;
            let selected = wanted.pop().unwrap();
            wanted.insert(2, selected);
            let after = state.queue();
            assert_eq!(after.entries, wanted);
            assert_eq!(after.current, Some(1));
            assert_eq!(
                state.take_orders(),
                vec![Order::Say("Moved to play next.".into())]
            );
            assert!(MoveNext::capture(state, selected).is_none());
        });
    }

    #[gpui::test]
    fn move_to_play_next_reveals_a_virtualized_row_and_keeps_keyboard_focus(
        cx: &mut TestAppContext,
    ) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        struct Surface {
            panel: Entity<QueuePanel>,
            menus: Entity<Menus>,
        }
        impl Render for Surface {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(self.panel.clone())
                    .child(self.menus.clone())
            }
        }
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let before = state.update(cx, |state, _| {
            state.accounts = Some(AccountsSnapshot {
                active_account_id: None,
                accounts: vec![],
                epoch: 1,
            });
            for i in 0..48 {
                state.enqueue(navigation_fixture(&format!("fixture-{i}")), false);
            }
            state.take_orders();
            state.queue()
        });
        let entry = *before.entries.last().unwrap();
        let menus = cx.new(|cx| Menus::new(state.clone(), player, Rc::new(|_, _, _| {}), cx));
        let panel_menus = menus.clone();
        let panel = cx.new(|_| {
            QueuePanel::new(
                state.clone(),
                Rc::new(move |choice, window, cx| {
                    if let Choice::Menu(kind, at, above) = choice {
                        panel_menus.update(cx, |menus, cx| menus.open(kind, at, above, window, cx));
                    }
                }),
            )
        });
        let (_, cx) = cx.add_window_view(|_, _| Surface {
            panel: panel.clone(),
            menus: menus.clone(),
        });
        cx.simulate_resize(gpui::size(px(320.), px(610.)));
        cx.run_until_parked();
        panel.update(cx, |panel, cx| panel.reveal_entry(entry, cx));
        cx.run_until_parked();
        // Last visible row is the last tab stop. Opening from the keyboard does not select it for playback.
        cx.update(|window, cx| window.focus_prev(cx));
        cx.run_until_parked();
        let opener = cx.update(|window, cx| window.focused(cx).unwrap());
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        assert!(menus.read_with(
            cx,
            |menus, _| matches!(menus.open.as_ref().map(|open| &open.kind),
            Some(Kind::Song(_, From::Queue(id, Some(_)))) if *id == entry)
        ));
        cx.simulate_keystrokes("down down enter");
        cx.run_until_parked();
        assert!(menus.read_with(cx, |menus, _| menus.open.is_none()));
        assert!(cx.update(|window, _| opener.is_rendered(window) && opener.is_focused(window)));
        state.update(cx, |state, _| {
            let mut wanted = before.entries;
            wanted.pop();
            wanted.insert(1, entry);
            assert_eq!(state.queue().entries, wanted);
            assert_eq!(state.queue().current, before.current);
            assert_eq!(
                state.take_orders(),
                vec![Order::Say("Moved to play next.".into())]
            );
        });
    }

    #[gpui::test]
    fn move_to_play_next_refuses_a_stale_menu_after_account_or_playback_changes(
        cx: &mut TestAppContext,
    ) {
        let (state, cx) = open(cx);
        let kind = state.update(cx, |state, _| {
            state.play_from_page(1);
            let entry = state.queue().entries[4];
            Kind::Song(
                Box::new(state.queue_track(entry).unwrap().clone()),
                From::Queue(entry, None),
            )
        });
        let menus = cx.update(|window, _| window.root::<Menus>().flatten().unwrap());
        let target = menus.update_in(cx, |menus, window, cx| {
            menus.open(kind, point(px(9.), px(9.)), false, window, cx);
            menus
                .open
                .as_ref()
                .unwrap()
                .move_next
                .clone()
                .expect("menu captured row")
        });
        state.update(cx, |state, _| {
            let original = state.queue().entries;
            // Same queue, song ID, row ID and epoch, but a different owner.
            let old = state.accounts.clone().unwrap();
            let mut new = old.clone();
            new.active_account_id = Some("other".into());
            new.accounts[0].id = "other".into();
            new.accounts[0].webkit_profile_id = "different-profile".into();
            state.accounts = Some(new);
            assert!(!target.available(state));
            state.take_orders();
            target.apply(state); // Even a previously installed callback must fail closed.
            assert_eq!(state.queue().entries, original);
            assert!(state
                .take_orders()
                .iter()
                .all(|o| matches!(o, Order::Say(_))));
            state.accounts = Some(old);
            state.jump_to(original[2]); // A change of song need not change the queue revision.
            assert!(!target.available(state));
            state.take_orders();
            target.apply(state);
            assert_eq!(state.queue().current, Some(2));
            assert_eq!(state.queue().entries, original);
            assert!(state
                .take_orders()
                .iter()
                .all(|o| matches!(o, Order::Say(_))));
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
                (
                    Kind::Song(Box::new(song), From::Queue(queue[2], None)),
                    queue[0],
                )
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
