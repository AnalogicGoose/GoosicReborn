//! The sidebar: the Mac's list, docked or floating over the page, and the 64-point rail of the
//! same destinations in the same order that a narrower window has, as on Windows (UI_DESIGN.md).

use std::rc::Rc;

use goosic_gpui::state::{Place, Section, ShellState, LIKED_MUSIC};
use goosic_gpui_kit::motion::{Marker, MarkerStyle};
use goosic_gpui_kit::{
    focus_region, glass_surface, AccountRow, Artwork, Glass, Icon, IconButton, ListRow, Radius,
    Size, Space, TextRole, Theme,
};
use goosic_shell_support::navigation::{EntityReference, Route};
use gpui::{div, prelude::*, px, AnyElement, App, Role, SharedString, Window};

use crate::page::cover;

/// Where an entry leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Page(Route),
    LikedMusic,
    Library(Section),
    History,
    /// One of the account's own playlists: its id and its title.
    Playlist(String, String),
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
            Destination::Playlist(id, title) => playlist(id, title),
        }
    }

    /// Whether this is the entry of the page on screen.
    fn leads_to(&self, place: &Place) -> bool {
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

/// The rail's own last entry. Expanded, Settings is in the account's menu, as on the Mac.
static RAIL_SETTINGS: Entry = page("Settings", Icon::Settings, Route::Settings);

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
    picture: Option<String>,
    /// Id, title and cover.
    playlists: Vec<(String, String, Option<String>)>,
}

