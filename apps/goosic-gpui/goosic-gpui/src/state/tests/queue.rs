use super::super::{navigation::Direction, snapshots::Reply, Order, Place, ShellState};
use goosic_protocol::{CatalogItem, CatalogItemKind, CatalogPage};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::{EntityReference, RepeatMode};

fn song(name: &str) -> CatalogItem {
    CatalogItem {
        kind: CatalogItemKind::Song,
        id: name.into(),
        title: name.to_uppercase(),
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
    }
}

fn showing(entity: EntityReference, songs: &[&str]) -> ShellState {
    let mut state = ShellState::default();
    let title = "The list".to_owned();
    let key = Place::Entity {
        entity,
        title: title.clone(),
    }
    .key();
    let ticket = state.begin_page(key, Direction::Push);
    let page = CatalogPage {
        title,
        tracks: songs.iter().map(|name| song(name)).collect(),
        ..Default::default()
    };
    assert!(state.finish_page(ticket, Some(page)));
    state
}

fn album(songs: &[&str]) -> ShellState {
    showing(EntityReference::Album("MPREb".into()), songs)
}

/// The songs asked for since the last call.
fn played(state: &mut ShellState) -> Vec<String> {
    state
        .take_orders()
        .into_iter()
        .filter_map(|order| match order {
            Order::Play(track) => Some(track.video_id),
            _ => None,
        })
        .collect()
}

fn upcoming(state: &ShellState) -> Vec<String> {
    let queue = state.queue();
    queue.entries[queue.current.unwrap() + 1..]
        .iter()
        .map(|entry| state.queue_track(*entry).unwrap().video_id.clone())
        .collect()
}

#[test]
fn visible_queue_rows_preserve_occurrences() {
    let mut state = album(&["a", "a", "c"]);
    state.play_from_page(1);
    let order = state.queue().entries;
    for index in (0..=order.len()).chain(std::iter::once(usize::MAX)) {
        let row = order
            .get(index)
            .and_then(|&id| Some((id, state.queue_track(id)?, order.len())));
        assert_eq!(state.queue_row(index), row);
    }
}

#[test]
fn borrowed_queue_identity_matches_the_display_snapshot_after_edits() {
    let mut state = album(&["a", "a", "c"]);
    state.play_from_page(1);
    let check = |state: &ShellState| {
        let snapshot = state.queue();
        assert_eq!(state.queue_entries().collect::<Vec<_>>(), snapshot.entries);
        assert_eq!(state.queue_revision(), snapshot.revision);
        assert_eq!(
            state.queue_current_entry(),
            snapshot
                .current
                .and_then(|at| snapshot.entries.get(at))
                .copied()
        );
    };
    check(&state);
    let order = state.queue().entries;
    state.move_in_queue(order[0], 2);
    check(&state);
    state.remove_from_queue(order[0]);
    check(&state);
}

#[test]
fn artist_continuations_list_count_and_queue_each_top_song_once() {
    use goosic_protocol::{ArtistHeader, CatalogShelf, ShelfLayout};

    let mut state = ShellState::default();
    let route = Place::Entity {
        entity: EntityReference::Artist("UCartist".into()),
        title: "Test artist".into(),
    }
    .key();
    let first = state.begin_page(route.clone(), Direction::Push);
    assert!(state.finish_page(
        first,
        Some(CatalogPage {
            artist: Some(ArtistHeader::default()),
            tracks: vec![song("a"), song("b")],
            next_cursor: Some("more".into()),
            ..Default::default()
        })
    ));
    let next = state.begin_page(route, Direction::Continue);
    assert!(state.finish_page(
        next,
        Some(CatalogPage {
            tracks: vec![song("b"), song("c")],
            shelves: vec![CatalogShelf {
                id: "top".into(),
                title: "Top songs".into(),
                items: vec![song("c"), song("d"), song("e")],
                layout: ShelfLayout::List,
            }],
            ..Default::default()
        })
    ));
    let ids: Vec<_> = state
        .rows()
        .into_iter()
        .map(|(_, track)| track.video_id)
        .collect();
    assert_eq!(ids, ["a", "b", "c", "d", "e"]);
    assert_eq!(state.song_count().as_deref(), Some("5 songs"));
    {
        let (tracks, rows) = state.listed_rows();
        assert_eq!(rows.len(), 5);
        assert_eq!(state.listed_song_count(&tracks).as_deref(), Some("5 songs"));
    }
    state.track_filter = "a".into();
    {
        let (tracks, rows) = state.listed_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(state.listed_song_count(&tracks).as_deref(), Some("5 songs"));
    }
    state.track_filter.clear();
    assert!(state.page.as_ref().unwrap().listed_shelves().is_empty());
    state.play_page(false);
    assert_eq!(played(&mut state), ["a"]);
    assert_eq!(upcoming(&state), ["b", "c", "d", "e"]);
}

