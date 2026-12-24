//! A catalog page: Home and the sidebar's others, an album, a playlist, an artist or a category,
//! drawn from the `PageView` in `ShellState`. The page is as wide as the window and scrolls beneath the sidebar
//! and the player; `Insets` says how much of it they cover.

use std::ops::Range;
use std::rc::Rc;

use goosic_gpui::state::{Place, Section};
use goosic_gpui_kit::decor::{HeroHeader, Skeleton};
use goosic_gpui_kit::motion::arrive;
use goosic_gpui_kit::sight::{span, Built};
use goosic_gpui_kit::tokens::{ARRIVAL_HEADING_RISE, ARRIVAL_ITEM_RISE};
use goosic_gpui_kit::{
    picture, themed, Artwork, Button, ButtonStyle, Card, Glass, Icon, IconButton, Lead, ListRow,
    Segmented, Shelf, Sight, Size, Space, TextField, TextLink, TextRole, Theme, Tile, TrackRow,
};
use goosic_shell_support::catalog::{self, CardAction, PageView, Track};
use goosic_shell_support::navigation::{EntityReference, SearchFilter};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, ElementId, Entity, FontWeight, Pixels, Point,
    ScrollHandle, SharedString, Window,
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
    #[cfg(not(target_os = "macos"))]
    Quit,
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
    /// The page's songs, and which of them are shown, as they are ordered and searched.
    pub tracks: &'a [Track],
    pub rows: &'a [usize],
    /// Which of the page is near enough to the window to build.
    pub sight: &'a Sight,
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
    (tracks, order): (&[Track], &[usize]),
    station: bool,
    choose: &OnChoose,
    theme: &Theme,
) -> impl IntoElement {
    let count = order.len();
    let entity = match showing.place {
        Place::Entity { entity, .. } => Some(entity),
        _ => None,
    };
    let numbered = matches!(entity, Some(EntityReference::Album(_)));
    let albums = matches!(entity, Some(EntityReference::Playlist(_)));
    let step = TrackRow::height(numbered, theme);
    let built = showing.sight.lines(key, count, step);
    let (above, below) = (built.start, count - built.end);
    let room = move |lines: usize| (lines > 0).then(|| div().flex_none().h(step * lines as f32));
    let watch = showing
        .sight
        .watch(key, Built::Lines(built.clone(), count, step));
    div()
        .id(SharedString::from(key.to_owned()))
        .role(gpui::Role::List)
        .aria_label(SharedString::from(title.to_owned()))
        .relative()
        .flex()
        .flex_col()
        .child(watch)
        .children(room(above))
        .children(built.map(|i| {
            let (place, track) = (order[i], &tracks[order[i]]);
            let menu = Kind::Song(
                Box::new(track.clone()),
                if station {
                    From::List
                } else {
                    From::Row { shown: i, place }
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
        .children(room(below))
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

/// Music videos are drawn wide, in their own shape.
fn is_wide(card: &catalog::Card) -> bool {
    matches!(&card.action, Some(CardAction::Play(track)) if track.is_video)
}

/// Every card of a shelf is given room for a subtitle if any has one.
fn card_height(shelf: &catalog::Shelf, theme: &Theme) -> Pixels {
    let subtitle = shelf.cards.iter().any(|card| !card.subtitle.is_empty());
    Card::height(subtitle, theme)
}

/// The `built` cards of a shelf, in a row or in a grid.
fn cards<'a>(
    key: &'a str,
    shelf: &'a catalog::Shelf,
    built: Range<usize>,
    scale: f32,
    choose: &'a OnChoose,
) -> impl Iterator<Item = AnyElement> + 'a {
    let count = shelf.cards.len();
    built.map(move |i| {
        let card = &shelf.cards[i];
        let artist = matches!(
            card.action,
            Some(CardAction::Show(EntityReference::Artist(_)))
        );
        let wide = is_wide(card);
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

fn grid_columns(width: Pixels) -> usize {
    ((width + Space::GRID_COLUMN_GAP) / (Size::CARD + Space::GRID_COLUMN_GAP)).max(1.) as usize
}

/// Cards in a grid down the page, of which only the lines near the window are built.
fn grid(
    key: &str,
    shelf: &catalog::Shelf,
    showing: &Showing,
    choose: &OnChoose,
    theme: &Theme,
) -> impl IntoElement {
    let count = shelf.cards.len();
    let width = showing.width - showing.insets.left - showing.insets.right;
    let step = card_height(shelf, theme) + Space::GRID_ROW_GAP;
    let wraps = div()
        .relative()
        .flex()
        .flex_wrap()
        .gap_x(Space::GRID_COLUMN_GAP)
        .gap_y(Space::GRID_ROW_GAP);
    // Lines of one width can be counted without being laid out.
    if shelf.cards.iter().any(is_wide) {
        return wraps.children(cards(key, shelf, 0..count, showing.scale, choose));
    }
    let across = grid_columns(width);
    let lines = count.div_ceil(across);
    let built = showing.sight.lines(key, lines, step);
    let (above, below) = (built.start, lines - built.end);
    let room = move |lines: usize| {
        let height = step * lines as f32 - Space::GRID_ROW_GAP;
        (lines > 0).then(|| div().flex_none().w_full().h(height))
    };
    let watch = showing
        .sight
        .watch(key, Built::Lines(built.clone(), lines, step));
    let shown = built.start * across..(built.end * across).min(count);
    let height = step - Space::GRID_ROW_GAP;
    wraps
        .child(watch)
        .children(room(above))
        .children(
            cards(key, shelf, shown, showing.scale, choose).map(|card| div().h(height).child(card)),
        )
        .children(room(below))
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
        return shelf(index, section, showing, choose, theme);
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
                let order: Vec<_> = (0..tracks.len()).collect();
                let songs = (&tracks[..], &order[..]);
                list.child(rows(
                    &key,
                    &section.title,
                    showing,
                    songs,
                    true,
                    choose,
                    theme,
                ))
            }
            None => list.child(grid(&key, section, showing, choose, theme)),
        })
        .into_any_element()
}

fn shelf(
    index: usize,
    shelf: &catalog::Shelf,
    showing: &Showing,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    let (insets, scale, sight) = (showing.insets, showing.scale, showing.sight);
    // Upstream can send two shelves with one id, and a repeated element id loses its scroll.
    let key = format!("shelf-{index}");
    let near = sight.near(&key, index < OPENS_ON);
    let handle = sight.shelf(&key);
    let place = |section: AnyElement| {
        div()
            .relative()
            .child(sight.watch(&key, if near { Built::Whole } else { Built::Nothing }))
            .child(section)
            .into_any_element()
    };
    if shelf.is_list && !near {
        let line = theme.text(TextRole::ShelfTitle).line_height;
        let lines = shelf.cards.len().min(Size::TRACK_COLUMN_ROWS) as f32;
        let column = Size::TRACK_COLUMN_ROW * lines + PICK_GAP * (lines - 1.);
        let height = line + Space::SHELF_TITLE_GAP + column + Space::XS * 2.;
        let height = sight.height(&key).unwrap_or(height);
        return place(div().h(height).into_any_element());
    }
    if let Some(tracks) = shelf.is_list.then(|| shelf.track_list()).flatten() {
        let section = div()
            .flex()
            .flex_col()
            .gap(Space::SHELF_TITLE_GAP)
            .child(div().pl(insets.left).pr(insets.right).child(heading(
                format!("{key}-title"),
                &shelf.title,
                theme,
            )))
            .child(columns(
                &key,
                &shelf.title,
                &tracks,
                &handle,
                showing,
                choose,
            ))
            .into_any_element();
        return place(section);
    }
    let count = shelf.cards.len();
    let card = card_height(shelf, theme);
    let section = Shelf::new(SharedString::from(key.clone()), shelf.title.clone())
        .insets(insets.left, insets.right)
        .place(index)
        .track(handle.clone());
    if !near {
        let height = sight.height(&key);
        let height = height.unwrap_or_else(|| Shelf::height(card, theme));
        return place(section.resting(height).into_any_element());
    }
    let wide = shelf.cards.iter().filter(|card| is_wide(card)).count();
    let step = Space::CARD_GAP
        + if wide == 0 {
            Size::CARD
        } else {
            Size::VIDEO_CARD_WIDTH
        };
    // One of both shapes is short, and built whole.
    let built = if wide == 0 || wide == count {
        across(&handle, insets, showing.width, count, step)
    } else {
        0..count
    };
    let (before, after) = (step * built.start as f32, step * (count - built.end) as f32);
    let items = cards(&key, shelf, built, scale, choose);
    place(
        section
            .items(items)
            .unbuilt(before, after, card)
            .into_any_element(),
    )
}

/// How many sections a window can open on, before any of them has been measured.
const OPENS_ON: usize = 4;

/// Which of a shelf's cards are in the window, or are the next either way.
fn across(
    handle: &ScrollHandle,
    insets: Insets,
    width: Pixels,
    count: usize,
    step: Pixels,
) -> Range<usize> {
    let from = -handle.offset().x - insets.left - step;
    span(from, width + step * 2., count, step)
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
    handle: &ScrollHandle,
    showing: &Showing,
    choose: &OnChoose,
) -> impl IntoElement {
    let (insets, scale) = (showing.insets, showing.scale);
    let count = tracks.len();
    let step = Size::TRACK_COLUMN_WIDTH + Space::GRID_COLUMN_GAP;
    let all = count.div_ceil(Size::TRACK_COLUMN_ROWS);
    let built = across(handle, insets, showing.width, all, step);
    let room = move |columns: usize| {
        let width = step * columns as f32 - Space::GRID_COLUMN_GAP;
        (columns > 0).then(|| div().flex_none().w(width))
    };
    let (before, after) = (built.start, all - built.end);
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
        .track_scroll(handle)
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .children(room(before))
        .children(
            tracks
                .chunks(Size::TRACK_COLUMN_ROWS)
                .enumerate()
                .skip(built.start)
                .take(built.len())
                .map(|(column, songs)| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(PICK_GAP)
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
        .children(room(after))
}

/// Between a column's songs.
const PICK_GAP: Pixels = px(6.);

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

fn collection_kind(place: &Place) -> Option<&'static str> {
    match place {
        Place::Entity {
            entity: EntityReference::Album(_),
            ..
        } => Some("Album"),
        Place::Entity {
            entity: EntityReference::Playlist(_),
            ..
        } => Some("Playlist"),
        _ => None,
    }
}

/// A successful empty collection still has an identity and management actions. The Library
/// likewise owns its selector even when the current section has no cards.
pub fn show_empty_or_populated(place: &Place, page: &PageView) -> bool {
    matches!(place, Place::Library(_)) || collection_kind(place).is_some() || !page.is_empty()
}

fn collection_title(place: &Place, page_title: &str, kind: &str) -> String {
    if !page_title.is_empty() {
        return page_title.to_owned();
    }
    match place {
        Place::Entity { title, .. } if !title.is_empty() => title.clone(),
        _ => kind.to_owned(),
    }
}

fn collection_geometry(width: Pixels, insets: Insets) -> (Pixels, Pixels, bool, Pixels) {
    let left = insets.left + Space::S;
    let right = insets.right + Space::XL;
    let stacked = width - left - right < px(270. + 34. + 280.);
    let size = if stacked { Size::CARD } else { px(270.) };
    (left, right, stacked, size)
}

/// The top of an album or a playlist, as Music lays it out: a large cover, the title, who made
/// it, a line of facts that says "100+" while more rows are to come, then Shuffle and Play.
fn collection(showing: &Showing, kind: &str, choose: &OnChoose, theme: &Theme) -> AnyElement {
    let page = showing.page;
    let (left, right, stacked, size) = collection_geometry(showing.width, showing.insets);
    let lines = catalog::CollectionLines::new(&page.subtitle, kind);

    let title = theme.text(TextRole::CollectionTitle);
    let name = collection_title(showing.place, &page.title, kind);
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
    let empty = showing.rows.is_empty();
    let actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(Space::M)
        .pt(px(18.))
        .child(
            IconButton::new("page-shuffle", Icon::Shuffle, "Shuffle")
                .style(ButtonStyle::Glass)
                .size(Size::TRANSPORT)
                .disabled(empty)
                .on_click(move |_, window, cx| shuffle(Choice::ShufflePage, window, cx)),
        )
        .child(
            Button::new("page-play", if sounding { "Pause" } else { "Play" })
                .icon(if sounding { Icon::Pause } else { Icon::Play })
                .capsule(px(150.))
                .disabled(empty && !queued)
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
    // The artist's coloured backdrop needs opaque controls when transparency is disabled.
    let glass = if theme.reduce_transparency || theme.increase_contrast {
        theme.colors.glass_solid
    } else if theme.performance {
        theme
            .colors
            .glass_solid
            .opacity(Glass::Control.plain_opacity())
    } else {
        gpui::white().opacity(0.16)
    };
    let rim = if theme.increase_contrast {
        gpui::white().opacity(0.8)
    } else {
        gpui::white().opacity(0.18)
    };
    hero.when_some(header.audience.clone(), |hero, line| hero.subtitle(line))
        .child(
            circle(46.).bg(glass).border_1().border_color(rim).child(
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
                theme.with_appearance(false),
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
                .bg(glass)
                .border_1()
                .border_color(rim)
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
    let (page, insets, width) = (showing.page, showing.insets, showing.width);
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
            .children(
                page.shelves
                    .first()
                    .filter(|shelf| !shelf.cards.is_empty())
                    .map(|shelf| {
                        let grid = grid("library", shelf, showing, choose, theme);
                        arrive("library-grid", ARRIVAL_ITEM_RISE, grid)
                    }),
            )
            .when(
                !showing.has_more
                    && page
                        .shelves
                        .first()
                        .is_none_or(|shelf| shelf.cards.is_empty()),
                |body| {
                    body.child(message(
                        format!("No {} yet", section.label().to_lowercase()).into(),
                        match section {
                            Section::Playlists => "Create a playlist or save one to your library.",
                            Section::Albums => "Save an album to see it here.",
                            Section::Artists => "Save music from artists to see them here.",
                            Section::Subscriptions => "Subscribe to an artist to see them here.",
                        }
                        .into(),
                        None,
                        Insets {
                            left: px(0.),
                            right: px(0.),
                        },
                        theme,
                    ))
                },
            )
            .into_any_element()];
    }
    let kind = collection_kind(showing.place);
    if let Some(kind) = kind {
        let top = collection(showing, kind, choose, theme);
        sections.push(arrive("collection", ARRIVAL_HEADING_RISE, top).into_any_element());
        if showing.tracks.is_empty() && !showing.has_more {
            sections.push(message(
                "No songs yet".into(),
                if showing.place.is_liked_music() {
                    "Music you like will appear here."
                } else if kind == "Playlist" {
                    "This playlist has no songs."
                } else {
                    "This album has no songs to show."
                }
                .into(),
                None,
                insets,
                theme,
            ));
        }
    }
    if !page.tracks.is_empty() {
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
            .when(showing.rows.is_empty(), |list| {
                list.child(
                    div()
                        .py(Space::XL)
                        .text_color(secondary.color)
                        .child("No songs here match that."),
                )
            })
            .child(rows(
                "tracks",
                &page.title,
                showing,
                (showing.tracks, showing.rows),
                false,
                choose,
                theme,
            ))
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
            shelf(i, section, showing, choose, theme)
        });
    }
    sections
}

/// Placeholders in the shape of what is coming.
pub fn loading(place: Option<&Place>, insets: Insets, width: Pixels) -> Vec<AnyElement> {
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
    let grid_placeholder = || {
        div()
            .pl(insets.left)
            .pr(insets.right)
            .flex()
            .flex_wrap()
            .gap_x(Space::GRID_COLUMN_GAP)
            .gap_y(Space::GRID_ROW_GAP)
            .children(
                (0..grid_columns(width - insets.left - insets.right) * 3)
                    .map(|i| Skeleton::card().id(("loading-card", i as u64))),
            )
            .into_any_element()
    };
    match entity {
        Some(EntityReference::Album(_) | EntityReference::Playlist(_)) => {
            let (left, right, stacked, size) = collection_geometry(width, insets);
            vec![
                div()
                    .pl(left)
                    .pr(right)
                    .pt(Space::S)
                    .pb(Space::S)
                    .flex()
                    .when(stacked, |header| header.flex_col().gap(px(20.)))
                    .when(!stacked, |header| header.items_end().gap(px(34.)))
                    .child(Skeleton::cover(size))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(Space::M)
                            .child(Skeleton::text(px(260.)).id("loading-title"))
                            .child(Skeleton::text(px(160.)).id("loading-byline"))
                            .child(Skeleton::text(px(188.)).id("loading-facts"))
                            .child(Skeleton::text(px(150.)).id("loading-actions")),
                    )
                    .into_any_element(),
                list(8),
            ]
        }
        Some(EntityReference::Artist(_)) => vec![list(6)],
        None if matches!(
            place,
            Some(Place::Search {
                filter: SearchFilter::Albums | SearchFilter::Artists | SearchFilter::Playlists,
                ..
            })
        ) =>
        {
            vec![grid_placeholder()]
        }
        None if matches!(place, Some(Place::Search { .. })) => vec![list(9)],
        None if matches!(place, Some(Place::Library(_))) => vec![
            div()
                .pl(insets.left)
                .pr(insets.right)
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(Space::M)
                .min_h(Size::CONTROL_HEIGHT)
                .child(Skeleton::text(px(260.)).id("loading-library-selector"))
                .when(
                    matches!(place, Some(Place::Library(Section::Playlists))),
                    |bar| bar.child(Skeleton::text(px(90.)).id("loading-new-playlist")),
                )
                .into_any_element(),
            grid_placeholder(),
        ],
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
    fn empty_collections_and_library_keep_their_template() {
        let empty = PageView {
            id: "fixture".into(),
            title: "Empty".into(),
            subtitle: String::new(),
            shelves: Vec::new(),
            tracks: Vec::new(),
            all_tracks_id: None,
            truncated: false,
            artist: None,
            thumbnail: None,
        };
        for entity in [
            EntityReference::Album("album".into()),
            EntityReference::Playlist("playlist".into()),
        ] {
            assert!(show_empty_or_populated(
                &Place::Entity {
                    entity,
                    title: "Empty".into()
                },
                &empty
            ));
        }
        assert!(show_empty_or_populated(
            &Place::Library(Section::Playlists),
            &empty
        ));
        assert!(!show_empty_or_populated(
            &Place::Search {
                query: "nothing".into(),
                filter: SearchFilter::All
            },
            &empty
        ));
    }

    #[test]
    fn a_collection_without_a_returned_title_uses_the_route_title() {
        let place = Place::Entity {
            entity: EntityReference::Playlist("fixture".into()),
            title: "Empty playlist".into(),
        };
        assert_eq!(collection_title(&place, "", "Playlist"), "Empty playlist");
        assert_eq!(collection_title(&place, "Renamed", "Playlist"), "Renamed");
    }

    #[test]
    fn collection_geometry_is_shared_at_narrow_and_wide_widths() {
        let insets = Insets {
            left: px(84.),
            right: px(24.),
        };
        assert_eq!(collection_geometry(px(552.), insets).2, true);
        assert_eq!(collection_geometry(px(552.), insets).3, px(158.));
        assert_eq!(collection_geometry(px(1200.), insets).2, false);
        assert_eq!(collection_geometry(px(1200.), insets).3, px(270.));
    }

    #[test]
    fn grid_columns_use_the_same_eighteen_point_gap_as_wrapping() {
        assert_eq!(grid_columns(px(333.)), 1);
        assert_eq!(grid_columns(px(334.)), 2);
        assert_eq!(grid_columns(px(510.)), 3);
    }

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