impl Who {
    pub fn of(state: &ShellState) -> Who {
        let account = state.account();
        let detail = match account {
            _ if state.account_busy() => "Changing account…",
            Some(_) if state.session_expired => "Session ended",
            Some(_) => "YouTube Music",
            None => "Browsing as a guest",
        };
        Who {
            name: account.map(|account| account.display_name.clone()),
            detail,
            picture: account.and_then(|account| account.avatar_url.clone()),
            playlists: state
                .library
                .playlists
                .iter()
                .map(|one| (one.id.clone(), one.title.clone(), one.thumbnail.clone()))
                .collect(),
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
const TOP: gpui::Pixels = if cfg!(target_os = "macos") {
    px(44.)
} else {
    Size::SIDEBAR_INSET
};

type OnOpen = Rc<dyn Fn(Destination, &mut Window, &mut App)>;
type OnMenu = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Sidebar {
    pub form: Form,
    /// How far it has come out, from 0 to 1.
    pub shown: f32,
    pub width: gpui::Pixels,
    pub current: Option<Place>,
    pub who: Who,
    pub scale: f32,
    pub on_open: OnOpen,
    /// Expands the rail, or collapses the panel to it.
    pub on_menu: OnMenu,
    pub on_account: OnMenu,
}

impl Sidebar {
    fn row(&self, entry: &'static Entry, marks: &(Marker, Marker)) -> AnyElement {
        let open = self.on_open.clone();
        let to = entry.to.clone();
        let here = self.current.as_ref();
        ListRow::new(
            SharedString::from(format!("nav-{}", entry.label)),
            entry.label,
        )
        .icon(entry.icon)
        .compact(self.form == Form::Rail)
        .marked(&marks.0, &marks.1)
        .selected(here.is_some_and(|here| to.leads_to(here)))
        .on_click(move |_, window, cx| open(to.clone(), window, cx))
        .into_any_element()
    }
}

impl Sidebar {
    /// The account's own playlists, with their covers, under All Playlists.
    fn playlists<'a>(
        &'a self,
        marks: &'a (Marker, Marker),
    ) -> impl Iterator<Item = AnyElement> + 'a {
        self.who.playlists.iter().map(move |(id, title, picture)| {
            let to = Destination::Playlist(id.clone(), title.clone());
            let here = self.current.as_ref();
            let open = self.on_open.clone();
            ListRow::new(SharedString::from(format!("own-{id}")), title.clone())
                .icon(Icon::Playlist)
                .marked(&marks.0, &marks.1)
                .thumbnail(cover(picture.as_deref(), px(19.), self.scale))
                .selected(here.is_some_and(|here| to.leads_to(here)))
                .on_click(move |_, window, cx| open(to.clone(), window, cx))
                .into_any_element()
        })
    }

    fn destinations(&self, theme: &Theme) -> impl IntoElement {
        let rail = self.form == Form::Rail;
        let header = theme.text(TextRole::SidebarHeader);
        let marks = (Marker::default(), Marker::default());
        let fill = MarkerStyle {
            color: theme.colors.selection,
            radius: if rail {
                Radius::ROW
            } else {
                Radius::SIDEBAR_ROW
            },
            shadow: Vec::new(),
        };
        let line = MarkerStyle {
            color: theme.colors.accent,
            radius: px(1.5),
            shadow: Vec::new(),
        };
        let mut list = div()
            .id("destinations")
            .role(Role::List)
            .aria_label("Destinations")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            // The padding is the list's own, or it would clip an entry's focus ring.
            .map(|list| {
                if rail {
                    list.mx(-Space::XS).px(Space::XS)
                } else {
                    list.px(Space::S + Space::XXS)
                }
            })
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .child(marks.0.track("marker", fill))
            .child(marks.1.track("marker-line", line));
        for (heading, entries) in GROUPS {
            if let (Some(heading), false) = (heading, rail) {
                list = list.child(
                    div()
                        .flex_none()
                        .h(Size::SIDEBAR_ROW)
                        .pt(Space::L)
                        .pl(Space::XS)
                        .text_size(header.size)
                        .line_height(header.line_height)
                        .font_weight(header.weight)
                        .text_color(header.color)
                        .child(*heading),
                );
            }
            list = list.children(
                entries
                    .iter()
                    .map(|entry| div().flex_none().child(self.row(entry, &marks))),
            );
        }
        list.when(!rail, |list| {
            list.children(
                self.playlists(&marks)
                    .map(|row| div().flex_none().child(row)),
            )
        })
        .when(rail, |list| {
            list.child(div().flex_none().child(self.row(&RAIL_SETTINGS, &marks)))
        })
    }

    /// Windows' rail: the initial, the menu button, every destination, and the account.
    fn rail(&self, theme: &Theme) -> impl IntoElement {
        let identity = theme.text(TextRole::PageTitle);
        let (menu, account) = (self.on_menu.clone(), self.on_account.clone());
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .p(Space::S)
            .child(
                div()
                    .flex_none()
                    .h(Size::ROW_HEIGHT)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(20.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(identity.color)
                    .child("G"),
            )
            .child(
                div().flex_none().child(
                    ListRow::new("menu", "Expand sidebar")
                        .icon(Icon::Sidebar)
                        .compact(true)
                        .on_click(move |_, window, cx| menu(window, cx)),
                ),
            )
            .child(self.destinations(theme))
            .child(
                div()
                    .flex_none()
                    .my(Space::XS)
                    .h(px(1.))
                    .bg(theme.colors.hairline),
            )
            .child(
                div().flex_none().child(
                    ListRow::new(
                        "account",
                        format!("Account: {}", self.who.name.as_deref().unwrap_or("Guest")),
                    )
                    .icon(Icon::Account)
                    .compact(true)
                    .on_click(move |_, window, cx| account(window, cx)),
                ),
            )
    }

    /// The Mac's sidebar: the list below the window's buttons, and the account under a line across
    /// the whole panel. The button that collapses it to the rail sits level with the window's own.
    fn panel(&self, theme: &Theme, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (menu, account) = (self.on_menu.clone(), self.on_account.clone());
        let docked = self.form == Form::Docked;
        let name = self.who.name.clone().unwrap_or_else(|| "Guest".into());
        let mut who = AccountRow::new("account", name, self.who.detail);
        if let art @ Artwork::Image(_) = cover(self.who.picture.as_deref(), px(32.), self.scale) {
            who = who.picture(art);
        }
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(docked, |panel| {
                panel.child(crate::frame::drag_band("sidebar-band", window, cx))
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
                    .child(
                        IconButton::new("menu", Icon::Sidebar, "Collapse sidebar")
                            .on_click(move |_, window, cx| menu(window, cx)),
                    ),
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
                        .top(TOP)
                        .bottom(Size::SIDEBAR_INSET)
                        .left(Size::SIDEBAR_INSET - Space::XL * away)
                        .opacity(self.shown)
                        .w(if self.form == Form::Rail {
                            Size::SIDEBAR_RAIL
                        } else {
                            self.width
                        })
                        .rounded(Radius::SIDEBAR)
                }
            })
            // The page scrolls beneath the glass; a click on the glass must not reach it.
            .occlude()
            .child(glass_surface(
                if docked {
                    Glass::Sidebar
                } else {
                    Glass::SidebarOverlay
                },
                &theme,
            ))
            .child(if self.form == Form::Rail {
                self.rail(&theme).into_any_element()
            } else {
                self.panel(&theme, window, cx).into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_route_has_one_entry_and_a_title() {
        for route in Route::ALL {
            let place = Place::parse(route.raw_value()).unwrap();
            let entries = GROUPS
                .iter()
                .flat_map(|(_, entries)| *entries)
                .filter(|entry| entry.to.leads_to(&place))
                .count();
            // Settings is in the account's menu, and on the rail.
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
