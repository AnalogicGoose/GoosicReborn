//! Drawing what `pages` decides, following the macOS design language and layout in
//! `docs/UI_DESIGN.md`.
//!
//! Every screen is one `GtkListView` over the rows `Browser::rows` returns. Only the rows on screen
//! have widgets, so a 500-track album costs what a dozen rows cost, and a row's widgets are built
//! when it is bound rather than kept for every row of every page.

use std::cell::RefCell;
use std::rc::Rc;

use goosic_protocol::ArtistHeader;
use goosic_shell_support::catalog::{Card, CardAction, Track};
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter, Theme};
use gtk::prelude::*;
use gtk::{gio, glib, pango};

use crate::artwork::ArtworkCache;
use crate::glass::{GlassFrame, GlassGroup, GlassKind};
use crate::pages::{route_title, LibrarySection, MoreRow, PageRow, ShellFacts, TrackSort};
use crate::sidebar_prefs::{Pin, SidebarPrefs};

/// What a row can ask the shell to do, and the artwork cache rows draw from.
pub struct Actions {
    pub navigate: Box<dyn Fn(Route)>,
    pub open: Box<dyn Fn(EntityReference)>,
    /// Plays a track; the list is what becomes the queue, and may be empty.
    pub play: Box<dyn Fn(Track, Rc<[Track]>)>,
    pub shuffle_play: Box<dyn Fn(Rc<[Track]>)>,
    /// A page's Play button: the whole list, in order.
    pub play_all: Box<dyn Fn(Rc<[Track]>)>,
    pub start_radio_for: Box<dyn Fn(Track)>,
    pub retry: Box<dyn Fn()>,
    pub back: Box<dyn Fn()>,
    pub set_theme: Box<dyn Fn(Theme)>,
    pub set_hide_explicit: Box<dyn Fn(bool)>,
    pub set_start_page: Box<dyn Fn(String)>,
    pub set_reduce_motion: Box<dyn Fn(bool)>,
    pub set_artwork_background: Box<dyn Fn(bool)>,
    pub set_discord_status: Box<dyn Fn(bool)>,
    pub set_now_playing_notifications: Box<dyn Fn(bool)>,
    pub set_launch_at_login: Box<dyn Fn(bool)>,
    pub set_debug_mode: Box<dyn Fn(bool)>,
    pub toggle_autoplay: Box<dyn Fn()>,
    pub toggle_shuffle: Box<dyn Fn()>,
    /// Pauses or resumes what is playing.
    pub toggle_pause: Box<dyn Fn()>,
    pub set_update_channel: Box<dyn Fn(goosic_shell_support::updates::UpdateChannel)>,
    pub import_legacy: Box<dyn Fn()>,
    /// Fetches the next part of a page that continues.
    pub load_more: Box<dyn Fn()>,
    /// Shows the open playlist in another order, without changing the playlist.
    pub sort_tracks: Box<dyn Fn(TrackSort)>,
    pub sign_in: Box<dyn Fn()>,
    pub switch_account: Box<dyn Fn(String)>,
    pub sign_out: Box<dyn Fn()>,
    pub remove_account: Box<dyn Fn(String)>,
    pub select_library_section: Box<dyn Fn(LibrarySection)>,
    pub create_playlist: Box<dyn Fn()>,
    pub manage_playlist: Box<dyn Fn(String)>,
    pub save_playlist: Box<dyn Fn(String, bool)>,
    pub like_track: Box<dyn Fn(String)>,
    pub unlike_track: Box<dyn Fn(String)>,
    pub subscribe_artist: Box<dyn Fn(String, bool)>,
    pub add_to_playlist: Box<dyn Fn(String)>,
    pub can_edit_library: Box<dyn Fn() -> bool>,
    pub is_refused: Box<dyn Fn(&str) -> bool>,
    pub queue_track: Box<dyn Fn(Track, bool)>,
    pub submit_search: Box<dyn Fn(String)>,
    pub clear_recent_searches: Box<dyn Fn()>,
    pub check_for_updates: Box<dyn Fn()>,
    /// Opens the newest release's download, even when this copy already reports that version.
    pub reinstall_latest: Box<dyn Fn()>,
    pub open_url: Box<dyn Fn(String)>,
    /// Opens an album, playlist or artist and plays it, shuffled or in order, once it is there.
    pub play_entity: Box<dyn Fn(EntityReference, bool)>,
    /// Pins something to the top of the sidebar, or unpins it if it is there.
    pub toggle_pin: Box<dyn Fn(Pin)>,
    pub is_pinned: Box<PinnedTest>,
    pub edit_sidebar: Box<dyn Fn()>,
    pub artwork: Rc<ArtworkCache>,
}

/// Whether something, by kind and id, is pinned to the sidebar.
pub type PinnedTest = dyn Fn(&str, &str) -> bool;

/// A scrolled list that draws `PageRow`s, and the store that feeds it.
pub fn page_list(actions: Rc<Actions>) -> (gtk::ScrolledWindow, gio::ListStore) {
    let at_end = actions.clone();
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let factory = gtk::SignalListItemFactory::new();
    // Since GTK 4.12 a factory also builds section headers, so it is handed a plain object.
    factory.connect_setup(|_, item| {
        let item = list_item(item);
        item.set_activatable(false);
        item.set_selectable(false);
        item.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
    });
    factory.connect_bind(move |_, item| {
        let item = list_item(item);
        let container = item
            .child()
            .and_downcast::<gtk::Box>()
            .expect("every row is set up with a box");
        while let Some(child) = container.first_child() {
            container.remove(&child);
        }
        let object = item
            .item()
            .and_downcast::<glib::BoxedAnyObject>()
            .expect("the store holds rows");
        container.append(&row_widget(&object.borrow::<PageRow>(), &actions));
    });
    let list = gtk::ListView::new(
        Some(gtk::NoSelection::new(Some(store.clone()))),
        Some(factory),
    );
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    scroller.add_css_class("goosic-page");
    scroller.connect_edge_reached(move |_, edge| {
        if edge == gtk::PositionType::Bottom {
            (at_end.load_more)();
        }
    });
    (scroller, store)
}

pub fn set_clearance(store: &gio::ListStore, top: i32, bottom: i32) {
    if store.n_items() < 2 {
        return;
    }
    for (position, height) in [(0, top), (store.n_items() - 1, bottom)] {
        let Some(object) = store.item(position).and_downcast::<glib::BoxedAnyObject>() else {
            continue;
        };
        let changed = match *object.borrow::<PageRow>() {
            PageRow::Clearance(old) => old != height,
            _ => false,
        };
        if changed {
            store.splice(
                position,
                1,
                &[glib::BoxedAnyObject::new(PageRow::Clearance(height))],
            );
        }
    }
}

fn list_item(object: &glib::Object) -> &gtk::ListItem {
    object
        .downcast_ref::<gtk::ListItem>()
        .expect("the page list has no section headers")
}

/// Replaces what the list shows, in one change. Only the rows after the last unchanged one are
/// replaced, so a page that grew at its end keeps its scroll position and the rows on screen keep
/// their widgets.
pub fn set_rows(store: &gio::ListStore, mut rows: Vec<PageRow>) {
    fn clearance(store: &gio::ListStore, index: u32, fallback: i32) -> i32 {
        store
            .item(index)
            .and_downcast::<glib::BoxedAnyObject>()
            .map_or(fallback, |object| match *object.borrow::<PageRow>() {
                PageRow::Clearance(height) => height,
                _ => fallback,
            })
    }
    let top = clearance(store, 0, 28);
    let bottom = clearance(store, store.n_items().saturating_sub(1), 110);
    rows.insert(0, PageRow::Clearance(top));
    rows.push(PageRow::Clearance(bottom));
    let unchanged = (0..store.n_items())
        .zip(rows.iter())
        .take_while(|(position, row)| {
            store
                .item(*position)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|object| same_row(&object.borrow::<PageRow>(), row))
        })
        .count();
    let objects: Vec<glib::BoxedAnyObject> = rows
        .into_iter()
        .skip(unchanged)
        .map(glib::BoxedAnyObject::new)
        .collect();
    let unchanged = u32::try_from(unchanged).expect("a list store position fits in u32");
    store.splice(unchanged, store.n_items() - unchanged, &objects);
}

/// Row equality that stays cheap on a long album: a track row's list is compared by identity, then
/// by the ids it holds, rather than field by field for every row.
fn same_row(old: &PageRow, new: &PageRow) -> bool {
    match (old, new) {
        (
            PageRow::Track {
                track: old_track,
                context: old_context,
                album_column: old_column,
                numbered: old_numbered,
            },
            PageRow::Track {
                track: new_track,
                context: new_context,
                album_column: new_column,
                numbered: new_numbered,
            },
        ) => {
            old_track == new_track
                && old_column == new_column
                && old_numbered == new_numbered
                && (Rc::ptr_eq(old_context, new_context)
                    || (old_context.len() == new_context.len()
                        && old_context
                            .iter()
                            .zip(new_context.iter())
                            .all(|(old, new)| old.id == new.id)))
        }
        _ => old == new,
    }
}

/// What a sidebar navigation row opens, matching the macOS sidebar hierarchy:
/// Search + Home; Discover (Explore, Charts, Moods & genres, New releases);
/// Library (Liked Music, Artists, Albums); Playlists (All Playlists + user playlists).
#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarEntry {
    Section(&'static str),
    Route(Route),
    Library(LibrarySection, &'static str, &'static str),
}

const SIDEBAR_ENTRIES: [SidebarEntry; 13] = [
    SidebarEntry::Route(Route::Search),
    SidebarEntry::Route(Route::Home),
    SidebarEntry::Section("Discover"),
    SidebarEntry::Route(Route::Explore),
    SidebarEntry::Route(Route::Charts),
    SidebarEntry::Route(Route::MoodsAndGenres),
    SidebarEntry::Route(Route::NewReleases),
    SidebarEntry::Section("Library"),
    SidebarEntry::Library(LibrarySection::Songs, "Liked Music", "emote-love-symbolic"),
    SidebarEntry::Library(
        LibrarySection::Artists,
        "Artists",
        "audio-input-microphone-symbolic",
    ),
    SidebarEntry::Library(
        LibrarySection::Albums,
        "Albums",
        "media-optical-cd-audio-symbolic",
    ),
    SidebarEntry::Section("Playlists"),
    SidebarEntry::Library(
        LibrarySection::Playlists,
        "All Playlists",
        "view-grid-symbolic",
    ),
];

/// Callbacks for the sidebar's navigation items and anchored account menu.
pub struct SidebarActions {
    pub navigate: Box<dyn Fn(Route)>,
    pub select_library: Box<dyn Fn(LibrarySection)>,
    pub open_entity: Box<dyn Fn(EntityReference)>,
    pub sign_in: Box<dyn Fn()>,
    pub switch_account: Box<dyn Fn(String)>,
    pub sign_out: Box<dyn Fn()>,
    /// Opens a pinned page, or plays a pinned song.
    pub open_pin: Box<dyn Fn(Pin)>,
    pub move_pin: Box<dyn Fn(usize, isize)>,
    pub unpin: Box<dyn Fn(Pin)>,
    pub edit_sidebar: Box<dyn Fn()>,
    /// What an item's menu can do, shared with the pages.
    pub items: Rc<Actions>,
    pub artwork: Rc<ArtworkCache>,
}

/// The tag a sidebar entry is hidden by, shared with the Windows app; `None` where it never hides.
fn entry_tag(entry: SidebarEntry) -> Option<&'static str> {
    match entry {
        SidebarEntry::Route(Route::Explore) => Some("explore"),
        SidebarEntry::Route(Route::Charts) => Some("charts"),
        SidebarEntry::Route(Route::MoodsAndGenres) => Some("moodsAndGenres"),
        SidebarEntry::Route(Route::NewReleases) => Some("newReleases"),
        SidebarEntry::Library(LibrarySection::Songs, _, _) => Some("liked"),
        SidebarEntry::Library(LibrarySection::Artists, _, _) => {
            Some("library:FEmusic_library_corpus_track_artists")
        }
        SidebarEntry::Library(LibrarySection::Albums, _, _) => Some("library:FEmusic_liked_albums"),
        SidebarEntry::Library(LibrarySection::Playlists, _, _) => {
            Some("library:FEmusic_liked_playlists")
        }
        SidebarEntry::Route(_) | SidebarEntry::Section(_) => None,
    }
}

fn pin_icon(pin: &Pin) -> &'static str {
    match pin.kind.as_str() {
        "album" => "media-optical-cd-audio-symbolic",
        "artist" => "avatar-default-symbolic",
        "playlist" => "folder-music-symbolic",
        _ => "audio-x-generic-symbolic",
    }
}

/// Opens the menu `build` makes at the point a secondary click landed on `widget`. The popover is
/// made for each click and unparented when it closes, so a redrawn sidebar leaves nothing behind.
pub(crate) fn context_click(
    widget: &impl IsA<gtk::Widget>,
    build: impl Fn() -> gtk::Popover + 'static,
) {
    let build = Rc::new(build);
    let show = move |target: &gtk::Widget, x: f64, y: f64| {
        let popover = build();
        popover.set_parent(target);
        popover.set_has_arrow(false);
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
    };
    let show = Rc::new(show);
    let gesture = gtk::GestureClick::builder().button(3).build();
    {
        let show = show.clone();
        gesture.connect_pressed(move |gesture, _, x, y| {
            let Some(target) = gesture.widget() else {
                return;
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            show(&target, x, y);
        });
    }
    widget.add_controller(gesture);
    // The keyboard's Menu key and Shift+F10 open the same menu, at the item's middle.
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |keys, key, _, modifiers| {
        let menu_key = key == gtk::gdk::Key::Menu
            || (key == gtk::gdk::Key::F10
                && modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK));
        let Some(target) = keys.widget().filter(|_| menu_key) else {
            return glib::Propagation::Proceed;
        };
        let (x, y) = (
            f64::from(target.width()) / 2.0,
            f64::from(target.height()) / 2.0,
        );
        show(&target, x, y);
        glib::Propagation::Stop
    });
    widget.add_controller(keys);
}

/// A context menu as macOS draws one: a rounded glass panel of flat rows, each a symbolic glyph
/// beside a left-aligned title, with thin separators between groups.
pub(crate) fn menu_popover() -> (gtk::Popover, gtk::Box) {
    let metrics = spark_glass::MenuMetrics::DEFAULT;
    let inset = metrics.panel_inset.round() as i32;
    let menu = column(0);
    menu.set_margin_top(inset);
    menu.set_margin_bottom(inset);
    menu.set_margin_start(inset);
    menu.set_margin_end(inset);
    menu.set_size_request(metrics.min_width.round() as i32, -1);
    let popover = glass_popover(&menu);
    (popover, menu)
}

