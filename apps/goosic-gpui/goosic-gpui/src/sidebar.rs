//! The sidebar: the Mac's list, docked or floating over the page, and what it collapses to: a glass
//! capsule of the same destinations in the same order, floating over the page (UI_DESIGN.md).

use std::cell::Cell;
use std::rc::Rc;

use goosic_gpui::state::{Place, Section, ShellState, LIKED_MUSIC};
use goosic_gpui_kit::motion::{Marker, MarkerStyle, Rows};
use goosic_gpui_kit::unfold::{morphed, stage};
use goosic_gpui_kit::{
    focus_region, glass_surface, glass_surface_moving, system, AccountRow, Artwork, ButtonStyle,
    Glass, Icon, IconButton, ListRow, Origin, Radius, Size, Space, TextRole, Theme,
};
use goosic_shell_support::navigation::{EntityReference, Route};
use gpui::{
    canvas, div, point, prelude::*, px, size, AnyElement, App, Bounds, Pixels, Role, SharedString,
    Window,
};

use crate::carry::{carries, Carried, Landing};
use crate::page::cover;
use goosic_shell_support::sidebar_pins::{playlist_key, Pin, PinKey, PinScope, SidebarPins};
use goosic_shell_support::sidebar_visibility::{SidebarDestination as Key, SidebarVisibility};
use gpui::Entity;

#[derive(Clone)]
pub enum PinEdit {
    Insert(Pin),
    Remove(PinKey),
    Move(PinKey, PinKey),
    /// Puts it in the other's place, or last.
    Place(Pin, Option<PinKey>),
    Clear,
}

/// Public pins need a confirmed signed-in profile, not a loaded private library.
pub fn pin_scope(state: &ShellState) -> Option<PinScope> {
    state.sidebar_pin_scope()
}

pub fn own(state: &ShellState, id: &str) -> bool {
    state.library.playlists_are == goosic_gpui::state::Playlists::Known
        && PinKey::playlist(id).is_some()
        && state.owns_playlist(id)
}

/// A pinned playlist's title is never persisted or synthesized. Albums and artists use
/// only the bounded public title the listener chose to keep on this device.
pub fn pin_title(state: &ShellState, pin: &Pin) -> Option<String> {
    match &pin.key {
        PinKey::Playlist(id) if own(state, id) => state.own_playlist(id).map(|p| p.title.clone()),
        PinKey::Playlist(_) => None,
        PinKey::Album(_) | PinKey::Artist(_) => pin.title.clone(),
    }
}

pub fn edit_pins(state: &Entity<ShellState>, owner: &PinScope, action: &PinEdit, cx: &mut App) {
    let live = state.read(cx);
    if pin_scope(live).as_ref() != Some(owner) {
        return;
    }
    let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
    let exists = |key: &PinKey| pins.contains_key(owner.profile, key);
    // Only a current owned playlist can be added. Removal/reordering of existing
    // unavailable pins is a local preference operation, not a library mutation.
    if let PinEdit::Insert(pin) | PinEdit::Place(pin, _) = action {
        if matches!(&pin.key, PinKey::Playlist(id) if !own(live, id)) && !exists(&pin.key) {
            return;
        }
    }
    let edits = match action {
        PinEdit::Insert(pin) | PinEdit::Place(pin, None) => {
            !exists(&pin.key)
                && pins.list(owner.profile).len() < goosic_shell_support::sidebar_pins::LIMIT
                && Pin::new(pin.key.clone(), pin.title.as_deref().unwrap_or_default()).is_some()
        }
        PinEdit::Remove(key) => exists(key),
        PinEdit::Move(a, b) => a != b && exists(a) && exists(b),
        PinEdit::Place(pin, Some(at)) => {
            &pin.key != at
                && (exists(&pin.key)
                    || pins.list(owner.profile).len() < goosic_shell_support::sidebar_pins::LIMIT)
        }
        PinEdit::Clear => !pins.list(owner.profile).is_empty(),
    };
    if !edits {
        return;
    }
    crate::preferences::Preferences::change(cx, |p| match action {
        PinEdit::Insert(pin) => {
            p.sidebar_playlist_pins.insert(owner.profile, pin.clone());
        }
        PinEdit::Remove(key) => {
            p.sidebar_playlist_pins.remove(owner.profile, key);
        }
        PinEdit::Move(a, b) => {
            p.sidebar_playlist_pins.swap_keys(owner.profile, a, b);
        }
        PinEdit::Place(pin, at) => {
            p.sidebar_playlist_pins
                .place(owner.profile, pin.clone(), at.as_ref());
        }
        PinEdit::Clear => {
            p.sidebar_playlist_pins.clear(owner.profile);
        }
    });
    cx.refresh_windows();
}

/// The row's captured account/key is an intent. The current preference and actual library
/// (for playlists) must still admit it, and supply the current display title.
pub fn resolve_pinned(
    state: &ShellState,
    pins: &SidebarPins,
    owner: &PinScope,
    key: &PinKey,
) -> Option<Destination> {
    if pin_scope(state).as_ref() != Some(owner) {
        return None;
    }
    let pin = pins
        .list(owner.profile)
        .iter()
        .find(|pin| &pin.key == key)?;
    Some(Destination::Pinned(
        owner.clone(),
        key.clone(),
        pin_title(state, pin)?,
    ))
}

/// Where an entry leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Page(Route),
    LikedMusic,
    Library(Section),
    History,
    ListenLater,
    /// One of the account's own playlists: its id and its title.
    Playlist(String, String),
    /// Confirm the same profile at click time; the row's cached label is not permission.
    Pinned(PinScope, PinKey, String),
}

impl Destination {
    pub fn place(&self) -> Place {
        let playlist = |id: &str, title: &str| Place::Entity {
            entity: EntityReference::Playlist(id.into()),
            title: title.into(),
        };
        match self {
            Destination::Page(route) => Place::Route(*route),
            Destination::LikedMusic => playlist(LIKED_MUSIC, "Liked Music"),
            Destination::Library(section) => Place::Library(*section),
            Destination::History => Place::History,
            Destination::ListenLater => Place::ListenLater,
            Destination::Playlist(id, title) => playlist(id, title),
            Destination::Pinned(_, key, title) => Place::Entity {
                entity: key.to_entity(),
                title: title.clone(),
            },
        }
    }

