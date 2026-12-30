//! A catalog page: Home and the sidebar's others, an album, a playlist, an artist or a category,
//! drawn from the `PageView` in `ShellState`. The page is as wide as the window and scrolls beneath the sidebar
//! and the player; `Insets` says how much of it they cover.

use std::ops::Range;
use std::rc::Rc;

use goosic_gpui::state::{Place, Section, ShellState};
use goosic_gpui_kit::decor::{HeroHeader, Skeleton};
use goosic_gpui_kit::motion::arrive;
use goosic_gpui_kit::sight::{span, Built};
use goosic_gpui_kit::tokens::{ARRIVAL_HEADING_RISE, ARRIVAL_ITEM_RISE, TAB_RISE};
use goosic_gpui_kit::{
    picture, themed, Artwork, Button, ButtonStyle, Card, Glass, Icon, IconButton, Lead, ListRow,
    Origin, Segmented, Shelf, Sight, Size, Space, Spot, TextField, TextLink, TextRole, Theme, Tile,
    TrackRow, UNAVAILABLE_OPACITY,
};
use goosic_shell_support::catalog::{self, CardAction, PageView, Track};
use goosic_shell_support::listen_later::{Item, ListenLater};
use goosic_shell_support::navigation::{EntityReference, SearchFilter};
use goosic_shell_support::sidebar_pins::PinScope;
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, ElementId, Entity, FontWeight, Pixels, ScrollHandle,
    SharedString, Window,
};

use crate::artwork::{pixels_for, sized_artwork_url, track_picture};
use crate::bleed::Bleed;
use crate::carry::{carries, Carried};
use crate::dialog::Ask;
use crate::menus::{with_menu, From, Kind};
use crate::page_art;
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
    Row(DrawnSong),
    PlayPage,
    ShufflePage,
    /// Pause or resume the page's own list, which is playing already.
    Toggle,
    About,
    /// A menu at a point, which is its lower corner when it opens upwards, and what it comes out of.
    Menu(Kind, Spot, bool),
    Ask(Ask),
    /// One of the library's lists.
    Section(Section),
    ClearLibraryFind,
    /// Sort only the loaded cards in this specific Library view.
    /// Whether the Library is by title, rather than as the service has it.
    LibraryByTitle(bool),
    Save(bool),
    /// Keeps something in Listen Later, or takes it out.
    Later(Box<Item>),
    Subscribe(bool),
    /// Shows or hides the panel beside the page.
    Lyrics,
    UpNext,
    FullPlayer,
    MiniPlayer,
    /// The mini player as large as this form of it asks for.
    MiniForm(crate::mini_player::Form),
    ShowMain,
    Settings,
    /// Home, with the bar that adjusts what is behind the pages.
    Background,
    #[cfg(not(target_os = "macos"))]
    Quit,
    Shortcut(Shortcut),
}

/// A direct play action belongs to the rendered source occurrence, not the displayed
/// index (which changes when the listener sorts or filters the page).
#[derive(Clone)]
pub struct DrawnSong {
    route: SharedString,
    owner: Option<Rc<PinScope>>,
    revision: u64,
    place: usize,
    entry: Option<String>,
    track: Box<Track>,
}

impl DrawnSong {
    pub fn play(&self, state: &mut ShellState) {
        let exact = (|| {
            if state.route.as_str() != &*self.route
                || state.loading().is_some()
                || state.failed().is_some()
                || state.changing_account()
                || (self.owner.is_none() && self.revision != state.row_revision())
                || state.sidebar_pin_scope().as_ref() != self.owner.as_deref()
            {
                return None;
            }
            let place = if let Some(entry) = self.entry.as_deref() {
                let mut matches = state
                    .row_entries()
                    .iter()
                    .enumerate()
                    .filter(|(_, id)| id.as_deref() == Some(entry));
                let (place, _) = matches.next()?;
                if matches.next().is_some() {
                    return None; // A contradictory entry list cannot identify one occurrence.
                }
                place
            } else {
                // Without an authoritative entry ID, only an unchanged source list proves
                // this occurrence. A new page or an in-place edit invalidates the old action.
                if self.revision != state.row_revision()
                    || state
                        .row_entries()
                        .get(self.place)
                        .is_some_and(Option::is_some)
                {
                    return None;
                }
                self.place
            };
            let row = state.page_row(place, &self.track)?;
            if state.place_of(&row) != Some(place) {
                return None;
            }
            let (tracks, order) = state.listed_view();
            if tracks.get(place).is_none()
                || order.as_ref().is_some_and(|rows| !rows.contains(&place))
            {
                return None; // Do not fall back to another copy hidden/shown by Find.
            }
            Some(row)
        })();
        if let Some(row) = exact {
            state.play_row(&row);
        } else {
            state.say(format!(
                "The list changed. Choose “{}” again.",
                self.track.title
            ));
        }
    }
}

pub type OnChoose = Rc<dyn Fn(Choice, &mut Window, &mut App)>;

fn chosen(action: &CardAction, title: &str) -> Choice {
    match action {
        CardAction::Play(track) => Choice::Station(track.clone()),
        CardAction::Show(entity) => Choice::Open(entity.clone(), title.to_owned()),
    }
}

pub struct LibraryTools<'a> {
    pub field: &'a Entity<TextField>,
    pub query: &'a str,
    pub sorted: Option<Rc<[usize]>>,
    /// Cached original positions for the current query and order, if either is active.
    pub positions: Option<Rc<[usize]>>,
    /// The rest of the section is being read, so that all of it is sorted.
    pub sorting: bool,
}

