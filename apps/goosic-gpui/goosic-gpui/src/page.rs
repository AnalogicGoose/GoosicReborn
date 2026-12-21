//! A catalog page: Home, Explore, Charts, Moods & genres and New releases, drawn from the
//! `PageView` in `ShellState`. The page is as wide as the window and scrolls beneath the sidebar
//! and the player; `Insets` says how much of it they cover.

use std::rc::Rc;

use goosic_gpui_kit::decor::Skeleton;
use goosic_gpui_kit::{Artwork, Card, ListRow, Shelf, Size, Space, TextRole, Theme, Tile};
use goosic_shell_support::catalog::{self, CardAction, PageView, Track};
use goosic_shell_support::navigation::EntityReference;
use gpui::{div, prelude::*, px, AnyElement, App, ElementId, Pixels, SharedString, Window};

use crate::artwork::{pixels_for, sized_artwork_url};

#[derive(Clone, Copy)]
pub struct Insets {
    pub left: Pixels,
    pub right: Pixels,
}

pub type OnChoose = Rc<dyn Fn(&CardAction, &mut Window, &mut App)>;

/// A cover at the size it is drawn. A picture the shared rule does not allow is a neutral tile.
pub fn cover(url: Option<&str>, size: Pixels, scale: f32) -> Artwork {
    url.and_then(|url| sized_artwork_url(url, pixels_for(size.into(), scale)))
        .map_or(Artwork::Empty, |url| Artwork::Image(url.into()))
}

fn row(
    id: ElementId,
    track: &Track,
    at: (usize, usize),
    (size, scale): (Pixels, f32),
    choose: &OnChoose,
) -> ListRow {
    let choose = choose.clone();
    let action = CardAction::Play(Box::new(track.clone()));
    let mut line = track.secondary_text();
    if track.explicit {
        line = if line.is_empty() {
            "Explicit".into()
        } else {
            format!("Explicit · {line}")
        };
    }
    ListRow::new(id, track.title.clone())
        .subtitle(line)
        .artwork(cover(track.thumbnail.as_deref(), size, scale), false)
        .trailing(track.duration.clone())
        .position(at.0, at.1)
        .on_click(move |_, window, cx| choose(&action, window, cx))
}

fn rows(key: &str, tracks: &[Track], scale: f32, choose: &OnChoose) -> gpui::Div {
    let count = tracks.len();
    div()
        .flex()
        .flex_col()
        .children(tracks.iter().enumerate().map(|(i, track)| {
            row(
                ElementId::NamedInteger(format!("{key}-row").into(), i as u64),
                track,
                (i + 1, count),
                (Size::ROW_ARTWORK, scale),
                choose,
            )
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
    let count = shelf.cards.len();
    let items = shelf.cards.iter().enumerate().map(|(i, card)| {
        let artist = matches!(
            card.action,
            Some(CardAction::Show(EntityReference::Artist(_)))
        );
        let mut view = Card::new(
            ElementId::NamedInteger(format!("{key}-card").into(), i as u64),
            card.title.clone(),
            cover(card.thumbnail.as_deref(), Size::CARD, scale),
        )
        .round(artist)
        .position(i + 1, count);
        if !card.subtitle.is_empty() {
            view = view.subtitle(card.subtitle.clone());
        }
        // A row this build does not understand stays visible but inert.
        if let Some(action) = card.action.clone() {
            let choose = choose.clone();
            view = view.on_click(move |_, window, cx| choose(&action, window, cx));
        }
        view
    });
    Shelf::new(SharedString::from(key.clone()), shelf.title.clone())
        .insets(insets.left, insets.right)
        .items(items)
        .into_any_element()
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
                                .child(
                                    row(
                                        ElementId::NamedInteger(
                                            format!("{key}-row").into(),
                                            at as u64,
                                        ),
                                        track,
                                        (at + 1, count),
                                        (Size::TRACK_COLUMN_ARTWORK, scale),
                                        choose,
                                    )
                                    // The Mac's columns leave the length out.
                                    .trailing("")
                                    .pick(),
                                )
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
        // TODO(contract C2): `catalog::Card` drops the colour YouTube Music gives a category, so
        // every stripe is neutral until it carries `CatalogItem::color`.
        let mut tile = Tile::new(
            ElementId::NamedInteger(format!("{key}-tile").into(), i as u64),
            card.title.clone(),
        );
        if let Some(action) = card.action.clone() {
            let choose = choose.clone();
            tile = tile.on_click(move |_, window, cx| choose(&action, window, cx));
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

pub fn loaded(
    page: &PageView,
    count: Option<String>,
    insets: Insets,
    (width, scale): (Pixels, f32),
    choose: &OnChoose,
    theme: &Theme,
) -> Vec<AnyElement> {
    let mut sections = Vec::new();
    let tracks = page.listed_tracks();
    if !tracks.is_empty() {
        let secondary = theme.text(TextRole::Secondary);
        sections.push(
            div()
                .flex()
                .flex_col()
                .gap(Space::S)
                .pl(insets.left)
                .pr(insets.right)
                .when_some(count, |list, count| {
                    list.child(
                        div()
                            .text_size(secondary.size)
                            .text_color(secondary.color)
                            .child(count),
                    )
                })
                .child(rows("tracks", &tracks, scale, choose))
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
        sections.push(if all_categories {
            categories(i, section, insets, width, choose, theme)
        } else {
            shelf(i, section, insets, scale, choose, theme)
        });
    }
    sections
}

pub fn loading(insets: Insets) -> Vec<AnyElement> {
    (0..3)
        .map(|i| {
            div()
                .pl(insets.left)
                .overflow_hidden()
                .child(Skeleton::shelf(8).id(("loading", i as u64)))
                .into_any_element()
        })
        .collect()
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