#[test]
fn continuation_that_reorders_artist_projection_invalidates_old_rows() {
    use goosic_protocol::{ArtistHeader, CatalogShelf, ShelfLayout};

    let mut state = ShellState::default();
    let route = Place::Entity {
        entity: EntityReference::Artist("UCartist".into()),
        title: "Test artist".into(),
    }
    .key();
    let first = state.begin_page(route.clone(), Direction::Push);
    assert!(state.finish_page(
        first,
        Some(CatalogPage {
            artist: Some(ArtistHeader::default()),
            tracks: vec![song("a")],
            shelves: vec![CatalogShelf {
                id: "top".into(),
                title: "Top songs".into(),
                items: vec![song("a"), song("b")],
                layout: ShelfLayout::List,
            }],
            next_cursor: Some("more".into()),
            ..Default::default()
        })
    ));
    let revision = state.row_revision();
    let next = state.begin_page(route, Direction::Continue);
    assert!(state.finish_page(
        next,
        Some(CatalogPage {
            tracks: vec![song("c")],
            ..Default::default()
        })
    ));
    let (tracks, _) = state.listed_view();
    assert_eq!(
        tracks
            .iter()
            .map(|t| t.video_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "c", "b"]
    );
    assert_ne!(state.row_revision(), revision);
}

#[test]
fn continued_playlists_keep_intentional_duplicate_songs() {
    let mut state = showing(EntityReference::Playlist("PL-1".into()), &["a", "b"]);
    let revision = state.row_revision();
    let next = state.begin_page(state.route.clone(), Direction::Continue);
    assert!(state.finish_page(
        next,
        Some(CatalogPage {
            tracks: vec![song("b"), song("c")],
            ..Default::default()
        })
    ));
    assert_eq!(
        state.row_revision(),
        revision,
        "append-only keeps exact old occurrences"
    );
    state.play_page(false);
    assert_eq!(upcoming(&state), ["b", "b", "c"]);
    assert_eq!(state.song_count().as_deref(), Some("4 songs"));
}

#[test]
fn implicit_natural_view_matches_shared_order_and_materialized_occurrences() {
    use goosic_shell_support::track_order::TrackOrder;

    let mut state = showing(
        EntityReference::Playlist("PL-1".into()),
        &["b", "a", "b", "c"],
    );
    state.next_cursor = Some("more".into());
    for order in TrackOrder::ALL {
        for filter in ["", "  ", "b", "nothing"] {
            state.track_order = order;
            state.track_filter = filter.into();
            let (tracks, projected) = state.listed_view();
            assert_eq!(projected.is_none(), !state.is_reordered());
            let expected = order.rows(&tracks, filter);
            let actual = projected.unwrap_or_else(|| (0..tracks.len()).collect());
            assert_eq!(actual, expected, "{order:?}, {filter:?}");
            assert_eq!(state.listed_rows().1, expected);
            let occurrences: Vec<_> = state.rows().into_iter().map(|(index, _)| index).collect();
            assert_eq!(occurrences, expected);
            assert_eq!(
                state.listed_song_count(&tracks).as_deref(),
                Some("4+ songs")
            );
        }
    }

    state.track_order = TrackOrder::Custom;
    state.track_filter = "b".into();
    let (_, rows) = state.listed_view();
    assert_eq!(rows, Some(vec![0, 2]), "both repeated occurrences remain");
    state.track_filter = "nothing".into();
    assert_eq!(state.listed_view().1, Some(Vec::new()));
    let no_page = ShellState::default();
    assert!(no_page.listed_view().0.is_empty());
    assert!(no_page.listed_view().1.is_none());
    assert!(no_page.listed_rows().1.is_empty());
}