/// A page and what the player is doing with it.
pub struct Showing<'a> {
    pub place: &'a Place,
    pub page: &'a PageView,
    /// The page's songs, and which of them are shown, as they are ordered and searched.
    pub tracks: &'a [Track],
    /// None means the tracks' natural order, not an empty result.
    pub rows: Option<&'a [usize]>,
    pub row_entries: &'a [Option<String>],
    pub row_revision: u64,
    pub route: &'a str,
    /// Read-only map of the complete (or explicitly partial) album.
    /// Which of the page is near enough to the window to build.
    pub sight: &'a Sight,
    /// Whose taste this page can be shared as, on Liked Music.
    pub taste: Option<uuid::Uuid>,
    /// Whether the playlist is saved, or the artist subscribed to; nothing when neither can be.
    pub kept: Option<bool>,
    /// That is being changed.
    pub busy: bool,
    /// What is kept in Listen Later.
    pub later: &'a ListenLater,
    /// This section’s local-only view; separate from both Search and playlist rows.
    pub library_tools: Option<LibraryTools<'a>>,
    pub pin_context: Option<Rc<crate::menus::PinContext>>,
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
    /// The cover with no frame, for a page over its colours (`page_art`).
    pub art: Option<&'a Bleed>,
}

impl Showing<'_> {
    fn row_count(&self) -> usize {
        self.rows.map_or(self.tracks.len(), <[usize]>::len)
    }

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
fn card_menu(
    action: &CardAction,
    title: &str,
    picture: Option<&str>,
    pin_context: Option<&Rc<crate::menus::PinContext>>,
) -> Kind {
    match action {
        CardAction::Play(track) => Kind::Song(track.clone(), From::List),
        CardAction::Show(entity) => {
            match pin_context
                .and_then(|context| crate::menus::PublicPinTarget::card(context, entity, title))
            {
                Some(pin) => {
                    Kind::PublicCard(entity.clone(), title.to_owned(), pin.pictured(picture))
                }
                None => Kind::Card(entity.clone(), title.to_owned()),
            }
        }
    }
}

/// A cover at the size it is drawn. A picture the shared rule does not allow is a neutral tile.
pub fn cover(url: Option<&str>, size: Pixels, scale: f32) -> Artwork {
    url.and_then(|url| sized_artwork_url(url, pixels_for(size.into(), scale)))
        .map_or(Artwork::Empty, |url| Artwork::Image(url.into()))
}

/// The same fixed slot for a playable track, with a contain fit only for a video or
/// an explicitly rectangular/frame source. Never substitute a different cover.
pub(crate) fn track_cover_source(
    url: Option<&str>,
    video: bool,
    size: Pixels,
    scale: f32,
) -> Artwork {
    let Some((sized, whole)) =
        url.and_then(|raw| track_picture(raw, pixels_for(size.into(), scale), video))
    else {
        return Artwork::Empty;
    };
    let art = Artwork::Image(sized.into());
    if whole {
        art.keep_whole()
    } else {
        art
    }
}