    pub fn visibility_key(&self) -> Option<Key> {
        Some(match self {
            Self::Page(Route::Search) => Key::Search,
            Self::Page(Route::Home) => Key::Home,
            Self::Page(Route::Settings) => Key::Settings,
            Self::Page(Route::Explore) => Key::Explore,
            Self::Page(Route::Charts) => Key::Charts,
            Self::Page(Route::MoodsAndGenres) => Key::MoodsAndGenres,
            Self::Page(Route::NewReleases) => Key::NewReleases,
            Self::LikedMusic => Key::LikedMusic,
            Self::History => Key::History,
            Self::ListenLater => Key::ListenLater,
            Self::Library(Section::Artists) => Key::Artists,
            Self::Library(Section::Albums) => Key::Albums,
            Self::Library(Section::Playlists) | Self::Page(Route::Library) => Key::AllPlaylists,
            Self::Library(Section::Subscriptions) | Self::Playlist(..) | Self::Pinned(..) => {
                return None
            }
        })
    }

    /// Whether this is the entry of the page on screen.
    pub(crate) fn leads_to(&self, place: &Place) -> bool {
        let playlist = |place: &Place| match place {
            Place::Entity {
                entity: EntityReference::Playlist(id),
                ..
            } => Some(id.strip_prefix("VL").unwrap_or(id).to_owned()),
            _ => None,
        };
        match (self, place) {
            (Destination::Page(Route::Search), Place::Search { .. }) => true,
            // The channels an account follows are artists too.
            (Destination::Library(Section::Artists), Place::Library(Section::Subscriptions)) => {
                true
            }
            // Compare the typed identity, not the saved label (which may differ from
            // the title of the current page). Album and artist IDs never alias playlists.
            (Destination::Pinned(_, key, _), Place::Entity { entity, .. }) => {
                PinKey::entity(entity).as_ref() == Some(key)
            }
            (Destination::Pinned(..), _) => false,
            (Destination::LikedMusic | Destination::Playlist(..), _) => {
                playlist(place).is_some_and(|id| playlist(&self.place()) == Some(id))
            }
            _ => self.place() == *place,
        }
    }
}

pub struct Entry {
    pub label: &'static str,
    pub icon: Icon,
    pub to: Destination,
}

const fn page(label: &'static str, icon: Icon, route: Route) -> Entry {
    Entry {
        label,
        icon,
        to: Destination::Page(route),
    }
}

const fn entry(label: &'static str, icon: Icon, to: Destination) -> Entry {
    Entry { label, icon, to }
}

/// Every destination, in order, under its heading. The rail drops the headings and keeps the
/// order.
pub static GROUPS: &[(Option<&str>, &[Entry])] = &[
    (
        None,
        &[
            page("Search", Icon::Search, Route::Search),
            page("Home", Icon::Home, Route::Home),
        ],
    ),
    (
        Some("Discover"),
        &[
            page("Explore", Icon::Explore, Route::Explore),
            page("Charts", Icon::Charts, Route::Charts),
            page("Moods & genres", Icon::Moods, Route::MoodsAndGenres),
            page("New releases", Icon::NewReleases, Route::NewReleases),
        ],
    ),
    (
        Some("Library"),
        &[
            entry("Liked Music", Icon::LikedMusic, Destination::LikedMusic),
            entry(
                "Artists",
                Icon::Artists,
                Destination::Library(Section::Artists),
            ),
            entry(
                "Albums",
                Icon::Albums,
                Destination::Library(Section::Albums),
            ),
            entry("History", Icon::History, Destination::History),
            entry("Listen Later", Icon::Clock, Destination::ListenLater),
        ],
    ),
    (
        Some("Playlists"),
        &[entry(
            "All Playlists",
            Icon::Grid,
            Destination::Library(Section::Playlists),
        )],
    ),
];

/// The title of a page, as its sidebar entry names it.
pub fn title(place: &Place) -> &'static str {
    match place {
        Place::Route(Route::Settings) => "Settings",
        Place::Library(section) => section.label(),
        _ => GROUPS
            .iter()
            .flat_map(|(_, entries)| *entries)
            .find(|entry| entry.to.leads_to(place))
            .map_or("Goosic", |entry| entry.label),
    }
}

/// Who the foot of the sidebar names, and the account's own playlists.
#[derive(Default)]
pub struct Who {
    name: Option<String>,
    detail: &'static str,
    /// Whether the account has Premium, drawn as a badge in the detail's place.
    premium: bool,
    picture: Option<String>,
    /// Id, title and cover.
    playlists: Vec<PlaylistRow>,
    pinned: Vec<PinnedRow>,
    scope: Option<PinScope>,
}

type PlaylistRow = (String, String, Option<String>);
type PinnedRow = (PinKey, String, Option<String>);

/// A public-only pin list leaves the owned rows untouched. Match a visible playlist's
/// canonical borrowed ID directly rather than allocating a new typed key for every row.
fn remove_pinned_playlists(playlists: &mut Vec<PlaylistRow>, pinned: &[PinnedRow]) {
    if !pinned
        .iter()
        .any(|(key, _, _)| matches!(key, PinKey::Playlist(_)))
    {
        return;
    }
    playlists.retain(|(id, _, _)| {
        !playlist_key(id).is_some_and(|id| {
            pinned
                .iter()
                .any(|(key, _, _)| matches!(key, PinKey::Playlist(pinned_id) if pinned_id == id))
        })
    });
}

impl Who {
    pub fn with_pins(mut self, state: &ShellState, pins: &SidebarPins) -> Self {
        if let Some(owner) = self
            .scope
            .as_ref()
            .filter(|scope| pin_scope(state).as_ref() == Some(*scope))
        {
            // Preserve a single order across all three types. Missing owned playlists stay
            // persisted for Settings, but cannot become active navigation rows.
            self.pinned = pins
                .list(owner.profile)
                .iter()
                .filter_map(|pin| {
                    let title = pin_title(state, pin)?;
                    let picture = match &pin.key {
                        PinKey::Playlist(id) => {
                            state.own_playlist(id).and_then(|p| p.thumbnail.clone())
                        }
                        _ => pin.picture.clone(),
                    };
                    Some((pin.key.clone(), title, picture))
                })
                .collect();
            // An available pinned playlist appears only once in the navigation list.
            remove_pinned_playlists(&mut self.playlists, &self.pinned);
        } else {
            self.scope = None;
            self.playlists.clear();
            self.pinned.clear();
        }
        self
    }