#[test]
fn an_album_plays_on_from_the_row_that_was_chosen() {
    let mut state = album(&["a", "b", "c", "d"]);
    assert!(!state.page_is_queued());
    state.play_from_page(1);
    assert_eq!(played(&mut state), ["b"]);
    assert_eq!(upcoming(&state), ["c", "d"]);
    assert!(state.page_is_queued());
    assert_eq!(state.current_track().unwrap().title, "B");
    state.move_track(true, false, 0.);
    assert_eq!(played(&mut state), ["c"]);
    state.move_track(true, true, 0.);
    assert_eq!(played(&mut state), ["d"]);
    // Past the first seconds Previous starts the song again; before them it goes back.
    state.move_track(false, false, 30.);
    assert_eq!(state.take_orders(), [Order::SeekToStart]);
    state.move_track(false, false, 1.);
    assert_eq!(played(&mut state), ["c"]);
}

#[test]
fn an_albums_songs_are_played_with_its_cover() {
    let mut state = album(&["a"]);
    let cover = Some("https://lh3.googleusercontent.com/cover".to_owned());
    state.page.as_mut().unwrap().thumbnail = cover.clone();
    state.play_page(false);
    assert_eq!(state.current_track().unwrap().thumbnail, cover);
}

#[test]
fn a_shelf_card_starts_a_station_that_fills_from_the_catalog() {
    let mut state = showing(EntityReference::Category("mood".into()), &["a", "b"]);
    let seed = state.page.as_ref().unwrap().tracks[0].clone();
    state.play_from_shelf(seed);
    assert_eq!(played(&mut state), ["a"]);
    // The neighbours on the shelf are not the queue, and with no service nothing is invented.
    assert!(upcoming(&state).is_empty());
    assert!(!state.queue().radio_loading);

    // A late answer to a request the engine has given up on changes nothing.
    let page = CatalogPage {
        tracks: vec![song("z")],
        ..Default::default()
    };
    state.apply_reply(Reply::Radio(1, Some(page)));
    assert!(upcoming(&state).is_empty());
}

#[test]
fn an_advertisement_holds_the_song_the_listener_cannot_skip() {
    let mut state = album(&["a", "b", "c"]);
    state.play_from_page(0);
    state.take_orders();
    state.advertisement = true;
    let queue = state.queue();
    state.move_track(true, false, 0.);
    state.move_track(false, false, 0.);
    state.jump_to(queue.entries[2]);
    state.play_from_page(2);
    state.play_page(true);
    let seed: Track = state.page.as_ref().unwrap().tracks[2].clone();
    state.start_station(seed);
    let orders = state.take_orders();
    assert_eq!(orders.len(), 6);
    assert!(orders.iter().all(|order| matches!(order, Order::Say(_))));
    assert_eq!(state.queue(), queue);
}

#[test]
fn a_refused_song_is_named_and_passed_over() {
    let mut state = album(&["a", "b"]);
    state.play_from_page(0);
    state.take_orders();
    let refused = state.current_track().unwrap().clone();
    state.report_refused(&refused);
    state.move_track(true, true, 0.);
    let orders = state.take_orders();
    assert!(matches!(&orders[0], Order::Say(text) if text.contains("“A”")));
    assert!(matches!(&orders[1], Order::Play(track) if track.video_id == "b"));
}

#[test]
fn a_song_youtube_music_disabled_is_not_played_from_its_page() {
    let mut state = album(&["a", "b", "c"]);
    state.page.as_mut().unwrap().tracks[1].unavailable = true;
    state.play_from_page(1);
    let orders = state.take_orders();
    assert!(matches!(&orders[..], [Order::Say(text)] if text.contains("“B”")));
    assert!(state.current_track().is_none());

    state.play_from_page(0);
    assert_eq!(upcoming(&state), ["c"]);
    let songs = state.page.as_ref().unwrap().tracks.clone();
    state.take_orders();
    state.enqueue_next(songs[1..2].to_vec());
    assert_eq!(upcoming(&state), ["c"]);
    assert_eq!(
        state.take_orders(),
        [Order::Say("Nothing here can be played.".into())]
    );
}