pub fn track_cover(track: &Track, size: Pixels, scale: f32) -> Artwork {
    track_cover_source(track.thumbnail.as_deref(), track.is_video, size, scale)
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
    (tracks, order): (&[Track], Option<&[usize]>),
    station: bool,
    choose: &OnChoose,
    theme: &Theme,
) -> impl IntoElement {
    let count = order.map_or(tracks.len(), <[usize]>::len);
    let route = SharedString::from(showing.route.to_owned());
    let owner = showing
        .pin_context
        .as_ref()
        .map(|context| Rc::new(context.scope().clone()));
    let owner_id = owner.as_ref().map(|scope| {
        SharedString::from(format!(
            "{}:{}:{}",
            scope.profile, scope.epoch, scope.account_id
        ))
    });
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
            let place = order.map_or(i, |positions| positions[i]);
            let track = &tracks[place];
            let song = Box::new(track.clone());
            let entry = (!station)
                .then(|| showing.row_entries.get(place).cloned().flatten())
                .flatten();
            let menu = if station {
                Kind::Song(song, From::List)
            } else {
                Kind::Row(song, place)
            };
            let opens = choose.clone();
            let choose = choose.clone();
            let song = station.then(|| track.clone());
            let drawn = (!station).then(|| DrawnSong {
                route: route.clone(),
                owner: owner.clone(),
                revision: showing.row_revision,
                place,
                entry: entry.clone(),
                track: Box::new(track.clone()),
            });
            // The original index preserves separate repetitions without scanning the list.
            // A new unnamed source list, or a different named entry, gets a new UI identity.
            let (kind, occurrence) = match entry.as_deref() {
                Some(entry) => ("entry", entry.to_owned()),
                None if station => ("station", String::new()),
                None => ("source", showing.row_revision.to_string()),
            };
            let id = ElementId::NamedInteger(
                format!(
                    "{key}-row:{kind}:{}:{}:{}",
                    track.video_id.len(),
                    track.video_id,
                    occurrence,
                )
                .into(),
                place as u64,
            );
            let id = if station {
                id
            } else {
                (id, route.clone()).into()
            };
            let id = match &owner_id {
                Some(owner) => (id, owner.clone()).into(),
                None => id,
            };
            let lead = if numbered {
                Lead::Number(i + 1)
            } else {
                Lead::Cover(track_cover(track, Size::ROW_ARTWORK, showing.scale))
            };
            let detail = if (numbered || albums) && !track.artist.is_empty() {
                track.artist.clone()
            } else {
                track.secondary_text()
            };
            let origin = Origin::default();
            let row = TrackRow::new(
                id.clone(),
                track.title.clone(),
                lead,
                move |_, window, cx| {
                    if let Some(song) = &song {
                        choose(Choice::Station(Box::new(song.clone())), window, cx);
                    } else if let Some(drawn) = &drawn {
                        choose(Choice::Row(drawn.clone()), window, cx);
                    }
                },
            )
            .origin(&origin)
            .detail(detail)
            .duration(track.duration.clone())
            .explicit(track.explicit)
            .unavailable(track.unavailable)
            .playing(
                showing
                    .current
                    .filter(|(id, _)| *id == track.video_id)
                    .map(|(_, sounding)| sounding),
            )
            .position(i + 1, count);
            let kept = Item::Song(Box::new(track.clone()));
            let keep = opens.clone();
            let carried = Carried::song(kept.clone(), &track.title);
            let row = if track.unavailable {
                row
            } else {
                row.later(showing.later.has(&kept.key()), move |_, window, cx| {
                    keep(Choice::Later(Box::new(kept.clone())), window, cx)
                })
            };
            let row = if albums {
                row.album(track.album.clone())
            } else {
                row
            };
            carries(
                with_menu(row, menu, &origin, &opens),
                (id, "carry"),
                carried,
            )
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
fn card_height(shelf: &catalog::Shelf, size: Pixels, theme: &Theme) -> Pixels {
    let subtitle = shelf.cards.iter().any(|card| {
        !card.subtitle.is_empty() || card.track().is_some_and(|track| track.unavailable)
    });
    Card::height(subtitle, theme) - Size::CARD + size
}

/// A card keeps keyboard, hover and accessibility identity when its source position moves,
/// but not when that position is filled by another item. Wire and continuation shelves
/// already deduplicate by Card::id; the local Listen Later shelf uses its unique item keys.
fn catalog_card_id(
    key: &str,
    shelf: &catalog::Shelf,
    card: &catalog::Card,
    scope_id: Option<&SharedString>,
) -> ElementId {
    let (kind, target) = match card.action.as_ref() {
        Some(CardAction::Show(EntityReference::Album(id))) => ("album", id.as_str()),
        Some(CardAction::Show(EntityReference::Artist(id))) => ("artist", id.as_str()),
        Some(CardAction::Show(EntityReference::Playlist(id))) => ("playlist", id.as_str()),
        Some(CardAction::Show(EntityReference::Category(id))) => ("category", id.as_str()),
        Some(CardAction::Play(track)) => ("play", track.video_id.as_str()),
        None => ("inert", ""),
    };
    // Length prefixes make opaque IDs unambiguous, including punctuation in the IDs.
    let id = ElementId::Name(
        format!(
            "{key}-card:{}:{}:{}:{}:{kind}:{target}",
            shelf.id.len(),
            shelf.id,
            card.id.len(),
            card.id,
        )
        .into(),
    );
    // The same private route can be repopulated after an account switch.
    match scope_id {
        Some(scope) => (id, scope.clone()).into(),
        None => id,
    }
}

/// The `built` cards of a shelf, in a row or in a grid.
fn cards<'a>(
    key: &'a str,
    shelf: &'a catalog::Shelf,
    order: Option<&'a [usize]>,
    built: Range<usize>,
    size: Pixels,
    scale: f32,
    choose: &'a OnChoose,
    pin_context: Option<&'a Rc<crate::menus::PinContext>>,
    later: &'a ListenLater,
) -> impl Iterator<Item = AnyElement> + 'a {
    let count = order.map_or(shelf.cards.len(), <[usize]>::len);
    // Format this shelf's verified owner once, not for every built card.
    let scope_id = pin_context.map(|context| {
        let scope = context.scope();
        SharedString::from(format!(
            "{}:{}:{}",
            scope.profile, scope.epoch, scope.account_id,
        ))
    });
    built.map(move |i| {
        let original = order.map_or(i, |rows| rows[i]);
        let card = &shelf.cards[original];
        let artist = matches!(
            card.action,
            Some(CardAction::Show(EntityReference::Artist(_)))
        );
        let wide = is_wide(card);
        let art = if wide { Size::VIDEO_CARD_WIDTH } else { size };
        let artwork = match &card.action {
            Some(CardAction::Play(track)) => {
                track_cover_source(card.thumbnail.as_deref(), track.is_video, art, scale)
            }
            _ => cover(card.thumbnail.as_deref(), art, scale),
        };
        let origin = Origin::default();
        let id = catalog_card_id(key, shelf, card, scope_id.as_ref());
        let mut view = Card::new(id.clone(), card.title.clone(), artwork)
            .origin(&origin)
            .size(size)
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
        let unavailable = card.track().is_some_and(|track| track.unavailable);
        if unavailable {
            view = view.subtitle(unavailable_line(&card.subtitle));
        } else if !card.subtitle.is_empty() {
            view = view.subtitle(card.subtitle.clone());
        }
        // A row this build does not understand stays visible but inert.
        let Some(action) = card.action.clone() else {
            return view.into_any_element();
        };
        let menu = card_menu(&action, &card.title, card.thumbnail.as_deref(), pin_context);
        let kept = goosic_gpui::state::later_item(&action, card);
        let carried = match &action {
            CardAction::Show(entity) => Some(Carried::entity(
                entity,
                &card.title,
                card.thumbnail.as_deref(),
                pin_context.map(|context| context.scope()),
                kept.clone(),
            )),
            CardAction::Play(_) => kept.clone().map(|song| Carried::song(song, &card.title)),
        };
        if let Some(kept) = kept {
            let keep = choose.clone();
            view = view.later(later.has(&kept.key()), move |_, window, cx| {
                keep(Choice::Later(Box::new(kept.clone())), window, cx)
            });
        }
        let (press, title) = (choose.clone(), card.title.clone());
        view = view.on_click(move |_, window, cx| press(chosen(&action, &title), window, cx));
        let view = with_menu(view, menu, &origin, choose)
            .flex_none()
            .when(unavailable, |card| card.opacity(UNAVAILABLE_OPACITY));
        match carried {
            Some(carried) => carries(view, (id, "carry"), carried).into_any_element(),
            None => view.into_any_element(),
        }
    })
}

fn grid_columns(width: Pixels, card_size: Pixels) -> usize {
    ((width + Space::GRID_COLUMN_GAP) / (card_size + Space::GRID_COLUMN_GAP)).max(1.) as usize
}