/// A popover drawn as SparkGlass over the page behind it, as the sidebar and the player capsule
/// are drawn, instead of GTK's flat popover plate.
pub(crate) fn glass_popover(child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.add_css_class("goosic-popover");
    popover.add_css_class("goosic-glass-menu");
    popover.set_has_arrow(false);
    let glass = GlassFrame::new(GlassKind::Menu);
    glass.set_child(child);
    glass.follow_window_appearance();
    popover.set_child(Some(&glass));
    popover.connect_map(|popover| {
        let Some(glass) = popover.child().and_downcast::<GlassFrame>() else {
            return;
        };
        // Read the page as it is now each time the menu opens, not as it was the last time.
        if let Some(scene) = crate::glass::window_scene() {
            glass.set_underlay(&scene);
        }
        glass.queue_draw();
    });
    popover
}

/// The glyph a menu row shows beside its title, in the spirit of the Mac's menu symbols.
fn menu_icon(label: &str) -> Option<&'static str> {
    let label = label.trim_end_matches('…');
    if label.starts_with("Pin ") || label.starts_with("Unpin ") {
        return Some("view-pin-symbolic");
    }
    if label.starts_with("Shuffle:") {
        return Some("media-playlist-shuffle-symbolic");
    }
    if label.starts_with("Repeat:") {
        return Some("media-playlist-repeat-symbolic");
    }
    Some(match label {
        "Play" => "media-playback-start-symbolic",
        "Pause" => "media-playback-pause-symbolic",
        "Next" => "media-skip-forward-symbolic",
        "Previous" => "media-skip-backward-symbolic",
        "Like Song" => "emblem-favorite-symbolic",
        "Queue" => "view-list-symbolic",
        "Full Player" => "view-fullscreen-symbolic",
        "Search" => "system-search-symbolic",
        "Show or Hide Sidebar" => "sidebar-show-symbolic",
        "Check for Updates" => "software-update-available-symbolic",
        "Quit Goosic" => "application-exit-symbolic",
        "Shuffle" => "media-playlist-shuffle-symbolic",
        "Play Next" => "media-skip-forward-symbolic",
        "Add to Queue" => "view-list-symbolic",
        "Start Radio" => "network-wireless-symbolic",
        "Like" => "emblem-favorite-symbolic",
        "Go to Artist" => "avatar-default-symbolic",
        "Go to Album" => "media-optical-symbolic",
        "Add to Playlist" | "Add to Library" | "Subscribe" | "Add Account" | "New Playlist" => {
            "list-add-symbolic"
        }
        "Remove from Liked Music"
        | "Remove from Library"
        | "Unsubscribe"
        | "Remove from Up Next" => "list-remove-symbolic",
        "Copy Link" => "edit-copy-symbolic",
        "Open" => "document-open-symbolic",
        "Edit Playlist" | "Manage Playlist" => "document-edit-symbolic",
        "Move Up" => "go-up-symbolic",
        "Move Down" => "go-down-symbolic",
        "Sign Out" => "system-log-out-symbolic",
        "Import Timed Lyrics" => "document-new-symbolic",
        "Lyrics" => "chat-message-new-symbolic",
        "Up Next" => "view-list-symbolic",
        "Mini Player" => "view-restore-symbolic",
        "Full-Screen Player" => "view-fullscreen-symbolic",
        "Stop Playback" => "media-playback-stop-symbolic",
        "Settings" => "emblem-system-symbolic",
        _ => return None,
    })
}

/// One menu row: a flat button holding a glyph and a left-aligned title. The glyph's space is
/// kept even without one, so every title in a menu lines up as on the Mac.
pub(crate) fn menu_entry(
    menu: &gtk::Box,
    popover: &gtk::Popover,
    label: &str,
    action: impl Fn() + 'static,
) -> gtk::Button {
    let button = menu_button(label, menu_icon(label));
    let close = popover.clone();
    button.connect_clicked(move |_| {
        close.popdown();
        action();
    });
    menu.append(&button);
    button
}

/// A menu row's contents: the glyph's 16-pixel slot, then the title.
pub(crate) fn menu_row(label: &str, icon: Option<&str>) -> gtk::Box {
    let metrics = spark_glass::MenuMetrics::DEFAULT;
    let content = gtk::Box::new(
        gtk::Orientation::Horizontal,
        metrics.glyph_gap.round() as i32,
    );
    let glyph = match icon {
        Some(icon) => gtk::Image::from_icon_name(icon),
        None => gtk::Image::new(),
    };
    glyph.set_pixel_size(metrics.glyph_size.round() as i32);
    content.append(&glyph);
    let title = gtk::Label::new(Some(label));
    title.set_xalign(0.0);
    title.set_hexpand(true);
    content.append(&title);
    content
}

/// A flat menu-row button that is not yet in a menu, for controls a shell keeps updating.
pub(crate) fn menu_button(label: &str, icon: Option<&str>) -> gtk::Button {
    let button = gtk::Button::builder().child(&menu_row(label, icon)).build();
    button.add_css_class("flat");
    button.add_css_class("goosic-menu-item");
    button
}

/// Changes a menu row's glyph and title in place.
pub(crate) fn set_menu_row(button: &impl IsA<gtk::Button>, icon: &str, label: &str) {
    let Some(content) = button.as_ref().child().and_downcast::<gtk::Box>() else {
        return;
    };
    if let Some(glyph) = content.first_child().and_downcast::<gtk::Image>() {
        if glyph.icon_name().as_deref() != Some(icon) {
            glyph.set_icon_name(Some(icon));
        }
    }
    if let Some(title) = content.last_child().and_downcast::<gtk::Label>() {
        if title.label() != label {
            title.set_label(label);
        }
    }
}

pub(crate) fn menu_item(
    menu: &gtk::Box,
    popover: &gtk::Popover,
    label: &str,
    action: impl Fn() + 'static,
) {
    menu_entry(menu, popover, label, action);
}

/// A glass menu built from a menu model, for menus the shell keeps as `gio::Menu`s (the window's
/// right-click menu). Each section is a group between separators, and a row activates its
/// action from `target`, as GTK's own model menus do.
pub(crate) fn model_menu(model: &gio::MenuModel, target: &gtk::Widget) -> gtk::Popover {
    let (popover, menu) = menu_popover();
    let mut first = true;
    for index in 0..model.n_items() {
        let Some(section) = model.item_link(index, gio::MENU_LINK_SECTION) else {
            continue;
        };
        if section.n_items() == 0 {
            continue;
        }
        if !first {
            menu_separator(&menu);
        }
        first = false;
        for item in 0..section.n_items() {
            let label = section
                .item_attribute_value(item, gio::MENU_ATTRIBUTE_LABEL, None)
                .and_then(|value| value.get::<String>());
            let action = section
                .item_attribute_value(item, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>());
            let (Some(label), Some(action)) = (label, action) else {
                continue;
            };
            let target = target.downgrade();
            menu_item(&menu, &popover, &label, move || {
                if let Some(target) = target.upgrade() {
                    let _ = target.activate_action(&action, None);
                }
            });
        }
    }
    popover
}

/// What a button in an alert does, for its look: the default action, a destructive one, or a
/// plain one such as Cancel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertButton {
    Plain,
    Default,
    Destructive,
}

/// A small modal alert as macOS draws one: a bold title, a line under it, an optional field, and
/// its buttons side by side at the bottom right, the default one last. Returns the window and the
/// buttons in the order given; Escape closes it.
pub(crate) fn alert_window(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    message: Option<&str>,
    body: Option<&gtk::Widget>,
    buttons: &[(&str, AlertButton)],
) -> (gtk::Window, Vec<gtk::Button>) {
    let parent: &gtk::Window = parent.upcast_ref();
    let content = column(10);
    content.set_margin_start(22);
    content.set_margin_end(22);
    content.set_margin_top(20);
    content.set_margin_bottom(18);
    content.set_width_request(300);
    let heading = bold(title);
    heading.set_xalign(0.0);
    heading.set_wrap(true);
    content.append(&heading);
    if let Some(message) = message {
        let line = dim(message);
        line.set_xalign(0.0);
        line.set_wrap(true);
        content.append(&line);
    }
    if let Some(body) = body {
        body.set_margin_top(4);
        content.append(body);
    }
    let actions = row(8);
    actions.set_halign(gtk::Align::End);
    actions.set_margin_top(10);
    let mut made = Vec::with_capacity(buttons.len());
    for (label, kind) in buttons {
        let button = gtk::Button::with_label(label);
        button.add_css_class("goosic-alert-button");
        match kind {
            AlertButton::Default => button.add_css_class("suggested-action"),
            AlertButton::Destructive => button.add_css_class("destructive-action"),
            AlertButton::Plain => {}
        }
        actions.append(&button);
        made.push(button);
    }
    content.append(&actions);
    let window = gtk::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(true)
        .resizable(false)
        .child(&content)
        .build();
    window.add_css_class("goosic-alert");
    crate::theme::match_window(&window, parent);
    let keys = gtk::EventControllerKey::new();
    let dismiss = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(window) = dismiss.upgrade() {
                window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    (window, made)
}

/// A thin line between a menu's groups.
pub(crate) fn menu_separator(menu: &gtk::Box) {
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    line.add_css_class("goosic-menu-separator");
    menu.append(&line);
}

/// The docked translucent sidebar, matching the macOS screenshot: grouped routes with neutral
/// symbolic icons, user playlists with thumbnails, and an anchored bottom account menu.
pub struct Sidebar {
    pub root: gtk::Box,
    pub routes: gtk::ListBox,
    /// What the listener pinned, under its own heading.
    pub pins: gtk::Box,
    pub playlists: gtk::Box,
    pub account: gtk::Label,
    pub avatar: AccountAvatar,
    pub connection: gtk::Label,
    pub status: gtk::Label,
    account_menu_box: gtk::Box,
    account_popover: gtk::Popover,
    /// The account's name and the menu's chevron, which the rail leaves out.
    account_text: gtk::Box,
    account_chevron: gtk::Image,
    footer_divider: gtk::Separator,
    actions: Rc<SidebarActions>,
}

impl Sidebar {
    /// What an item's menu can do, for the layout fixture.
    #[cfg(test)]
    pub fn item_actions(&self) -> Rc<Actions> {
        self.actions.items.clone()
    }
}

impl Sidebar {
    /// Folds the sidebar to its icon rail, or opens it out again, as Windows' rail: each
    /// destination by its icon alone with its name as the tooltip, and the account by its picture.
    pub fn set_rail(&self, rail: bool) {
        if rail == self.root.has_css_class("goosic-sidebar-rail") {
            return;
        }
        if rail {
            self.root.add_css_class("goosic-sidebar-rail");
        } else {
            self.root.remove_css_class("goosic-sidebar-rail");
        }
        self.root
            .set_width_request(if rail { crate::layout::RAIL_WIDTH } else { 212 });
        let mut child = self.routes.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            let Ok(row) = widget.downcast::<gtk::ListBoxRow>() else {
                continue;
            };
            match row.child() {
                Some(item) if item.is::<gtk::Label>() => {
                    // The heading's label, not its row: the row's visibility is the listener's
                    // choice in Edit Sidebar.
                    item.set_visible(!rail);
                    if rail {
                        row.add_css_class("goosic-sidebar-heading-row");
                    } else {
                        row.remove_css_class("goosic-sidebar-heading-row");
                    }
                }
                Some(item) => {
                    let title = item
                        .last_child()
                        .and_then(|label| label.downcast::<gtk::Label>().ok());
                    if let Some(title) = &title {
                        title.set_visible(!rail);
                        row.set_tooltip_text(rail.then(|| title.label().to_string()).as_deref());
                    }
                    item.set_halign(if rail {
                        gtk::Align::Center
                    } else {
                        gtk::Align::Fill
                    });
                    item.set_margin_start(if rail { 0 } else { 10 });
                    item.set_margin_end(if rail { 0 } else { 8 });
                }
                None => {}
            }
        }
        // The rail mirrors the pins by their artwork, as Windows' does; the playlists are titles
        // first, so it leaves them to the open sidebar.
        self.fit_pins(rail);
        self.playlists.set_visible(!rail);
        self.account_text.set_visible(!rail);
        self.account_chevron.set_visible(!rail);
        self.footer_divider.set_visible(!rail);
    }

    /// Shows the pins by their artwork alone on the rail, with each title as its tooltip, or by
    /// artwork and title in the open sidebar.
    fn fit_pins(&self, rail: bool) {
        let mut child = self.pins.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.is::<gtk::Label>() {
                widget.set_visible(!rail);
                continue;
            }
            let Some(content) = widget.first_child() else {
                continue;
            };
            if let Some(title) = content.last_child() {
                title.set_visible(!rail);
            }
            content.set_halign(if rail {
                gtk::Align::Center
            } else {
                gtk::Align::Fill
            });
        }
    }

    /// Whether the sidebar shows as its icon rail.
    pub fn is_rail(&self) -> bool {
        self.root.has_css_class("goosic-sidebar-rail")
    }

    /// Shows the signed-in account's name and picture, or Guest, at the foot of the sidebar.
    pub fn show_account(&self, name: Option<&str>, avatar_url: Option<&str>) {
        self.account.set_label(name.unwrap_or("Guest"));
        self.avatar
            .show(&self.actions.artwork, name.unwrap_or("Guest"), avatar_url);
    }
}

/// The account's picture in a circle, as the Mac's `NativeMacAccountAvatar` draws it, with the
/// name's initial underneath until the picture arrives, or for good when there is none.
pub struct AccountAvatar {
    pub root: gtk::Overlay,
    initial: gtk::Label,
    picture: gtk::Picture,
    shown: RefCell<Option<String>>,
}

impl AccountAvatar {
    pub fn new(size: i32) -> AccountAvatar {
        let initial = gtk::Label::builder()
            .label("G")
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .width_request(size)
            .height_request(size)
            .build();
        let root = gtk::Overlay::builder()
            .child(&initial)
            .width_request(size)
            .height_request(size)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        root.add_overlay(&picture);
        root.set_overflow(gtk::Overflow::Hidden);
        root.add_css_class("goosic-account-avatar");
        if size < 28 {
            root.add_css_class("goosic-account-avatar-small");
        }
        AccountAvatar {
            root,
            initial,
            picture,
            shown: RefCell::new(None),
        }
    }

    /// Draws `name`'s initial and, once it has loaded, the picture at `url`. The same picture is
    /// not fetched again on every redraw, and another account's picture never lingers.
    pub fn show(&self, cache: &Rc<ArtworkCache>, name: &str, url: Option<&str>) {
        let initial = name
            .chars()
            .next()
            .unwrap_or('G')
            .to_uppercase()
            .to_string();
        self.initial.set_label(&initial);
        let url = url.filter(|url| !url.is_empty()).map(str::to_owned);
        if *self.shown.borrow() == url {
            return;
        }
        self.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        cache.show_picture(url.as_deref(), &self.picture);
        self.shown.replace(url);
    }
}

/// A one-off account picture for a menu or the Accounts settings.
fn account_avatar(
    cache: &Rc<ArtworkCache>,
    name: &str,
    url: Option<&str>,
    size: i32,
) -> gtk::Overlay {
    let avatar = AccountAvatar::new(size);
    avatar.show(cache, name, url);
    avatar.root
}

