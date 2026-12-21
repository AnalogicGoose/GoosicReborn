//! A catalog page: Home and the sidebar's others, an album, a playlist, an artist or a category,
//! drawn from the `PageView` in `ShellState`. The page is as wide as the window and scrolls beneath the sidebar
//! and the player; `Insets` says how much of it they cover.

use std::rc::Rc;

use goosic_gpui::state::{Place, Section};
use goosic_gpui_kit::decor::{HeroHeader, Skeleton};
use goosic_gpui_kit::motion::arrive;
use goosic_gpui_kit::tokens::{ARRIVAL_HEADING_RISE, ARRIVAL_ITEM_RISE};
use goosic_gpui_kit::{
    picture, themed, Artwork, Button, ButtonStyle, Card, Icon, IconButton, Lead, ListRow,
    Segmented, Shelf, Size, Space, TextField, TextLink, TextRole, Theme, Tile, TrackRow,
};
use goosic_shell_support::catalog::{self, CardAction, PageView, Track};
use goosic_shell_support::navigation::{EntityReference, SearchFilter};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, ElementId, Entity, FontWeight, Pixels, Point,
    SharedString, Window,
};

use crate::artwork::{pixels_for, sized_artwork_url};
use crate::dialog::Ask;
use crate::menus::{with_menu, From, Kind};
use crate::shortcuts::Shortcut;

#[derive(Clone, Copy)]
pub struct Insets {
    pub left: Pixels,
    pub right: Pixels,
}

/// What a press on the page asks for.
pub enum Choice {
    Open(EntityReference, String),
    /// A song on a shelf, which starts a station.
    Station(Box<Track>),
    /// The song at this row of the page's own list, which plays on from there.
    Row(usize),
    PlayPage,
    ShufflePage,
    /// Pause or resume the page's own list, which is playing already.
    Toggle,
    About,
    /// A menu at a point, which is its lower corner when it opens upwards.
    Menu(Kind, Point<Pixels>, bool),
    Ask(Ask),
    /// One of the library's lists.
    Section(Section),
    Save(bool),
    Subscribe(bool),
    /// Shows or hides the panel beside the page.
    Lyrics,
    UpNext,
    FullPlayer,
    MiniPlayer,
    ShowMain,
    Settings,
    ImportLyrics,
    Shortcut(Shortcut),
}

pub type OnChoose = Rc<dyn Fn(Choice, &mut Window, &mut App)>;

fn chosen(action: &CardAction, title: &str) -> Choice {
    match action {
        CardAction::Play(track) => Choice::Station(track.clone()),
        CardAction::Show(entity) => Choice::Open(entity.clone(), title.to_owned()),
    }
}

/// A page and what the player is doing with it.
pub struct Showing<'a> {
    pub place: &'a Place,
    pub page: &'a PageView,
    /// The page's songs as they are ordered and searched, each with its place in the page.
    pub rows: &'a [(usize, Track)],
    /// Whether the playlist is saved, or the artist subscribed to; nothing when neither can be.
    pub kept: Option<bool>,
    /// That is being changed.
    pub busy: bool,
    /// The field that finds a song in this playlist, and how it is sorted.
    pub find: Option<(&'a Entity<TextField>, &'static str)>,
    /// "12 songs", or "100+ songs" while more are to come.
    pub count: Option<String>,
    pub has_more: bool,
    /// The song playing now, and whether it is sounding.
    pub current: Option<(&'a str, bool)>,
    /// This page's list is the one the queue plays.
    pub queued: bool,
    pub insets: Insets,
    pub width: Pixels,
    pub scale: f32,
}

impl Showing<'_> {
    fn sounding(&self) -> bool {
        self.queued && self.current.is_some_and(|(_, sounding)| sounding)
    }
}

/// What Play does on a page whose list may be playing already.
fn play_or_pause(queued: bool) -> Choice {
    if queued {
        Choice::Toggle
    } else {
        Choice::PlayPage
    }
}

/// The menu a card opens, if it leads anywhere.
fn card_menu(action: &CardAction, title: &str) -> Kind {
    match action {
        CardAction::Play(track) => Kind::Song(track.clone(), From::List),
        CardAction::Show(entity) => Kind::Card(entity.clone(), title.to_owned()),
    }
}

