//! The floating toolbar over an album, playlist or artist page.
//!
//! The Mac puts a round Back button at the page's top-leading corner and Find, Share and a More
//! menu at its trailing corner, all floating over the page as it scrolls; Windows does the same
//! with its glyph buttons. This is the Linux equivalent: two frosted shapes on the window overlay,
//! placed by `Shell::apply_layout`, so the page itself starts with its artwork.

use std::cell::RefCell;
use std::rc::Rc;

use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::EntityReference;
use gtk::prelude::*;

use crate::glass::{GlassFrame, GlassGroup, GlassKind};
use crate::pages::{PageRow, TrackSort};
use crate::sidebar_prefs::Pin;
use crate::ui::{self, Actions};

/// The height of the toolbar's buttons, which is also how far it reaches down the page.
pub const BUTTON_SIZE: i32 = 34;
/// How far the toolbar sits from the window's top edge.
pub const TOP_MARGIN: i32 = 14;

/// What the More menu offers for the page on screen, read from the page's own rows.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMenu {
    pub entity: EntityReference,
    pub title: String,
    pub tracks: Rc<[Track]>,
    pub pin: Option<Pin>,
    /// The playlist's id, when someone is signed in and can keep it in their library or edit it.
    pub playlist_id: Option<String>,
    /// The order the playlist is shown in, when it can be sorted.
    pub sort: Option<TrackSort>,
    /// Whether Find in Playlist has songs to look through.
    pub findable: bool,
    /// An artist page, whose hero runs edge to edge under the toolbar.
    pub artist_hero: bool,
}

impl PageMenu {
    /// The menu for `entity`, from the header row the page drew for it.
    pub fn from_rows(entity: &EntityReference, rows: &[PageRow], findable: bool) -> PageMenu {
        let mut menu = PageMenu {
            entity: entity.clone(),
            title: String::new(),
            tracks: Rc::from(Vec::new()),
            pin: None,
            playlist_id: None,
            sort: None,
            findable,
            artist_hero: false,
        };
        for row in rows {
            match row {
                PageRow::CollectionHeader {
                    title,
                    tracks,
                    playlist_id,
                    sort,
                    pin,
                    ..
                } => {
                    menu.title = title.clone();
                    menu.tracks = tracks.clone();
                    menu.playlist_id = playlist_id.clone();
                    menu.sort = *sort;
                    menu.pin = pin.clone();
                    break;
                }
                PageRow::ArtistHero {
                    artist_id,
                    name,
                    header,
                    tracks,
                    ..
                } => {
                    menu.title = name.clone();
                    menu.tracks = tracks.clone();
                    menu.artist_hero = true;
                    menu.pin = Some(Pin {
                        kind: "artist".to_owned(),
                        id: artist_id.clone(),
                        title: name.clone(),
                        subtitle: "Artist".to_owned(),
                        thumbnail: header.portrait.clone().or_else(|| header.banner.clone()),
                    });
                    break;
                }
                PageRow::PlaylistActions(id) => {
                    menu.playlist_id = Some(id.clone());
                }
                _ => {}
            }
        }
        menu.findable = menu.findable && !menu.tracks.is_empty();
        menu
    }
}

/// The round Back button and the Find, Share and More capsule.
pub struct PageToolbar {
    pub back: GlassFrame,
    pub trailing: GlassFrame,
    find: gtk::Button,
    more: gtk::MenuButton,
    actions: Rc<Actions>,
    menu: Rc<RefCell<Option<PageMenu>>>,
}

impl PageToolbar {
    pub fn new(
        actions: Rc<Actions>,
        glass: &GlassGroup,
        underlay: &gtk::Widget,
        on_find: impl Fn() + 'static,
    ) -> PageToolbar {
        let back_button = toolbar_button("go-previous-symbolic", "Back");
        {
            let actions = actions.clone();
            back_button.connect_clicked(move |_| (actions.back)());
        }
        let back = glass.wrap(&back_button, GlassKind::Circle, Some(underlay));
        back.set_halign(gtk::Align::Start);
        back.set_valign(gtk::Align::Start);
        back.set_margin_top(TOP_MARGIN);
        back.set_visible(false);

        let find = toolbar_button("system-search-symbolic", "Find in Playlist");
        find.connect_clicked(move |_| on_find());

        let menu: Rc<RefCell<Option<PageMenu>>> = Rc::new(RefCell::new(None));
        let share = toolbar_button("send-to-symbolic", "Copy Link");
        {
            let menu = menu.clone();
            share.connect_clicked(move |button| {
                let link = menu
                    .borrow()
                    .as_ref()
                    .and_then(|menu| ui::entity_link(&menu.entity));
                if let Some(link) = link {
                    ui::copy_text(&link);
                    button.set_tooltip_text(Some("Link copied"));
                }
            });
        }

        let more = gtk::MenuButton::builder()
            .icon_name("view-more-horizontal-symbolic")
            .tooltip_text("More")
            .build();
        more.add_css_class("goosic-toolbar-menu");
        more.update_property(&[gtk::accessible::Property::Label("More")]);

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        buttons.add_css_class("goosic-page-toolbar");
        buttons.append(&find);
        buttons.append(&share);
        buttons.append(&more);
        let trailing = glass.wrap(&buttons, GlassKind::Capsule, Some(underlay));
        trailing.set_halign(gtk::Align::End);
        trailing.set_valign(gtk::Align::Start);
        trailing.set_margin_top(TOP_MARGIN);
        trailing.set_visible(false);

        PageToolbar {
            back,
            trailing,
            find,
            more,
            actions,
            menu,
        }
    }