impl Sidebar {
    pub fn update_account_menu(&self, facts: &ShellFacts) {
        while let Some(child) = self.account_menu_box.first_child() {
            self.account_menu_box.remove(&child);
        }
        let (menu, popover) = (&self.account_menu_box, &self.account_popover);
        if !facts.accounts.is_empty() {
            let heading = dim("Accounts");
            heading.add_css_class("goosic-menu-heading");
            heading.set_margin_start(10);
            heading.set_margin_top(4);
            heading.set_margin_bottom(4);
            menu.append(&heading);
            for account in &facts.accounts {
                let active = facts.active_account_id.as_deref() == Some(account.id.as_str());
                // The Mac's account rows: the account's picture beside its name, and a check
                // on the one in use.
                let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                content.append(&account_avatar(
                    &self.actions.artwork,
                    &account.display_name,
                    account.avatar_url.as_deref(),
                    22,
                ));
                let name = gtk::Label::new(Some(&account.display_name));
                name.set_xalign(0.0);
                name.set_hexpand(true);
                name.set_ellipsize(pango::EllipsizeMode::End);
                content.append(&name);
                if active {
                    content.append(&gtk::Image::from_icon_name("object-select-symbolic"));
                }
                let button = gtk::Button::builder().child(&content).build();
                button.add_css_class("flat");
                button.add_css_class("goosic-menu-item");
                button.set_sensitive(!active && !facts.account_busy && facts.connected);
                let (actions, close, id) =
                    (self.actions.clone(), popover.clone(), account.id.clone());
                button.connect_clicked(move |_| {
                    close.popdown();
                    (actions.switch_account)(id.clone());
                });
                menu.append(&button);
            }
            menu_separator(menu);
        }
        let add = {
            let actions = self.actions.clone();
            menu_entry(menu, popover, "Add Account…", move || (actions.sign_in)())
        };
        add.set_sensitive(facts.connected && !facts.account_busy);
        if facts.active_account_id.is_some() {
            let actions = self.actions.clone();
            let sign_out = menu_entry(menu, popover, "Sign Out", move || (actions.sign_out)());
            sign_out.set_sensitive(!facts.account_busy);
        }
        menu_separator(menu);
        let actions = self.actions.clone();
        menu_entry(menu, popover, "Settings…", move || {
            // The account menu opens Settings on Accounts, as the Mac's does.
            set_settings_tab("accounts");
            (actions.navigate)(Route::Settings);
        });
    }

    /// Hides what the listener hid, with any heading left empty, and draws their pins.
    pub fn apply_prefs(&self, prefs: &SidebarPrefs) {
        self.build_from_prefs(prefs);
        self.fit_pins(self.is_rail());
    }

    fn build_from_prefs(&self, prefs: &SidebarPrefs) {
        for (index, entry) in SIDEBAR_ENTRIES.into_iter().enumerate() {
            let Some(row) = i32::try_from(index)
                .ok()
                .and_then(|index| self.routes.row_at_index(index))
            else {
                continue;
            };
            row.set_visible(match entry {
                SidebarEntry::Section(heading) => prefs.section_has_items(heading),
                entry => entry_tag(entry).is_none_or(|tag| prefs.is_shown(tag)),
            });
        }
        while let Some(child) = self.pins.first_child() {
            self.pins.remove(&child);
        }
        self.pins.set_visible(!prefs.pins.is_empty());
        if prefs.pins.is_empty() {
            return;
        }
        let heading = plain("Pinned");
        heading.add_css_class("goosic-sidebar-section");
        heading.set_xalign(0.0);
        heading.set_margin_start(10);
        heading.set_margin_top(6);
        heading.set_margin_bottom(4);
        self.pins.append(&heading);
        let last = prefs.pins.len() - 1;
        for (index, pin) in prefs.pins.iter().enumerate() {
            let thumb = artwork_picture(
                &self.actions.artwork,
                pin.thumbnail.as_deref(),
                22,
                22,
                pin.kind == "artist",
                pin_icon(pin),
            );
            thumb.add_css_class("goosic-sidebar-thumb");
            let label = single_line(plain(&pin.title));
            label.set_hexpand(true);
            let content = row(8);
            content.set_valign(gtk::Align::Center);
            content.append(&thumb);
            content.append(&label);
            let button = gtk::Button::builder()
                .child(&content)
                .tooltip_text(&pin.title)
                .build();
            button.add_css_class("flat");
            button.add_css_class("goosic-sidebar-playlist");
            {
                let (actions, pin) = (self.actions.clone(), pin.clone());
                button.connect_clicked(move |_| (actions.open_pin)(pin.clone()));
            }
            // A pin's menu: open it, move it, or unpin it. Move Up and Move Down are the reorder,
            // as they are on Windows for anyone not dragging.
            let (actions, pin) = (self.actions.clone(), pin.clone());
            context_click(&button, move || {
                let (popover, menu) = menu_popover();
                let open = if pin.is_song() { "Play" } else { "Open" };
                {
                    let (actions, pin) = (actions.clone(), pin.clone());
                    menu_item(&menu, &popover, open, move || {
                        (actions.open_pin)(pin.clone())
                    });
                }
                menu_separator(&menu);
                if index > 0 {
                    let actions = actions.clone();
                    menu_item(&menu, &popover, "Move Up", move || {
                        (actions.move_pin)(index, -1)
                    });
                }
                if index < last {
                    let actions = actions.clone();
                    menu_item(&menu, &popover, "Move Down", move || {
                        (actions.move_pin)(index, 1)
                    });
                }
                {
                    let (actions, pin) = (actions.clone(), pin.clone());
                    menu_item(
                        &menu,
                        &popover,
                        &format!("Unpin {}", pin.noun()),
                        move || (actions.unpin)(pin.clone()),
                    );
                }
                menu_separator(&menu);
                {
                    let actions = actions.clone();
                    menu_item(&menu, &popover, "Edit Sidebar…", move || {
                        (actions.edit_sidebar)()
                    });
                }
                popover
            });
            self.pins.append(&button);
        }
    }

    pub fn set_playlists(&self, cards: &[Card]) {
        while let Some(child) = self.playlists.first_child() {
            self.playlists.remove(&child);
        }
        for card in cards {
            let Some(CardAction::Show(entity)) = &card.action else {
                continue;
            };
            let thumb = artwork_picture(
                &self.actions.artwork,
                card.thumbnail.as_deref(),
                22,
                22,
                false,
                "folder-music-symbolic",
            );
            thumb.add_css_class("goosic-sidebar-thumb");
            let label = single_line(plain(&card.title));
            label.set_hexpand(true);
            let content = row(8);
            content.set_valign(gtk::Align::Center);
            content.append(&thumb);
            content.append(&label);
            let button = gtk::Button::builder()
                .child(&content)
                .tooltip_text(&card.title)
                .build();
            button.add_css_class("flat");
            button.add_css_class("goosic-sidebar-playlist");
            {
                let (actions, entity) = (self.actions.clone(), entity.clone());
                button.connect_clicked(move |_| (actions.open_entity)(entity.clone()));
            }
            let (items, entity, card) = (self.actions.items.clone(), entity.clone(), card.clone());
            context_click(&button, move || {
                entity_popover(
                    &entity,
                    &card.title,
                    &card.subtitle,
                    card.thumbnail.as_deref(),
                    &items,
                )
            });
            self.playlists.append(&button);
        }
    }
}

pub fn sidebar(actions: SidebarActions) -> Sidebar {
    let actions = Rc::new(actions);
    let routes = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    routes.add_css_class("navigation-sidebar");

    for entry in SIDEBAR_ENTRIES {
        match entry {
            SidebarEntry::Section(heading) => {
                let label = plain(heading);
                label.add_css_class("goosic-sidebar-section");
                label.set_margin_start(10);
                label.set_margin_top(14);
                label.set_margin_bottom(4);
                let header = gtk::ListBoxRow::new();
                header.set_selectable(false);
                header.set_activatable(false);
                header.set_child(Some(&label));
                routes.append(&header);
            }
            SidebarEntry::Route(route) => {
                routes.append(&sidebar_nav_item(route_icon(route), route_title(route)));
            }
            SidebarEntry::Library(_, title, icon_name) => {
                routes.append(&sidebar_nav_item(icon_name, title));
            }
        }
    }
    select_route(&routes, Route::Home);
    {
        let actions = actions.clone();
        routes.connect_row_activated(move |_, row| {
            let Some(entry) = usize::try_from(row.index())
                .ok()
                .and_then(|index| SIDEBAR_ENTRIES.get(index))
            else {
                return;
            };
            match *entry {
                SidebarEntry::Route(route) => (actions.navigate)(route),
                SidebarEntry::Library(section, _, _) => {
                    (actions.navigate)(Route::Library);
                    (actions.select_library)(section);
                }
                SidebarEntry::Section(_) => {}
            }
        });
    }

    {
        let actions = actions.clone();
        context_click(&routes, move || {
            let (popover, menu) = menu_popover();
            let actions = actions.clone();
            menu_item(&menu, &popover, "Edit Sidebar…", move || {
                (actions.edit_sidebar)()
            });
            popover
        });
    }

    let pins = column(2);
    pins.set_margin_start(4);
    pins.set_margin_end(4);
    pins.set_visible(false);

    let playlists = column(2);
    playlists.set_margin_start(4);
    playlists.set_margin_end(4);

    // Pins sit at the top, as Apple Music keeps them, so they are never read as part of the
    // playlists listed under All Playlists.
    let nav_body = column(2);
    nav_body.append(&pins);
    nav_body.append(&routes);
    nav_body.append(&playlists);

    let navigation = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&nav_body)
        .build();

    let connection = dim("Connecting…");
    connection.add_css_class("goosic-account-connection");
    let status = dim("");
    status.set_wrap_mode(pango::WrapMode::WordChar);
    status.set_lines(2);
    status.set_ellipsize(pango::EllipsizeMode::End);
    status.set_visible(false);
    let account = single_line(plain("Guest"));
    account.set_max_width_chars(16);
    account.add_css_class("goosic-account-name");
    let avatar = AccountAvatar::new(32);
    let account_text = column(1);
    account_text.set_valign(gtk::Align::Center);
    account_text.set_hexpand(true);
    account_text.append(&account);
    account_text.append(&connection);
    let chevron = gtk::Image::builder()
        .icon_name("pan-down-symbolic")
        .pixel_size(12)
        .valign(gtk::Align::Center)
        .build();
    chevron.add_css_class("dim-label");

    let account_contents = row(10);
    account_contents.set_valign(gtk::Align::Center);
    account_contents.append(&avatar.root);
    account_contents.append(&account_text);
    account_contents.append(&chevron);

    let (account_popover, account_menu_box) = menu_popover();
    account_menu_box.set_size_request(230, -1);

    let account_button = gtk::MenuButton::builder()
        .child(&account_contents)
        .popover(&account_popover)
        .tooltip_text("Account and settings")
        .build();
    account_button.add_css_class("goosic-account-row");

    let footer_divider = gtk::Separator::new(gtk::Orientation::Horizontal);
    footer_divider.add_css_class("goosic-sidebar-divider");

    let root = column(0);
    root.set_width_request(212);
    root.append(&navigation);
    root.append(&status);
    root.append(&footer_divider);
    root.append(&account_button);

    let sidebar = Sidebar {
        root,
        routes,
        pins,
        playlists,
        account,
        avatar,
        connection,
        status,
        account_menu_box,
        account_popover,
        account_text,
        account_chevron: chevron,
        footer_divider,
        actions,
    };
    sidebar.update_account_menu(&ShellFacts::default());
    sidebar
}

fn sidebar_nav_item(icon_name: &str, title: &str) -> gtk::Box {
    let icon = gtk::Image::builder()
        .icon_name(icon_name)
        .pixel_size(16)
        .valign(gtk::Align::Center)
        .build();
    icon.add_css_class("goosic-route-icon");
    let label = single_line(plain(title));
    label.set_valign(gtk::Align::Center);
    let item = row(10);
    item.set_margin_top(5);
    item.set_margin_bottom(5);
    item.set_margin_start(10);
    item.set_margin_end(8);
    item.append(&icon);
    item.append(&label);
    item
}

fn route_icon(route: Route) -> &'static str {
    match route {
        Route::Search => "system-search-symbolic",
        Route::Home => "user-home-symbolic",
        Route::Explore => "web-browser-symbolic",
        Route::Charts => "view-sort-ascending-symbolic",
        Route::MoodsAndGenres => "face-smile-symbolic",
        Route::NewReleases => "starred-symbolic",
        Route::Library => "view-grid-symbolic",
        Route::Settings => "preferences-system-symbolic",
    }
}

/// Marks `route` as selected in the sidebar.
pub fn select_route(routes: &gtk::ListBox, route: Route) {
    let index = SIDEBAR_ENTRIES.iter().position(|entry| match *entry {
        SidebarEntry::Route(candidate) => candidate == route,
        SidebarEntry::Library(LibrarySection::Playlists, _, _) => route == Route::Library,
        _ => false,
    });
    let row = index.and_then(|index| routes.row_at_index(i32::try_from(index).ok()?));
    routes.select_row(row.as_ref());
}

/// Marks a specific Library section (`Liked Music`, `Artists`, `Albums`, `All Playlists`) as selected.
pub fn select_library_section(routes: &gtk::ListBox, section: LibrarySection) {
    let index = SIDEBAR_ENTRIES
        .iter()
        .position(|entry| matches!(*entry, SidebarEntry::Library(s, _, _) if s == section));
    let row = index.and_then(|index| routes.row_at_index(i32::try_from(index).ok()?));
    routes.select_row(row.as_ref());
}

/// The floating macOS-style Search capsule and linked native segmented category control.
/// Both sit inside frosted `GlassFrame`s so scrolled rows blur smoothly beneath them.
pub fn search_bar(
    on_submit: impl Fn(String) + 'static,
    on_filter: impl Fn(SearchFilter) + 'static,
    glass: &GlassGroup,
) -> gtk::Box {
    let on_submit = Rc::new(on_submit);
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Search music")
        .hexpand(true)
        .build();
    entry.add_css_class("goosic-search-entry");
    let search = gtk::Button::with_label("Search");
    search.add_css_class("goosic-search-submit");
    {
        let on_submit = on_submit.clone();
        entry.connect_activate(move |entry| on_submit(entry.text().to_string()));
    }
    {
        let entry = entry.clone();
        search.connect_clicked(move |_| on_submit(entry.text().to_string()));
    }
    let pill = row(8);
    pill.add_css_class("goosic-search-pill");
    pill.append(&entry);
    pill.append(&search);
    let pill_glass = glass.wrap(&pill, GlassKind::SearchPill, None);

    let on_filter = Rc::new(on_filter);
    let segments = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    segments.add_css_class("goosic-search-segments");
    segments.set_halign(gtk::Align::Center);
    let mut first: Option<gtk::ToggleButton> = None;
    for filter in SearchFilter::ALL {
        let toggle = gtk::ToggleButton::with_label(filter_label(filter));
        toggle.add_css_class("goosic-segment-button");
        match &first {
            Some(first) => toggle.set_group(Some(first)),
            None => {
                toggle.set_active(true);
                first = Some(toggle.clone());
            }
        }
        let on_filter = on_filter.clone();
        toggle.connect_toggled(move |toggle| {
            if toggle.is_active() {
                on_filter(filter);
            }
        });
        segments.append(&toggle);
    }
    let segments_glass = glass.wrap(&segments, GlassKind::SegmentedPill, None);
    segments_glass.set_halign(gtk::Align::Center);
    let filter_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&segments_glass)
        .build();

    let root = column(12);
    root.set_margin_top(16);
    root.set_margin_start(24);
    root.set_margin_end(24);
    root.append(&pill_glass);
    root.append(&filter_scroll);
    root
}