/// A cover at the size it is drawn. A picture the shared rule does not allow is a neutral tile.
pub fn cover(url: Option<&str>, size: Pixels, scale: f32) -> Artwork {
    url.and_then(|url| sized_artwork_url(url, pixels_for(size.into(), scale)))
        .map_or(Artwork::Empty, |url| Artwork::Image(url.into()))
}

/// Album rows are numbered and leave the album out, since every row shares it; a playlist's have
/// a column for it.
///
/// `station` is for songs found by a search: each was chosen on its own, so it starts a station
/// instead of playing on through the results.
fn rows(
    key: &str,
    title: &str,
    showing: &Showing,
    tracks: &[(usize, Track)],
    station: bool,
    choose: &OnChoose,
) -> impl IntoElement {
    let count = tracks.len();
    let entity = match showing.place {
        Place::Entity { entity, .. } => Some(entity),
        _ => None,
    };
    let numbered = matches!(entity, Some(EntityReference::Album(_)));
    let albums = matches!(entity, Some(EntityReference::Playlist(_)));
    div()
        .id(SharedString::from(key.to_owned()))
        .role(gpui::Role::List)
        .aria_label(SharedString::from(title.to_owned()))
        .flex()
        .flex_col()
        .children(tracks.iter().enumerate().map(|(i, (place, track))| {
            let menu = Kind::Song(
                Box::new(track.clone()),
                if station {
                    From::List
                } else {
                    From::Row {
                        shown: i,
                        place: *place,
                    }
                },
            );
            let opens = choose.clone();
            let choose = choose.clone();
            let song = station.then(|| track.clone());
            let lead = if numbered {
                Lead::Number(i + 1)
            } else {
                let url = track.thumbnail.as_deref();
                Lead::Cover(cover(url, Size::ROW_ARTWORK, showing.scale))
            };
            let detail = if (numbered || albums) && !track.artist.is_empty() {
                track.artist.clone()
            } else {
                track.secondary_text()
            };
            let row = TrackRow::new(
                ElementId::NamedInteger(format!("{key}-row").into(), i as u64),
                track.title.clone(),
                lead,
                move |_, window, cx| {
                    let choice = match &song {
                        Some(song) => Choice::Station(Box::new(song.clone())),
                        None => Choice::Row(i),
                    };
                    choose(choice, window, cx)
                },
            )
            .detail(detail)
            .duration(track.duration.clone())
            .explicit(track.explicit)
            .playing(
                showing
                    .current
                    .filter(|(id, _)| *id == track.video_id)
                    .map(|(_, sounding)| sounding),
            )
            .position(i + 1, count);
            let row = if albums {
                row.album(track.album.clone())
            } else {
                row
            };
            with_menu(row, menu, &opens)
        }))
}

fn heading(id: String, title: &str, theme: &Theme) -> impl IntoElement {
    let style = theme.text(TextRole::ShelfTitle);
    div()
        .id(SharedString::from(id))
        .role(gpui::Role::Heading)
        .aria_level(2)
        .aria_label(SharedString::from(title.to_owned()))
        .text_size(style.size)
        .line_height(style.line_height)
        .font_weight(style.weight)
        .text_color(style.color)
        .child(SharedString::from(title.to_owned()))
}