    pub fn of(state: &ShellState, form: Form) -> Who {
        let account = state.account();
        let scope = pin_scope(state);
        // Only an account that is signed in, now, has a membership to speak of.
        let settled = !state.accounts_failed
            && state.account_metadata_available()
            && !state.account_busy()
            && !state.session_expired;
        let premium = state
            .library
            .premium
            .filter(|_| settled && account.is_some());
        let detail = match account {
            _ if state.accounts_failed => "Account status unavailable",
            _ if !state.account_metadata_available() => "Checking account status…",
            _ if state.account_busy() => "Changing account…",
            Some(_) if state.session_expired => "Session ended",
            Some(_) => match premium {
                Some(true) => "Premium",
                Some(false) => "Free account",
                None => "",
            },
            None => "Browsing as a guest",
        };
        Who {
            name: account
                .map(|account| account.display_name.clone())
                .or_else(|| {
                    (!state.account_metadata_available()).then(|| {
                        if state.accounts_failed {
                            "Accounts unavailable"
                        } else {
                            "Checking accounts…"
                        }
                        .into()
                    })
                }),
            detail,
            premium: premium == Some(true),
            picture: account.and_then(|account| account.avatar_url.clone()),
            scope: scope.clone(),
            pinned: Vec::new(),
            // Do not let private cached title/cover rows appear as ordinary shortcuts
            // while the profile or its owned-playlist snapshot is uncertain.
            // The rail draws pins, but never ordinary owned playlist rows.
            playlists: if form != Form::Rail
                && scope.is_some()
                && state.library.playlists_are == goosic_gpui::state::Playlists::Known
            {
                state
                    .library
                    .playlists
                    .iter()
                    .map(|one| (one.id.clone(), one.title.clone(), one.thumbnail.clone()))
                    .collect()
            } else {
                Vec::new()
            },
        }
    }
}

/// How the sidebar is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Flush with the window's edge, reserving its width.
    Docked,
    /// Expanded over the page, until something is chosen.
    Overlay,
    Rail,
}

/// Where a floating panel starts: at the inset, but on the Mac below the window's own buttons.
fn top() -> gpui::Pixels {
    if system::mac() {
        px(44.)
    } else {
        Size::SIDEBAR_INSET
    }
}

/// The account's circle under the rail.
const ACCOUNT: gpui::Pixels = px(44.);

/// Where the button that expands the rail is: after the window's own buttons on the Mac, and over
/// the rail where they are at the other end.
pub fn rail_button(window: &Window) -> gpui::Pixels {
    if system::mac() && !window.is_fullscreen() {
        px(80.)
    } else {
        Size::SIDEBAR_INSET + (Size::SIDEBAR_RAIL - Size::MIN_HIT_TARGET) / 2.
    }
}

/// Where the rail's capsule was last drawn. It is as tall as its entries, so the panel that grows
/// out of it has to be told.
#[derive(Clone, Default)]
pub struct RailPlace(Rc<Cell<Option<Bounds<Pixels>>>>);

impl RailPlace {
    /// Marks its parent as the capsule.
    fn here(&self) -> impl IntoElement {
        let place = self.0.clone();
        canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }

    fn capsule(&self, window: &Window) -> (Bounds<Pixels>, Pixels) {
        let foot = window.viewport_size().height - Size::SIDEBAR_INSET - ACCOUNT - Space::S;
        let mut place = self.0.get().unwrap_or_else(|| {
            let corner = point(Size::SIDEBAR_INSET, Size::TITLE_BAR);
            Bounds::new(corner, size(Size::SIDEBAR_RAIL, foot - Size::TITLE_BAR))
        });
        // The window may have become shorter since.
        place.size.height = place.size.height.min(foot - place.top()).max(px(0.));
        (place, Size::SIDEBAR_RAIL / 2.)
    }
}

/// The floating panel, which the capsule spreads into.
fn floating_panel(window: &Window) -> (Bounds<Pixels>, Pixels) {
    let corner = point(Size::SIDEBAR_INSET, top());
    let tall = window.viewport_size().height - top() - Size::SIDEBAR_INSET;
    (
        Bounds::new(corner, size(Size::SIDEBAR_WIDTH, tall.max(px(0.)))),
        Radius::SIDEBAR,
    )
}

type OnOpen = Rc<dyn Fn(Destination, &mut Window, &mut App)>;
type OnLand = Rc<dyn Fn(Carried, Landing, &mut Window, &mut App)>;
type OnMenu = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Sidebar {
    pub form: Form,
    /// How far it has come out, from 0 to 1 and, on a spring, a little past it. The rail and the
    /// floating panel are one piece of glass: as far as one has come out, the other has gone in.
    pub shown: f32,
    pub rail_place: RailPlace,
    pub width: gpui::Pixels,
    pub current: Option<Place>,
    pub visibility: SidebarVisibility,
    pub who: Who,
    pub scale: f32,
    pub on_open: OnOpen,
    /// Something dragged was let go here.
    pub on_land: OnLand,
    /// Expands the rail, or collapses the panel to it.
    pub on_menu: OnMenu,
    pub on_account: OnMenu,
    /// What the account's menu comes out of.
    pub account_origin: Origin,
}

impl Sidebar {
    /// Takes what is let go on `element`, which shows that it would.
    fn lands<E: InteractiveElement + Styled>(
        &self,
        element: E,
        landing: Landing,
        fill: gpui::Hsla,
    ) -> E {
        let land = self.on_land.clone();
        let later = landing == Landing::ListenLater;
        element
            .drag_over::<Carried>(move |style, carried, _, _| {
                let takes = if later {
                    carried.later.is_some()
                } else {
                    carried.entity.is_some()
                };
                if takes {
                    style.bg(fill).rounded(Radius::SIDEBAR_ROW)
                } else {
                    style
                }
            })
            .on_drop(move |carried: &Carried, window, cx| {
                land(carried.clone(), landing.clone(), window, cx)
            })
    }

    fn row(&self, entry: &'static Entry, mark: &Marker) -> AnyElement {
        let open = self.on_open.clone();
        let to = entry.to.clone();
        let here = self.current.as_ref();
        ListRow::new(
            SharedString::from(format!("nav-{}", entry.label)),
            entry.label,
        )
        .icon(entry.icon)
        .compact(self.form == Form::Rail)
        .marked(mark)
        .selected(here.is_some_and(|here| to.leads_to(here)))
        .on_click(move |_, window, cx| open(to.clone(), window, cx))
        .into_any_element()
    }
}