/// Floating frosted "Find in Playlist" bar triggered by Ctrl+Shift+F on track lists.
pub fn find_bar(
    on_change: impl Fn(String) + 'static,
    on_close: impl Fn() + 'static,
    glass: &GlassGroup,
) -> (GlassFrame, gtk::SearchEntry) {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Find in playlist or album")
        .hexpand(true)
        .width_request(260)
        .build();
    entry.add_css_class("goosic-search-entry");
    entry.connect_search_changed(move |e| on_change(e.text().to_string()));
    let close = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Close find (Esc)")
        .build();
    close.add_css_class("flat");
    {
        let entry = entry.clone();
        close.connect_clicked(move |_| {
            entry.set_text("");
            on_close();
        });
    }
    let box_inner = row(8);
    box_inner.add_css_class("goosic-find-bar");
    box_inner.append(&entry);
    box_inner.append(&close);
    let frame = glass.wrap(&box_inner, GlassKind::SearchPill, None);
    frame.set_halign(gtk::Align::End);
    frame.set_valign(gtk::Align::Start);
    frame.set_margin_top(14);
    frame.set_margin_end(24);
    frame.set_visible(false);
    (frame, entry)
}

fn filter_label(filter: SearchFilter) -> &'static str {
    match filter {
        SearchFilter::All => "All",
        SearchFilter::Songs => "Songs",
        SearchFilter::Albums => "Albums",
        SearchFilter::Artists => "Artists",
        SearchFilter::Playlists => "Playlists",
        SearchFilter::Videos => "Videos",
    }
}

fn row_widget(page_row: &PageRow, actions: &Rc<Actions>) -> gtk::Widget {
    match page_row {
        PageRow::Clearance(height) => gtk::Box::builder().height_request(*height).build().upcast(),
        // Back is the round button on the floating page toolbar; the row only marks the page.
        PageRow::Back => gtk::Box::new(gtk::Orientation::Vertical, 0).upcast(),
        PageRow::Header { title, subtitle } => {
            let header = column(4);
            let heading = plain(title);
            heading.add_css_class("goosic-page-title");
            header.append(&heading);
            if !subtitle.is_empty() {
                header.append(&dim(subtitle));
            }
            padded(&header, 12, 10)
        }
        PageRow::CollectionHeader { .. } => padded(&collection_header(page_row, actions), 8, 18),
        PageRow::ArtistHero {
            artist_id,
            name,
            header,
            tracks,
            playing_here,
        } => {
            // The hero fills the page edge to edge, under the floating toolbar, as on the Mac.
            let hero = artist_hero(artist_id, name, header, tracks, *playing_here, actions);
            hero.set_margin_bottom(18);
            hero.upcast()
        }
        PageRow::RecentSearches(queries) => padded(&recent_searches(queries, actions), 8, 12),
        // The Mac leaves 30 pixels between Recently searched and Browse categories.
        PageRow::SearchBrowse => padded(&search_browse(actions), 22, 20),
        PageRow::LibrarySections(active) => {
            let tabs = row(4);
            tabs.add_css_class("goosic-search-segments");
            tabs.set_halign(gtk::Align::Start);
            let active = *active;
            for section in LibrarySection::ALL {
                let button = gtk::ToggleButton::with_label(section.title());
                button.add_css_class("goosic-segment-button");
                button.set_active(section == active);
                let actions = actions.clone();
                button.connect_toggled(move |btn| {
                    if btn.is_active() && section != active {
                        (actions.select_library_section)(section);
                    }
                });
                tabs.append(&button);
            }
            padded(&tabs, 2, 12)
        }
        PageRow::LibraryActions => {
            let icon = gtk::Image::from_icon_name("list-add-symbolic");
            let content = row(6);
            content.append(&icon);
            content.append(&plain("New Playlist"));
            let button = gtk::Button::builder()
                .child(&content)
                .halign(gtk::Align::Start)
                .build();
            button.add_css_class("goosic-glass-pill-action");
            let actions = actions.clone();
            button.connect_clicked(move |_| (actions.create_playlist)());
            padded(&button, 4, 12)
        }
        // Only a marker that hands the page's playlist to the toolbar's More menu, where macOS
        // keeps Save to Library and Manage Playlist; it draws nothing of its own.
        PageRow::PlaylistActions(_) => gtk::Box::new(gtk::Orientation::Vertical, 0).upcast(),
        // macOS draws a page's loading, failure, empty and idle states centred in the content,
        // a quiet glyph over a title and one line, not a left-aligned status line.
        PageRow::Loading { subject } => {
            let loading = page_state(None);
            loading.append(&gtk::Spinner::builder().spinning(true).build());
            loading.append(&centered_dim(&format!("Loading {subject}…")));
            padded(&loading, 18, 18)
        }
        PageRow::Failure { title, detail } => {
            let failure = page_state(Some("dialog-warning-symbolic"));
            failure.append(&centered_bold(title));
            if !detail.is_empty() {
                failure.append(&centered_dim(detail));
            }
            let retry = retry_button("Try Again", actions);
            retry.set_halign(gtk::Align::Center);
            failure.append(&retry);
            padded(&failure, 18, 18)
        }
        PageRow::Empty { title, message } => {
            let empty = page_state(Some("folder-music-symbolic"));
            empty.append(&centered_bold(title));
            empty.append(&centered_dim(message));
            padded(&empty, 18, 18)
        }
        PageRow::NotLoaded { subject } => {
            let idle = page_state(None);
            idle.append(&centered_dim("Not loaded yet."));
            let load = retry_button(&format!("Load {subject}"), actions);
            load.set_halign(gtk::Align::Center);
            idle.append(&load);
            padded(&idle, 18, 18)
        }
        PageRow::PlayAll(tracks) => {
            let play_all = gtk::Button::builder()
                .label("Play")
                .halign(gtk::Align::Start)
                .build();
            play_all.add_css_class("goosic-collection-play");
            let (actions, tracks) = (actions.clone(), tracks.clone());
            play_all.connect_clicked(move |_| {
                (actions.play_all)(tracks.clone());
            });
            padded(&play_all, 4, 8)
        }
        PageRow::Track {
            track,
            context,
            album_column,
            numbered,
        } => padded(
            &track_row(track, context, *album_column, *numbered, actions),
            0,
            0,
        ),
        PageRow::ShelfTitle(title) => {
            let heading = plain(title);
            heading.add_css_class("goosic-shelf-title");
            padded(&heading, 18, 8)
        }
        PageRow::TrackShelf(tracks) => padded(&track_shelf(tracks, actions), 0, 12),
        PageRow::CardShelf { title, cards } => padded(&card_shelf(title, cards, actions), 14, 14),
        PageRow::Cards(cards) => padded(&card_strip(cards, actions).0, 0, 14),
        PageRow::CardGrid(cards) => padded(&card_grid(cards, actions), 4, 24),
        PageRow::ShowAll(id) => {
            let button = gtk::Button::with_label("Show all");
            button.add_css_class("goosic-glass-pill-action");
            button.set_halign(gtk::Align::Start);
            button.set_tooltip_text(Some("Every song, as a playlist"));
            let (actions, id) = (actions.clone(), id.clone());
            button.connect_clicked(move |_| (actions.open)(EntityReference::Playlist(id.clone())));
            padded(&button, 6, 12)
        }
        // macOS shows why a long page was cut only in debug mode; the count already says "100+".
        PageRow::Truncated if crate::diagnostics::enabled() => padded(
            &dim("This page was long, so only the first part is shown."),
            4,
            18,
        ),
        PageRow::Truncated => gtk::Box::new(gtk::Orientation::Vertical, 0).upcast(),
        PageRow::Settings(facts) => padded(&settings_page(facts, actions), 8, 24),
        // macOS `NativeMacCatalogSurface`'s continuation footer: the next part loads by itself
        // as the end of the list comes into view, with a small spinner while it does and a
        // quiet retry glyph when it failed. There is no Load more button.
        PageRow::More(more) => {
            let footer = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .halign(gtk::Align::Center)
                .height_request(28)
                .build();
            footer.add_css_class("goosic-continuation");
            match more {
                MoreRow::Available => {
                    // The row is bound as it nears the viewport, which is the Mac's onAppear.
                    let actions = actions.clone();
                    glib::idle_add_local_once(move || (actions.load_more)());
                }
                MoreRow::Loading => {
                    let spinner = gtk::Spinner::builder().spinning(true).build();
                    spinner.update_property(&[gtk::accessible::Property::Label("Loading more")]);
                    footer.append(&spinner);
                }
                MoreRow::Failed(message) => {
                    let retry = gtk::Button::from_icon_name("view-refresh-symbolic");
                    retry.add_css_class("flat");
                    retry.add_css_class("circular");
                    retry.set_tooltip_text(Some(&crate::diagnostics::failure(
                        "Couldn't load more",
                        message,
                    )));
                    retry
                        .update_property(&[gtk::accessible::Property::Label("Retry loading more")]);
                    let actions = actions.clone();
                    retry.connect_clicked(move |_| (actions.load_more)());
                    footer.append(&retry);
                }
            }
            padded(&footer, 4, 20)
        }
    }
}

/// macOS `NativeMacCollectionHeader`: a large shadowed cover beside the title, the artist or owner
/// as a byline, the facts and song count, a round Shuffle and a quiet Play capsule. Beside the
/// cover while it fits, and stacked under a smaller cover in a narrow window.
fn collection_header(header_row: &PageRow, actions: &Rc<Actions>) -> gtk::Box {
    let PageRow::CollectionHeader {
        title,
        subtitle,
        kind,
        thumbnail,
        tracks,
        has_more,
        playing_here,
        ..
    } = header_row
    else {
        unreachable!("collection_header draws only a collection header");
    };
    let (byline, facts) = crate::pages::header_lines(subtitle, kind);
    let covers: Vec<gtk::Frame> = [(270, "wide"), (158, "narrow")]
        .into_iter()
        .map(|(size, name)| {
            let cover = artwork_picture(
                &actions.artwork,
                thumbnail.as_deref(),
                size,
                size,
                false,
                "audio-x-generic-symbolic",
            );
            cover.add_css_class("goosic-collection-cover");
            cover.set_widget_name(name);
            cover.set_valign(gtk::Align::End);
            cover
        })
        .collect();

    let meta = column(6);
    meta.set_valign(gtk::Align::End);
    meta.set_hexpand(true);
    let heading = plain(if title.is_empty() { kind } else { title });
    heading.add_css_class("goosic-collection-title");
    heading.set_wrap(true);
    heading.set_lines(3);
    heading.set_ellipsize(pango::EllipsizeMode::End);
    meta.append(&heading);
    if let Some(byline) = byline {
        let artist = tracks
            .iter()
            .find(|track| track.artist == byline)
            .and_then(|track| track.artist_id.clone());
        let label = single_line(plain(&byline));
        label.add_css_class("goosic-collection-byline");
        match artist {
            Some(artist_id) => {
                let button = gtk::Button::builder()
                    .child(&label)
                    .halign(gtk::Align::Start)
                    .tooltip_text("Go to Artist")
                    .build();
                button.add_css_class("goosic-collection-byline-link");
                let actions = actions.clone();
                button.connect_clicked(move |_| {
                    (actions.open)(EntityReference::Artist(artist_id.clone()))
                });
                meta.append(&button);
            }
            None => meta.append(&label),
        }
    }
    let mut line = facts;
    if !tracks.is_empty() {
        line.push(crate::pages::collection_count(tracks, *has_more));
    }
    if !line.is_empty() {
        let facts = single_line(dim(&line.join(" · ")));
        facts.add_css_class("goosic-collection-meta");
        meta.append(&facts);
    }

    let buttons = row(12);
    buttons.set_margin_top(18);
    let shuffle = gtk::Button::builder()
        .icon_name("media-playlist-shuffle-symbolic")
        .tooltip_text("Shuffle")
        .sensitive(!tracks.is_empty())
        .build();
    shuffle.add_css_class("goosic-collection-circle");
    shuffle.update_property(&[gtk::accessible::Property::Label("Shuffle")]);
    {
        let (actions, tracks) = (actions.clone(), tracks.clone());
        shuffle.connect_clicked(move |_| (actions.shuffle_play)(tracks.clone()));
    }

    let playing_here = *playing_here;
    let (label, icon) = page_play_face(playing_here);
    let play_content = row(8);
    play_content.set_halign(gtk::Align::Center);
    play_content.append(&gtk::Image::from_icon_name(icon));
    play_content.append(&plain(label));
    let play = gtk::Button::builder()
        .child(&play_content)
        .sensitive(!tracks.is_empty() || playing_here.is_some())
        .build();
    play.add_css_class("goosic-collection-play");
    connect_page_play(&play, tracks, playing_here, actions);
    buttons.append(&shuffle);
    buttons.append(&play);
    // Pinning, the library, editing and sorting live in the page toolbar's More menu, as on the Mac.
    meta.append(&buttons);

    let header = row(34);
    header.set_margin_top(8);
    for cover in &covers {
        header.append(cover);
    }
    header.append(&meta);
    // The Mac's ViewThatFits: the cover sits beside the metadata until the page is too narrow,
    // then a smaller cover stands above it.
    let probe = gtk::DrawingArea::builder().hexpand(true).build();
    probe.set_can_target(false);
    let stacked = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stacked.append(&header);
    stacked.append(&probe);
    let arrange = {
        let header = header.downgrade();
        let covers: Vec<_> = covers.iter().map(|c| c.downgrade()).collect();
        move |width: i32| {
            let Some(header) = header.upgrade() else {
                return;
            };
            let narrow = width < 270 + 34 + 280;
            header.set_orientation(if narrow {
                gtk::Orientation::Vertical
            } else {
                gtk::Orientation::Horizontal
            });
            header.set_spacing(if narrow { 20 } else { 34 });
            for cover in covers.iter().filter_map(|c| c.upgrade()) {
                let wide = cover.widget_name() == "wide";
                cover.set_visible(wide != narrow);
                cover.set_halign(gtk::Align::Start);
            }
        }
    };
    arrange(10_000);
    probe.connect_resize(move |_, width, _| {
        let arrange = arrange.clone();
        glib::idle_add_local_once(move || arrange(width));
    });
    stacked
}

/// "Pin Album" or "Unpin Album", as Apple Music words it.
pub(crate) fn pin_label(pin: &Pin, actions: &Actions) -> String {
    let verb = if (actions.is_pinned)(&pin.kind, &pin.id) {
        "Unpin"
    } else {
        "Pin"
    };
    format!("{verb} {}", pin.noun())
}