/// The cards of a shelf, in a row or in a grid.
fn cards<'a>(
    key: &'a str,
    shelf: &'a catalog::Shelf,
    scale: f32,
    choose: &'a OnChoose,
) -> impl Iterator<Item = AnyElement> + 'a {
    let count = shelf.cards.len();
    shelf.cards.iter().enumerate().map(move |(i, card)| {
        let artist = matches!(
            card.action,
            Some(CardAction::Show(EntityReference::Artist(_)))
        );
        // Music videos are drawn wide, in their own shape.
        let wide = matches!(&card.action, Some(CardAction::Play(track)) if track.is_video);
        let art = if wide {
            Size::VIDEO_CARD_WIDTH
        } else {
            Size::CARD
        };
        let mut view = Card::new(
            ElementId::NamedInteger(format!("{key}-card").into(), i as u64),
            card.title.clone(),
            cover(card.thumbnail.as_deref(), art, scale),
        )
        .round(artist)
        .position(i + 1, count);
        view = match &card.action {
            Some(CardAction::Play(_)) => view.badge(Icon::Play),
            Some(CardAction::Show(_)) => view.badge(Icon::Forward),
            None => view,
        };
        if wide {
            view = view.wide();
        }
        if !card.subtitle.is_empty() {
            view = view.subtitle(card.subtitle.clone());
        }
        // A row this build does not understand stays visible but inert.
        let Some(action) = card.action.clone() else {
            return view.into_any_element();
        };
        let menu = card_menu(&action, &card.title);
        let (press, title) = (choose.clone(), card.title.clone());
        view = view.on_click(move |_, window, cx| press(chosen(&action, &title), window, cx));
        with_menu(view, menu, choose).flex_none().into_any_element()
    })
}

/// A search result's shelf. Songs are a list down the page, as the Mac draws them. So are the
/// albums, artists and playlists of a chosen category: that page is one list which goes on for as
/// long as it is scrolled, and a sideways shelf would never let its end be reached.
fn found(
    index: usize,
    section: &catalog::Shelf,
    filtered: bool,
    showing: &Showing,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    let key = format!("shelf-{index}");
    let tracks = section.track_list();
    if tracks.is_none() && !filtered {
        return shelf(index, section, showing.insets, showing.scale, choose, theme);
    }
    div()
        .flex()
        .flex_col()
        .gap(Space::SHELF_TITLE_GAP)
        .pl(showing.insets.left)
        .pr(showing.insets.right)
        .child(heading(format!("{key}-title"), &section.title, theme))
        .map(|list| match tracks {
            Some(tracks) => {
                let tracks: Vec<_> = tracks.into_iter().enumerate().collect();
                list.child(rows(&key, &section.title, showing, &tracks, true, choose))
            }
            None => list.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(Space::CARD_GAP)
                    .gap_y(Space::GRID_ROW_GAP)
                    .children(cards(&key, section, showing.scale, choose)),
            ),
        })
        .into_any_element()
}

fn shelf(
    index: usize,
    shelf: &catalog::Shelf,
    insets: Insets,
    scale: f32,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    // Upstream can send two shelves with one id, and a repeated element id loses its scroll.
    let key = format!("shelf-{index}");
    if let Some(tracks) = shelf.is_list.then(|| shelf.track_list()).flatten() {
        return div()
            .flex()
            .flex_col()
            .gap(Space::SHELF_TITLE_GAP)
            .child(div().pl(insets.left).pr(insets.right).child(heading(
                format!("{key}-title"),
                &shelf.title,
                theme,
            )))
            .child(columns(&key, &shelf.title, &tracks, insets, scale, choose))
            .into_any_element();
    }
    let items = cards(&key, shelf, scale, choose);
    Shelf::new(SharedString::from(key.clone()), shelf.title.clone())
        .insets(insets.left, insets.right)
        .place(index)
        .items(items)
        .into_any_element()
}

/// One of a shelf's songs, without its length, as the Mac's columns leave it out.
fn pick(
    id: ElementId,
    track: &Track,
    at: (usize, usize),
    scale: f32,
    choose: &OnChoose,
) -> impl IntoElement {
    let opens = choose.clone();
    let (choose, song) = (choose.clone(), track.clone());
    let mut line = track.secondary_text();
    if track.explicit {
        line = if line.is_empty() {
            "Explicit".into()
        } else {
            format!("Explicit · {line}")
        };
    }
    let art = cover(
        track.thumbnail.as_deref(),
        Size::TRACK_COLUMN_ARTWORK,
        scale,
    );
    let row = ListRow::new(id, track.title.clone())
        .subtitle(line)
        .artwork(art, false)
        .position(at.0, at.1)
        .on_click(move |_, window, cx| choose(Choice::Station(Box::new(song.clone())), window, cx))
        .pick();
    with_menu(row, Kind::Song(Box::new(track.clone()), From::List), &opens)
}