    /// Shows the toolbar for the page `menu` describes, or hides it on a top-level page.
    pub fn update(&self, menu: Option<PageMenu>) {
        if self.menu.borrow().as_ref() == menu.as_ref() {
            return;
        }
        if let Some(menu) = &menu {
            self.find.set_visible(menu.findable);
            self.more
                .set_popover(Some(&page_popover(menu, &self.actions)));
        } else {
            self.more.set_popover(None::<&gtk::Popover>);
        }
        *self.menu.borrow_mut() = menu;
    }

    /// The More menu for the page on screen.
    #[cfg(test)]
    pub fn popover(&self) -> Option<gtk::Popover> {
        self.more.popover().and_downcast::<gtk::Popover>()
    }

    pub fn has_page(&self) -> bool {
        self.menu.borrow().is_some()
    }

    /// Whether the page on screen starts with an artist hero that runs under the toolbar.
    pub fn has_artist_hero(&self) -> bool {
        self.menu
            .borrow()
            .as_ref()
            .is_some_and(|menu| menu.artist_hero)
    }

    /// Places the toolbar inside the page's own edges; `lead` clears the sidebar button when it
    /// floats at the window's corner. The capsule steps aside while Find in Playlist is open.
    pub fn place(&self, left: i32, right: i32, lead: i32, shown: bool, finding: bool) {
        let shown = shown && self.has_page();
        self.back.set_margin_start(left + 14 + lead);
        self.trailing.set_margin_end(right + 14);
        self.back.set_visible(shown);
        self.trailing.set_visible(shown && !finding);
    }
}

fn toolbar_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .width_request(BUTTON_SIZE)
        .height_request(BUTTON_SIZE)
        .build();
    button.add_css_class("goosic-toolbar-button");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// The Mac's page menu: Sort By for a playlist, then Shuffle, pinning, the library and the link.
fn page_popover(menu: &PageMenu, actions: &Rc<Actions>) -> gtk::Popover {
    let (popover, items) = ui::menu_popover();
    if let Some(current) = menu.sort {
        let heading = gtk::Label::new(Some("Sort By"));
        heading.set_xalign(0.0);
        heading.add_css_class("goosic-menu-heading");
        items.append(&heading);
        let mut group: Option<gtk::CheckButton> = None;
        for order in TrackSort::ALL {
            let choice = gtk::CheckButton::with_label(order.label());
            choice.set_group(group.as_ref());
            choice.set_active(order == current);
            let (actions, close) = (actions.clone(), popover.clone());
            choice.connect_toggled(move |choice| {
                if choice.is_active() && order != current {
                    close.popdown();
                    (actions.sort_tracks)(order);
                }
            });
            items.append(&choice);
            group.get_or_insert(choice);
        }
        items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    if !menu.tracks.is_empty() {
        {
            let (actions, tracks) = (actions.clone(), menu.tracks.clone());
            ui::menu_item(&items, &popover, "Shuffle", move || {
                (actions.shuffle_play)(tracks.clone())
            });
        }
        if let Some(first) = menu.tracks.first().cloned() {
            let actions = actions.clone();
            ui::menu_item(&items, &popover, "Start Radio", move || {
                (actions.start_radio_for)(first.clone())
            });
        }
    }
    if let Some(pin) = &menu.pin {
        let label = ui::pin_label(pin, actions);
        let (actions, pin) = (actions.clone(), pin.clone());
        ui::menu_item(&items, &popover, &label, move || {
            (actions.toggle_pin)(pin.clone())
        });
    }
    if (actions.can_edit_library)() {
        match &menu.entity {
            EntityReference::Playlist(_) => {
                if let Some(id) = &menu.playlist_id {
                    for (label, saved) in [("Add to Library", true), ("Remove from Library", false)]
                    {
                        let (actions, id) = (actions.clone(), id.clone());
                        ui::menu_item(&items, &popover, label, move || {
                            (actions.save_playlist)(id.clone(), saved)
                        });
                    }
                    let (actions, id) = (actions.clone(), id.clone());
                    ui::menu_item(&items, &popover, "Edit Playlist…", move || {
                        (actions.manage_playlist)(id.clone())
                    });
                }
            }
            EntityReference::Artist(id) => {
                for (label, follow) in [("Subscribe", true), ("Unsubscribe", false)] {
                    let (actions, id) = (actions.clone(), id.clone());
                    ui::menu_item(&items, &popover, label, move || {
                        (actions.subscribe_artist)(id.clone(), follow)
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(link) = ui::entity_link(&menu.entity) {
        items.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        ui::menu_item(&items, &popover, "Copy Link", move || ui::copy_text(&link));
    }
    popover
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playlist_menu_takes_its_header() {
        let entity = EntityReference::Playlist("VLPL1".to_owned());
        let rows = vec![
            PageRow::Back,
            PageRow::CollectionHeader {
                title: "Mix".to_owned(),
                subtitle: String::new(),
                kind: "Playlist".to_owned(),
                thumbnail: None,
                tracks: Rc::from(Vec::new()),
                playlist_id: Some("VLPL1".to_owned()),
                has_more: false,
                sort: Some(TrackSort::Custom),
                playing_here: None,
                pin: None,
            },
        ];
        let menu = PageMenu::from_rows(&entity, &rows, true);
        assert_eq!(menu.title, "Mix");
        assert_eq!(menu.playlist_id.as_deref(), Some("VLPL1"));
        assert_eq!(menu.sort, Some(TrackSort::Custom));
        // Nothing to find in a playlist with no songs yet.
        assert!(!menu.findable);
    }
}