/// A page's Play button reads Pause while that page's own list is playing, and Play otherwise.
fn page_play_face(playing_here: Option<bool>) -> (&'static str, &'static str) {
    if playing_here == Some(false) {
        ("Pause", "media-playback-pause-symbolic")
    } else {
        ("Play", "media-playback-start-symbolic")
    }
}

/// Starts the page's list, or pauses and resumes it when it is already the one playing, so the
/// button never starts the listener's place over, as on the Mac.
fn connect_page_play(
    button: &gtk::Button,
    tracks: &Rc<[Track]>,
    playing_here: Option<bool>,
    actions: &Rc<Actions>,
) {
    let (actions, tracks) = (actions.clone(), tracks.clone());
    button.connect_clicked(move |_| {
        if playing_here.is_some() {
            (actions.toggle_pause)();
        } else {
            (actions.play_all)(tracks.clone());
        }
    });
}

/// macOS `NativeMacArtistHero`: edge-to-edge top-anchored banner (or circular portrait),
/// tint-sampled gradient foot scrim, bold centered name, audience line, and frosted About / Play / Subscribe.
fn artist_hero(
    artist_id: &str,
    name: &str,
    header: &ArtistHeader,
    tracks: &Rc<[Track]>,
    playing_here: Option<bool>,
    actions: &Rc<Actions>,
) -> gtk::Overlay {
    let hero_height = goosic_shell_support::hero::MIN_HEIGHT as i32;
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    backdrop.set_height_request(hero_height);
    // The hero's height follows the page's width between a floor and a ceiling, as the shared
    // rule says; a zero-height probe reports the width the row was given.
    let probe = gtk::DrawingArea::builder().hexpand(true).build();
    probe.set_can_target(false);
    {
        let backdrop = backdrop.downgrade();
        probe.connect_resize(move |_, width, _| {
            let height = goosic_shell_support::hero::height(f64::from(width)).round() as i32;
            let backdrop = backdrop.clone();
            glib::idle_add_local_once(move || {
                if let Some(backdrop) = backdrop.upgrade() {
                    if backdrop.height_request() != height {
                        backdrop.set_height_request(height);
                    }
                }
            });
        });
    }
    backdrop.set_hexpand(true);
    backdrop.set_overflow(gtk::Overflow::Hidden);
    backdrop.add_css_class("goosic-artist-hero");

    let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
    scrim.add_css_class("goosic-artist-scrim");
    scrim.set_can_target(false);
    scrim.set_hexpand(true);
    scrim.set_vexpand(true);

    // Apply sampled artist page tint from the loaded banner/portrait texture via `hero::tint`.
    let apply_tint = |picture: &gtk::Picture, scrim: &gtk::Box| {
        let scrim_weak = scrim.downgrade();
        let update = move |picture: &gtk::Picture| {
            let Some(scrim) = scrim_weak.upgrade() else {
                return;
            };
            let Some(texture) = picture.paintable().and_downcast::<gtk::gdk::Texture>() else {
                return;
            };
            if let Some((r, g, b)) = crate::cover::sample_hero_tint(&texture) {
                let (ri, gi, bi) = (
                    (r * 255.0).round() as u8,
                    (g * 255.0).round() as u8,
                    (b * 255.0).round() as u8,
                );
                let css = format!(
                    ".goosic-artist-scrim {{ background: linear-gradient(to bottom, rgba({ri},{gi},{bi},0.0) 0%, rgba({ri},{gi},{bi},0.12) 35%, rgba({ri},{gi},{bi},0.72) 72%, rgb({ri},{gi},{bi}) 100%); }}"
                );
                set_artist_page_tint(ri, gi, bi);
                let provider = gtk::CssProvider::new();
                provider.load_from_string(&css);
                #[allow(deprecated)]
                scrim
                    .style_context()
                    .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_USER);
            }
        };
        update(picture);
        picture.connect_paintable_notify(update);
    };

    if let Some(banner) = header.banner.as_deref() {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .build();
        actions.artwork.show_picture(Some(banner), &picture);
        apply_tint(&picture, &scrim);
        backdrop.append(&picture);
    } else if let Some(portrait) = header.portrait.as_deref() {
        let circle = artwork_picture(
            &actions.artwork,
            Some(portrait),
            150,
            150,
            true,
            "audio-input-microphone-symbolic",
        );
        if let Some(picture) = circle
            .child()
            .and_downcast::<gtk::Overlay>()
            .and_then(|o| o.last_child())
            .and_downcast::<gtk::Picture>()
        {
            apply_tint(&picture, &scrim);
        }
        circle.set_halign(gtk::Align::Center);
        circle.set_margin_top(28);
        backdrop.append(&circle);
    }

    let title = gtk::Label::builder()
        .label(name)
        .justify(gtk::Justification::Center)
        .halign(gtk::Align::Center)
        .wrap(true)
        .build();
    title.add_css_class("goosic-artist-hero-name");

    let content = column(8);
    content.set_halign(gtk::Align::Center);
    content.set_valign(gtk::Align::End);
    content.set_margin_bottom(24);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.append(&title);

    if let Some(audience) = header.audience.as_deref() {
        let aud = gtk::Label::builder()
            .label(audience)
            .halign(gtk::Align::Center)
            .build();
        aud.add_css_class("goosic-artist-hero-audience");
        content.append(&aud);
    }

    let buttons = row(22);
    buttons.set_halign(gtk::Align::Center);
    buttons.set_margin_top(10);

    // Frosted About popover button blurring the artist banner behind it.
    let about_box = column(8);
    let about_popover = glass_popover(&about_box);
    about_box.set_margin_top(12);
    about_box.set_margin_bottom(12);
    about_box.set_margin_start(14);
    about_box.set_margin_end(14);
    about_box.set_width_request(320);
    about_box.append(&bold(name));
    if let Some(subs) = header.subscribers.as_deref() {
        about_box.append(&dim(&format!("{subs} subscribers")));
    }
    if let Some(desc) = header.description.as_deref() {
        let d = plain(desc);
        d.set_max_width_chars(46);
        about_box.append(&d);
    }
    let artist_pin = Pin {
        kind: "artist".to_owned(),
        id: artist_id.to_owned(),
        title: name.to_owned(),
        subtitle: String::new(),
        thumbnail: header.portrait.clone(),
    };
    about_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let pin_artist = gtk::Button::with_label(&pin_label(&artist_pin, actions));
    pin_artist.add_css_class("flat");
    {
        let (actions, close) = (actions.clone(), about_popover.clone());
        pin_artist.connect_clicked(move |_| {
            close.popdown();
            (actions.toggle_pin)(artist_pin.clone());
        });
    }
    about_box.append(&pin_artist);
    let about_btn = gtk::MenuButton::builder()
        .icon_name("help-about-symbolic")
        .tooltip_text("About")
        .valign(gtk::Align::Center)
        .popover(&about_popover)
        .build();
    about_btn.add_css_class("goosic-artist-round-menu");
    let about_glass = GlassFrame::new(GlassKind::Circle);
    about_glass.set_child(&about_btn);
    about_glass.set_underlay(&backdrop);
    about_glass.set_valign(gtk::Align::Center);

    // Large white Play button centered under artist name.
    let (label, icon) = page_play_face(playing_here);
    let play_btn = gtk::Button::builder()
        .child(&gtk::Image::builder().icon_name(icon).pixel_size(26).build())
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .sensitive(!tracks.is_empty() || playing_here.is_some())
        .build();
    play_btn.add_css_class("goosic-artist-play-button");
    connect_page_play(&play_btn, tracks, playing_here, actions);

    // Frosted Subscribe star toggle on the right (balances About so Play stays centered).
    let sub_btn = gtk::ToggleButton::builder()
        .icon_name("non-starred-symbolic")
        .tooltip_text(if (actions.can_edit_library)() {
            "Subscribe to artist"
        } else {
            "Sign in to subscribe"
        })
        .valign(gtk::Align::Center)
        .sensitive((actions.can_edit_library)())
        .build();
    sub_btn.add_css_class("goosic-artist-round-btn");
    {
        let (actions, artist_id) = (actions.clone(), artist_id.to_owned());
        sub_btn.connect_toggled(move |btn| {
            let subscribed = btn.is_active();
            btn.set_icon_name(if subscribed {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            });
            btn.set_tooltip_text(Some(if subscribed {
                "Unsubscribe from artist"
            } else {
                "Subscribe to artist"
            }));
            (actions.subscribe_artist)(artist_id.clone(), subscribed);
        });
    }
    let sub_glass = GlassFrame::new(GlassKind::Circle);
    sub_glass.set_child(&sub_btn);
    sub_glass.set_underlay(&backdrop);
    sub_glass.set_valign(gtk::Align::Center);

    buttons.append(&about_glass);
    buttons.append(&play_btn);
    buttons.append(&sub_glass);
    content.append(&buttons);

    let overlay = gtk::Overlay::new();
    overlay.set_overflow(gtk::Overflow::Hidden);
    overlay.add_css_class("goosic-artist-hero-frame");
    overlay.set_child(Some(&backdrop));
    overlay.add_overlay(&probe);
    overlay.add_overlay(&scrim);
    overlay.add_overlay(&content);
    probe.set_valign(gtk::Align::Start);
    overlay
}

thread_local! {
    static ARTIST_PAGE_TINT: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_USER,
            );
        }
        provider
    };
}

/// Gives the artist page the colour sampled from the foot of its picture. The colour runs
/// unchanged for the hero's height and then deepens toward black down the page, so the hero's foot
/// meets it wherever it has scrolled to. It is drawn under the whole window, behind the glass of
/// the sidebar, the side panel and the player bar, as on the Mac.
fn set_artist_page_tint(r: u8, g: u8, b: u8) {
    let hero = goosic_shell_support::hero::MAX_HEIGHT as i32;
    let deep = |c: u8| (f32::from(c) * 0.35).round() as u8;
    let css = format!(
        "box.goosic-artist-backdrop {{ background: linear-gradient(to bottom, rgb({r},{g},{b}) 0px, rgb({r},{g},{b}) {hero}px, rgb({},{},{}) 100%); }}",
        deep(r),
        deep(g),
        deep(b)
    );
    ARTIST_PAGE_TINT.with(|provider| provider.load_from_string(&css));
}

/// Recently searched, as the Mac and Windows draw it: a row of 240 by 80 cards, each a history
/// glyph beside the query on up to two lines, with a plain Clear beside the heading.
fn recent_searches(queries: &[String], actions: &Rc<Actions>) -> gtk::Box {
    let section = column(14);
    let header = row(8);
    let heading = plain("Recently searched");
    heading.add_css_class("goosic-search-heading");
    heading.set_hexpand(true);
    let clear = gtk::Button::with_label("Clear");
    clear.add_css_class("goosic-search-clear");
    clear.set_tooltip_text(Some("Clear recent searches"));
    {
        let actions = actions.clone();
        clear.connect_clicked(move |_| (actions.clear_recent_searches)());
    }
    header.append(&heading);
    header.append(&clear);
    section.append(&header);

    let strip = row(16);
    for query in queries {
        let icon = gtk::Image::from_icon_name("document-open-recent-symbolic");
        icon.set_pixel_size(22);
        icon.set_size_request(28, -1);
        icon.add_css_class("dim-label");
        let label = gtk::Label::builder()
            .label(query)
            .xalign(0.0)
            // Fills the card; the card's own hexpand is set false so this stops there.
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(1)
            .build();
        label.add_css_class("goosic-recent-search-text");
        let inner = row(12);
        inner.set_valign(gtk::Align::Center);
        inner.append(&icon);
        inner.append(&label);
        let btn = gtk::Button::builder().child(&inner).build();
        btn.set_size_request(240, 80);
        btn.set_hexpand(false);
        btn.set_halign(gtk::Align::Start);
        btn.add_css_class("goosic-recent-search-card");
        btn.set_tooltip_text(Some(&format!("Search for {query}")));
        let (actions, q) = (actions.clone(), query.clone());
        btn.connect_clicked(move |_| (actions.submit_search)(q.clone()));
        strip.append(&btn);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&strip)
        .build();
    section.append(&scroller);
    section
}

/// Browse categories: the Mac's 150-high cards, at least 200 wide, each the category's gradient
/// with a large faint glyph in its top corner and the name at its foot.
fn search_browse(actions: &Rc<Actions>) -> gtk::Box {
    let section = column(16);
    let heading = plain("Browse categories");
    heading.add_css_class("goosic-search-heading");
    section.append(&heading);

    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(4)
        .column_spacing(18)
        .row_spacing(18)
        .build();

    for (route, icon_name, css_class) in [
        (
            Route::Explore,
            "web-browser-symbolic",
            "goosic-browse-explore",
        ),
        (
            Route::Charts,
            "view-sort-ascending-symbolic",
            "goosic-browse-charts",
        ),
        (
            Route::MoodsAndGenres,
            "face-smile-symbolic",
            "goosic-browse-moods",
        ),
        (
            Route::NewReleases,
            "starred-symbolic",
            "goosic-browse-releases",
        ),
    ] {
        let glyph = gtk::Image::builder()
            .icon_name(icon_name)
            .pixel_size(64)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .margin_top(18)
            .margin_end(18)
            .build();
        glyph.add_css_class("goosic-browse-glyph");

        let label = gtk::Label::builder()
            .label(route_title(route))
            .halign(gtk::Align::Start)
            .valign(gtk::Align::End)
            .margin_start(18)
            .margin_bottom(18)
            .build();
        label.add_css_class("goosic-browse-title");

        let card_bg = gtk::Overlay::new();
        card_bg.set_size_request(200, 150);
        let fill = gtk::Box::new(gtk::Orientation::Vertical, 0);
        fill.set_hexpand(true);
        fill.set_vexpand(true);
        card_bg.set_child(Some(&fill));
        card_bg.add_overlay(&glyph);
        card_bg.add_overlay(&label);

        let button = gtk::Button::builder().child(&card_bg).build();
        button.set_overflow(gtk::Overflow::Hidden);
        button.add_css_class("goosic-browse-card");
        button.add_css_class(css_class);
        let actions = actions.clone();
        button.connect_clicked(move |_| (actions.navigate)(route));
        grid.insert(&button, -1);
    }
    section.append(&grid);
    section
}