#[test]
fn cleared_songs_come_back_whole_while_undo_is_offered() {
    let mut state = album(&["a", "b", "c"]);
    state.play_from_page(0);
    state.clear_upcoming(10.);
    assert!(upcoming(&state).is_empty());
    state.undo_clear(11.);
    assert_eq!(upcoming(&state), ["b", "c"]);
    let last = *state.queue().entries.last().unwrap();
    state.remove_from_queue(last);
    assert!(state.queue_track(last).is_none());
}

#[test]
fn shuffle_and_repeat_never_ask_for_a_song() {
    let mut state = album(&["a", "b", "c"]);
    state.play_from_page(0);
    state.take_orders();
    state.toggle_shuffle();
    assert!(state.queue().shuffle);
    state.cycle_repeat();
    assert_ne!(state.queue().repeat, RepeatMode::Off);
    state.set_sleep_at_end_of_song(true);
    assert!(played(&mut state).is_empty());
    state.move_track(true, true, 0.);
    assert!(state.take_orders().contains(&Order::StopForSleep));
}

#[test]
fn a_moved_song_keeps_the_playing_one_and_stops_at_the_ends() {
    let mut state = album(&["a", "b", "c", "d"]);
    state.play_from_page(1);
    let last = *state.queue().entries.last().unwrap();
    let playing = state.current_track().unwrap().video_id.clone();
    state.move_in_queue(last, 0);
    assert_eq!(state.queue().entries[0], last);
    assert_eq!(state.current_track().unwrap().video_id, playing);
    state.move_in_queue(last, 99);
    assert_eq!(state.queue().entries.last(), Some(&last));
    let before = state.queue().entries;
    state.move_in_queue(u64::MAX, 0);
    assert_eq!(state.queue().entries, before);
}

#[test]
fn undo_does_not_resurrect_entries_whose_metadata_was_discarded() {
    let mut state = album(&["a", "b", "c", "d"]);
    state.play_from_page(1);
    state.take_orders();
    let old = state.queue();
    let removed = old.entries[2..].to_vec();
    state.clear_upcoming(10.0);
    assert!(removed.iter().all(|id| state.queue_track(*id).is_some()));
    state.move_track(false, false, 1.0);
    assert!(removed.iter().all(|id| state.queue_track(*id).is_none()));
    state.move_track(true, false, 0.0);
    state.take_orders();

    // Once GPUI prunes the old metadata, the engine must never offer the old
    // Undo again even if the listener goes back to the original playing entry.
    assert_eq!(state.queue().undo_deadline, None);
    state.undo_clear(13.0);
    assert_eq!(state.queue().entries, old.entries[..2]);
    assert!(state
        .queue()
        .entries
        .iter()
        .all(|id| state.queue_track(*id).is_some()));
    assert!(played(&mut state).is_empty());
}

#[test]
fn a_looked_up_album_fills_the_song_that_came_without_one() {
    let mut state = ShellState::default();
    let track = Track::from_catalog(&song("a")).unwrap();
    let mut found = song("a");
    found.album = Some("First Light".into());
    found.album_id = Some("MPREb_first".into());
    assert!(state.with_album(&track).album_id.is_none());

    let page = CatalogPage {
        tracks: vec![found],
        ..Default::default()
    };
    state.apply_reply(Reply::Album("a".into(), Some(page)));
    let filled = state.with_album(&track);
    assert_eq!(filled.album_id.as_deref(), Some("MPREb_first"));
    assert_eq!(filled.album, "First Light");

    // A song on no album stays without one, and a failed lookup changes nothing.
    state.apply_reply(Reply::Album("a".into(), Some(CatalogPage::default())));
    assert!(state.with_album(&track).album_id.is_none());
    state.apply_reply(Reply::Album("a".into(), None));
    assert!(state.with_album(&track).album_id.is_none());
}