impl Sidebar {
    /// The account's own playlists, with their covers, under All Playlists.
    fn playlists<'a>(
        &'a self,
        own: &'a [PlaylistRow],
        mark: &'a Marker,
        rows: &'a Rows,
    ) -> impl Iterator<Item = AnyElement> + 'a {
        own.iter().map(move |(id, title, picture)| {
            let to = Destination::Playlist(id.clone(), title.clone());
            let here = self.current.as_ref();
            let open = self.on_open.clone();
            let entity = EntityReference::Playlist(id.clone());
            let scope = self.who.scope.as_ref();
            let carried = Carried::entity(&entity, title, None, scope, None);
            let row = ListRow::new(SharedString::from(format!("own-{id}")), title.clone())
                .icon(Icon::Playlist)
                .compact(self.form == Form::Rail)
                .marked(mark)
                .thumbnail(cover(picture.as_deref(), px(19.), self.scale))
                .selected(here.is_some_and(|here| to.leads_to(here)))
                .on_click(move |_, window, cx| open(to.clone(), window, cx));
            let carry = SharedString::from(format!("carry-own-{id}"));
            let row = carries(div().child(row), carry, carried);
            let place = SharedString::from(format!("own-{id}"));
            rows.row(place, div().flex_none().child(row))
                .into_any_element()
        })
    }

    fn pins<'a>(
        &'a self,
        mark: &'a Marker,
        rows: &'a Rows,
        over: gpui::Hsla,
    ) -> impl Iterator<Item = AnyElement> + 'a {
        let scope = self.who.scope.as_ref();
        self.who
            .pinned
            .iter()
            .filter_map(move |(key, title, picture)| {
                let owner = scope?.clone();
                let carried = Carried {
                    pinned: true,
                    ..Carried::entity(
                        &key.to_entity(),
                        title,
                        picture.as_deref(),
                        Some(&owner),
                        None,
                    )
                };
                let to = Destination::Pinned(owner, key.clone(), title.clone());
                let open = self.on_open.clone();
                let rail = self.form == Form::Rail;
                let kind = key.kind_label();
                let icon = match key {
                    PinKey::Playlist(_) => Icon::Playlist,
                    PinKey::Album(_) => Icon::Albums,
                    PinKey::Artist(_) => Icon::Artists,
                };
                let id = format!("pin-{}-{}", kind, key.id());
                // The compact rail's tooltip uses the title; adding the kind there also
                // distinguishes a same-titled album and artist under the pointer.
                let label = if rail {
                    format!("{title} · {kind}")
                } else {
                    title.clone()
                };
                let row = ListRow::new(SharedString::from(id.clone()), label)
                    .icon(icon)
                    .thumbnail(cover(picture.as_deref(), px(19.), self.scale));
                let row = if rail { row } else { row.subtitle(kind) };
                let row = row
                    .compact(rail)
                    .marked(mark)
                    .selected(self.current.as_ref().is_some_and(|here| to.leads_to(here)))
                    .on_click(move |_, window, cx| open(to.clone(), window, cx));
                let carry = SharedString::from(format!("carry-{id}"));
                let row = div().debug_selector(move || id).flex_none().child(row);
                let row = self.lands(row, Landing::Pins(Some(key.clone())), over);
                // A playlist is the same row as among the others, and slides up from there.
                let place = match key {
                    PinKey::Playlist(id) => format!("own-{id}"),
                    _ => carry.to_string(),
                };
                let row = carries(row, carry, carried);
                Some(rows.row(SharedString::from(place), row).into_any_element())
            })
    }

    fn destinations(&self, theme: &Theme) -> impl IntoElement {
        let rail = self.form == Form::Rail;
        let header = theme.text(TextRole::SidebarHeader);
        let mark = Marker::default();
        // Pinning something moves all that is under it.
        let rows = Rows::default();
        let over = theme.colors.fill_strong;
        let fill = MarkerStyle {
            color: theme.colors.selection,
            radius: if rail {
                Size::RAIL_ENTRY / 2.
            } else {
                Radius::SIDEBAR_ROW
            },
            shadow: Vec::new(),
        };
        let mut list = div()
            .id("destinations")
            .role(Role::List)
            .aria_label("Destinations")
            .flex()
            .flex_col()
            .min_h_0()
            // The padding is the list's own, or it would clip an entry's focus ring.
            .map(|list| {
                if rail {
                    list.p(Space::S).gap(Space::XXS)
                } else {
                    list.flex_1().px(Space::S + Space::XXS)
                }
            })
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .child(rows.begin("destinations-rows"))
            .child(mark.track("marker", fill));
        let group_heading = |label: &'static str| {
            div()
                .flex_none()
                .h(Size::SIDEBAR_ROW)
                .pt(Space::L)
                .pl(Space::XS)
                .text_size(header.size)
                .line_height(header.line_height)
                .font_weight(header.weight)
                .text_color(header.color)
                .child(label)
        };
        for (heading, entries) in GROUPS {
            let mut visible = self
                .visibility
                .visible_group(entries, |e| e.to.visibility_key())
                .peekable();
            let own_rows = *heading == Some("Playlists") && !rail && !self.who.playlists.is_empty();
            if visible.peek().is_none() && !own_rows {
                continue;
            }
            if let (Some(heading), false) = (heading, rail) {
                list = list.child(rows.row(*heading, group_heading(heading)));
            }
            list = list.children(visible.map(|entry| {
                let row = div().flex_none().child(self.row(entry, &mark));
                let row = if entry.to == Destination::ListenLater {
                    self.lands(row, Landing::ListenLater, over)
                } else {
                    row
                };
                rows.row(entry.label, row)
            }));
            if heading.is_none() && !self.who.pinned.is_empty() {
                if !rail {
                    let heading = group_heading("Pins")
                        .id("pins-heading")
                        .role(Role::Heading)
                        .aria_label("Pins")
                        .aria_level(2);
                    list = list.child(rows.row("Pins", heading));
                }
                list = list.children(self.pins(&mark, &rows, over));
            }
        }
        // Anywhere else in the list pins it after the others, so the first pin has a place to go.
        let list = self.lands(list, Landing::Pins(None), theme.colors.fill);
        list.when(!rail, |list| {
            list.children(self.playlists(&self.who.playlists, &mark, &rows))
        })
    }

    /// The rail: the destinations in a capsule no taller than they are, so the page shows around
    /// it, the account in a circle at the foot, and the button that expands it beside the window's
    /// own, where the Mac keeps it.
    fn rail(self, theme: &Theme, window: &Window) -> impl IntoElement {
        let (menu, account) = (self.on_menu.clone(), self.on_account.clone());
        let name = self.who.name.clone().unwrap_or_else(|| "Guest".into());
        let picture = cover(self.who.picture.as_deref(), Size::AVATAR, self.scale);
        // The glass gathers first, and what is in it comes as it closes round.
        let (shown, held) = (self.shown, stage(self.shown, 0.4, 0.85));
        let place = self.rail_place.clone();
        let entry = Size::MIN_HIT_TARGET;
        div()
            .h_full()
            .child(
                div()
                    .absolute()
                    .top((Size::TITLE_BAR - entry) / 2.)
                    .left(rail_button(window))
                    .opacity(held)
                    .occlude()
                    .child(
                        IconButton::new("menu", Icon::Sidebar, "Expand sidebar")
                            .on_click(move |_, window, cx| menu(window, cx)),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(Size::TITLE_BAR)
                    .bottom(Size::SIDEBAR_INSET + ACCOUNT + Space::S)
                    .left(Size::SIDEBAR_INSET)
                    .w(Size::SIDEBAR_RAIL)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .rounded(Size::SIDEBAR_RAIL / 2.)
                            .occlude()
                            .child(place.here())
                            .child(if shown == 1. {
                                glass_surface(Glass::Rail, theme)
                            } else {
                                veiled(
                                    stage(shown, 0.1, 0.5),
                                    glass_surface_moving(Glass::Rail, theme, move |to, _, w| {
                                        let round = Size::SIDEBAR_RAIL / 2.;
                                        morphed(floating_panel(w), (to, round), shown)
                                    }),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_h_0()
                                    .opacity(held)
                                    .child(self.destinations(theme)),
                            ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom(Size::SIDEBAR_INSET)
                    .left(Size::SIDEBAR_INSET + (Size::SIDEBAR_RAIL - ACCOUNT) / 2.)
                    .opacity(held)
                    .rounded_full()
                    .occlude()
                    .child(
                        IconButton::new(
                            "account",
                            Icon::Account,
                            if self.who.detail.is_empty() {
                                format!("Account: {name}")
                            } else {
                                format!("Account: {name}, {}", self.who.detail)
                            },
                        )
                        .size(ACCOUNT)
                        .style(ButtonStyle::Glass)
                        .origin(&self.account_origin)
                        .on_click(move |_, window, cx| account(window, cx)),
                    )
                    .when(matches!(picture, Artwork::Image(_)), |circle| {
                        circle.child(
                            div()
                                .absolute()
                                .top((ACCOUNT - Size::AVATAR) / 2.)
                                .left((ACCOUNT - Size::AVATAR) / 2.)
                                .child(goosic_gpui_kit::components::artwork(
                                    picture,
                                    Size::AVATAR,
                                    true,
                                    theme,
                                )),
                        )
                    }),
            )
    }

    /// The Mac's sidebar: the list below the window's buttons, and the account under a line across
    /// the whole panel. The button that collapses it to the rail sits level with the window's own.
    fn panel(&self, theme: &Theme, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (menu, account) = (self.on_menu.clone(), self.on_account.clone());
        let docked = self.form == Form::Docked;
        let edit = self.on_open.clone();
        let name = self.who.name.clone().unwrap_or_else(|| "Guest".into());
        let mut who = AccountRow::new("account", name, self.who.detail)
            .badged(self.who.premium)
            .origin(&self.account_origin);
        if let art @ Artwork::Image(_) = cover(self.who.picture.as_deref(), px(32.), self.scale) {
            who = who.picture(art);
        }
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(docked, |panel| {
                let inset = goosic_gpui_kit::column_inset(theme);
                panel
                    .px(inset)
                    .pb(inset)
                    .child(crate::frame::drag_band("sidebar-band", window, cx))
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(if docked {
                        Size::TITLE_BAR
                    } else {
                        Size::TITLE_BAR - Size::SIDEBAR_INSET
                    })
                    .pr(Space::S)
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(crate::frame::on_band(
                        IconButton::new("edit-sidebar", Icon::Edit, "Edit sidebar").on_click(
                            move |_, window, cx| {
                                crate::settings::open_sidebar_editor(cx);
                                edit(Destination::Page(Route::Settings), window, cx);
                            },
                        ),
                    ))
                    .child(crate::frame::on_band(
                        IconButton::new("menu", Icon::Sidebar, "Collapse sidebar")
                            .on_click(move |_, window, cx| menu(window, cx)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.destinations(theme)),
            )
            .child(div().flex_none().h(px(1.)).bg(theme.colors.hairline))
            .child(
                div()
                    .flex_none()
                    .px(Space::S)
                    .pb(Space::S)
                    .child(who.on_click(move |_, window, cx| account(window, cx))),
            )
    }
}

/// Something as large as its parent, drawn this strongly.
fn veiled(alpha: f32, child: impl IntoElement) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .opacity(alpha)
        .child(child)
        .into_any_element()
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let docked = self.form == Form::Docked;
        // Two of its forms are drawn while one gives way to the other.
        let id = match self.form {
            Form::Docked => "sidebar",
            Form::Overlay => "sidebar-overlay",
            Form::Rail => "sidebar-rail",
        };
        if self.form == Form::Rail {
            return focus_region(div().id(id), 0)
                .role(Role::Navigation)
                .aria_label("Sidebar")
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .child(self.rail(&theme, window))
                .into_any_element();
        }
        let away = 1. - self.shown;
        focus_region(div().id(id), 0)
            .role(Role::Navigation)
            .aria_label("Sidebar")
            .absolute()
            .map(|panel| {
                if docked {
                    panel
                        .top_0()
                        .bottom_0()
                        .left(self.width * -away)
                        .w(self.width)
                } else {
                    panel
                        .top(top())
                        .bottom(Size::SIDEBAR_INSET)
                        .left(Size::SIDEBAR_INSET)
                        .w(self.width)
                        .rounded(Radius::SIDEBAR)
                }
            })
            // The page scrolls beneath the glass; a click on the glass must not reach it.
            .occlude()
            // Docked, its glass is drawn with the page, whose colours it takes.
            .when(!docked, |panel| {
                if self.shown == 1. {
                    return panel.child(glass_surface(Glass::SidebarOverlay, &theme));
                }
                let (shown, place) = (self.shown, self.rail_place.clone());
                panel.child(veiled(
                    stage(shown, 0.05, 0.4),
                    glass_surface_moving(Glass::SidebarOverlay, &theme, move |to, round, w| {
                        morphed(place.capsule(w), (to, round), shown)
                    }),
                ))
            })
            .text_color(theme.colors.text_primary)
            .child({
                // Docked, its words are gone before it slides beneath the rail's icons. Floating, they
                // wait for the glass and are seen only through it.
                let words = div()
                    .size_full()
                    .opacity(stage(self.shown, 0.45, 0.95))
                    .child(self.panel(&theme, window, cx));
                if docked || self.shown == 1. {
                    div().relative().size_full().child(words)
                } else {
                    let (rest, round) = floating_panel(window);
                    let capsule = self.rail_place.capsule(window);
                    let (glass, _) = morphed(capsule, (rest, round), self.shown);
                    let away = glass.origin - rest.origin;
                    let place = |at: gpui::Point<Pixels>, size: gpui::Size<Pixels>| {
                        div()
                            .absolute()
                            .left(at.x)
                            .top(at.y)
                            .w(size.width)
                            .h(size.height)
                    };
                    place(away, glass.size)
                        .overflow_hidden()
                        .child(place(point(-away.x, -away.y), rest.size).child(words))
                }
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, Modifiers, Render, TestAppContext, WindowControlArea};

    use super::*;

    #[test]
    fn the_account_control_distinguishes_guest_from_unavailable_metadata() {
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        let mut state = ShellState::default();
        assert_eq!(
            Who::of(&state, Form::Docked).name.as_deref(),
            Some("Checking accounts…")
        );
        state.accounts_failed = true;
        assert_eq!(
            Who::of(&state, Form::Docked).name.as_deref(),
            Some("Accounts unavailable")
        );

        state.accounts = Some(AccountsSnapshot::default());
        state.accounts_failed = false;
        let guest = Who::of(&state, Form::Docked);
        assert!(guest.name.is_none());
        assert_eq!(guest.detail, "Browsing as a guest");

        state.accounts = Some(AccountsSnapshot {
            epoch: 1,
            active_account_id: Some("example".into()),
            accounts: vec![AccountSummary {
                id: "example".into(),
                webkit_profile_id: "fixture".into(),
                display_name: "Example".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        let account = Who::of(&state, Form::Docked);
        assert_eq!(account.name.as_deref(), Some("Example"));
        // Nothing is claimed until the account's page has said.
        assert_eq!((account.detail, account.premium), ("", false));
        state.library.premium = Some(true);
        let premium = Who::of(&state, Form::Docked);
        assert_eq!((premium.detail, premium.premium), ("Premium", true));
        state.library.premium = Some(false);
        let free = Who::of(&state, Form::Docked);
        assert_eq!((free.detail, free.premium), ("Free account", false));
        state.library.premium = Some(true);
        state.session_expired = true;
        let ended = Who::of(&state, Form::Docked);
        assert_eq!((ended.detail, ended.premium), ("Session ended", false));
        state.session_expired = false;

        state.accounts_failed = true;
        let cached = Who::of(&state, Form::Docked);
        assert_eq!(cached.name.as_deref(), Some("Example"));
        assert_eq!(cached.detail, "Account status unavailable");
    }

    struct Docked(Rc<std::cell::Cell<u32>>);

    impl Render for Docked {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let pressed = self.0.clone();
            div().w(px(220.)).h_full().child(Sidebar {
                form: Form::Docked,
                shown: 1.,
                rail_place: RailPlace::default(),
                width: px(220.),
                current: None,
                who: Who::default(),
                visibility: SidebarVisibility::default(),
                scale: 1.,
                on_open: Rc::new(|_, _, _| {}),
                on_land: Rc::new(|_, _, _, _| {}),
                on_menu: Rc::new(move |_, _| pressed.set(pressed.get() + 1)),
                on_account: Rc::new(|_, _| {}),
                account_origin: Origin::default(),
            })
        }
    }

    #[gpui::test]
    fn the_collapse_button_is_not_taken_for_the_title_bar(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(Theme::new(true)));
        let pressed = Rc::new(std::cell::Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| Docked(pressed.clone()));
        let button = point(px(220.) - Space::S - px(16.), Size::TITLE_BAR / 2.);
        cx.simulate_mouse_move(button, None, Modifiers::default());
        let area = cx.update(|window, _| window.window_control_at_pointer());
        assert!(area.is_none(), "{area:?}");
        cx.simulate_click(button, Modifiers::default());
        assert_eq!(pressed.get(), 1);
        let beside = point(px(60.), Size::TITLE_BAR / 2.);
        cx.simulate_mouse_move(beside, None, Modifiers::default());
        let area = cx.update(|window, _| window.window_control_at_pointer());
        assert!(matches!(area, Some(WindowControlArea::Drag)));
    }

    #[test]
    fn every_edit_control_has_one_matching_destination_and_fixed_routes_are_not_hideable() {
        let keys: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, rows)| *rows)
            .filter_map(|e| e.to.visibility_key())
            .filter(|k| k.hideable())
            .collect();
        assert_eq!(keys, Key::HIDEABLE);
        let mut hidden = SidebarVisibility::default();
        for k in Key::HIDEABLE {
            hidden.set_shown(k, false);
        }
        let visible: Vec<_> = GROUPS
            .iter()
            .flat_map(|(_, r)| hidden.visible_group(r, |e| e.to.visibility_key()))
            .map(|e| e.label)
            .collect();
        assert_eq!(visible, ["Search", "Home"]);
        assert_eq!(title(&Place::Route(Route::Charts)), "Charts");
    }

    const FIXTURE_ALBUM: &str = "MPREfixture";
    const FIXTURE_ARTIST: &str = "UC0000000000000000000001";

    fn signed_fixture() -> ShellState {
        use goosic_gpui::state::Playlists;
        use goosic_gpui::web_host::protocol::{Engine, Event, OwnPlaylist};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        let profile = uuid::Uuid::from_u128(7).to_string();
        let mut state = ShellState::default();
        state.accounts = Some(AccountsSnapshot {
            epoch: 1,
            active_account_id: Some(profile.clone()),
            accounts: vec![AccountSummary {
                id: profile.clone(),
                webkit_profile_id: profile,
                display_name: "Synthetic listener".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        state.accounts_failed = false;
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        state.library.playlists = [("PL_a", "Live playlist"), ("PL_b", "Other playlist")]
            .into_iter()
            .map(|(id, title)| OwnPlaylist {
                id: id.into(),
                title: title.into(),
                subtitle: String::new(),
                thumbnail: None,
            })
            .collect();
        state.library.playlists_are = Playlists::Known;
        state
    }

    fn mixed_fixture(state: &ShellState) -> SidebarPins {
        let owner = pin_scope(state).expect("confirmed synthetic profile");
        let mut pins = SidebarPins::default();
        for (key, title) in [
            (PinKey::album(FIXTURE_ALBUM).unwrap(), "Same name"),
            (
                PinKey::playlist("VLPL_a").unwrap(),
                "Never a stored playlist label",
            ),
            (PinKey::artist(FIXTURE_ARTIST).unwrap(), "Same name"),
            (
                PinKey::playlist("PL_missing").unwrap(),
                "Never a stored missing label",
            ),
        ] {
            pins.insert(owner.profile, Pin::new(key, title).unwrap());
        }
        pins.insert(
            uuid::Uuid::from_u128(8),
            Pin::new(PinKey::album("MPREother").unwrap(), "Other profile album").unwrap(),
        );
        pins
    }

    #[test]
    fn only_a_visible_playlist_pin_removes_its_owned_row() {
        let original = vec![
            ("PL_a".into(), "First".into(), Some("cover-a".into())),
            (
                "VLMPREb_fixture".into(),
                "Second".into(),
                Some("cover-b".into()),
            ),
            ("PL_c".into(), "Third".into(), None),
        ];
        let public = (
            PinKey::album("MPREb_fixture").unwrap(),
            "Public album".into(),
            None,
        );
        let mut rows = original.clone();
        remove_pinned_playlists(&mut rows, &[]);
        assert_eq!(rows, original);
        remove_pinned_playlists(&mut rows, &[public.clone()]);
        assert_eq!(rows, original, "same raw ID, different kind");
        let playlist = (
            PinKey::playlist("MPREb_fixture").unwrap(),
            "Live playlist".into(),
            Some("cover-b".into()),
        );
        remove_pinned_playlists(&mut rows, &[public, playlist]);
        assert_eq!(rows, [original[0].clone(), original[2].clone()]);
    }

    #[test]
    fn the_rail_skips_owned_rows_but_keeps_the_same_scoped_pins() {
        let mut state = signed_fixture();
        state.library.playlists[0].thumbnail = Some("synthetic-cover".into());
        let pins = mixed_fixture(&state);

        let docked = Who::of(&state, Form::Docked).with_pins(&state, &pins);
        let overlay = Who::of(&state, Form::Overlay).with_pins(&state, &pins);
        let rail = Who::of(&state, Form::Rail).with_pins(&state, &pins);

        assert_eq!(docked.playlists.len(), 1);
        assert_eq!(docked.playlists, overlay.playlists);
        assert!(rail.playlists.is_empty());
        assert_eq!(rail.pinned, docked.pinned);
        assert_eq!(rail.pinned, overlay.pinned);
        assert_eq!(rail.pinned.len(), 3);
        assert_eq!(rail.pinned[1].1, "Live playlist");
        assert_eq!(rail.pinned[1].2.as_deref(), Some("synthetic-cover"));
        assert_eq!(rail.scope, docked.scope);

        state.accounts_failed = true;
        let blocked = Who::of(&state, Form::Rail).with_pins(&state, &pins);
        assert!(blocked.scope.is_none());
        assert!(blocked.playlists.is_empty());
        assert!(blocked.pinned.is_empty());
    }

    #[test]
    fn typed_pins_keep_order_live_playlist_titles_and_confirmed_profile() {
        use goosic_gpui::state::Playlists;
        let mut state = signed_fixture();
        // Pure model check only: no network or artwork renderer sees this fixture URL.
        let live_cover = "https://lh3.googleusercontent.com/synthetic=w64-h64";
        state.library.playlists[0].thumbnail = Some(live_cover.into());
        let owner = pin_scope(&state).unwrap();
        let mut pins = mixed_fixture(&state);
        let album = PinKey::album(FIXTURE_ALBUM).unwrap();
        let artist = PinKey::artist(FIXTURE_ARTIST).unwrap();
        let playlist = PinKey::playlist("PL_a").unwrap();
        let missing = PinKey::playlist("PL_missing").unwrap();
        let who = |state: &ShellState, pins: &SidebarPins| {
            Who::of(state, Form::Docked).with_pins(state, pins)
        };
        let w = who(&state, &pins);
        assert_eq!(
            w.pinned,
            [
                (album.clone(), "Same name".into(), None),
                (
                    playlist.clone(),
                    "Live playlist".into(),
                    Some(live_cover.into())
                ),
                (artist.clone(), "Same name".into(), None)
            ]
        );
        assert_eq!(w.playlists.len(), 1);
        assert_eq!(w.playlists[0].1, "Other playlist");
        assert!(pins.contains_key(owner.profile, &missing));

        // Playback and navigation identity is independent of a saved public title.
        let destination = resolve_pinned(&state, &pins, &owner, &album).unwrap();
        assert!(destination.leads_to(&Place::Entity {
            entity: EntityReference::Album(FIXTURE_ALBUM.into()),
            title: "Updated public label".into(),
        }));
        assert!(!destination.leads_to(&Place::Entity {
            entity: artist.to_entity(),
            title: "Same name".into(),
        }));
        assert!(resolve_pinned(&state, &pins, &owner, &missing).is_none());
        state.library.playlists[0].title = "Renamed live".into();
        assert_eq!(
            resolve_pinned(&state, &pins, &owner, &playlist)
                .unwrap()
                .place(),
            Place::Entity {
                entity: EntityReference::Playlist("PL_a".into()),
                title: "Renamed live".into(),
            }
        );

        state.library.playlists_are = Playlists::Unknown;
        let w = who(&state, &pins);
        assert_eq!(
            w.pinned,
            [
                (album.clone(), "Same name".into(), None),
                (artist.clone(), "Same name".into(), None)
            ]
        );
        assert!(w.playlists.is_empty());
        assert!(resolve_pinned(&state, &pins, &owner, &playlist).is_none());
        assert_eq!(
            pins.list(owner.profile).len(),
            4,
            "unavailable pins are retained"
        );

        pins.remove(owner.profile, &album);
        assert!(resolve_pinned(&state, &pins, &owner, &album).is_none());
        state.accounts.as_mut().unwrap().epoch += 1;
        assert!(resolve_pinned(&state, &pins, &owner, &artist).is_none());
        state.accounts_failed = true;
        let w = who(&state, &pins);
        assert!(w.pinned.is_empty() && w.playlists.is_empty());

        // Another confirmed owner gets only their own public pin, even while the
        // previous playlist vector still exists in an unavailable library snapshot.
        let another = uuid::Uuid::from_u128(8).to_string();
        state.accounts = Some(goosic_protocol::AccountsSnapshot {
            epoch: 3,
            active_account_id: Some(another.clone()),
            accounts: vec![goosic_protocol::AccountSummary {
                id: another.clone(),
                webkit_profile_id: another,
                display_name: "Another fixture".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        state.accounts_failed = false;
        state.hear(goosic_gpui::web_host::protocol::Event::Ready {
            engine: goosic_gpui::web_host::protocol::Engine::WKWebView,
        });
        let w = who(&state, &pins);
        assert_eq!(
            w.pinned,
            [(
                PinKey::album("MPREother").unwrap(),
                "Other profile album".into(),
                None
            )]
        );
        assert!(w.playlists.is_empty());
        assert!(resolve_pinned(&state, &pins, &owner, &artist).is_none());
    }

    struct MixedPins {
        state: Entity<ShellState>,
        pins: SidebarPins,
        form: Form,
        opened: Rc<std::cell::RefCell<Vec<Destination>>>,
        landed: Rc<std::cell::RefCell<Vec<(Carried, Landing)>>>,
    }

    impl Render for MixedPins {
        fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
            let state = self.state.read(cx);
            let mut visibility = SidebarVisibility::default();
            // Keep the test's three actual user pins within the rail viewport; the
            // optional static destinations are unrelated to the mixed group.
            for key in Key::HIDEABLE {
                visibility.set_shown(key, false);
            }
            let opened = self.opened.clone();
            let landed = self.landed.clone();
            div().size_full().child(Sidebar {
                form: self.form,
                shown: 1.,
                rail_place: RailPlace::default(),
                width: Size::SIDEBAR_WIDTH,
                current: Some(Place::Entity {
                    entity: EntityReference::Album(FIXTURE_ALBUM.into()),
                    title: "A more recent name".into(),
                }),
                who: Who::of(state, self.form).with_pins(state, &self.pins),
                visibility,
                scale: 1.,
                on_open: Rc::new(move |destination, _, _| opened.borrow_mut().push(destination)),
                on_land: Rc::new(move |carried, landing, _, _| {
                    landed.borrow_mut().push((carried, landing))
                }),
                on_menu: Rc::new(|_, _| {}),
                on_account: Rc::new(|_, _| {}),
                account_origin: Origin::default(),
            })
        }
    }

    #[gpui::test]
    fn a_pin_dragged_onto_another_lands_in_its_place(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            goosic_gpui_kit::init(cx);
            cx.set_global(theme);
        });
        let state = cx.new(|_| signed_fixture());
        let pins = state.read_with(cx, |state, _| mixed_fixture(state));
        let landed = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = landed.clone();
        let (_, cx) = cx.add_window_view(|_, _| MixedPins {
            state,
            pins,
            form: Form::Docked,
            opened: Default::default(),
            landed: record,
        });
        cx.run_until_parked();
        let mut middle = |id: String| {
            let id: &'static str = Box::leak(id.into_boxed_str());
            cx.debug_bounds(id).expect("the pin is drawn").center()
        };
        let from = middle(format!("pin-Album-{FIXTURE_ALBUM}"));
        let to = middle(format!("pin-Artist-{FIXTURE_ARTIST}"));
        cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::default());
        for at in [from + point(px(0.), px(8.)), to] {
            cx.simulate_mouse_move(at, gpui::MouseButton::Left, Modifiers::default());
        }
        cx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::default());
        let landed = landed.borrow();
        let [(carried, landing)] = &landed[..] else {
            panic!("one drop, not {}", landed.len());
        };
        assert!(carried.pinned && carried.pin.is_some());
        let artist = PinKey::artist(FIXTURE_ARTIST).unwrap();
        assert_eq!(landing, &Landing::Pins(Some(artist)));
    }

    #[gpui::test]
    fn mixed_sidebar_pins_render_and_activate_in_the_rail_and_expanded_sidebar(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            goosic_gpui_kit::init(cx);
            cx.set_global(theme);
        });
        let state = cx.new(|_| signed_fixture());
        let (pins, owner) = state.read_with(cx, |state, _| {
            (mixed_fixture(state), pin_scope(state).unwrap())
        });
        let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = opened.clone();
        let (fixture, cx) = cx.add_window_view(|_, _| MixedPins {
            state: state.clone(),
            pins,
            form: Form::Rail,
            landed: Default::default(),
            opened: record,
        });
        cx.simulate_accessibility_activation();
        for (width, form) in [(552., Form::Rail), (1280., Form::Docked)] {
            fixture.update(cx, |fixture, cx| {
                fixture.form = form;
                cx.notify();
            });
            cx.simulate_resize(gpui::size(px(width), px(800.)));
            cx.run_until_parked();
            let bounds = [
                "pin-Album-MPREfixture",
                "pin-Playlist-PL_a",
                "pin-Artist-UC0000000000000000000001",
            ]
            .map(|id| cx.debug_bounds(id).expect(id));
            assert!(bounds[0].bottom() <= bounds[1].top());
            assert!(bounds[1].bottom() <= bounds[2].top());
            assert!(bounds
                .iter()
                .all(|b| b.left() >= px(0.) && b.bottom() <= px(800.)));
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let album = nodes
                .values()
                .find(|node| {
                    node["element_id"]
                        .as_str()
                        .is_some_and(|id| id.contains("pin-Album-MPREfixture"))
                        && node["aria"]["role"] == "ListItem"
                })
                .expect("actual album row");
            let artist = nodes
                .values()
                .find(|node| {
                    node["element_id"]
                        .as_str()
                        .is_some_and(|id| id.contains("pin-Artist-UC0000000000000000000001"))
                        && node["aria"]["role"] == "ListItem"
                })
                .expect("actual artist row");
            assert_eq!(album["aria"]["selected"], true);
            assert_eq!(artist["aria"]["selected"], false);
            if form == Form::Rail {
                assert_eq!(album["aria"]["label"], "Same name · Album");
                assert_eq!(artist["aria"]["label"], "Same name · Artist");
            } else {
                assert_eq!(album["aria"]["label"], "Same name");
                assert_eq!(album["aria"]["description"], "Album");
                assert_eq!(artist["aria"]["description"], "Artist");
            }
            for (bounds, key) in bounds.into_iter().zip([
                PinKey::album(FIXTURE_ALBUM).unwrap(),
                PinKey::playlist("PL_a").unwrap(),
                PinKey::artist(FIXTURE_ARTIST).unwrap(),
            ]) {
                cx.simulate_click(bounds.center(), Modifiers::none());
                cx.run_until_parked();
                let destination = opened.borrow_mut().pop().expect("actual navigation click");
                assert!(
                    matches!(destination, Destination::Pinned(got, chosen, _) if got == owner && chosen == key)
                );
            }
        }
    }

    #[test]
    fn every_route_has_one_entry_and_a_title() {
        for route in Route::ALL {
            let place = Place::parse(route.raw_value()).unwrap();
            let entries = GROUPS
                .iter()
                .flat_map(|(_, entries)| *entries)
                .filter(|entry| entry.to.leads_to(&place))
                .count();
            // Settings is in the account's menu.
            assert_eq!(entries, usize::from(route != Route::Settings), "{route:?}");
            assert_ne!(title(&place), "Goosic");
        }
        assert_eq!(
            title(&Place::Route(Route::MoodsAndGenres)),
            "Moods & genres"
        );
    }

    #[test]
    fn a_playlist_is_marked_whichever_form_its_id_has() {
        let page = |id: &str| Place::Entity {
            entity: EntityReference::Playlist(id.into()),
            title: "As a card called it".into(),
        };
        let own = Destination::Playlist("PL1".into(), "Mine".into());
        assert!(own.leads_to(&page("VLPL1")) && own.leads_to(&page("PL1")));
        assert!(!own.leads_to(&page("PL2")) && !own.leads_to(&Place::History));
        assert!(Destination::LikedMusic.leads_to(&page("VLLM")));
    }

    #[test]
    fn there_is_no_downloads_destination() {
        assert!(GROUPS
            .iter()
            .flat_map(|(_, entries)| *entries)
            .all(|entry| !entry.label.to_lowercase().contains("download")));
    }
}