/// Cards in a grid down the page, of which only the lines near the window are built.
fn grid(
    key: &str,
    shelf: &catalog::Shelf,
    order: Option<&[usize]>,
    showing: &Showing,
    choose: &OnChoose,
    theme: &Theme,
) -> impl IntoElement {
    let count = order.map_or(shelf.cards.len(), <[usize]>::len);
    let width = showing.width - showing.insets.left - showing.insets.right;
    let size = Size::CARD;
    let step = card_height(shelf, size, theme) + Space::GRID_ROW_GAP;
    let wraps = div()
        .relative()
        .flex()
        .flex_wrap()
        .gap_x(Space::GRID_COLUMN_GAP)
        .gap_y(Space::GRID_ROW_GAP);
    // Lines of one width can be counted without being laid out.
    if shelf.cards.iter().any(is_wide) {
        return wraps.children(cards(
            key,
            shelf,
            order,
            0..count,
            size,
            showing.scale,
            choose,
            showing.pin_context.as_ref(),
            showing.later,
        ));
    }
    let across = grid_columns(width, size);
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
            cards(
                key,
                shelf,
                order,
                shown,
                size,
                showing.scale,
                choose,
                showing.pin_context.as_ref(),
                showing.later,
            )
            .map(|card| div().h(height).child(card)),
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
                let songs = (&tracks[..], None);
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
            None => list.child(grid(&key, section, None, showing, choose, theme)),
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
    let size = Size::CARD;
    let card = card_height(shelf, size, theme);
    let section = Shelf::new(SharedString::from(key.clone()), shelf.title.clone())
        .insets(insets.left, insets.right)
        .stride(size + Space::CARD_GAP)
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
            size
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
    let items = cards(
        &key,
        shelf,
        None,
        built,
        size,
        scale,
        choose,
        showing.pin_context.as_ref(),
        showing.later,
    );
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
    later: &ListenLater,
    choose: &OnChoose,
) -> impl IntoElement {
    let opens = choose.clone();
    let kept = Item::Song(Box::new(track.clone()));
    let keep = choose.clone();
    let carried = Carried::song(kept.clone(), &track.title);
    let carry = ElementId::from((id.clone(), "carry"));
    let (choose, song) = (choose.clone(), track.clone());
    let mut line = track.secondary_text();
    if track.explicit {
        line = if line.is_empty() {
            "Explicit".into()
        } else {
            format!("Explicit · {line}")
        };
    }
    if track.unavailable {
        line = unavailable_line(&line);
    }
    let art = track_cover(track, Size::TRACK_COLUMN_ARTWORK, scale);
    let origin = Origin::default();
    let row = ListRow::new(id, track.title.clone())
        .origin(&origin)
        .subtitle(line)
        .artwork(art, false)
        .position(at.0, at.1)
        .song()
        .on_click(move |_, window, cx| choose(Choice::Station(Box::new(song.clone())), window, cx))
        .later(later.has(&kept.key()), move |_, window, cx| {
            keep(Choice::Later(Box::new(kept.clone())), window, cx)
        })
        .pick();
    let menu = Kind::Song(Box::new(track.clone()), From::List);
    let row = with_menu(row, menu, &origin, &opens);
    div()
        .when(track.unavailable, |row| row.opacity(UNAVAILABLE_OPACITY))
        .child(carries(row, carry, carried))
}

/// The line under a song that cannot be played, which says so first.
fn unavailable_line(line: &str) -> String {
    if line.is_empty() {
        "Unavailable".into()
    } else {
        format!("Unavailable · {line}")
    }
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
        // A row's fill lines up with the title; its artwork sits inside (UI_DESIGN.md).
        .pl(insets.left)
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
                                    showing.later,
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

/// Opens the card made from the listener's likes and recent songs, already filled.
pub fn share_taste(owner: uuid::Uuid, choose: &OnChoose) -> impl IntoElement {
    let choose = choose.clone();
    let share = Button::new("share-taste", "Share my taste")
        .icon(Icon::Picture)
        .style(ButtonStyle::Glass)
        .on_click(move |_, window, cx| {
            let ask = crate::dialog::Ask::TasteCard(owner);
            choose(Choice::Ask(ask), window, cx)
        });
    div()
        .flex_none()
        .debug_selector(|| "share-taste".into())
        .child(share)
}

fn page_more(showing: &Showing, choose: &OnChoose) -> impl IntoElement {
    let choose = choose.clone();
    let menu = match showing.place {
        Place::Entity {
            entity: entity @ EntityReference::Album(_),
            ..
        } => showing
            .pin_context
            .as_ref()
            .and_then(|context| {
                crate::menus::PublicPinTarget::detail(context, entity, &showing.page.title)
            })
            .map(Kind::PublicAlbumPage)
            .unwrap_or(Kind::Page),
        _ => Kind::Page,
    };
    let origin = Origin::default();
    IconButton::new("page-more", Icon::More, "More")
        .origin(&origin)
        .style(ButtonStyle::Glass)
        .size(Size::TRANSPORT)
        .on_click(move |event, window, cx| {
            let menu = Choice::Menu(menu.clone(), origin.spot(event.position()), false);
            choose(menu, window, cx)
        })
}

/// Finding and sorting, above a playlist's songs.
fn tools(field: &Entity<TextField>, order: &'static str, choose: &OnChoose) -> impl IntoElement {
    let choose = choose.clone();
    let origin = Origin::default();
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
                .origin(&origin)
                .on_click(move |event, window, cx| {
                    let menu = Choice::Menu(Kind::Order, origin.spot(event.position()), false);
                    choose(menu, window, cx)
                }),
        )
}

/// The library's four lists, and a new playlist in the first of them. It is drawn while a list is
/// on its way as well as once it has come, so the picker stays put and its lift can slide.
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
            let button = Button::new("new-playlist", "New Playlist…")
                .icon(Icon::Plus)
                .on_click(move |_, window, cx| {
                    new(Choice::Ask(Ask::NewPlaylist(None, None)), window, cx)
                });
            bar.child(arrive("new-playlist-arrives", px(0.), button).as_tab())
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
    matches!(place, Place::Library(_) | Place::ListenLater)
        || collection_kind(place).is_some()
        || !page.is_empty()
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