fn track_row(
    track: &Track,
    context: &Rc<[Track]>,
    album_column: bool,
    numbered: bool,
    actions: &Rc<Actions>,
) -> gtk::Box {
    let line = row(12);
    // The leading slot: the artwork, or the song's place on an album, with a play glyph on hover
    // and a speaker while the song is the one playing, as the Mac's rows have.
    let lead = gtk::Overlay::new();
    lead.set_valign(gtk::Align::Center);
    let lead_size = if numbered {
        let number = context
            .iter()
            .position(|t| t.id == track.id)
            .map(|at| (at + 1).to_string())
            .unwrap_or_default();
        let label = dim(&number);
        label.add_css_class("goosic-track-number");
        label.add_css_class("numeric");
        label.set_width_request(28);
        label.set_height_request(34);
        label.set_xalign(0.5);
        lead.set_child(Some(&label));
        28
    } else {
        lead.set_child(Some(&artwork_picture(
            &actions.artwork,
            track.thumbnail.as_deref(),
            40,
            40,
            false,
            "audio-x-generic-symbolic",
        )));
        40
    };
    for (icon, class) in [
        ("media-playback-start-symbolic", "goosic-track-hover-play"),
        ("audio-volume-high-symbolic", "goosic-track-playing"),
    ] {
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.add_css_class(class);
        if numbered {
            glyph.add_css_class("goosic-track-glyph-bare");
        }
        glyph.set_can_target(false);
        glyph.set_size_request(lead_size, lead_size.min(40));
        lead.add_overlay(&glyph);
    }
    line.append(&lead);

    let text = column(2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let title_line = row(6);
    let title = single_line(plain(&track.title));
    title.add_css_class("goosic-track-title");
    title_line.append(&title);
    if track.explicit {
        let badge = plain("E");
        badge.add_css_class("goosic-explicit-badge");
        title_line.append(&badge);
    }
    text.append(&title_line);
    // With an album column the line under the title names only the artist, as on the Mac.
    // On an album the page already names the album, so the line names only the artist.
    let byline = if (album_column || numbered) && !track.artist.is_empty() {
        track.artist.clone()
    } else {
        track.secondary_text()
    };
    let subtitle = single_line(dim(&byline));
    subtitle.add_css_class("goosic-track-subtitle");
    text.append(&subtitle);
    if album_column {
        // Title and album share the width evenly, so the album column lines up row to row.
        let columns = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        columns.set_homogeneous(true);
        columns.set_hexpand(true);
        let album = single_line(dim(&track.album));
        album.add_css_class("goosic-track-album");
        album.set_xalign(0.0);
        album.set_valign(gtk::Align::Center);
        columns.append(&text);
        columns.append(&album);
        line.append(&columns);
    } else {
        line.append(&text);
    }

    let duration = dim(&track.duration);
    duration.set_valign(gtk::Align::Center);
    duration.add_css_class("numeric");
    duration.add_css_class("goosic-track-duration");
    line.append(&duration);
    let refused = (actions.is_refused)(&track.video_id);
    let button = gtk::Button::builder()
        .child(&line)
        .tooltip_text(if refused {
            "This song isn’t available to play here."
        } else {
            "Play"
        })
        .build();
    button.add_css_class("flat");
    button.add_css_class("goosic-track-row");
    if numbered {
        button.add_css_class("goosic-track-row-numbered");
    }
    if refused {
        button.add_css_class("goosic-track-refused");
    }
    track_marker(&track.video_id, button.upcast_ref());
    let (selected, context_for_play, play_actions) =
        (track.clone(), context.clone(), actions.clone());
    button
        .connect_clicked(move |_| (play_actions.play)(selected.clone(), context_for_play.clone()));
    let outer = row(4);
    button.set_hexpand(true);
    outer.append(&button);
    outer.append(&track_menu(track, context, actions));
    let (track, context, actions) = (track.clone(), context.clone(), actions.clone());
    context_click(&button, move || track_popover(&track, &context, &actions));
    // A hairline under the row that starts after the artwork or number, never cutting through it.
    let hairline = gtk::Separator::new(gtk::Orientation::Horizontal);
    hairline.add_css_class("goosic-track-hairline");
    hairline.set_margin_start(8 + lead_size + 12);
    let stack = column(0);
    stack.append(&outer);
    stack.append(&hairline);
    stack
}

/// The song playing now, and the song rows on screen with the song each one plays.
type NowPlaying = (Option<String>, Vec<(String, glib::WeakRef<gtk::Widget>)>);

thread_local! {
    static NOW_PLAYING: std::cell::RefCell<NowPlaying> = Default::default();
}

/// Marks the rows of the song playing now, and unmarks the others. Rows drawn later mark
/// themselves as they are bound.
pub fn set_now_playing(video_id: Option<&str>) {
    NOW_PLAYING.with(|cell| {
        let mut state = cell.borrow_mut();
        if state.0.as_deref() == video_id {
            return;
        }
        state.0 = video_id.map(str::to_owned);
        state.1.retain(|(id, weak)| match weak.upgrade() {
            Some(row) => {
                set_playing_class(&row, video_id == Some(id.as_str()));
                true
            }
            None => false,
        });
    });
}

fn track_marker(video_id: &str, row: &gtk::Widget) {
    NOW_PLAYING.with(|cell| {
        let mut state = cell.borrow_mut();
        set_playing_class(row, state.0.as_deref() == Some(video_id));
        state.1.retain(|(_, weak)| weak.upgrade().is_some());
        state.1.push((video_id.to_owned(), row.downgrade()));
    });
}

fn set_playing_class(row: &gtk::Widget, playing: bool) {
    if playing {
        row.add_css_class("goosic-now-playing");
    } else {
        row.remove_css_class("goosic-now-playing");
    }
}

fn track_menu(track: &Track, context: &Rc<[Track]>, actions: &Rc<Actions>) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-horizontal-symbolic")
        .tooltip_text("Song actions")
        .valign(gtk::Align::Center)
        .popover(&track_popover(track, context, actions))
        .build();
    button.add_css_class("goosic-song-menu");
    button
}

/// A song's menu, from its More button or a right-click on it, in the order and with the names the
/// Mac and Windows menus use.
fn track_popover(track: &Track, context: &Rc<[Track]>, actions: &Rc<Actions>) -> gtk::Popover {
    let (popover, menu) = menu_popover();
    {
        let (track, context, action) = (track.clone(), context.clone(), actions.clone());
        menu_item(&menu, &popover, "Play", move || {
            (action.play)(track.clone(), context.clone())
        });
    }
    for (label, next) in [("Play Next", true), ("Add to Queue", false)] {
        let (track, action) = (track.clone(), actions.clone());
        menu_item(&menu, &popover, label, move || {
            (action.queue_track)(track.clone(), next)
        });
    }
    {
        let (track, action) = (track.clone(), actions.clone());
        menu_item(&menu, &popover, "Start Radio", move || {
            (action.start_radio_for)(track.clone())
        });
    }
    if !track.video_id.is_empty() {
        let pin = Pin::song(track);
        let label = pin_label(&pin, actions);
        let action = actions.clone();
        menu_item(&menu, &popover, &label, move || {
            (action.toggle_pin)(pin.clone())
        });
    }
    if (actions.can_edit_library)() {
        menu_separator(&menu);
        for (label, liked) in [("Like", true), ("Remove from Liked Music", false)] {
            let (id, action) = (track.video_id.clone(), actions.clone());
            menu_item(&menu, &popover, label, move || {
                if liked {
                    (action.like_track)(id.clone())
                } else {
                    (action.unlike_track)(id.clone())
                }
            });
        }
    }
    if (actions.can_edit_library)() {
        menu_separator(&menu);
        let (id, action) = (track.video_id.clone(), actions.clone());
        menu_item(&menu, &popover, "Add to Playlist…", move || {
            (action.add_to_playlist)(id.clone())
        });
    }
    if !track.video_id.is_empty() {
        menu_separator(&menu);
        let url = format!("https://music.youtube.com/watch?v={}", track.video_id);
        menu_item(&menu, &popover, "Copy Link", move || copy_text(&url));
    }
    popover
}

/// The public YouTube Music address of an album, playlist or artist.
pub fn entity_link(entity: &EntityReference) -> Option<String> {
    match entity {
        EntityReference::Playlist(id) => Some(format!(
            "https://music.youtube.com/playlist?list={}",
            id.strip_prefix("VL").unwrap_or(id)
        )),
        EntityReference::Artist(id) => Some(format!("https://music.youtube.com/channel/{id}")),
        EntityReference::Album(id) => Some(format!("https://music.youtube.com/browse/{id}")),
        EntityReference::Category(_) => None,
    }
}

pub(crate) fn copy_text(text: &str) {
    if let Some(display) = gtk::gdk::Display::default() {
        display.clipboard().set_text(text);
    }
}