/// Quick picks and the like: songs in columns of four that scroll sideways.
fn columns(
    key: &str,
    title: &str,
    tracks: &[Track],
    insets: Insets,
    scale: f32,
    choose: &OnChoose,
) -> impl IntoElement {
    let count = tracks.len();
    div()
        .id(SharedString::from(format!("{key}-columns")))
        .role(gpui::Role::List)
        .aria_label(SharedString::from(title.to_owned()))
        .flex()
        .gap(Space::GRID_COLUMN_GAP)
        // A row's fill reaches 8 past its artwork, which is what lines up with the title.
        .pl(insets.left - Space::S)
        .pr(insets.right)
        .py(Space::XS)
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .children(
            tracks
                .chunks(Size::TRACK_COLUMN_ROWS)
                .enumerate()
                .map(|(column, songs)| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(px(6.))
                        .w(Size::TRACK_COLUMN_WIDTH)
                        .children(songs.iter().enumerate().map(|(i, track)| {
                            let at = column * Size::TRACK_COLUMN_ROWS + i;
                            div()
                                .h(Size::TRACK_COLUMN_ROW)
                                .flex()
                                .flex_col()
                                .justify_center()
                                .child(pick(
                                    ElementId::NamedInteger(format!("{key}-row").into(), at as u64),
                                    track,
                                    (at + 1, count),
                                    scale,
                                    choose,
                                ))
                        }))
                }),
        )
}

/// How many tiles share a row, and how wide each is, in `width`.
fn tiles_in(width: Pixels) -> (usize, Pixels) {
    let count = ((width + Space::M) / (Size::TILE_MIN_WIDTH + Space::M))
        .floor()
        .max(1.);
    let each = (width + Space::M) / count - Space::M;
    (count as usize, each.min(Size::TILE_MAX_WIDTH))
}

/// Moods and genres have no pictures: a grid of tiles that wraps, not a shelf of blank covers.
fn categories(
    index: usize,
    shelf: &catalog::Shelf,
    insets: Insets,
    width: Pixels,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    let key = format!("shelf-{index}");
    let (_, each) = tiles_in(width - insets.left - insets.right);
    let tiles = shelf.cards.iter().enumerate().map(|(i, card)| {
        let mut tile = Tile::new(
            ElementId::NamedInteger(format!("{key}-tile").into(), i as u64),
            card.title.clone(),
        );
        if let Some([r, g, b]) = card.color.as_deref().and_then(catalog::category_color) {
            tile = tile.stripe(rgb(u32::from_be_bytes([0, r, g, b])).into());
        }
        if let Some(action) = card.action.clone() {
            let (choose, title) = (choose.clone(), card.title.clone());
            tile = tile.on_click(move |_, window, cx| choose(chosen(&action, &title), window, cx));
        }
        div().flex_none().w(each).child(tile)
    });
    div()
        .flex()
        .flex_col()
        .gap(Space::SHELF_TITLE_GAP)
        .pl(insets.left)
        .pr(insets.right)
        .child(heading(format!("{key}-title"), &shelf.title, theme))
        .child(div().flex().flex_wrap().gap(Space::M).children(tiles))
        .into_any_element()
}

fn page_more(choose: &OnChoose) -> impl IntoElement {
    let choose = choose.clone();
    IconButton::new("page-more", Icon::More, "More")
        .style(ButtonStyle::Glass)
        .size(Size::TRANSPORT)
        .on_click(move |event, window, cx| {
            let menu = Choice::Menu(Kind::Page, event.position(), false);
            choose(menu, window, cx)
        })
}

/// Finding and sorting, above a playlist's songs.
fn tools(field: &Entity<TextField>, order: &'static str, choose: &OnChoose) -> impl IntoElement {
    let choose = choose.clone();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(Space::M)
        .child(div().w(px(260.)).child(field.clone()))
        .child(
            Button::new("sort", format!("Sort: {order}"))
                .icon(Icon::Sort)
                .on_click(move |event, window, cx| {
                    let menu = Choice::Menu(Kind::Order, event.position(), false);
                    choose(menu, window, cx)
                }),
        )
}