/// The top of an album or a playlist, as Music lays it out: a large cover, the title, who made
/// it, a line of facts that says "100+" while more rows are to come, then Shuffle and Play.
fn collection(showing: &Showing, kind: &str, choose: &OnChoose, theme: &Theme) -> AnyElement {
    let page = showing.page;
    let frameless = showing.art.is_some();
    let (left, right) = (showing.insets.left, showing.insets.right + Space::XL);
    // The side by side form needs its cover, the gap and room for a title.
    let (size, stacked) = if frameless {
        page_art::cover_side(showing.insets, showing.width)
    } else {
        let stacked = showing.width - left - right < px(270. + 34. + 280.);
        (if stacked { Size::CARD } else { px(270.) }, stacked)
    };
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
            // The accent is not readable over every cover's colours.
            .text_color(if frameless {
                theme.colors.text_primary.opacity(0.85)
            } else {
                theme.colors.accent
            })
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
    let empty = showing.row_count() == 0;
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
        .children(showing.taste.map(|owner| share_taste(owner, choose)))
        .child(page_more(showing, choose));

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
                .font_family(title.family)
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
    let framed = || {
        div()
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
            ))
    };
    let art = match showing.art {
        // The cover lies behind the page with its colours.
        Some(_) => page_art::slot(size, stacked),
        None => framed(),
    };
    div()
        .pl(left)
        .pr(right)
        .pt(Space::S)
        .pb(if frameless {
            page_art::below(stacked)
        } else {
            Space::S
        })
        .flex()
        .when(stacked, |header| header.flex_col().gap(px(20.)))
        .when(!stacked && !frameless, |header| {
            header.items_end().gap(px(34.))
        })
        // Centred on a cover whose foot has faded away.
        .when(!stacked && frameless, |header| {
            header.items_center().gap(page_art::GAP)
        })
        .child(art)
        .child(words)
        .into_any_element()
}

/// Contrast and transparency fallback for the two controls over an artist's backdrop.
fn artist_control_colors(theme: &Theme) -> (gpui::Hsla, gpui::Hsla) {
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
    (glass, rim)
}