/// The menu for an album, playlist or artist card: open it, play or shuffle it, pin it, keep it in
/// the library or follow the artist, and copy its link, as on Windows.
pub(crate) fn entity_popover(
    entity: &EntityReference,
    title: &str,
    subtitle: &str,
    thumbnail: Option<&str>,
    actions: &Rc<Actions>,
) -> gtk::Popover {
    let (popover, menu) = menu_popover();
    {
        let (actions, entity) = (actions.clone(), entity.clone());
        menu_item(&menu, &popover, "Open", move || {
            (actions.open)(entity.clone())
        });
    }
    let pin_kind = match entity {
        EntityReference::Album(_) => Some("album"),
        EntityReference::Artist(_) => Some("artist"),
        EntityReference::Playlist(_) => Some("playlist"),
        EntityReference::Category(_) => None,
    };
    let Some(pin_kind) = pin_kind else {
        return popover;
    };
    for (label, shuffle) in [("Play", false), ("Shuffle", true)] {
        let (actions, entity) = (actions.clone(), entity.clone());
        menu_item(&menu, &popover, label, move || {
            (actions.play_entity)(entity.clone(), shuffle)
        });
    }
    menu_separator(&menu);
    let id = match entity {
        EntityReference::Album(id)
        | EntityReference::Artist(id)
        | EntityReference::Playlist(id) => id.clone(),
        EntityReference::Category(id) => id.clone(),
    };
    let pin = Pin {
        kind: pin_kind.to_owned(),
        id: id.clone(),
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
        thumbnail: thumbnail.map(str::to_owned),
    };
    {
        let label = pin_label(&pin, actions);
        let actions = actions.clone();
        menu_item(&menu, &popover, &label, move || {
            (actions.toggle_pin)(pin.clone())
        });
    }
    if (actions.can_edit_library)() {
        match entity {
            EntityReference::Playlist(_) => {
                for (label, saved) in [("Add to Library", true), ("Remove from Library", false)] {
                    let (actions, id) = (actions.clone(), id.clone());
                    menu_item(&menu, &popover, label, move || {
                        (actions.save_playlist)(id.clone(), saved)
                    });
                }
            }
            EntityReference::Artist(_) => {
                for (label, follow) in [("Subscribe", true), ("Unsubscribe", false)] {
                    let (actions, id) = (actions.clone(), id.clone());
                    menu_item(&menu, &popover, label, move || {
                        (actions.subscribe_artist)(id.clone(), follow)
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(link) = entity_link(entity) {
        menu_separator(&menu);
        menu_item(&menu, &popover, "Copy Link", move || copy_text(&link));
    }
    popover
}

fn track_shelf(tracks: &Rc<[Track]>, actions: &Rc<Actions>) -> gtk::ScrolledWindow {
    let columns = row(18);
    columns.set_margin_bottom(10);
    for group in tracks.chunks(4) {
        let track_column = column(2);
        track_column.set_width_request(310);
        for track in group {
            let line = row(10);
            line.append(&artwork_picture(
                &actions.artwork,
                track.thumbnail.as_deref(),
                48,
                48,
                false,
                "audio-x-generic-symbolic",
            ));
            let labels = column(2);
            labels.set_valign(gtk::Align::Center);
            labels.set_hexpand(true);
            let title = single_line(plain(&track.title));
            title.add_css_class("goosic-track-title");
            labels.append(&title);
            let subtitle = single_line(dim(&track.secondary_text()));
            subtitle.add_css_class("goosic-track-subtitle");
            labels.append(&subtitle);
            line.append(&labels);
            let button = gtk::Button::builder().child(&line).build();
            button.add_css_class("flat");
            button.add_css_class("goosic-track-row");
            let (track, context, actions) = (track.clone(), tracks.clone(), actions.clone());
            let menu_track = track.clone();
            let menu_context = context.clone();
            let menu_actions = actions.clone();
            if (actions.is_refused)(&track.video_id) {
                button.add_css_class("goosic-track-refused");
                button.set_tooltip_text(Some("This song isn’t available to play here."));
            }
            button.connect_clicked(move |_| (actions.play)(track.clone(), context.clone()));
            let item = row(4);
            button.set_hexpand(true);
            item.append(&button);
            item.append(&track_menu(&menu_track, &menu_context, &menu_actions));
            context_click(&button, move || {
                track_popover(&menu_track, &menu_context, &menu_actions)
            });
            track_column.append(&item);
        }
        columns.append(&track_column);
    }
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&columns)
        .build()
}

/// macOS-style titled card carousel with trailing circular `<` `>` scroll chevrons.
fn card_shelf(title: &str, cards: &[Card], actions: &Rc<Actions>) -> gtk::Box {
    let (scroller, hadj) = card_strip(cards, actions);

    let header = row(8);
    header.set_valign(gtk::Align::Center);
    let heading = plain(title);
    heading.add_css_class("goosic-shelf-title");
    heading.set_hexpand(true);
    header.append(&heading);

    if cards.len() > 1 {
        let prev = gtk::Button::builder()
            .icon_name("go-previous-symbolic")
            .tooltip_text("Previous items")
            .valign(gtk::Align::Center)
            .build();
        prev.add_css_class("goosic-carousel-arrow");
        let next = gtk::Button::builder()
            .icon_name("go-next-symbolic")
            .tooltip_text("More items")
            .valign(gtk::Align::Center)
            .build();
        next.add_css_class("goosic-carousel-arrow");
        {
            let hadj = hadj.clone();
            prev.connect_clicked(move |_| {
                let step = (hadj.page_size() * 0.75).max(340.0);
                hadj.set_value((hadj.value() - step).max(hadj.lower()));
            });
        }
        {
            let hadj = hadj.clone();
            next.connect_clicked(move |_| {
                let step = (hadj.page_size() * 0.75).max(340.0);
                let max = (hadj.upper() - hadj.page_size()).max(0.0);
                hadj.set_value((hadj.value() + step).min(max));
            });
        }
        header.append(&prev);
        header.append(&next);
    }

    let shelf = column(10);
    shelf.append(&header);
    shelf.append(&scroller);
    shelf
}

/// macOS `NativeMacCardGrid`: cards that wrap to the page's width, 18 points apart across and
/// 22 down, for a library that reads as one grid instead of rows that scroll sideways.
fn card_grid(cards: &[Card], actions: &Rc<Actions>) -> gtk::FlowBox {
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(24)
        .column_spacing(18)
        .row_spacing(22)
        .valign(gtk::Align::Start)
        .build();
    grid.add_css_class("goosic-card-grid");
    for card in cards {
        let child = gtk::FlowBoxChild::new();
        // The card's own button takes focus and clicks; the grid cell is only a slot.
        child.set_focusable(false);
        child.set_child(Some(&card_widget(card, actions)));
        grid.insert(&child, -1);
    }
    grid
}

fn card_strip(cards: &[Card], actions: &Rc<Actions>) -> (gtk::ScrolledWindow, gtk::Adjustment) {
    let strip = row(16);
    strip.set_margin_bottom(8);
    for card in cards {
        strip.append(&card_widget(card, actions));
    }
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&strip)
        .build();
    let hadj = scroller.hadjustment();
    (scroller, hadj)
}

fn is_wide_video_card(card: &Card) -> bool {
    if !matches!(&card.action, Some(CardAction::Play(_))) {
        return false;
    }
    let lower = card.subtitle.to_ascii_lowercase();
    lower.starts_with("video") || lower.contains(" views")
}

fn card_widget(card: &Card, actions: &Rc<Actions>) -> gtk::Button {
    let is_artist = matches!(
        &card.action,
        Some(CardAction::Show(EntityReference::Artist(_)))
    );
    let is_wide = is_wide_video_card(card);
    let art_width = if is_wide { 280 } else { 158 };
    let art_height = 158;
    let fallback_icon = if is_artist {
        "audio-input-microphone-symbolic"
    } else {
        "audio-x-generic-symbolic"
    };

    let body = column(6);
    body.set_size_request(art_width, -1);
    let art = artwork_picture(
        &actions.artwork,
        card.thumbnail.as_deref(),
        art_width,
        art_height,
        is_artist,
        fallback_icon,
    );
    if is_artist {
        art.set_halign(gtk::Align::Center);
        body.append(&art);
    } else {
        let art_overlay = gtk::Overlay::new();
        art_overlay.set_child(Some(&art));
        let badge = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        badge.add_css_class("goosic-card-badge");
        badge.set_halign(gtk::Align::End);
        badge.set_valign(gtk::Align::End);
        badge.set_margin_end(8);
        badge.set_margin_bottom(8);
        badge.set_can_target(false);
        let badge_icon = gtk::Image::builder()
            .icon_name(if matches!(&card.action, Some(CardAction::Play(_))) {
                "media-playback-start-symbolic"
            } else {
                "go-next-symbolic"
            })
            .pixel_size(14)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        badge.append(&badge_icon);
        art_overlay.add_overlay(&badge);
        body.append(&art_overlay);
    }

    let title = single_line(plain(&card.title));
    title.add_css_class("goosic-card-title");
    title.set_max_width_chars(if is_wide { 36 } else { 20 });
    let subtitle = single_line(dim(&card.subtitle));
    subtitle.add_css_class("goosic-card-subtitle");
    subtitle.set_max_width_chars(if is_wide { 36 } else { 20 });
    if is_artist {
        title.set_xalign(0.5);
        subtitle.set_xalign(0.5);
    }
    body.append(&title);
    body.append(&subtitle);

    let button = gtk::Button::builder()
        .child(&body)
        .tooltip_text(&card.title)
        .build();
    button.add_css_class("flat");
    button.add_css_class("goosic-card");
    match &card.action {
        Some(CardAction::Show(entity)) => {
            {
                let entity = entity.clone();
                let actions = actions.clone();
                button.connect_clicked(move |_| (actions.open)(entity.clone()));
            }
            let (entity, card, actions) = (entity.clone(), card.clone(), actions.clone());
            context_click(&button, move || {
                entity_popover(
                    &entity,
                    &card.title,
                    &card.subtitle,
                    card.thumbnail.as_deref(),
                    &actions,
                )
            });
        }
        Some(CardAction::Play(track)) => {
            let track = track.as_ref().clone();
            {
                let (track, actions) = (track.clone(), actions.clone());
                button
                    .connect_clicked(move |_| (actions.play)(track.clone(), Rc::from(Vec::new())));
            }
            let actions = actions.clone();
            context_click(&button, move || {
                track_popover(&track, &Rc::from(Vec::new()), &actions)
            });
        }
        None => button.set_sensitive(false),
    }
    button
}

/// Settings in the Mac's four tabs: General, Playback, Accounts and Advanced, switched at the top
/// as the Mac's toolbar and Windows' tab strip do, one tab's groups at a time in a 560-pixel
/// column. The chosen tab outlives the redraws a change of setting causes.
fn settings_page(facts: &ShellFacts, actions: &Rc<Actions>) -> gtk::Box {
    let general = column(14);
    let playback_tab = column(14);
    let accounts_tab = column(14);
    let advanced = column(14);

    let appearance = column(10);
    appearance.add_css_class("goosic-settings-group");
    {
        let actions = actions.clone();
        appearance.append(&crate::appearance_settings::rows(
            facts.theme,
            move |theme| (actions.set_theme)(theme),
        ));
    }
    let more = gtk::Separator::new(gtk::Orientation::Horizontal);
    more.add_css_class("goosic-form-hairline");
    appearance.append(&more);
    let backdrop = gtk::CheckButton::with_label("Album art background");
    backdrop.set_active(facts.artwork_background);
    {
        let actions = actions.clone();
        backdrop
            .connect_toggled(move |button| (actions.set_artwork_background)(button.is_active()));
    }
    appearance.append(&backdrop);
    appearance.append(&dim("Blur the playing song's artwork behind the window."));
    let sidebar_row = row(12);
    let sidebar_text = dim("Choose which destinations the sidebar shows, and reorder your pins.");
    sidebar_text.set_hexpand(true);
    sidebar_text.set_wrap(true);
    sidebar_text.set_xalign(0.0);
    let edit_sidebar = gtk::Button::with_label("Edit Sidebar…");
    edit_sidebar.add_css_class("goosic-glass-pill-action");
    edit_sidebar.set_valign(gtk::Align::Center);
    {
        let actions = actions.clone();
        edit_sidebar.connect_clicked(move |_| (actions.edit_sidebar)());
    }
    sidebar_row.append(&sidebar_text);
    sidebar_row.append(&edit_sidebar);
    appearance.append(&sidebar_row);
    general.append(&appearance);

    let content = settings_group("Content");
    let explicit = gtk::CheckButton::with_label("Hide explicit songs");
    explicit.set_active(facts.hide_explicit);
    {
        let actions = actions.clone();
        explicit.connect_toggled(move |button| (actions.set_hide_explicit)(button.is_active()));
    }
    content.append(&explicit);
    content.append(&dim(
        "Leave songs marked explicit out of lists and shelves.",
    ));
    // The Mac's "Open Goosic to:" pop-up button.
    let start = row(10);
    start.append(&plain("Open Goosic to:"));
    {
        let actions = actions.clone();
        start.append(&choice_menu(
            &[
                ("last", "Where I Left Off"),
                ("home", "Home"),
                ("library", "Library"),
                ("liked", "Liked Music"),
            ],
            &facts.start_page,
            move |value| (actions.set_start_page)(value.to_owned()),
        ));
    }
    content.append(&start);
    general.append(&content);

    let playback_group = settings_group("Playback & Integrations");
    let autoplay = wrapped_check("Autoplay");
    autoplay.set_active(facts.autoplay);
    {
        let actions = actions.clone();
        autoplay.connect_toggled(move |_| (actions.toggle_autoplay)());
    }
    playback_group.append(&autoplay);
    playback_group.append(&dim("Keep the music going with related recommendations."));
    let shuffle = wrapped_check("Shuffle");
    shuffle.set_active(facts.shuffle);
    {
        let actions = actions.clone();
        shuffle.connect_toggled(move |_| (actions.toggle_shuffle)());
    }
    playback_group.append(&shuffle);
    playback_group.append(&dim("Play the current queue in a randomized order."));
    let discord = wrapped_check("Discord status");
    discord.set_active(facts.discord_status);
    {
        let actions = actions.clone();
        discord.connect_toggled(move |button| (actions.set_discord_status)(button.is_active()));
    }
    playback_group.append(&discord);
    playback_group.append(&dim(
        "Show the song playing on your Discord profile while Discord is open.",
    ));
    let notify = wrapped_check("Now-playing notifications");
    notify.set_active(facts.now_playing_notifications);
    {
        let actions = actions.clone();
        notify.connect_toggled(move |button| {
            (actions.set_now_playing_notifications)(button.is_active())
        });
    }
    playback_group.append(&notify);
    playback_group.append(&dim("Show the new song when Goosic is in the background."));
    if let Some(enabled) = facts.launch_at_login {
        let login = wrapped_check("Launch at login");
        login.set_active(enabled);
        {
            let actions = actions.clone();
            login.connect_toggled(move |button| (actions.set_launch_at_login)(button.is_active()));
        }
        playback_group.append(&login);
        playback_group.append(&dim("Start quietly when you sign in to your computer."));
        if let Some(error) = &facts.launch_at_login_error {
            let reason = gtk::Label::new(Some(error));
            reason.set_xalign(0.0);
            reason.set_wrap(true);
            reason.add_css_class("error");
            playback_group.append(&reason);
        }
    }
    playback_tab.append(&playback_group);

    let motion = settings_group("Motion & Debugging");
    let reduce = wrapped_check("Reduce motion");
    reduce.set_active(facts.reduce_motion);
    {
        let actions = actions.clone();
        reduce.connect_toggled(move |button| (actions.set_reduce_motion)(button.is_active()));
    }
    motion.append(&reduce);
    motion.append(&dim(
        "Skip decorative animation, on top of the system setting.",
    ));
    // A tuning switch for the glass renderer, kept with the other technical controls: macOS has
    // no such setting, so it shows only in debug mode.
    let bending = wrapped_check("Bend light through glass");
    let can_bend = crate::glass::blur_enabled() && crate::liquid_glass::available();
    bending.set_active(can_bend && crate::liquid_glass::bending_enabled());
    bending.set_sensitive(can_bend);
    bending.connect_toggled(|button| {
        crate::liquid_glass::set_bending_enabled(button.is_active());
        crate::glass::redraw_all();
    });
    if facts.debug_mode {
        motion.append(&bending);
        motion.append(&dim(if can_bend {
            "Liquid Glass refracts what is behind it. Turn this off for smoother scrolling on \
             slower graphics; glass stays frosted."
        } else {
            "This graphics setup cannot bend light, so glass stays frosted."
        }));
    }
    let debug = wrapped_check("Debug mode");
    debug.set_active(facts.debug_mode);
    {
        let actions = actions.clone();
        debug.connect_toggled(move |button| (actions.set_debug_mode)(button.is_active()));
    }
    motion.append(&debug);
    motion.append(&dim(
        "Show technical details, status messages, and full error text.",
    ));
    advanced.append(&motion);

    let updates = settings_group("Updates");
    updates.append(&dim(&format!(
        "Version {}",
        crate::updater::CURRENT_VERSION
    )));
    {
        use goosic_shell_support::updates::UpdateChannel;
        let channel_row = row(10);
        channel_row.append(&plain("Updates:"));
        let current = match facts.update_channel {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Experimental => "experimental",
        };
        let actions = actions.clone();
        let channel = choice_menu(
            &[("stable", "Stable"), ("experimental", "Experimental")],
            current,
            move |value| {
                (actions.set_update_channel)(if value == "experimental" {
                    UpdateChannel::Experimental
                } else {
                    UpdateChannel::Stable
                })
            },
        );
        channel.set_tooltip_text(Some("Which releases Goosic offers"));
        channel_row.append(&channel);
        updates.append(&channel_row);
        updates.append(&dim(match facts.update_channel {
            UpdateChannel::Experimental => {
                "Get pre-release builds with new features first. They may have rough edges."
            }
            UpdateChannel::Stable => "Get tested releases only.",
        }));
    }
    let update_row = row(10);
    let check_btn = gtk::Button::builder()
        .label(match &facts.update_status {
            crate::updater::UpdateStatus::Checking => "Checking…",
            _ => "Check for Updates…",
        })
        .sensitive(!matches!(
            facts.update_status,
            crate::updater::UpdateStatus::Checking
        ))
        .halign(gtk::Align::Start)
        .build();
    check_btn.add_css_class("goosic-glass-pill-action");
    {
        let actions = actions.clone();
        check_btn.connect_clicked(move |_| (actions.check_for_updates)());
    }
    update_row.append(&check_btn);
    if let crate::updater::UpdateStatus::Available {
        version,
        download_url,
        ..
    } = &facts.update_status
    {
        let dl_btn = gtk::Button::builder()
            .label(format!("Download {version}"))
            .halign(gtk::Align::Start)
            .build();
        dl_btn.add_css_class("goosic-collection-play");
        let (actions, url) = (actions.clone(), download_url.clone());
        dl_btn.connect_clicked(move |_| (actions.open_url)(url.clone()));
        update_row.append(&dl_btn);
    }
    let reinstall_btn = gtk::Button::builder()
        .label("Reinstall Latest…")
        .tooltip_text("Download the newest release again if something isn’t working")
        .sensitive(check_btn.is_sensitive())
        .halign(gtk::Align::Start)
        .build();
    reinstall_btn.add_css_class("goosic-glass-pill-action");
    {
        let actions = actions.clone();
        reinstall_btn.connect_clicked(move |_| (actions.reinstall_latest)());
    }
    updates.append(&update_row);
    let update_note = match &facts.update_status {
        crate::updater::UpdateStatus::Idle => {
            "Goosic checks for new versions without sending anything about you.".to_owned()
        }
        crate::updater::UpdateStatus::Checking => "Checking for updates…".to_owned(),
        crate::updater::UpdateStatus::UpToDate => "Goosic is up to date.".to_owned(),
        crate::updater::UpdateStatus::Available { version, .. } => {
            format!("Goosic {version} is available.")
        }
        crate::updater::UpdateStatus::Failed(reason) => {
            crate::diagnostics::failure("Couldn't check for updates", reason)
        }
    };
    updates.append(&dim(&update_note));
    updates.append(&reinstall_btn);
    general.append(&updates);
    let shortcuts = gtk::Expander::builder().label("Keyboard shortcuts").build();
    let keys = column(6);
    for (key, action) in [
        ("Space", "Play / pause, outside text fields and controls"),
        ("Ctrl+Left / Right", "Previous / next song"),
        ("Shift+Left / Right", "Seek backward / forward ten seconds"),
        ("Ctrl+Up / Down", "Volume up / down"),
        ("Ctrl+M", "Mute"),
        ("Alt+Shift+B", "Like / unlike current song"),
        ("Ctrl+S / Ctrl+R", "Shuffle / repeat"),
        ("Ctrl+F / Ctrl+K", "Search"),
        ("Ctrl+Shift+F", "Find in playlist or album"),
        ("Ctrl+L / Ctrl+Alt+L", "Lyrics"),
        ("Ctrl+Shift+Q / Ctrl+Alt+U", "Up Next"),
        ("Ctrl+Alt+M", "Mini Player"),
        ("Ctrl+B", "Sidebar"),
        ("Ctrl+Shift+Alt+F / F11", "Full-Screen Player"),
        ("Esc", "Close full player, find bar, or panels"),
        ("Alt+Left / Ctrl+[", "Go back"),
        ("Ctrl+,", "Settings"),
        ("Ctrl+W / Ctrl+Q", "Close window / quit"),
    ] {
        keys.append(&dim(&format!("{key}  ·  {action}")));
    }
    shortcuts.set_child(Some(&keys));
    advanced.append(&shortcuts);

    // The Mac's Accounts list: each account's picture and name, "In use" on the one playing,
    // Use on the others, and Sign Out or Remove beside it.
    let accounts = settings_group("Accounts");
    if facts.accounts.is_empty() {
        accounts.append(&dim("Sign in to use your YouTube Music account."));
    }
    for account in &facts.accounts {
        let active = facts.active_account_id.as_deref() == Some(account.id.as_str());
        let line = row(10);
        line.add_css_class("goosic-account-line");
        line.append(&account_avatar(
            &actions.artwork,
            &account.display_name,
            account.avatar_url.as_deref(),
            34,
        ));
        let text = column(2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&single_line(plain(&account.display_name)));
        text.append(&single_line(dim(if active {
            "In use"
        } else {
            account
                .email
                .as_deref()
                .or(account.channel.as_deref())
                .unwrap_or("YouTube Music account")
        })));
        line.append(&text);
        if !active {
            let switch = gtk::Button::with_label("Use");
            switch.add_css_class("goosic-glass-pill-action");
            switch.set_valign(gtk::Align::Center);
            switch.set_sensitive(!facts.account_busy && facts.connected);
            let (actions, id) = (actions.clone(), account.id.clone());
            switch.connect_clicked(move |_| (actions.switch_account)(id.clone()));
            line.append(&switch);
        }
        let leave = gtk::Button::with_label(if active { "Sign Out" } else { "Remove" });
        leave.add_css_class("goosic-glass-pill-action");
        leave.set_valign(gtk::Align::Center);
        leave.set_sensitive(!facts.account_busy);
        let (actions, id) = (actions.clone(), account.id.clone());
        leave.connect_clicked(move |_| {
            if active {
                (actions.sign_out)();
            } else {
                (actions.remove_account)(id.clone());
            }
        });
        line.append(&leave);
        accounts.append(&line);
    }
    let add = gtk::Button::builder()
        .label(if facts.accounts.is_empty() {
            "Sign In with Google…"
        } else {
            "Add Account…"
        })
        .halign(gtk::Align::Start)
        .sensitive(facts.connected && !facts.account_busy)
        .build();
    add.add_css_class("goosic-glass-pill-action");
    {
        let actions = actions.clone();
        add.connect_clicked(move |_| (actions.sign_in)());
    }
    accounts.append(&add);
    accounts_tab.append(&accounts);

    let migration = settings_group("Previous Goosic install");
    if facts.legacy_imported {
        migration.append(&dim(
            "Preferences imported. Your old data was left in place.",
        ));
    } else if facts.legacy_available {
        migration.append(&dim("Preferences from a previous install are available."));
        let import = gtk::Button::builder()
            .label("Import previous Goosic preferences")
            .halign(gtk::Align::Start)
            .build();
        import.add_css_class("goosic-glass-pill-action");
        let actions = actions.clone();
        import.connect_clicked(move |_| (actions.import_legacy)());
        migration.append(&import);
    }
    // With nothing to import there is nothing to say, so the group is left out.
    if facts.legacy_imported || facts.legacy_available {
        accounts_tab.append(&migration);
    }

    let connection = settings_group("Service Status");
    connection.append(&plain(if facts.connected {
        "Connected"
    } else {
        "Offline. Restart Goosic to reconnect."
    }));
    advanced.append(&connection);
    settings_tabs([
        ("general", "General", general),
        ("playback", "Playback", playback_tab),
        ("accounts", "Accounts", accounts_tab),
        ("advanced", "Advanced", advanced),
    ])
}

thread_local! {
    /// The Settings tab on show, kept across redraws, and the stack showing it.
    static SETTINGS_TAB: std::cell::RefCell<(String, glib::WeakRef<gtk::Stack>)> =
        std::cell::RefCell::new(("general".to_owned(), glib::WeakRef::new()));
}

/// Shows the Settings tab called `name` (general, playback, accounts or advanced) now and after
/// the next redraw.
pub fn set_settings_tab(name: &str) {
    let stack = SETTINGS_TAB.with(|tab| {
        let mut tab = tab.borrow_mut();
        tab.0 = name.to_owned();
        tab.1.upgrade()
    });
    // Outside the borrow: the stack's own notify handler records the tab too.
    if let Some(stack) = stack {
        stack.set_visible_child_name(name);
    }
}

fn settings_tabs(tabs: [(&str, &str, gtk::Box); 4]) -> gtk::Box {
    let stack = gtk::Stack::builder()
        .vhomogeneous(false)
        // Each tab is as wide as its own groups need, so no hidden tab widens a narrow window.
        .hhomogeneous(false)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(120)
        .build();
    for (name, title, content) in tabs {
        stack.add_titled(&content, Some(name), title);
    }
    let name = SETTINGS_TAB.with(|tab| {
        let tab = tab.borrow_mut();
        tab.1.set(Some(&stack));
        tab.0.clone()
    });
    stack.set_visible_child_name(&name);
    stack.connect_visible_child_name_notify(|stack| {
        if let Some(name) = stack.visible_child_name() {
            SETTINGS_TAB.with(|tab| tab.borrow_mut().0 = name.to_string());
        }
    });
    let switcher = gtk::StackSwitcher::builder()
        .stack(&stack)
        .halign(gtk::Align::Center)
        .build();
    switcher.add_css_class("goosic-settings-tabs");
    let page = column(18);
    page.add_css_class("goosic-settings");
    page.append(&switcher);
    page.append(&stack);
    // The Mac's pane is 560 wide; a wider page centres it, a narrower one gives it all there is.
    let outer = column(0);
    outer.append(&crate::max_width::MaxWidth::new(&page, 560));
    outer
}

/// A pop-up button as macOS draws one in a form: the current choice and a small chevron, opening
/// a menu with a tick beside the chosen row. GTK's own drop-down looks out of place beside it.
fn choice_menu(
    choices: &[(&'static str, &'static str)],
    current: &str,
    on_pick: impl Fn(&'static str) + 'static,
) -> gtk::MenuButton {
    let shown = choices
        .iter()
        .find(|(value, _)| *value == current)
        .or(choices.first())
        .map_or("", |(_, label)| *label);
    let face = row(6);
    face.append(&plain(shown));
    let chevron = gtk::Image::from_icon_name("pan-down-symbolic");
    chevron.set_pixel_size(12);
    chevron.add_css_class("dim-label");
    face.append(&chevron);
    let (popover, menu) = menu_popover();
    let on_pick = Rc::new(on_pick);
    for (value, label) in choices.iter().copied() {
        let tick = (value == current).then_some("object-select-symbolic");
        let button = menu_button(label, tick);
        let (close, on_pick) = (popover.clone(), on_pick.clone());
        button.connect_clicked(move |_| {
            close.popdown();
            on_pick(value);
        });
        menu.append(&button);
    }
    let picker = gtk::MenuButton::builder()
        .child(&face)
        .popover(&popover)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .build();
    picker.add_css_class("goosic-choice-menu");
    picker
}

fn settings_group(title: &str) -> gtk::Box {
    let group = column(10);
    group.add_css_class("goosic-settings-group");
    group.append(&markup(&format!(
        "<span size='large' weight='bold'>{}</span>",
        glib::markup_escape_text(title)
    )));
    group
}

fn retry_button(label: &str, actions: &Rc<Actions>) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Start)
        .build();
    button.add_css_class("goosic-glass-pill-action");
    let actions = actions.clone();
    button.connect_clicked(move |_| (actions.retry)());
    button
}

/// Cover-fitted artwork inside a clipped rounded or circular frame.
fn artwork_picture(
    cache: &Rc<ArtworkCache>,
    remote: Option<&str>,
    width: i32,
    height: i32,
    round: bool,
    fallback_icon: &str,
) -> gtk::Frame {
    let icon = gtk::Image::builder()
        .icon_name(fallback_icon)
        .pixel_size((width.min(height) / 3).clamp(14, 42))
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    icon.add_css_class("dim-label");

    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .width_request(width)
        .height_request(height)
        .build();
    cache.show_picture(remote, &picture);

    let overlay = gtk::Overlay::builder().child(&icon).build();
    overlay.add_overlay(&picture);

    let frame = gtk::Frame::builder()
        .child(&overlay)
        .width_request(width)
        .height_request(height)
        .valign(gtk::Align::Center)
        .build();
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.add_css_class(if round {
        "goosic-artwork-round"
    } else {
        "goosic-artwork"
    });
    frame
}

/// A centred page state as macOS draws it: an optional glyph, then the lines the caller adds.
fn page_state(icon: Option<&str>) -> gtk::Box {
    let state = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .halign(gtk::Align::Center)
        .margin_top(72)
        .margin_bottom(72)
        .build();
    state.add_css_class("goosic-page-state");
    if let Some(icon) = icon {
        let glyph = gtk::Image::from_icon_name(icon);
        glyph.set_pixel_size(40);
        glyph.add_css_class("dim-label");
        state.append(&glyph);
    }
    state
}

fn centered_bold(text: &str) -> gtk::Label {
    let label = bold(text);
    label.set_xalign(0.5);
    label.set_justify(gtk::Justification::Center);
    label.set_halign(gtk::Align::Center);
    label
}

fn centered_dim(text: &str) -> gtk::Label {
    let label = dim(text);
    label.set_xalign(0.5);
    label.set_justify(gtk::Justification::Center);
    label.set_halign(gtk::Align::Center);
    label.set_max_width_chars(60);
    label
}

fn padded(widget: &impl IsA<gtk::Widget>, top: i32, bottom: i32) -> gtk::Widget {
    widget.set_margin_start(24);
    widget.set_margin_end(24);
    widget.set_margin_top(top);
    widget.set_margin_bottom(bottom);
    widget.clone().upcast()
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn row(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

fn plain(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build()
}

fn wrapped_check(text: &str) -> gtk::CheckButton {
    let check = gtk::CheckButton::new();
    let label = plain(text);
    check.set_child(Some(&label));
    check
}

fn dim(text: &str) -> gtk::Label {
    let label = plain(text);
    label.add_css_class("dim-label");
    label
}

fn markup(markup: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(markup)
        .use_markup(true)
        .xalign(0.0)
        .wrap(true)
        .build()
}

fn bold(text: &str) -> gtk::Label {
    markup(&format!("<b>{}</b>", glib::markup_escape_text(text)))
}

fn single_line(label: gtk::Label) -> gtk::Label {
    label.set_wrap(false);
    label.set_ellipsize(pango::EllipsizeMode::End);
    label
}

/// Callbacks for the Edit Sidebar window.
pub struct EditSidebarActions {
    pub current: Box<dyn Fn() -> SidebarPrefs>,
    pub set_shown: Box<dyn Fn(&'static str, bool)>,
    pub move_pin: Box<dyn Fn(usize, isize)>,
    pub unpin: Box<dyn Fn(Pin)>,
}

/// The Edit Sidebar window, as Windows has it: a box for each destination that can be hidden,
/// grouped under its heading, and the pins with buttons to move or remove each one. Changes apply
/// as they are made, so Done only closes it.
pub fn edit_sidebar_window(parent: &gtk::Window, actions: EditSidebarActions) -> gtk::Window {
    let actions = Rc::new(actions);
    let prefs = (actions.current)();
    let content = column(4);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(20);
    content.set_margin_end(20);
    let mut section = "";
    for (tag, title, heading) in crate::sidebar_prefs::HIDEABLE {
        if heading != section {
            section = heading;
            let label = bold(heading);
            label.set_xalign(0.0);
            if content.first_child().is_some() {
                label.set_margin_top(10);
            }
            content.append(&label);
        }
        let check = gtk::CheckButton::with_label(title);
        check.set_active(prefs.is_shown(tag));
        let actions = actions.clone();
        check.connect_toggled(move |check| (actions.set_shown)(tag, check.is_active()));
        content.append(&check);
    }
    let note = dim("Search, Home and Settings always stay in the sidebar.");
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.set_margin_top(6);
    content.append(&note);
    let pins_heading = bold("Pins");
    pins_heading.set_xalign(0.0);
    pins_heading.set_margin_top(14);
    content.append(&pins_heading);
    let pins = column(4);
    content.append(&pins);
    fill_pin_editor(&pins, &actions);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(520)
        .child(&content)
        .vexpand(true)
        .build();
    let done = gtk::Button::with_label("Done");
    done.add_css_class("suggested-action");
    done.set_halign(gtk::Align::End);
    done.set_margin_end(20);
    done.set_margin_top(12);
    done.set_margin_bottom(16);
    let body = column(0);
    body.append(&scroller);
    body.append(&done);
    let window = gtk::Window::builder()
        .title("Edit Sidebar")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(380)
        .default_height(600)
        .resizable(false)
        .child(&body)
        .build();
    crate::theme::match_window(&window, parent);
    window.set_application(parent.application().as_ref());
    {
        let window = window.clone();
        done.connect_clicked(move |_| window.close());
    }
    window.set_default_widget(Some(&done));
    window
}

/// An icon, its accessible name, whether it can be pressed, and what pressing it does.
type PinEditButton = (&'static str, String, bool, Box<dyn Fn()>);

fn fill_pin_editor(panel: &gtk::Box, actions: &Rc<EditSidebarActions>) {
    while let Some(child) = panel.first_child() {
        panel.remove(&child);
    }
    let pins = (actions.current)().pins;
    if pins.is_empty() {
        let hint = dim(
            "Pin a playlist, album, artist or song from its menu to keep it at the top of the \
             sidebar.",
        );
        hint.set_wrap(true);
        hint.set_xalign(0.0);
        panel.append(&hint);
        return;
    }
    let last = pins.len() - 1;
    for (index, pin) in pins.into_iter().enumerate() {
        let line = row(4);
        let title = single_line(plain(&pin.title));
        title.set_hexpand(true);
        line.append(&title);
        let buttons: [PinEditButton; 3] = [
            (
                "go-up-symbolic",
                format!("Move {} up", pin.title),
                index > 0,
                {
                    let actions = actions.clone();
                    Box::new(move || (actions.move_pin)(index, -1))
                },
            ),
            (
                "go-down-symbolic",
                format!("Move {} down", pin.title),
                index < last,
                {
                    let actions = actions.clone();
                    Box::new(move || (actions.move_pin)(index, 1))
                },
            ),
            (
                "window-close-symbolic",
                format!("Unpin {}", pin.title),
                true,
                {
                    let (actions, pin) = (actions.clone(), pin.clone());
                    Box::new(move || (actions.unpin)(pin.clone()))
                },
            ),
        ];
        for (icon, name, enabled, action) in buttons {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(&name)
                .sensitive(enabled)
                .build();
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
            button.add_css_class("flat");
            let (panel, actions) = (panel.clone(), actions.clone());
            button.connect_clicked(move |_| {
                action();
                fill_pin_editor(&panel, &actions);
            });
            line.append(&button);
        }
        panel.append(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_links_match_the_windows_app() {
        let link = |entity| entity_link(&entity);
        assert_eq!(
            link(EntityReference::Playlist("VLPL123".into())).as_deref(),
            Some("https://music.youtube.com/playlist?list=PL123")
        );
        assert_eq!(
            link(EntityReference::Playlist("RDCLAK5".into())).as_deref(),
            Some("https://music.youtube.com/playlist?list=RDCLAK5")
        );
        assert_eq!(
            link(EntityReference::Artist("UC9".into())).as_deref(),
            Some("https://music.youtube.com/channel/UC9")
        );
        assert_eq!(
            link(EntityReference::Album("MPREb_1".into())).as_deref(),
            Some("https://music.youtube.com/browse/MPREb_1")
        );
        assert_eq!(
            link(EntityReference::Category("FEmusic_moods".into())),
            None
        );
    }
}