/// The library's four lists, and a new playlist in the first of them.
fn sections_bar(section: Section, choose: &OnChoose) -> impl IntoElement {
    let (pick, new) = (choose.clone(), choose.clone());
    let selected = Section::ALL.iter().position(|one| *one == section);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(Space::M)
        .child(
            div().flex().child(
                Segmented::new(
                    "library-section",
                    "Library",
                    Section::ALL.iter().map(|one| one.label().into()).collect(),
                    selected.unwrap_or(0),
                )
                .on_select(move |index, window, cx| {
                    pick(Choice::Section(Section::ALL[index]), window, cx)
                }),
            ),
        )
        .when(section == Section::Playlists, |bar| {
            bar.child(
                Button::new("new-playlist", "New Playlist…")
                    .icon(Icon::Plus)
                    .on_click(move |_, window, cx| {
                        new(Choice::Ask(Ask::NewPlaylist(None)), window, cx)
                    }),
            )
        })
}

/// The top of an album or a playlist, as Music lays it out: a large cover, the title, who made
/// it, a line of facts that says "100+" while more rows are to come, then Shuffle and Play.
fn collection(showing: &Showing, kind: &str, choose: &OnChoose, theme: &Theme) -> AnyElement {
    let page = showing.page;
    let (left, right) = (
        showing.insets.left + Space::S,
        showing.insets.right + Space::XL,
    );
    // The side by side form needs its cover, the gap and room for a title.
    let stacked = showing.width - left - right < px(270. + 34. + 280.);
    let size = if stacked { Size::CARD } else { px(270.) };
    let lines = catalog::CollectionLines::new(&page.subtitle, kind);

    let title = theme.text(TextRole::CollectionTitle);
    let name = if page.title.is_empty() {
        kind.to_owned()
    } else {
        page.title.clone()
    };
    let mut facts = lines.facts;
    if let Some(mut count) = showing.count.clone() {
        if let Some(length) = catalog::total_length(&page.tracks).filter(|_| !showing.has_more) {
            count = format!("{count}, {length}");
        }
        facts.push(count);
    }
    let small = theme.text(TextRole::PageSubtitle);
    let byline = lines.byline.map(|maker| {
        let artist = page
            .tracks
            .iter()
            .find(|track| track.artist == maker)
            .and_then(|track| track.artist_id.clone());
        let line = div()
            .text_size(px(24.))
            .line_height(px(29.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.colors.accent)
            .truncate();
        match artist {
            Some(id) => {
                let (choose, name) = (choose.clone(), maker.clone());
                line.flex()
                    .child(TextLink::new("byline", maker, move |_, window, cx| {
                        let artist = EntityReference::Artist(id.clone());
                        choose(Choice::Open(artist, name.clone()), window, cx)
                    }))
            }
            None => line.child(maker),
        }
    });

    let (play, shuffle) = (choose.clone(), choose.clone());
    let queued = showing.queued;
    let sounding = showing.sounding();
    let actions = div()
        .flex()
        .items_center()
        .gap(Space::M)
        .pt(px(18.))
        .child(
            IconButton::new("page-shuffle", Icon::Shuffle, "Shuffle")
                .style(ButtonStyle::Glass)
                .size(Size::TRANSPORT)
                .on_click(move |_, window, cx| shuffle(Choice::ShufflePage, window, cx)),
        )
        .child(
            Button::new("page-play", if sounding { "Pause" } else { "Play" })
                .icon(if sounding { Icon::Pause } else { Icon::Play })
                .capsule(px(150.))
                .on_click(move |_, window, cx| play(play_or_pause(queued), window, cx)),
        )
        .children(showing.kept.map(|saved| {
            let save = choose.clone();
            let (icon, label) = if saved {
                (Icon::Check, "Remove from Library")
            } else {
                (Icon::Plus, "Save to Library")
            };
            IconButton::new("page-save", icon, label)
                .style(ButtonStyle::Glass)
                .size(Size::TRANSPORT)
                .disabled(showing.busy)
                .on_click(move |_, window, cx| save(Choice::Save(!saved), window, cx))
        }))
        .child(page_more(choose));

    let words = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .min_w_0()
        .max_w(px(760.))
        .when(!stacked, |words| words.flex_1())
        .child(
            div()
                .id("page-title")
                .role(gpui::Role::Heading)
                .aria_level(1)
                .aria_label(SharedString::from(name.clone()))
                .text_size(title.size)
                .line_height(title.line_height)
                .font_weight(title.weight)
                .text_color(title.color)
                .line_clamp(3)
                .child(name),
        )
        .children(byline)
        .child(
            div()
                .text_size(small.size)
                .line_height(small.line_height)
                .font_weight(FontWeight::MEDIUM)
                .text_color(small.color)
                .truncate()
                .child(facts.join(" · ")),
        )
        .child(actions);
    let art = div()
        .size(size)
        .flex_none()
        .rounded(px(10.))
        .shadow(vec![gpui::BoxShadow {
            color: gpui::black().opacity(0.22),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(18.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(picture(
            cover(page.cover(), size, showing.scale),
            (size, size),
            px(10.),
            theme,
        ));
    div()
        .pl(left)
        .pr(right)
        .pt(Space::S)
        .pb(Space::S)
        .flex()
        .when(stacked, |header| header.flex_col().gap(px(20.)))
        .when(!stacked, |header| header.items_end().gap(px(34.)))
        .child(art)
        .child(words)
        .into_any_element()
}

/// The name over an artist's picture, with About, Play and room for Subscribe.
pub fn artist(
    name: &str,
    showing: Option<&Showing>,
    height: Pixels,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    let hero = HeroHeader::new("hero", name.to_owned(), height);
    let header = showing.and_then(|showing| Some((showing, showing.page.artist.as_ref()?)));
    let Some((showing, header)) = header else {
        // The buttons' row stays empty, so the name does not move when they arrive.
        return hero.child(div().h(px(72.))).into_any_element();
    };
    let sounding = showing.sounding();
    let has_about = header.description.is_some() || header.subscribers.is_some();
    let empty = showing.page.tracks.is_empty() && !showing.queued;
    let (about, play) = (choose.clone(), choose.clone());
    let queued = showing.queued;
    let circle = |size: f32| {
        div()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
    };
    let glass = if theme.reduce_transparency {
        0.28
    } else {
        0.16
    };
    hero.when_some(header.audience.clone(), |hero, line| hero.subtitle(line))
        .child(
            circle(46.)
                .bg(gpui::white().opacity(glass))
                .border_1()
                .border_color(gpui::white().opacity(0.18))
                .child(
                    IconButton::new("about", Icon::Info, "About")
                        .size(px(44.))
                        .glyph_size(px(22.))
                        .disabled(!has_about)
                        .on_click(move |_, window, cx| about(Choice::About, window, cx)),
                ),
        )
        .child(
            circle(72.).bg(gpui::white()).child(themed(
                // Black on white, whatever the page is.
                Theme::new(false),
                IconButton::new(
                    "page-play",
                    if sounding { Icon::Pause } else { Icon::Play },
                    if sounding {
                        "Pause".to_owned()
                    } else {
                        format!("Play {name}")
                    },
                )
                .size(px(72.))
                .glyph_size(px(38.))
                .disabled(empty)
                .on_click(move |_, window, cx| play(play_or_pause(queued), window, cx)),
            )),
        )
        // Subscribe needs an account; without one its place has More, and Play stays in the middle.
        .child(
            circle(46.)
                .bg(gpui::white().opacity(glass))
                .border_1()
                .border_color(gpui::white().opacity(0.18))
                .map(|place| match showing.kept {
                    Some(on) => {
                        let subscribe = choose.clone();
                        let (icon, label) = if on {
                            (Icon::Check, "Unsubscribe")
                        } else {
                            (Icon::Plus, "Subscribe")
                        };
                        place.child(
                            IconButton::new("subscribe", icon, label)
                                .size(px(44.))
                                .glyph_size(px(22.))
                                .disabled(showing.busy)
                                .on_click(move |_, window, cx| {
                                    subscribe(Choice::Subscribe(!on), window, cx)
                                }),
                        )
                    }
                    None => {
                        let more = choose.clone();
                        place.child(
                            IconButton::new("page-more", Icon::More, "More")
                                .size(px(44.))
                                .glyph_size(px(22.))
                                .on_click(move |event, window, cx| {
                                    let menu = Choice::Menu(Kind::Page, event.position(), false);
                                    more(menu, window, cx)
                                }),
                        )
                    }
                }),
        )
        .into_any_element()
}

/// What About says: the artist's name, their numbers, and YouTube Music's own words.
pub fn about(page: &PageView, height: Pixels, theme: &Theme) -> impl IntoElement {
    let header = page.artist.clone().unwrap_or_default();
    let facts: Vec<String> = header
        .audience
        .into_iter()
        .chain(
            header
                .subscribers
                .map(|count| format!("{count} subscribers")),
        )
        .collect();
    let line = theme.text(TextRole::Body);
    div()
        .id("about-text")
        .relative()
        .w(px(420.))
        .max_h(height)
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .p(Space::S)
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(line.size)
        .line_height(px(18.))
        .text_color(theme.colors.text_primary)
        .child(
            div()
                .text_size(px(17.))
                .line_height(px(22.))
                .font_weight(FontWeight::BOLD)
                .child(page.title.clone()),
        )
        .when(!facts.is_empty(), |about| {
            about.child(
                div()
                    .text_color(theme.colors.text_secondary)
                    .child(facts.join(" · ")),
            )
        })
        .children(header.description)
}

pub fn loaded(showing: &Showing, choose: &OnChoose, theme: &Theme) -> Vec<AnyElement> {
    let (page, insets, width, scale) = (showing.page, showing.insets, showing.width, showing.scale);
    let mut sections = Vec::new();
    if let Place::Library(section) = showing.place {
        // One grid down the page, which goes on for as long as it is scrolled.
        return vec![div()
            .pl(insets.left)
            .pr(insets.right)
            .flex()
            .flex_col()
            .gap(Space::XL)
            .child(sections_bar(*section, choose))
            .children(page.shelves.first().map(|shelf| {
                let grid = div()
                    .flex()
                    .flex_wrap()
                    .gap_x(Space::CARD_GAP)
                    .gap_y(Space::GRID_ROW_GAP)
                    .children(cards("library", shelf, scale, choose));
                arrive("library-grid", ARRIVAL_ITEM_RISE, grid)
            }))
            .into_any_element()];
    }
    let tracks = showing.rows;
    let kind = match showing.place {
        Place::Entity {
            entity: EntityReference::Album(_),
            ..
        } => Some("Album"),
        Place::Entity {
            entity: EntityReference::Playlist(_),
            ..
        } => Some("Playlist"),
        _ => None,
    };
    if !page.tracks.is_empty() {
        if let Some(kind) = kind {
            let top = collection(showing, kind, choose, theme);
            sections.push(arrive("collection", ARRIVAL_HEADING_RISE, top).into_any_element());
        }
        let secondary = theme.text(TextRole::Secondary);
        let count = showing.count.clone().filter(|_| kind.is_none());
        let list = div()
            .flex()
            .flex_col()
            .gap(Space::S)
            .pl(insets.left)
            .pr(insets.right)
            .map(|list| {
                if page.artist.is_some() {
                    list.child(heading("top-songs".into(), "Top Songs", theme))
                } else {
                    list.when_some(count, |list, count| {
                        list.child(
                            div()
                                .text_size(secondary.size)
                                .text_color(secondary.color)
                                .child(count),
                        )
                    })
                }
            })
            .children(
                showing
                    .find
                    .map(|(field, order)| tools(field, order, choose)),
            )
            .when(tracks.is_empty(), |list| {
                list.child(
                    div()
                        .py(Space::XL)
                        .text_color(secondary.color)
                        .child("No songs here match that."),
                )
            })
            .child(rows("tracks", &page.title, showing, tracks, false, choose))
            .when_some(page.all_tracks_id.clone(), |list, id| {
                let (choose, title) = (choose.clone(), page.title.clone());
                list.child(
                    div().flex().pt(Space::S).child(
                        Button::new("show-all", "Show all")
                            .capsule(px(96.))
                            .on_click(move |_, window, cx| {
                                let all = EntityReference::Playlist(id.clone());
                                choose(Choice::Open(all, title.clone()), window, cx)
                            }),
                    ),
                )
            });
        sections.push(
            arrive("songs", ARRIVAL_ITEM_RISE, list)
                .nth(1)
                .into_any_element(),
        );
    }
    for (i, section) in page.listed_shelves().iter().enumerate() {
        let all_categories = !section.cards.is_empty()
            && section.cards.iter().all(|card| {
                matches!(
                    card.action,
                    Some(CardAction::Show(EntityReference::Category(_)))
                )
            });
        let rises = |section| {
            arrive(("section", i), ARRIVAL_ITEM_RISE, section)
                .nth(i)
                .into_any_element()
        };
        sections.push(if all_categories {
            rises(categories(i, section, insets, width, choose, theme))
        } else if let Place::Search { filter, .. } = showing.place {
            let filtered = *filter != SearchFilter::All;
            rises(found(i, section, filtered, showing, choose, theme))
        } else {
            shelf(i, section, insets, scale, choose, theme)
        });
    }
    sections
}

/// Placeholders in the shape of what is coming.
pub fn loading(place: Option<&Place>, insets: Insets) -> Vec<AnyElement> {
    let entity = match place {
        Some(Place::Entity { entity, .. }) => Some(entity),
        _ => None,
    };
    let list = |count: usize| {
        div()
            .pl(insets.left)
            .pr(insets.right)
            .flex()
            .flex_col()
            .gap(Space::S)
            .children((0..count).map(|i| Skeleton::row().id(("loading-row", i as u64))))
            .into_any_element()
    };
    match entity {
        Some(EntityReference::Album(_) | EntityReference::Playlist(_)) => vec![
            div()
                .pl(insets.left + Space::S)
                .flex()
                .items_end()
                .gap(px(34.))
                .child(Skeleton::cover(px(270.)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::M)
                        .child(Skeleton::text(px(260.)).id("loading-title"))
                        .child(Skeleton::text(px(160.)).id("loading-byline")),
                )
                .into_any_element(),
            list(8),
        ],
        Some(EntityReference::Artist(_)) => vec![list(6)],
        None if matches!(place, Some(Place::Search { .. })) => vec![list(9)],
        _ => (0..3)
            .map(|i| {
                div()
                    .pl(insets.left)
                    .overflow_hidden()
                    .child(Skeleton::shelf(8).id(("loading", i as u64)))
                    .into_any_element()
            })
            .collect(),
    }
}

/// A page with nothing to show, and what to do about it.
pub fn message(
    title: SharedString,
    detail: SharedString,
    action: Option<AnyElement>,
    insets: Insets,
    theme: &Theme,
) -> AnyElement {
    let (large, small) = (theme.text(TextRole::ShelfTitle), theme.text(TextRole::Body));
    div()
        .id("page-message")
        .role(gpui::Role::Status)
        .aria_label(title.clone())
        .aria_description(detail.clone())
        .pl(insets.left)
        .pr(insets.right)
        .pt(px(80.))
        .flex()
        .flex_col()
        .items_center()
        .gap(Space::M)
        .child(
            div()
                .text_size(large.size)
                .font_weight(large.weight)
                .text_color(large.color)
                .child(title),
        )
        .child(
            div()
                .text_size(small.size)
                .text_color(theme.colors.text_secondary)
                .child(detail),
        )
        .children(action)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_fill_the_width_between_their_limits() {
        assert_eq!(tiles_in(px(1000.)).0, 5);
        for width in [200., 380., 552., 900., 1400.] {
            let (count, each) = tiles_in(px(width));
            assert!(each >= Size::TILE_MIN_WIDTH && each <= Size::TILE_MAX_WIDTH);
            let used = each * count as f32 + Space::M * (count - 1) as f32;
            assert!(used <= px(width + 0.5), "{count} tiles overflow {width}");
        }
    }

    #[test]
    fn a_picture_from_an_unknown_host_is_never_requested() {
        assert!(matches!(
            cover(Some("https://example.test/a.jpg"), Size::CARD, 2.),
            Artwork::Empty
        ));
        assert!(matches!(cover(None, Size::CARD, 2.), Artwork::Empty));
        assert!(matches!(
            cover(
                Some("https://lh3.googleusercontent.com/a=w60-h60"),
                Size::CARD,
                2.
            ),
            Artwork::Image(_)
        ));
    }
}
