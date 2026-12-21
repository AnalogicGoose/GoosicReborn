//! The sidebar: the Mac's list, docked or floating over the page, and the 64-point rail of the
//! same destinations in the same order that a narrower window has, as on Windows (UI_DESIGN.md).

use std::rc::Rc;

use goosic_gpui_kit::{
    focus_region, glass_surface, AccountRow, Glass, Icon, IconButton, ListRow, Radius, Size, Space,
    TextRole, Theme,
};
use goosic_shell_support::navigation::Route;
use gpui::{div, prelude::*, px, AnyElement, App, Role, SharedString, Window};

/// Where an entry leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Page(Route),
    /// Needs a part of `ShellState` that is not connected; the shell says so.
    /// TODO(contract C2): library, settings and account providers.
    Pending(&'static str),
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

const fn pending(label: &'static str, icon: Icon) -> Entry {
    Entry {
        label,
        icon,
        to: Destination::Pending(label),
    }
}

/// Every destination, in order, under its heading. The rail drops the headings and keeps the
/// order.
pub const GROUPS: &[(Option<&str>, &[Entry])] = &[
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
            pending("Liked Music", Icon::LikedMusic),
            pending("Artists", Icon::Artists),
            pending("Albums", Icon::Albums),
            pending("History", Icon::History),
        ],
    ),
    (Some("Playlists"), &[pending("All Playlists", Icon::Grid)]),
];

/// The rail's own last entry. Expanded, Settings is in the account's menu, as on the Mac.
const RAIL_SETTINGS: Entry = pending("Settings", Icon::Settings);

/// The title of a page, as its sidebar entry names it.
pub fn title(route: &str) -> &'static str {
    let route = Route::from_raw(route);
    GROUPS
        .iter()
        .flat_map(|(_, entries)| *entries)
        .find(|entry| matches!((entry.to, route), (Destination::Page(a), Some(b)) if a == b))
        .map_or("Goosic", |entry| entry.label)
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
    pub width: gpui::Pixels,
    pub current: Option<Route>,
    pub on_open: OnOpen,
    /// Expands the rail, or collapses the panel to it.
    pub on_menu: OnMenu,
    pub on_account: OnMenu,
}

impl Sidebar {
    fn row(&self, entry: &'static Entry) -> AnyElement {
        let open = self.on_open.clone();
        let to = entry.to;
        ListRow::new(
            SharedString::from(format!("nav-{}", entry.label)),
            entry.label,
        )
        .icon(entry.icon)
        .compact(self.form == Form::Rail)
        .selected(matches!(to, Destination::Page(route) if Some(route) == self.current))
        .on_click(move |_, window, cx| open(to, window, cx))
        .into_any_element()
    }
}

impl Sidebar {
    fn destinations(&self, theme: &Theme) -> impl IntoElement {
        let rail = self.form == Form::Rail;
        let header = theme.text(TextRole::SidebarHeader);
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
            .overflow_y_scroll();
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
                    .map(|entry| div().flex_none().child(self.row(entry))),
            );
        }
        list.when(rail, |list| {
            list.child(div().flex_none().child(self.row(&RAIL_SETTINGS)))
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
                    ListRow::new("account", "Account: Guest")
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
                div().flex_none().px(Space::S).pb(Space::S).child(
                    AccountRow::new("account", "Guest", "Browsing as a guest")
                        .on_click(move |_, window, cx| account(window, cx)),
                ),
            )
    }
}

impl RenderOnce for Sidebar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let docked = self.form == Form::Docked;
        focus_region(div().id("sidebar"), 0)
            .role(Role::Navigation)
            .aria_label("Sidebar")
            .absolute()
            .map(|panel| {
                if docked {
                    panel.top_0().bottom_0().left_0().w(self.width)
                } else {
                    panel
                        .top(TOP)
                        .bottom(Size::SIDEBAR_INSET)
                        .left(Size::SIDEBAR_INSET)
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
    fn every_route_that_opens_has_exactly_one_entry_and_a_title() {
        for route in Route::ALL {
            let entries = GROUPS
                .iter()
                .flat_map(|(_, entries)| *entries)
                .filter(|entry| entry.to == Destination::Page(route))
                .count();
            // A page entry is one the anonymous catalog can answer, or Search.
            let opens = route == Route::Search || route.catalog_route().is_some();
            assert_eq!(entries, usize::from(opens));
        }
        assert_eq!(title("moodsAndGenres"), "Moods & genres");
    }

    #[test]
    fn there_is_no_downloads_destination() {
        assert!(GROUPS
            .iter()
            .flat_map(|(_, entries)| *entries)
            .all(|entry| !entry.label.to_lowercase().contains("download")));
    }
}