/// The name over an artist's picture, with About, Play and room for Subscribe.
pub fn artist(
    name: &str,
    showing: Option<&Showing>,
    (width, side): (Pixels, Pixels),
    height: Pixels,
    choose: &OnChoose,
    theme: &Theme,
) -> AnyElement {
    let hero = HeroHeader::new("hero", name.to_owned(), height).room(width, side);
    let play_size = px(72.);
    // HeroHeader places its audience under the heading with a 10-point gap. Reserve
    // that single-line space using layout, not a blank or fabricated accessible string.
    let audience_space = theme.text(TextRole::Secondary).line_height + px(10.);
    let header = showing.and_then(|showing| Some((showing, showing.page.artist.as_ref()?)));
    let Some((showing, header)) = header else {
        return hero
            .child(div().h(play_size + audience_space))
            .into_any_element();
    };
    let audience = header
        .audience
        .clone()
        .filter(|line| !line.trim().is_empty());
    let reserved = if audience.is_none() {
        audience_space
    } else {
        px(0.)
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
    // The taller layout-only slot keeps every circle at its original control center,
    // even though the heading now has room for an absent audience line.
    let slot = |size: f32, control: gpui::Div| {
        div()
            .flex_none()
            .h(play_size + reserved)
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .pb((play_size - px(size)) / 2.)
            .child(control)
    };
    let (glass, rim) = artist_control_colors(theme);
    hero.when_some(audience, |hero, line| hero.subtitle(line))
        .child(slot(
            46.,
            circle(46.)
                .debug_selector(|| "artist-about".into())
                .bg(glass)
                .border_1()
                .border_color(rim)
                .child(
                    IconButton::new("about", Icon::Info, "About")
                        .size(px(44.))
                        .glyph_size(px(22.))
                        .disabled(!has_about)
                        .on_click(move |_, window, cx| about(Choice::About, window, cx)),
                ),
        ))
        .child(slot(
            72.,
            circle(72.)
                .debug_selector(|| "artist-play".into())
                .bg(gpui::white())
                .child(themed(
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
        ))
        // Keep this slot the same size for guests so Play stays precisely centered;
        // More is in the window toolbar for either account state.
        .child(slot(
            46.,
            circle(46.)
                .debug_selector(|| "artist-subscribe-slot".into())
                .map(|place| match showing.kept {
                    Some(on) => {
                        let subscribe = choose.clone();
                        let (icon, label) = if on {
                            (Icon::Check, "Unsubscribe")
                        } else {
                            (Icon::Plus, "Subscribe")
                        };
                        place.bg(glass).border_1().border_color(rim).child(
                            IconButton::new("subscribe", icon, label)
                                .size(px(44.))
                                .glyph_size(px(22.))
                                .disabled(showing.busy)
                                .on_click(move |_, window, cx| {
                                    subscribe(Choice::Subscribe(!on), window, cx)
                                }),
                        )
                    }
                    None => place,
                }),
        ))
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
        .debug_selector(|| "about-text".into())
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
        let shelf = page.shelves.first();
        let tools = showing.library_tools.as_ref();
        let query = tools.map_or("", |tools| tools.query.trim());
        let filtering = !query.is_empty();
        let matches = tools.and_then(|tools| tools.positions.as_deref());
        let count = matches.as_ref().map_or_else(
            || shelf.map_or(0, |s| s.cards.len()),
            |positions| positions.len(),
        );
        let matches_label = match count {
            0 => "No matches".to_owned(),
            1 => "1 match".to_owned(),
            n => format!("{n} matches"),
        };
        let matches_label = if showing.has_more {
            format!(
                "{matches_label} in loaded {}",
                section.label().to_lowercase()
            )
        } else {
            matches_label
        };
        // Until every page is here the order is only that of what is, and it says so.
        let sorted_so_far: Option<SharedString> = tools
            .filter(|tools| tools.sorted.is_some() && !filtering && showing.has_more)
            .zip(shelf)
            .map(|(tools, shelf)| {
                let (loaded, what) = (shelf.cards.len(), section.label().to_lowercase());
                if tools.sorting {
                    format!("Sorting your {what}… {loaded} so far")
                } else {
                    format!("The first {loaded} {what}, by title")
                }
                .into()
            });
        // Only the matching positions change. Card actions still use the original item.
        return vec![div()
            .pl(insets.left)
            .pr(insets.right)
            .flex()
            .flex_col()
            .gap(Space::XL)
            .child(sections_bar(*section, choose))
            .when_some(tools, |body, tools| {
                let clear = choose.clone();
                let sort = choose.clone();
                let origin = Origin::default();
                body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(Space::M)
                        .child(div().w(px(260.)).max_w_full().child(tools.field.clone()))
                        .when(
                            shelf.is_some_and(|s| s.cards.len() > 1) || tools.sorted.is_some(),
                            |bar| {
                                let order = crate::library_order::label(tools.sorted.is_some());
                                bar.child(
                                    Button::new("library-sort", format!("Sort: {order}"))
                                        .icon(Icon::Sort)
                                        .origin(&origin)
                                        .on_click(move |event, window, cx| {
                                            let at = origin.spot(event.position());
                                            sort(
                                                Choice::Menu(Kind::LibraryOrder, at, false),
                                                window,
                                                cx,
                                            )
                                        }),
                                )
                            },
                        )
                        .when(filtering, |bar| {
                            bar.child(Button::new("clear-library-find", "Clear filter").on_click(
                                move |_, window, cx| clear(Choice::ClearLibraryFind, window, cx),
                            ))
                        }),
                )
            })
            .when(filtering, |body| {
                let label: SharedString = matches_label.into();
                body.child(
                    div()
                        .id("library-find-count")
                        .role(gpui::Role::Status)
                        .aria_label(label.clone())
                        .text_color(theme.colors.text_secondary)
                        .child(label),
                )
            })
            .children(sorted_so_far.map(|label| {
                div()
                    .id("library-sort-progress")
                    .role(gpui::Role::Status)
                    .aria_label(label.clone())
                    .text_color(theme.colors.text_secondary)
                    .child(label)
            }))
            .children(shelf.filter(|_| count > 0).map(|shelf| {
                let grid = grid("library", shelf, matches, showing, choose, theme);
                // The four lists share the page, so what their cards keep is told apart here.
                div()
                    .id(("library-list", *section as u64))
                    .child(arrive("library-grid", TAB_RISE, grid).as_tab())
            }))
            .when(!filtering && !showing.has_more && count == 0, |body| {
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
            })
            .into_any_element()];
    }
    let kind = collection_kind(showing.place);
    if let Some(kind) = kind {
        let top = collection(showing, kind, choose, theme);
        sections.push(arrive("collection", ARRIVAL_HEADING_RISE, top).into_any_element());
        if showing.tracks.is_empty() && !showing.has_more && page.all_tracks_id.is_none() {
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
    if matches!(showing.place, Place::ListenLater) && page.is_empty() {
        sections.push(message(
            "Nothing saved yet".into(),
            "Point at a song, an album or a playlist and press the clock. It waits here until you have heard it."
                .into(),
            None,
            insets,
            theme,
        ));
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
            .when(showing.row_count() == 0, |list| {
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

/// Where a collection's title and maker will stand.
fn loading_words() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(Space::M)
        .child(Skeleton::text(px(260.)).id("loading-title"))
        .child(Skeleton::text(px(160.)).id("loading-byline"))
}

/// Placeholders in the shape of what is coming.
pub fn loading(
    place: Option<&Place>,
    insets: Insets,
    width: Pixels,
    choose: &OnChoose,
) -> Vec<AnyElement> {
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
    // The filtered browse routes and Library use the same cards and gaps as
    // their loaded grids. Keep the existing frameless collection reservation.
    let grid_placeholder = || {
        let size = Size::CARD;
        div()
            .flex()
            .flex_wrap()
            .gap_x(Space::GRID_COLUMN_GAP)
            .gap_y(Space::GRID_ROW_GAP)
            .children(
                (0..grid_columns(width - insets.left - insets.right, size) * 3)
                    .map(|i| Skeleton::card_at(size).id(("loading-card", i as u64))),
            )
    };
    match entity {
        // The cover comes in behind the page, with no block standing in for it.
        Some(EntityReference::Album(_) | EntityReference::Playlist(_)) => {
            let (side, stacked) = page_art::cover_side(insets, width);
            vec![
                div()
                    .pl(insets.left)
                    .pr(insets.right + Space::XL)
                    .pt(Space::S)
                    .pb(page_art::below(stacked))
                    .flex()
                    .when(stacked, |header| header.flex_col().gap(px(20.)))
                    .when(!stacked, |header| header.items_center().gap(page_art::GAP))
                    .child(page_art::slot(side, stacked))
                    .child(loading_words())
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
            vec![div()
                .pl(insets.left)
                .pr(insets.right)
                .flex()
                .flex_col()
                .gap(Space::SHELF_TITLE_GAP)
                .child(Skeleton::text(px(160.)).id("loading-grid-heading"))
                .child(grid_placeholder())
                .into_any_element()]
        }
        None if matches!(place, Some(Place::Search { .. })) => vec![list(9)],
        _ => match place {
            Some(Place::Library(section)) => vec![div()
                .pl(insets.left)
                .pr(insets.right)
                .flex()
                .flex_col()
                .gap(Space::XL)
                .child(sections_bar(*section, choose))
                .child(grid_placeholder())
                .into_any_element()],
            _ => (0..3)
                .map(|i| {
                    div()
                        .pl(insets.left)
                        .overflow_hidden()
                        .child(Skeleton::shelf(8).id(("loading", i as u64)))
                        .into_any_element()
                })
                .collect(),
        },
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
    fn hidden_drawn_song_does_not_play_a_visible_duplicate() {
        let mut state = ShellState::default();
        state.route = Place::Entity {
            entity: EntityReference::Album("album".into()),
            title: "Fixture".into(),
        }
        .key();
        let track = |title: &str| Track {
            id: "same-id".into(),
            video_id: "same-video".into(),
            title: title.into(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            subtitle: String::new(),
            duration: String::new(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        };
        state.page = Some(PageView {
            id: "album".into(),
            title: "Fixture".into(),
            subtitle: String::new(),
            shelves: Vec::new(),
            tracks: vec![track("First copy"), track("Second copy")],
            all_tracks_id: None,
            truncated: false,
            artist: None,
            thumbnail: None,
        });
        let drawn = DrawnSong {
            route: state.route.clone().into(),
            owner: None,
            revision: state.row_revision(),
            place: 1,
            entry: None,
            track: Box::new(track("Second copy")),
        };
        state.track_filter = "first".into();
        drawn.play(&mut state);
        assert!(state.queue().entries.is_empty());
        assert!(matches!(
            state.take_orders().as_slice(),
            [goosic_gpui::state::Order::Say(_)]
        ));
        state.track_filter.clear();
        drawn.play(&mut state);
        assert_eq!(state.queue().current, Some(1));
    }

    #[test]
    fn explicit_song_entry_moves_but_unnamed_occurrences_expire_with_the_source() {
        use goosic_gpui::state::Order;
        use goosic_gpui::web_host::protocol::{Command, Engine, Event};
        use goosic_protocol::{
            AccountSummary, AccountsSnapshot, CatalogItem, CatalogItemKind, CatalogPage,
        };

        let mut state = ShellState::default();
        state.accounts = Some(AccountsSnapshot {
            epoch: 1,
            active_account_id: Some("listener".into()),
            accounts: vec![AccountSummary {
                id: "listener".into(),
                webkit_profile_id: "22222222-2222-4222-8222-222222222222".into(),
                display_name: "Listener".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        let read = |state: &mut ShellState, songs: &[&str], entries: &[&str]| {
            state
                .open_entity(EntityReference::Playlist("PL1".into()), "Mix".into())
                .unwrap();
            let request_id = state
                .take_orders()
                .into_iter()
                .find_map(|order| match order {
                    Order::Host(Command::Read { request_id, .. }) => Some(request_id),
                    _ => None,
                })
                .unwrap();
            state.hear(Event::Page {
                request_id,
                page: Box::new(CatalogPage {
                    tracks: songs
                        .iter()
                        .map(|id| CatalogItem {
                            kind: CatalogItemKind::Song,
                            id: (*id).into(),
                            title: (*id).into(),
                            subtitle: String::new(),
                            artist: None,
                            artist_id: None,
                            album: None,
                            album_id: None,
                            duration: None,
                            thumbnail: None,
                            video_id: Some((*id).into()),
                            explicit: false,
                            unavailable: false,
                            color: None,
                        })
                        .collect(),
                    ..Default::default()
                }),
                entries: entries.iter().map(|entry| Some((*entry).into())).collect(),
                cursor: None,
            });
            state.take_orders();
        };
        let draw = |state: &ShellState, place: usize| DrawnSong {
            route: state.route.clone().into(),
            owner: state.sidebar_pin_scope().map(Rc::new),
            revision: state.row_revision(),
            place,
            entry: state.row_entries().get(place).cloned().flatten(),
            track: Box::new(state.listed_view().0[place].clone()),
        };
        read(&mut state, &["a", "a", "b"], &["one", "two", "three"]);
        let named = draw(&state, 1);
        read(&mut state, &["a", "b", "a"], &["one", "three", "two"]);
        named.play(&mut state);
        assert_eq!(state.queue().current, Some(2));
        let before = state.queue();
        read(&mut state, &["a", "b"], &["one", "three"]);
        named.play(&mut state);
        assert_eq!(
            state.queue(),
            before,
            "do not substitute the other named copy"
        );

        read(&mut state, &["a", "a"], &[]);
        let unnamed = draw(&state, 1);
        read(&mut state, &["a", "a"], &[]);
        assert_ne!(state.row_revision(), unnamed.revision);
        unnamed.play(&mut state);
        assert_eq!(
            state.queue(),
            before,
            "the old unnamed occurrence is unproven"
        );
        draw(&state, 1).play(&mut state);
        assert_eq!(state.queue().current, Some(1));

        // Failed account metadata yields no confirmed owner scope, never proof
        // that a named occurrence in a replaced source still belongs to us.
        state.accounts_failed = true;
        read(&mut state, &["a", "a"], &["one", "two"]);
        let unverified = draw(&state, 0);
        assert!(unverified.owner.is_none());
        let before = state.queue();
        read(&mut state, &["a", "a"], &["one", "two"]);
        unverified.play(&mut state);
        assert_eq!(state.queue(), before);
        draw(&state, 0).play(&mut state);
        assert_eq!(
            state.queue().current,
            Some(0),
            "fresh unverified rows still play"
        );
    }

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

    #[derive(Clone, Copy)]
    enum ArtistAudienceFixture {
        Pending,
        Missing,
        Known,
    }

    impl gpui::Render for ArtistAudienceFixture {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let theme = cx.global::<Theme>().clone();
            let width = window.viewport_size().width;
            let height = px(goosic_shell_support::hero::height(f32::from(width).into()) as f32);
            let page = PageView::from_wire(&goosic_protocol::CatalogPage {
                title: "Fixture Artist".into(),
                id: "UCfixture".into(),
                artist: Some(goosic_protocol::ArtistHeader {
                    audience: matches!(self, Self::Known).then(|| "12 listeners".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
            let place = Place::Entity {
                entity: EntityReference::Artist(page.id.clone()),
                title: page.title.clone(),
            };
            let sight = Sight::default();
            let later = ListenLater::default();
            let showing = Showing {
                later: &later,
                place: &place,
                page: &page,
                tracks: &page.tracks,
                rows: Some(&[]),
                row_entries: &[],
                row_revision: 0,
                route: "",
                sight: &sight,
                taste: None,
                kept: Some(false),
                busy: false,
                library_tools: None,
                pin_context: None,
                find: None,
                count: None,
                has_more: false,
                current: None,
                queued: false,
                insets: Insets {
                    left: px(0.),
                    right: px(0.),
                },
                width,
                scale: window.scale_factor(),
                art: None,
            };
            let choose: OnChoose = Rc::new(|_, _, _| {});
            // Test-only underline decoration does not alter text layout and lets us
            // measure where the real hero heading is painted via GPUI's existing API.
            div().size_full().underline().child(artist(
                &page.title,
                (!matches!(self, Self::Pending)).then_some(&showing),
                (width, px(32.)),
                height,
                &choose,
                &theme,
            ))
        }
    }

    #[gpui::test]
    fn artist_heading_keeps_its_painted_baseline_when_audience_arrives(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            goosic_gpui_kit::init(cx);
            cx.set_global(theme);
        });
        let (fixture, cx) = cx.add_window_view(|_, _| ArtistAudienceFixture::Pending);
        cx.simulate_accessibility_activation();
        for (width, height) in [(552., 560.), (1280., 800.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            let mut heading = None;
            let mut controls = None;
            // A cold response, followed by an artist with no audience, then a real
            // one-line (invented fixture data) audience. Neither changes the title's row.
            for phase in [
                ArtistAudienceFixture::Pending,
                ArtistAudienceFixture::Missing,
                ArtistAudienceFixture::Known,
            ] {
                fixture.update(cx, |fixture, cx| {
                    *fixture = phase;
                    cx.notify();
                });
                cx.run_until_parked();
                let (baseline, underlines, tree) = cx.update(|window, _| {
                    let underlines = window.painted_underlines();
                    let baseline = underlines
                        .iter()
                        .map(|line| line.bounds)
                        .min_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
                        .expect("the real heading was painted");
                    let tree: serde_json::Value =
                        serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                    (baseline, underlines.len(), tree)
                });
                let nodes = tree["nodes"].as_object().unwrap();
                assert!(nodes.values().any(|node| {
                    node["aria"]["role"] == "Heading" && node["aria"]["label"] == "Fixture Artist"
                }));
                assert!(!nodes.values().any(|node| {
                    node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.trim().is_empty())
                }));
                if let Some(expected) = heading {
                    assert_eq!(baseline, expected, "heading moved at {width} points");
                } else {
                    heading = Some(baseline);
                }
                if matches!(phase, ArtistAudienceFixture::Pending) {
                    assert!(cx.debug_bounds("artist-play").is_none());
                    assert_eq!(underlines, 1, "loading has only the heading");
                } else {
                    let bounds = ["artist-about", "artist-play", "artist-subscribe-slot"]
                        .map(|id| cx.debug_bounds(id).expect("hero circle"));
                    if let Some(expected) = controls {
                        assert_eq!(bounds, expected, "the original circles moved");
                    } else {
                        controls = Some(bounds);
                    }
                    assert_eq!(
                        underlines,
                        if matches!(phase, ArtistAudienceFixture::Known) {
                            2
                        } else {
                            1
                        },
                        "only a supplied audience paints a line"
                    );
                }
            }
        }
    }

    #[test]
    fn artist_controls_are_opaque_when_transparency_or_contrast_requires_it() {
        let mut theme = Theme::new(true);
        assert_eq!(artist_control_colors(&theme).0.a, 0.16);
        theme.performance = true;
        assert_eq!(
            artist_control_colors(&theme).0.a,
            Glass::Control.plain_opacity()
        );
        theme.reduce_transparency = true;
        assert_eq!(artist_control_colors(&theme).0.a, 1.);
        theme.reduce_transparency = false;
        theme.increase_contrast = true;
        let (surface, rim) = artist_control_colors(&theme);
        assert_eq!(surface.a, 1.);
        assert_eq!(rim.a, 0.8);
    }

    #[test]
    fn grid_columns_leave_the_gap_between_cards() {
        let two = Size::CARD * 2. + Space::GRID_COLUMN_GAP;
        let three = Size::CARD * 3. + Space::GRID_COLUMN_GAP * 2.;
        assert_eq!(grid_columns(two - px(1.), Size::CARD), 1);
        assert_eq!(grid_columns(two, Size::CARD), 2);
        assert_eq!(grid_columns(three, Size::CARD), 3);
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
    fn playlist_song_frame_keeps_its_picture_whole_without_changing_track_kind() {
        let mut track = Track {
            id: "synthetic".into(),
            video_id: "synthetic".into(),
            title: "Synthetic track".into(),
            subtitle: String::new(),
            artist: "Example".into(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: "2:40".into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: Some("https://i.ytimg.com/vi/synthetic/hqdefault.jpg".into()),
        };
        // Queue/playlist items may be catalogued as songs despite a video-frame thumbnail.
        assert!(matches!(
            track_cover(&track, px(40.), 2.),
            Artwork::WholeImage(_)
        ));
        assert!(!track.is_video);
        track.thumbnail = Some("https://lh3.googleusercontent.com/synthetic=w512-h512".into());
        assert!(matches!(
            track_cover(&track, px(40.), 2.),
            Artwork::Image(_)
        ));
        track.thumbnail = Some("https://lh3.googleusercontent.com/synthetic=w640-h360".into());
        assert!(matches!(
            track_cover(&track, px(40.), 2.),
            Artwork::WholeImage(_)
        ));
        track.thumbnail = Some("https://example.test/synthetic".into());
        assert!(matches!(track_cover(&track, px(40.), 2.), Artwork::Empty));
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
