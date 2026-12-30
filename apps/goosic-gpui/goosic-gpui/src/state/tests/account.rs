use super::super::{Heard, Order, Place, Playlists, Portrait, Section, ShellState, LIKED_MUSIC};
use crate::web_host::protocol::{
    Change, Code, Command, Engine, Event, OwnPlaylist, Rating, Reader,
};
use goosic_protocol::{
    AccountSummary, AccountsSnapshot, CatalogItem, CatalogItemKind, CatalogPage,
};
use goosic_shell_support::bridge::GUEST_PROFILE_ID;
use goosic_shell_support::navigation::EntityReference;
use std::num::NonZeroU64;

const ID: &str = "11111111-1111-4111-8111-111111111111";
const PROFILE: &str = "22222222-2222-4222-8222-222222222222";

fn snapshot(epoch: u64, active: bool) -> AccountsSnapshot {
    AccountsSnapshot {
        active_account_id: active.then(|| ID.to_owned()),
        epoch,
        accounts: vec![AccountSummary {
            id: ID.into(),
            webkit_profile_id: PROFILE.into(),
            display_name: "Example".into(),
            email: None,
            channel: None,
            avatar_url: None,
        }],
    }
}

fn commands(state: &mut ShellState) -> Vec<Command> {
    let orders = state.take_orders().into_iter();
    orders
        .filter_map(|order| match order {
            Order::Host(command) => Some(command),
            _ => None,
        })
        .collect()
}

fn signed_in() -> (ShellState, Vec<Command>) {
    let mut state = ShellState::default();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert!(state.take_snapshot(snapshot(1, true)));
    let sent = commands(&mut state);
    (state, sent)
}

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

fn playlist(id: &str) -> Place {
    Place::Entity {
        entity: EntityReference::Playlist(id.into()),
        title: "Mine".into(),
    }
}

/// The id of the last thing asked, and answers it with a page.
fn answer(state: &mut ShellState, songs: &[&str], entries: &[&str], cursor: Option<u64>) {
    let request = asked(state);
    state.hear(Event::Page {
        request_id: request,
        page: Box::new(CatalogPage {
            title: "Mine".into(),
            tracks: songs.iter().map(|name| song(name)).collect(),
            ..Default::default()
        }),
        entries: entries.iter().map(|id| Some((*id).to_owned())).collect(),
        cursor: cursor.and_then(NonZeroU64::new),
    });
}

fn asked(state: &mut ShellState) -> NonZeroU64 {
    let sent = commands(state);
    match sent.last() {
        Some(Command::Read { request_id, .. } | Command::Change { request_id, .. }) => *request_id,
        other => panic!("nothing was asked: {other:?}"),
    }
}

fn own(state: &mut ShellState, sent: &[Command], id: &str) {
    let listing = sent.iter().find_map(|command| match command {
        Command::Change {
            request_id,
            change: Change::ListUserPlaylists {},
        } => Some(*request_id),
        _ => None,
    });
    state.hear(Event::Changed {
        request_id: listing.expect("the playlists were asked for"),
        playlist_id: None,
        playlists: vec![OwnPlaylist {
            id: id.into(),
            title: "Mine".into(),
            subtitle: String::new(),
            thumbnail: None,
        }],
    });
}

fn shown(state: &ShellState) -> Vec<String> {
    let rows = state.rows().into_iter();
    rows.map(|(_, track)| track.video_id).collect()
}

#[test]
fn known_playlist_rows_match_the_single_lookup_and_keep_opening_order() {
    let mut state = ShellState::default();
    let playlist = |id: &str, title: &str| OwnPlaylist {
        id: id.into(),
        title: title.into(),
        subtitle: String::new(),
        thumbnail: None,
    };
    state.library.playlists = vec![
        playlist("VLPL2", "First two"),
        playlist("PL1", "One"),
        playlist("PL2", "Duplicate two"),
    ];
    let ids = ["PL1", "PL2", "VLPL2", "PL_missing"].map(str::to_owned);
    state.library.playlists_are = Playlists::Known;
    let check = |state: &ShellState| {
        for (expected, (id, live)) in ids.iter().zip(state.known_owned_playlist_rows(&ids)) {
            assert_eq!(id, expected.as_str());
            assert_eq!(
                live.map(|playlist| playlist.title.as_str()),
                state
                    .own_playlist(id)
                    .map(|playlist| playlist.title.as_str())
            );
        }
    };
    check(&state);
    assert_eq!(
        state
            .known_owned_playlist_rows(&ids)
            .map(|(_, live)| live.map(|playlist| playlist.title.as_str()))
            .collect::<Vec<_>>(),
        [Some("One"), Some("First two"), Some("First two"), None]
    );
    state.library.playlists.swap(0, 2);
    state.library.playlists.remove(1);
    check(&state);
    assert_eq!(
        state
            .known_owned_playlist_rows(&ids)
            .map(|(_, live)| live.map(|playlist| playlist.title.as_str()))
            .collect::<Vec<_>>(),
        [None, Some("Duplicate two"), Some("Duplicate two"), None]
    );
    for status in [Playlists::Unknown, Playlists::Failed] {
        state.library.playlists_are = status;
        let rows: Vec<_> = state.known_owned_playlist_rows(&ids).collect();
        assert_eq!(rows.len(), ids.len());
        assert!(rows.iter().all(|(_, live)| live.is_none()));
    }
}

#[test]
fn playlist_menu_and_create_intents_cannot_cross_a_real_account_snapshot_transition() {
    use crate::web_host::protocol::Privacy;
    use goosic_shell_support::catalog::Track;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let first = state.playlist_intent().unwrap();
    let track = Track::from_catalog(&song("synthetic")).unwrap();
    commands(&mut state);
    // Positive control: the same account's exact playlist and track are sent.
    state.add_to_playlist_for(&first, "PL1", &track).unwrap();
    assert!(commands(&mut state).iter().any(|c| matches!(c,
        Command::Change { change: Change::AddToPlaylist { playlist_id, video_id }, ..}
        if playlist_id == "PL1" && video_id == &track.video_id)));

    let mut switched = snapshot(2, true);
    switched.accounts[0].id = "33333333-3333-4333-8333-333333333333".into();
    switched.accounts[0].webkit_profile_id = "44444444-4444-4444-8444-444444444444".into();
    switched.active_account_id = Some(switched.accounts[0].id.clone());
    assert!(state.take_snapshot(switched));
    let sent = commands(&mut state);
    own(&mut state, &sent, "PL2");
    let second = state.playlist_intent().unwrap();
    assert_ne!(first, second);
    commands(&mut state);
    // The new account's list is now available. A stale old menu could otherwise add to it,
    // and a stale create dialog could make a playlist in it.
    assert!(state.add_to_playlist_for(&first, "PL2", &track).is_err());
    assert!(state
        .create_playlist_for(Some(&first), "Old draft", Privacy::Private, Some(&track))
        .is_err());
    assert!(state.add_to_playlist_for(&second, "PL1", &track).is_err());
    assert!(
        commands(&mut state).is_empty(),
        "no host action from stale intent or departed playlist"
    );
    let mut invalid = track.clone();
    invalid.video_id.clear();
    assert!(state.add_to_playlist_for(&second, "PL2", &invalid).is_err());
    assert!(state
        .create_playlist_for(Some(&second), "No track", Privacy::Private, Some(&invalid))
        .is_err());
    assert!(commands(&mut state).is_empty());
    // A deliberately reopened dialog in the current profile is still functional.
    state
        .create_playlist_for(Some(&second), "New draft", Privacy::Private, Some(&track))
        .unwrap();
    assert!(commands(&mut state).iter().any(|c| matches!(c,
        Command::Change { change: Change::CreatePlaylist { title, video_ids, .. }, ..}
        if title == "New draft" && video_ids == &vec![track.video_id.clone()])));
}

#[test]
fn local_inbox_uses_only_the_confirmed_canonical_active_profile() {
    let mut state = ShellState::default();
    assert!(state.inbox_profile().is_none());
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert!(state.inbox_profile().is_none());
    state.take_snapshot(snapshot(1, false));
    assert_eq!(state.inbox_profile(), Some(GUEST_PROFILE_ID));
    state.take_snapshot(snapshot(2, true));
    assert_eq!(state.inbox_profile().unwrap().to_string(), PROFILE);
    let mut renewed = snapshot(3, true);
    let other = "33333333-3333-4333-8333-333333333333";
    renewed.accounts[0].webkit_profile_id = other.into();
    state.take_snapshot(renewed);
    assert_eq!(
        state.inbox_profile().unwrap().to_string(),
        other,
        "account ID is unchanged, profile is not"
    );
    state.session_expired = true;
    assert!(state.inbox_profile().is_none());
    state.session_expired = false;
    state.accounts_failed = true;
    assert!(state.inbox_profile().is_none());
    state.accounts_failed = false;
    state.open_profile = Some(GUEST_PROFILE_ID.to_string());
    assert!(
        state.inbox_profile().is_none(),
        "no guest fallback from a signed-in scope"
    );
    state.take_snapshot(snapshot(4, false));
    assert_eq!(state.inbox_profile(), Some(GUEST_PROFILE_ID));
    state.host_gone();
    assert!(state.inbox_profile().is_none());
}

#[test]
fn no_profile_opens_until_it_is_known_whose() {
    let mut state = ShellState::default();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert!(commands(&mut state).is_empty());
    state.take_snapshot(AccountsSnapshot::default());
    assert_eq!(
        commands(&mut state),
        [Command::Open {
            webkit_profile_id: GUEST_PROFILE_ID.to_string()
        }]
    );
}

#[test]
fn an_accounts_profile_opens_before_anything_is_asked_of_it() {
    let (state, sent) = signed_in();
    assert_eq!(
        sent[0],
        Command::Open {
            webkit_profile_id: PROFILE.into()
        }
    );
    assert!(matches!(sent[1], Command::Change { .. }));
    assert!(matches!(sent[2], Command::Read { .. }));
    assert!(matches!(sent[3], Command::Picture { .. }));
    assert!(matches!(sent[4], Command::Membership { .. }));
    assert_eq!(state.library.playlists_are, Playlists::Loading);
}

#[test]
fn what_was_asked_before_the_host_was_ready_waits_for_the_profile() {
    let mut state = ShellState::default();
    state.take_snapshot(snapshot(1, true));
    assert!(commands(&mut state).is_empty());
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert_eq!(commands(&mut state).len(), 5);
}

#[test]
fn a_membership_is_the_answer_to_what_was_asked_and_goes_with_its_account() {
    let (mut state, sent) = signed_in();
    let Command::Membership { request_id } = sent[4] else {
        panic!("{:?}", sent[4]);
    };
    state.hear(Event::Membership {
        request_id,
        premium: Some(true),
    });
    assert_eq!(state.library.premium, Some(true));
    // A second answer to the same question is not one.
    state.hear(Event::Membership {
        request_id,
        premium: Some(false),
    });
    assert_eq!(state.library.premium, Some(true));
    assert!(state.switch_account(None).is_ok());
    state.take_orders();
    state.account_changed(Some(snapshot(2, false)));
    assert_eq!(state.library.premium, None);
}

#[test]
fn an_advertisement_notes_the_players_session_beside_the_accounts() {
    let advertised = || Event::Advertised {
        generation: 1,
        signed_in: Some(false),
        premium: None,
    };
    let (mut state, _) = signed_in();
    state.library.premium = Some(true);
    state.hear(advertised());
    assert_eq!(
        state.library.advertisement_note.as_deref(),
        Some(
            "advertisement on an account: player signed in: no, player Premium: not said, \
             account Premium: yes, session ended: no"
        )
    );
    let mut guest = ShellState::default();
    guest.hear(advertised());
    assert_eq!(guest.library.advertisement_note, None);
}

#[test]
fn leaving_an_account_stops_the_music_first_and_changes_the_profile_last() {
    let (mut state, _) = signed_in();
    assert!(state.switch_account(None).is_ok());
    assert!(state.account_busy());
    assert_eq!(state.take_orders(), [Order::Quiet]);
    // Rust agreed: only now does the host change hands.
    state.account_changed(Some(snapshot(2, false)));
    assert!(!state.signed_in() && !state.account_busy());
    assert_eq!(
        commands(&mut state),
        [
            Command::Close {
                webkit_profile_id: PROFILE.into()
            },
            Command::Open {
                webkit_profile_id: GUEST_PROFILE_ID.to_string()
            }
        ]
    );
}

#[test]
fn a_refused_change_leaves_the_account_and_its_profile_alone() {
    let (mut state, _) = signed_in();
    assert!(state.switch_account(None).is_ok());
    state.quieted(None);
    assert!(state.signed_in() && !state.account_busy());
    assert!(commands(&mut state).is_empty());
}

#[test]
fn signing_out_erases_the_profile_after_it_has_closed() {
    let (mut state, _) = signed_in();
    assert!(state.sign_out().is_ok());
    let mut gone = snapshot(2, false);
    gone.accounts.clear();
    state.account_changed(Some(gone));
    let sent = commands(&mut state);
    assert!(matches!(&sent[0], Command::Close { .. }));
    assert!(matches!(&sent[1], Command::Open { .. }));
    assert_eq!(
        sent[2],
        Command::Erase {
            webkit_profile_id: PROFILE.into()
        }
    );
}

#[test]
fn a_cancelled_sign_in_changes_nothing() {
    use crate::web_host::protocol::LoginState;
    let mut state = ShellState::default();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    state.take_snapshot(AccountsSnapshot::default());
    commands(&mut state);
    assert!(state.sign_in().is_ok());
    let Some(Command::Begin { request_id }) = commands(&mut state).pop() else {
        panic!("the window was not asked for");
    };
    assert!(state.sign_in().is_err(), "one at a time");
    state.hear(Event::Login {
        request_id,
        state: LoginState::Cancelled,
    });
    assert!(!state.account_busy() && !state.signed_in());
}

#[test]
fn accounts_wait_for_an_advertisement() {
    let (mut state, _) = signed_in();
    state.advertisement = true;
    assert!(state.switch_account(None).is_err());
    assert!(!state.account_busy());
}

#[test]
fn a_library_page_needs_an_account_and_a_live_session() {
    let mut state = ShellState::default();
    state.take_snapshot(AccountsSnapshot::default());
    assert!(state.show_library_section(Section::Albums).is_ok());
    assert!(state.page.is_some() && commands(&mut state).is_empty());

    let (mut state, _) = signed_in();
    assert!(state.show_library_section(Section::Albums).is_ok());
    let request = asked(&mut state);
    state.hear(Event::Error {
        code: Code::SignedOut,
        request_id: Some(request),
    });
    assert!(state.session_expired && state.signed_in());
    assert!(state.failed().is_some());
}

#[test]
fn a_playlist_goes_on_with_the_reader_that_began_it() {
    let (mut state, _) = signed_in();
    let place = playlist("PL1");
    let _ = state.browse(place.key(), super::super::navigation::Direction::Push);
    answer(&mut state, &["a", "b"], &["1", "2"], Some(7));
    assert_eq!(state.song_count().as_deref(), Some("2+ songs"));
    assert!(state.load_more().is_ok());
    let sent = commands(&mut state);
    let Some(Command::Read {
        request_id,
        reader: Reader::Browse { browse_id, .. },
        cursor,
    }) = sent.last()
    else {
        panic!("not read on: {sent:?}");
    };
    assert_eq!((browse_id.as_str(), cursor.unwrap().get()), ("VLPL1", 7));
    state.hear(Event::Page {
        request_id: *request_id,
        page: Box::new(CatalogPage {
            tracks: vec![song("c")],
            ..Default::default()
        }),
        entries: vec![Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a", "b", "c"]);
}

#[test]
fn an_edit_shows_once_the_account_has_made_it() {
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let place = playlist("VLPL1");
    let _ = state.browse(place.key(), super::super::navigation::Direction::Push);
    answer(&mut state, &["a", "b", "a"], &["1", "2", "3"], None);
    assert!(state.can_edit_page());

    // The last of two copies of one song goes, and only that one.
    assert!(state.remove_from_page_playlist(2).is_ok());
    assert_eq!(shown(&state), ["a", "b", "a"]);
    let request_id = asked(&mut state);
    state.hear(Event::Changed {
        request_id,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(shown(&state), ["a", "b"]);

    assert!(state.move_in_page_playlist(0, false).is_ok());
    let request_id = asked(&mut state);
    state.hear(Event::Changed {
        request_id,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(shown(&state), ["b", "a"]);

    assert!(state.move_in_page_playlist(1, true).is_ok());
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        code: Code::Unavailable,
        request_id: Some(request_id),
    });
    assert_eq!(shown(&state), ["b", "a"], "a refused move shows nothing");
}

fn playlist_for_move(entries: &[Option<&str>], truncated: bool, cursor: Option<u64>) -> ShellState {
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    let request_id = asked(&mut state);
    state.hear(Event::Page {
        request_id,
        page: Box::new(CatalogPage {
            title: "Mine".into(),
            truncated,
            tracks: (0..entries.len())
                .map(|i| song(&format!("song-{i}")))
                .collect(),
            ..Default::default()
        }),
        entries: entries.iter().map(|id| id.map(str::to_owned)).collect(),
        cursor: cursor.and_then(NonZeroU64::new),
    });
    state.take_orders();
    state
}

#[test]
fn moving_a_playlist_row_never_turns_a_missing_target_into_the_end() {
    for (entries, row, up) in [
        ([Some("one"), None, Some("three")], 2, true),
        ([Some("one"), Some("two"), None], 0, false),
    ] {
        let mut state = playlist_for_move(&entries, false, None);
        assert!(!state.can_move_in_page_playlist(row, up));
        assert!(state.move_in_page_playlist(row, up).is_err());
        assert!(
            commands(&mut state).is_empty(),
            "no remote edit was requested"
        );
    }
    for (truncated, cursor) in [(true, None), (false, Some(7))] {
        let mut state = playlist_for_move(&[Some("one"), Some("two")], truncated, cursor);
        assert!(!state.can_move_in_page_playlist(0, false));
        assert!(state.move_in_page_playlist(0, false).is_err());
        assert!(
            commands(&mut state).is_empty(),
            "loaded end is not playlist end"
        );
    }
    let mut complete = playlist_for_move(&[Some("one"), Some("two")], false, None);
    assert!(complete.can_move_in_page_playlist(0, false));
    complete.move_in_page_playlist(0, false).unwrap();
    assert!(matches!(
        commands(&mut complete).as_slice(),
        [Command::Change {
            change: Change::MovePlaylistItem {
                successor_set_video_id: None,
                ..
            },
            ..
        }]
    ));

    let mut changed_view =
        playlist_for_move(&[Some("one"), Some("two"), Some("three")], false, None);
    assert!(changed_view.can_move_in_page_playlist(0, false));
    changed_view.track_order = goosic_shell_support::track_order::TrackOrder::Title;
    assert!(!changed_view.can_move_in_page_playlist(0, false));
    assert!(changed_view.move_in_page_playlist(0, false).is_err());
    assert!(
        commands(&mut changed_view).is_empty(),
        "stale menu cannot edit sorted rows"
    );
}

/// Names the row at `place`, reads the page again as these songs and entries, and says where that
/// row is then.
fn after_reading(
    state: &mut ShellState,
    place: usize,
    songs: &[&str],
    entries: &[&str],
) -> Option<usize> {
    let track = state.rows()[place].1.clone();
    let row = state.page_row(place, &track).unwrap();
    state.refresh_page();
    answer(state, songs, entries, None);
    state.place_of(&row)
}

#[test]
fn a_row_is_found_by_its_own_entry_or_not_at_all() {
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["a", "b", "a"], &["1", "2", "3"], None);
    let read = after_reading;
    let songs = ["z", "a", "b", "a"];
    assert_eq!(read(&mut state, 2, &songs, &["9", "1", "2", "3"]), Some(3));
    // The other copy of the song is not the one that was chosen.
    assert_eq!(read(&mut state, 3, &["a", "b"], &["1", "2"]), None);

    // What is on screen is another song than the one that was pressed.
    let other = state.rows()[1].1.clone();
    assert!(state.page_row(0, &other).is_none());

    // Playlists use the same ids for their entries.
    let row = state.page_row(1, &other).unwrap();
    let _ = state.browse(
        playlist("PL2").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    assert_eq!(state.place_of(&row), None);
}

#[test]
fn copies_without_entries_are_told_apart_only_while_all_are_there() {
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["a", "b", "a"], &[], None);
    let read = after_reading;
    assert_eq!(read(&mut state, 2, &["z", "a", "b", "a"], &[]), Some(3));
    assert_eq!(read(&mut state, 2, &["b", "a"], &[]), Some(0));
    assert_eq!(read(&mut state, 1, &["a", "b", "a"], &[]), None);
    assert_eq!(read(&mut state, 0, &["b", "a"], &[]), None);
}

#[test]
fn nothing_is_done_to_a_row_that_has_gone_and_the_listener_hears_it() {
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    let track = state.rows()[0].1.clone();
    let row = state.page_row(0, &track).unwrap();
    state.refresh_page();
    answer(&mut state, &["b"], &["2"], None);
    let said = [Order::Say("The list changed. Choose “A” again.".into())];
    state.play_row(&row);
    assert_eq!(state.take_orders(), said);
    state.at_row(&row, |state, place| {
        let _ = state.remove_from_page_playlist(place);
    });
    assert_eq!(state.take_orders(), said);
    assert!(state.queue().entries.is_empty());
}

/// Plays the row at `place` once `meanwhile` has changed the page, and says where in the list the
/// queue began.
fn played(
    state: &mut ShellState,
    place: usize,
    meanwhile: impl FnOnce(&mut ShellState),
) -> Option<usize> {
    let track = state.rows()[place].1.clone();
    let row = state.page_row(place, &track).unwrap();
    meanwhile(state);
    state.take_orders();
    state.play_row(&row);
    let said = |order: &Order| matches!(order, Order::Say(_));
    assert!(!state.take_orders().iter().any(said));
    assert_eq!(state.current_track().unwrap().video_id, track.video_id);
    state.queue().current
}

#[test]
fn a_song_plays_when_another_copy_of_it_has_come_or_its_own_has_gone() {
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    // The rest of the page holds the song a second time.
    answer(&mut state, &["b", "a"], &[], Some(7));
    let more = |state: &mut ShellState| {
        state.load_more().unwrap();
        answer(state, &["c", "a"], &[], None);
    };
    assert_eq!(played(&mut state, 1, more), Some(1));

    state.refresh_page();
    answer(&mut state, &["a", "b", "a"], &["1", "2", "3"], None);
    // The page is read again without its entries, as the public catalog answers it.
    let nameless = |state: &mut ShellState| {
        state.refresh_page();
        answer(state, &["a", "b", "a"], &[], None);
    };
    assert_eq!(played(&mut state, 2, nameless), Some(2));

    state.refresh_page();
    answer(&mut state, &["a", "b", "a"], &["1", "2", "3"], None);
    let shorter = |state: &mut ShellState| {
        state.refresh_page();
        answer(state, &["a", "b"], &["1", "2"], None);
    };
    assert_eq!(played(&mut state, 2, shorter), Some(0));
}

#[test]
fn a_row_of_a_sorted_playlist_plays_from_where_it_is_shown() {
    use goosic_shell_support::track_order::TrackOrder;
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["c", "a", "b"], &["1", "2", "3"], None);
    state.track_order = TrackOrder::Title;
    let (place, track) = state.rows()[2].clone();
    let row = state.page_row(place, &track).unwrap();
    state.play_row(&row);
    assert_eq!(state.current_track().unwrap().video_id, "c");
}

#[test]
fn a_song_taken_out_of_liked_music_leaves_the_page() {
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist(LIKED_MUSIC).key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["a", "b"], &[], None);
    assert_eq!(state.rating_of("a"), Rating::Like);
    let track = state.rows()[0].1.clone();
    assert!(state.toggle_rating(&track, Rating::Like).is_ok());
    let request_id = asked(&mut state);
    state.hear(Event::Changed {
        request_id,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(state.rating_of("a"), Rating::Indifferent);
    assert_eq!(shown(&state), ["b"]);
}

#[test]
fn a_second_visit_shows_the_last_answer_while_it_is_read_again() {
    use super::super::navigation::Direction;
    let (mut state, _) = signed_in();
    let place = playlist("PL1").key();
    let _ = state.browse(place.clone(), Direction::Push);
    answer(&mut state, &["a"], &[], None);
    let _ = state.show_library_section(Section::Playlists);
    answer(&mut state, &[], &[], None);
    let _ = state.browse(place, Direction::Push);
    assert_eq!(shown(&state), ["a"]);
    assert!(state.loading().is_none());
    answer(&mut state, &["a", "b"], &[], None);
    assert_eq!(shown(&state), ["a", "b"]);
}

#[test]
fn a_sorted_playlist_plays_in_the_order_shown() {
    use goosic_shell_support::track_order::TrackOrder;
    let (mut state, _) = signed_in();
    let _ = state.browse(
        playlist("PL1").key(),
        super::super::navigation::Direction::Push,
    );
    answer(&mut state, &["c", "a", "b"], &[], None);
    state.track_order = TrackOrder::Title;
    assert_eq!(shown(&state), ["a", "b", "c"]);
    state.take_orders();
    state.play_from_page(1);
    let queue = state.queue();
    let titles: Vec<_> = queue
        .entries
        .iter()
        .filter_map(|entry| state.queue_track(*entry))
        .map(|track| track.video_id.as_str())
        .collect();
    assert_eq!(titles, ["a", "b", "c"]);
    assert_eq!(state.current_track().unwrap().video_id, "b");
}

const NEW_PROFILE: &str = "33333333-3333-4333-8333-333333333333";

/// Signs in up to the host being asked to keep the profile, with Rust agreeing to everything.
/// Gives back the request.
fn until_kept(state: &mut ShellState, again: bool) -> NonZeroU64 {
    let started = if again {
        state.sign_in_again()
    } else {
        state.sign_in()
    };
    assert!(started.is_ok());
    let Some(Command::Begin { request_id }) = commands(state).pop() else {
        panic!("the window was not asked for");
    };
    let id = if again {
        ID
    } else {
        "44444444-4444-4444-8444-444444444444"
    };
    let previous = again.then(|| state.account().unwrap().clone());
    let mut stored = state.accounts.clone().unwrap();
    stored.epoch += 1;
    stored.accounts.retain(|account| account.id != id);
    stored.accounts.push(AccountSummary {
        id: id.into(),
        webkit_profile_id: NEW_PROFILE.into(),
        display_name: "New".into(),
        email: None,
        channel: None,
        avatar_url: None,
    });
    state.stored_for_test(request_id, id, "New", previous);
    state.account_changed(Some(stored.clone()));
    assert_eq!(state.take_orders(), [Order::Quiet]);
    stored.epoch += 1;
    stored.active_account_id = Some(id.into());
    state.account_changed(Some(stored));
    assert_eq!(commands(state), [Command::Commit { request_id }]);
    request_id
}

#[test]
fn a_renewed_session_replaces_the_old_one_only_once_the_host_has_kept_it() {
    use crate::web_host::protocol::LoginState;
    let (mut state, _) = signed_in();
    let request_id = until_kept(&mut state, true);
    assert!(state.account_busy());
    assert_eq!(state.account().unwrap().webkit_profile_id, PROFILE);
    state.hear(Event::Login {
        request_id,
        state: LoginState::SignedIn,
    });
    assert_eq!(state.account().unwrap().webkit_profile_id, NEW_PROFILE);
    assert!(!state.account_busy());
    assert!(commands(&mut state).contains(&Command::Erase {
        webkit_profile_id: PROFILE.into()
    }));
}

#[test]
fn a_profile_the_host_could_not_keep_leaves_the_old_session_alone() {
    use crate::web_host::protocol::LoginState;
    let failures: [fn(&mut ShellState, NonZeroU64); 3] = [
        |state, request_id| {
            state.hear(Event::Login {
                request_id,
                state: LoginState::Failed,
            })
        },
        |state, request_id| {
            state.hear(Event::Error {
                code: Code::InvalidCommand,
                request_id: Some(request_id),
            })
        },
        |state, _| state.host_gone(),
    ];
    for fail in failures {
        let (mut state, _) = signed_in();
        let request_id = until_kept(&mut state, true);
        fail(&mut state, request_id);
        assert!(!state.account_busy());
        assert_eq!(state.account().unwrap().webkit_profile_id, PROFILE);
        let sent = commands(&mut state);
        assert!(!sent.iter().any(|one| matches!(one, Command::Erase { .. })));

        // A new account gives way to the one that was active.
        let (mut state, _) = signed_in();
        let request_id = until_kept(&mut state, false);
        fail(&mut state, request_id);
        assert!(state.take_orders().contains(&Order::Quiet));
        assert!(state.account_busy());
        state.account_changed(Some(snapshot(9, true)));
        assert!(!state.account_busy());
        assert_eq!(state.account().unwrap().id, ID);
    }
}

#[test]
fn what_one_account_asked_for_never_reaches_the_next() {
    let mut state = ShellState::default();
    state.take_snapshot(snapshot(1, true));
    assert!(!state.waiting.is_empty());
    let mut next = snapshot(2, true);
    next.active_account_id = Some("55555555-5555-4555-8555-555555555555".into());
    next.accounts[0].id = "55555555-5555-4555-8555-555555555555".into();
    next.accounts[0].webkit_profile_id = NEW_PROFILE.into();
    let old = state.waiting.clone();
    state.take_snapshot(next);
    assert!(!state.waiting.iter().any(|command| old.contains(command)));
    state.take_snapshot(snapshot(3, false));
    assert!(state.waiting.is_empty());
}

#[test]
fn a_copy_that_could_not_be_read_again_is_still_only_the_first_part() {
    use super::super::navigation::Direction;
    let (mut state, _) = signed_in();
    let place = playlist("PL1").key();
    let _ = state.browse(place.clone(), Direction::Push);
    answer(&mut state, &["a", "b"], &[], Some(7));
    let _ = state.show_library_section(Section::Playlists);
    answer(&mut state, &[], &[], None);
    let _ = state.browse(place, Direction::Push);
    assert!(state.refreshing());
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        code: Code::Unavailable,
        request_id: Some(request_id),
    });
    assert!(!state.refreshing());
    assert_eq!(state.song_count().as_deref(), Some("2+ songs"));
    assert!(state.load_more().is_ok());
    let sent = commands(&mut state);
    assert!(matches!(
        sent.last(),
        Some(Command::Read { cursor: Some(handle), .. }) if handle.get() == 7
    ));
}

#[test]
fn a_page_whose_host_went_is_read_again_by_the_next_one() {
    use super::super::navigation::Direction;
    let (mut state, _) = signed_in();
    let _ = state.browse(playlist("PL1").key(), Direction::Push);
    answer(&mut state, &["a", "b"], &[], Some(7));
    state.host_gone();
    assert_eq!(state.song_count().as_deref(), Some("2+ songs"));
    assert!(state.load_more().is_err(), "the old host's cursor is gone");
    state.host_starting();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert!(state.refreshing());
    assert_eq!(shown(&state), ["a", "b"]);
    answer(&mut state, &["a", "b"], &[], Some(1));
    assert!(state.load_more().is_ok());

    // A page that had arrived whole is left alone.
    let (mut state, _) = signed_in();
    let _ = state.browse(playlist("PL1").key(), Direction::Push);
    answer(&mut state, &["a", "b"], &[], None);
    state.host_gone();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    assert!(!state.refreshing());
}

#[test]
fn a_cursor_the_host_let_go_has_the_page_read_again() {
    use super::super::navigation::Direction;
    let (mut state, _) = signed_in();
    let _ = state.browse(playlist("PL1").key(), Direction::Push);
    answer(&mut state, &["a", "b"], &[], Some(7));
    assert!(state.load_more().is_ok());
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        code: Code::InvalidCommand,
        request_id: Some(request_id),
    });
    assert!(state.refreshing() && !state.more_failed());
    assert_eq!(state.song_count().as_deref(), Some("2+ songs"));
    // Any other failure leaves the cursor to be tried again.
    answer(&mut state, &["a", "b"], &[], Some(8));
    assert!(state.load_more().is_ok());
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        code: Code::Unavailable,
        request_id: Some(request_id),
    });
    assert!(state.more_failed() && !state.refreshing());
}

#[test]
fn acknowledged_removal_supersedes_an_older_refresh_without_resurrecting_rows() {
    use super::super::navigation::Direction;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let route = playlist("PL1").key();
    state.browse(route.clone(), Direction::Push).unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    state.refresh_page();
    let stale = asked(&mut state);
    let before_rows = state.row_revision();
    state.remove_from_page_playlist(1).unwrap();
    let removal = asked(&mut state);
    state.hear(Event::Changed {
        request_id: removal,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(shown(&state), ["a"]);
    assert_ne!(state.row_revision(), before_rows);
    assert!(state.refreshing());
    let fresh = asked(&mut state);
    assert_ne!(stale, fresh);
    state.hear(Event::Page {
        request_id: stale,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into())],
        cursor: None,
    });
    assert_eq!(
        shown(&state),
        ["a"],
        "the earlier response must not resurrect the removed song"
    );
    assert!(state.refreshing());
    state.hear(Event::Page {
        request_id: fresh,
        page: Box::new(CatalogPage {
            tracks: vec![song("a")],
            ..Default::default()
        }),
        entries: vec![Some("1".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a"]);
    assert!(!state.refreshing());
    assert_eq!(state.route, route);
}

#[test]
fn a_removal_during_continuation_restarts_the_affected_page_without_appending_stale_rows() {
    use super::super::navigation::Direction;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let route = playlist("PL1").key();
    state.browse(route.clone(), Direction::Push).unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], Some(7));
    state.load_more().unwrap();
    let stale = asked(&mut state);
    state.remove_from_page_playlist(1).unwrap();
    let removal = asked(&mut state);
    state.hear(Event::Changed {
        request_id: removal,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert!(state.refreshing() && !state.loading_more());
    assert!(state.next_cursor.is_none());
    assert_eq!(state.song_count().as_deref(), Some("1+ songs"));
    let fresh = asked(&mut state);
    state.hear(Event::Page {
        request_id: stale,
        page: Box::new(CatalogPage {
            tracks: vec![song("c")],
            ..Default::default()
        }),
        entries: vec![Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a"]);
    state.hear(Event::Page {
        request_id: fresh,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("c")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a", "c"]);
    assert_eq!(state.song_count().as_deref(), Some("2 songs"));
    assert_eq!(state.route, route);
}

#[test]
fn acknowledging_a_removal_does_not_replace_an_unrelated_pending_destination() {
    use super::super::navigation::Direction;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    state
        .browse(playlist("PL1").key(), Direction::Push)
        .unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], Some(7));
    state.remove_from_page_playlist(1).unwrap();
    let removal = asked(&mut state);
    let next = playlist("PL2").key();
    state.browse(next.clone(), Direction::Push).unwrap();
    let navigation = asked(&mut state);
    state.hear(Event::Changed {
        request_id: removal,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(state.loading(), Some(next.as_str()));
    assert!(commands(&mut state).is_empty());
    assert_eq!(shown(&state), ["a"]);
    state.hear(Event::Page {
        request_id: navigation,
        page: Box::new(CatalogPage {
            tracks: vec![song("other")],
            ..Default::default()
        }),
        entries: vec![Some("5".into())],
        cursor: None,
    });
    assert_eq!(state.route, next);
    assert_eq!(shown(&state), ["other"]);
}

#[test]
fn acknowledged_move_cannot_be_reverted_by_old_playlist_refresh() {
    use super::super::navigation::Direction;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let route = playlist("PL1").key();
    state.browse(route.clone(), Direction::Push).unwrap();
    answer(&mut state, &["a", "b", "c"], &["1", "2", "3"], None);
    state.refresh_page();
    let stale = asked(&mut state);
    state.move_in_page_playlist(0, false).unwrap();
    let movement = asked(&mut state);
    state.hear(Event::Changed {
        request_id: movement,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(shown(&state), ["b", "a", "c"]);
    let fresh = asked(&mut state);
    assert_ne!(stale, fresh);
    state.hear(Event::Page {
        request_id: stale,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b"), song("c")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into()), Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["b", "a", "c"]);
    assert!(state.refreshing());
    state.hear(Event::Page {
        request_id: fresh,
        page: Box::new(CatalogPage {
            tracks: vec![song("b"), song("a"), song("c")],
            ..Default::default()
        }),
        entries: vec![Some("2".into()), Some("1".into()), Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["b", "a", "c"]);
    assert_eq!(state.route, route);
    assert!(!state.refreshing());
}

#[test]
fn move_acknowledgement_respects_unrelated_navigation_and_refusal_keeps_the_old_read() {
    use super::super::navigation::Direction;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    state
        .browse(playlist("PL1").key(), Direction::Push)
        .unwrap();
    answer(&mut state, &["a", "b", "c"], &["1", "2", "3"], None);
    state.refresh_page();
    let still_current = asked(&mut state);
    state.move_in_page_playlist(0, false).unwrap();
    let failed = asked(&mut state);
    state.hear(Event::Error {
        request_id: Some(failed),
        code: Code::Unavailable,
    });
    assert!(state.refreshing());
    assert!(commands(&mut state).is_empty());
    state.hear(Event::Page {
        request_id: still_current,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b"), song("c")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into()), Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a", "b", "c"]);
    state.move_in_page_playlist(0, false).unwrap();
    let movement = asked(&mut state);
    let next = playlist("PL2").key();
    state.browse(next.clone(), Direction::Push).unwrap();
    let pending = asked(&mut state);
    state.hear(Event::Changed {
        request_id: movement,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(state.loading(), Some(next.as_str()));
    assert!(commands(&mut state).is_empty());
    assert_eq!(shown(&state), ["b", "a", "c"]);
    state.hear(Event::Page {
        request_id: pending,
        page: Box::new(CatalogPage {
            tracks: vec![song("other")],
            ..Default::default()
        }),
        entries: vec![Some("4".into())],
        cursor: None,
    });
    assert_eq!(state.route, next);
}

#[test]
fn acknowledged_add_replaces_a_pre_edit_refresh_and_waits_for_the_authoritative_new_row() {
    use super::super::navigation::Direction;
    use goosic_shell_support::catalog::Track;
    let (mut state, sent) = signed_in();
    own(&mut state, &sent, "PL1");
    let route = playlist("PL1").key();
    state.browse(route.clone(), Direction::Push).unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    state.refresh_page();
    let stale = asked(&mut state);
    let target = state.own_playlist("PL1").unwrap().clone();
    let new_song = Track::from_catalog(&song("c")).unwrap();
    state.add_to_playlist(&target, &new_song).unwrap();
    let addition = asked(&mut state);
    state.hear(Event::Changed {
        request_id: addition,
        playlist_id: None,
        playlists: Vec::new(),
    });
    assert_eq!(
        shown(&state),
        ["a", "b"],
        "entry ID must come from the fresh read"
    );
    let fresh = asked(&mut state);
    assert_ne!(stale, fresh);
    state.hear(Event::Page {
        request_id: stale,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a", "b"]);
    assert!(state.refreshing());
    state.hear(Event::Page {
        request_id: fresh,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b"), song("c")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into()), Some("3".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["a", "b", "c"]);
    assert_eq!(state.route, route);
    assert!(!state.refreshing());
}

fn deferred_play_fixture() -> (ShellState, EntityReference) {
    use super::super::navigation::Direction;
    let (mut state, _) = signed_in();
    state
        .browse(playlist("PL0").key(), Direction::Push)
        .unwrap();
    answer(&mut state, &["current"], &["0"], None);
    (state, EntityReference::Playlist("PL1".into()))
}

#[test]
fn ordinary_open_of_the_same_target_does_not_inherit_deferred_play() {
    for cancellation in [0, 1, 2] {
        let (mut state, target) = deferred_play_fixture();
        state.play_entity(target.clone(), "Mine".into(), true);
        let old = asked(&mut state);
        match cancellation {
            1 => assert!(state.stay_here()),
            2 => state.cancel_pending_navigation_except_search().unwrap(),
            _ => {}
        }
        state.open_entity(target, "Mine".into()).unwrap();
        let new = asked(&mut state);
        assert_ne!(old, new);
        state.hear(Event::Page {
            request_id: old,
            page: Box::new(CatalogPage {
                tracks: vec![song("target")],
                ..Default::default()
            }),
            entries: vec![Some("1".into())],
            cursor: None,
        });
        state.hear(Event::Page {
            request_id: new,
            page: Box::new(CatalogPage {
                tracks: vec![song("target")],
                ..Default::default()
            }),
            entries: vec![Some("1".into())],
            cursor: None,
        });
        assert_eq!(shown(&state), ["target"]);
        assert!(state.queue().entries.is_empty());
        assert!(!state
            .take_orders()
            .iter()
            .any(|order| matches!(order, Order::Play(_))));
    }
}

#[test]
fn deferred_play_cannot_cross_an_account_or_webview_profile() {
    let (mut state, target) = deferred_play_fixture();
    state.play_entity(target.clone(), "Mine".into(), true);
    let _old = asked(&mut state);
    state.started = true;
    // A renewal can keep the account slot ID while replacing its WebView profile UUID.
    let mut next = snapshot(2, true);
    next.accounts[0].webkit_profile_id = NEW_PROFILE.into();
    assert!(state.take_snapshot(next));
    state.open_entity(target, "Mine".into()).unwrap();
    answer(&mut state, &["target"], &["1"], None);
    assert_eq!(shown(&state), ["target"]);
    assert!(state.queue().entries.is_empty());
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
}

#[test]
fn explicit_play_and_its_retry_keep_only_their_own_play_intent() {
    let (mut state, target) = deferred_play_fixture();
    state.play_entity(target.clone(), "Mine".into(), false);
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    assert_eq!(state.current_track().unwrap().video_id, "a");
    assert_eq!(
        state
            .take_orders()
            .iter()
            .filter(|order| matches!(order, Order::Play(_)))
            .count(),
        1
    );
    let (mut state, target) = deferred_play_fixture();
    state.play_entity(target, "Mine".into(), false);
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        request_id: Some(request_id),
        code: Code::Unavailable,
    });
    assert!(state.failed().is_some());
    state.retry_page().unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    assert_eq!(state.current_track().unwrap().video_id, "a");
    assert_eq!(
        state
            .take_orders()
            .iter()
            .filter(|order| matches!(order, Order::Play(_)))
            .count(),
        1
    );
    let (mut state, target) = deferred_play_fixture();
    state.play_entity(target, "Mine".into(), true);
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        request_id: Some(request_id),
        code: Code::Unavailable,
    });
    state.cancel_pending_navigation_except_search().unwrap();
    state.retry_page().unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    assert!(
        state.queue().entries.is_empty(),
        "cancelled failed play is only a page retry"
    );
}

#[test]
fn explicit_play_from_cache_is_consumed_once_and_ordinary_retry_never_arms_it() {
    let (mut state, target) = deferred_play_fixture();
    state.open_entity(target.clone(), "Mine".into()).unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    state
        .open_entity(EntityReference::Playlist("PL2".into()), "Mine".into())
        .unwrap();
    answer(&mut state, &["other"], &["9"], None);
    state.play_entity(target, "Mine".into(), false);
    let sent = state.take_orders();
    assert_eq!(
        sent.iter()
            .filter(|order| matches!(order, Order::Play(_)))
            .count(),
        1
    );
    let refresh = sent
        .iter()
        .find_map(|order| match order {
            Order::Host(Command::Read { request_id, .. }) => Some(*request_id),
            _ => None,
        })
        .unwrap();
    state.hear(Event::Page {
        request_id: refresh,
        page: Box::new(CatalogPage {
            tracks: vec![song("a"), song("b")],
            ..Default::default()
        }),
        entries: vec![Some("1".into()), Some("2".into())],
        cursor: None,
    });
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
    assert_eq!(state.current_track().unwrap().video_id, "a");

    let (mut state, target) = deferred_play_fixture();
    state.open_entity(target, "Mine".into()).unwrap();
    let request_id = asked(&mut state);
    state.hear(Event::Error {
        request_id: Some(request_id),
        code: Code::Unavailable,
    });
    state.retry_page().unwrap();
    answer(&mut state, &["a", "b"], &["1", "2"], None);
    assert!(state.queue().entries.is_empty());
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
}

#[test]
fn old_playlist_listing_cannot_undo_acknowledged_create_rename_or_delete() {
    fn listing(commands: &[Command]) -> NonZeroU64 {
        commands
            .iter()
            .find_map(|command| match command {
                Command::Change {
                    request_id,
                    change: Change::ListUserPlaylists {},
                } => Some(*request_id),
                _ => None,
            })
            .expect("an authoritative playlist listing")
    }

    for edit in ["create", "rename", "delete"] {
        let (mut state, first) = signed_in();
        own(&mut state, &first, "PL1");
        let original = state.library.playlists.clone();
        state.load_user_playlists();
        let before_edit = listing(&commands(&mut state));
        match edit {
            "create" => {
                state.create_playlist("New", crate::web_host::protocol::Privacy::Private, None)
            }
            "rename" => state.rename_playlist("PL1", "Renamed"),
            _ => state.delete_playlist("PL1", "Mine"),
        }
        .unwrap();
        let mutation = asked(&mut state);
        state.hear(Event::Changed {
            request_id: mutation,
            playlist_id: (edit == "create").then(|| "PL2".to_owned()),
            playlists: Vec::new(),
        });
        let after_edit = commands(&mut state);
        state.hear(Event::Changed {
            request_id: before_edit,
            playlist_id: None,
            playlists: original.clone(),
        });
        assert_eq!(state.library.playlists_are, Playlists::Loading, "{edit}");
        let mut expected = original.clone();
        match edit {
            "create" => expected.push(OwnPlaylist {
                id: "PL2".into(),
                title: "New".into(),
                subtitle: String::new(),
                thumbnail: None,
            }),
            "rename" => expected[0].title = "Renamed".into(),
            _ => {
                assert!(state.own_playlist("PL1").is_none());
                expected.clear();
            }
        }
        state.hear(Event::Changed {
            request_id: listing(&after_edit),
            playlist_id: None,
            playlists: expected.clone(),
        });
        assert_eq!(state.library.playlists_are, Playlists::Known);
        assert_eq!(state.library.playlists, expected);
    }
}

#[test]
fn a_direct_row_choice_revokes_an_older_deferred_album_or_playlist_play() {
    for failure in [false, true] {
        let (mut state, target) = deferred_play_fixture();
        state.play_entity(target, "Mine".into(), false);
        let request_id = asked(&mut state);

        if failure {
            state.hear(Event::Error {
                request_id: Some(request_id),
                code: Code::Unavailable,
            });
            assert!(state.failed().is_some());
        }
        state.play_from_page(0);
        assert_eq!(state.current_track().unwrap().video_id, "current");
        assert!(state
            .take_orders()
            .iter()
            .any(|order| matches!(order, Order::Play(_))));

        let request_id = if failure {
            state.retry_page().unwrap();
            asked(&mut state)
        } else {
            request_id
        };
        state.hear(Event::Page {
            request_id,
            page: Box::new(CatalogPage {
                tracks: vec![song("obsolete")],
                ..Default::default()
            }),
            entries: vec![Some("1".into())],
            cursor: None,
        });
        assert_eq!(shown(&state), ["obsolete"]);
        assert_eq!(state.current_track().unwrap().video_id, "current");
        assert!(!state
            .take_orders()
            .iter()
            .any(|order| matches!(order, Order::Play(_))));
    }
}

#[test]
fn an_account_quiet_disarms_a_pending_radio_move_before_the_account_changes() {
    let (mut state, _) = deferred_play_fixture();
    let track = state.rows()[0].1.clone();
    state.start_station(track);
    let request_id = asked(&mut state);
    state.move_track(true, false, 0.);
    assert!(state.queue().radio_loading);
    assert!(state.switch_account(None).is_ok());
    assert_eq!(state.take_orders(), [Order::Quiet]);

    // The old reader can answer before the lease release and account-change acknowledgement.
    state.hear(Event::Page {
        request_id,
        page: Box::new(CatalogPage {
            tracks: vec![song("recommendation")],
            ..Default::default()
        }),
        entries: vec![],
        cursor: None,
    });
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
    assert_eq!(state.current_track().unwrap().video_id, "current");
}

#[test]
fn a_refused_account_change_does_not_rearm_the_previous_deferred_play() {
    let (mut state, target) = deferred_play_fixture();
    state.play_entity(target, "Mine".into(), false);
    let request_id = asked(&mut state);
    state.switch_account(None).unwrap();
    assert_eq!(state.take_orders(), [Order::Quiet]);
    state.quieted(None);
    assert!(!state.account_busy());
    state.take_orders();
    state.hear(Event::Page {
        request_id,
        page: Box::new(CatalogPage {
            tracks: vec![song("obsolete")],
            ..Default::default()
        }),
        entries: vec![Some("1".into())],
        cursor: None,
    });
    assert_eq!(shown(&state), ["obsolete"]);
    assert!(state.queue().entries.is_empty());
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
}

#[test]
fn enqueue_on_an_empty_queue_is_a_new_play_choice_and_waits_for_account_quiet() {
    let (mut state, target) = deferred_play_fixture();
    let track = state.rows()[0].1.clone();
    state.play_entity(target, "Mine".into(), false);
    let request_id = asked(&mut state);
    state.enqueue(track, false);
    assert_eq!(state.current_track().unwrap().video_id, "current");
    state.take_orders();
    state.hear(Event::Page {
        request_id,
        page: Box::new(CatalogPage {
            tracks: vec![song("obsolete")],
            ..Default::default()
        }),
        entries: vec![Some("1".into())],
        cursor: None,
    });
    assert_eq!(state.current_track().unwrap().video_id, "current");
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));

    let (mut state, _) = deferred_play_fixture();
    let track = state.rows()[0].1.clone();
    state.switch_account(None).unwrap();
    state.enqueue(track, false);
    assert!(state.queue().entries.is_empty());
    assert!(!state
        .take_orders()
        .iter()
        .any(|order| matches!(order, Order::Play(_))));
}

// ---- For a Taste Card ---------------------------------------------------------------------

/// The two lists asked for, Liked Music's and the history's.
fn asked_for_taste(state: &mut ShellState) -> [NonZeroU64; 2] {
    let sent = commands(state);
    let reads: Vec<_> = sent
        .iter()
        .filter_map(|command| match command {
            Command::Read {
                request_id,
                reader: Reader::Browse { browse_id, .. },
                ..
            } => Some((*request_id, browse_id.as_str())),
            _ => None,
        })
        .collect();
    match reads[..] {
        [(liked, "VLLM"), (recent, "FEmusic_history")] => [liked, recent],
        _ => panic!("{sent:?}"),
    }
}

fn page_of(songs: &[&str], shelved: bool) -> Box<CatalogPage> {
    let songs = songs.iter().map(|name| song(name)).collect();
    let mut page = CatalogPage::default();
    if shelved {
        page.shelves = vec![goosic_protocol::CatalogShelf {
            id: "today".into(),
            title: "Today".into(),
            items: songs,
            layout: Default::default(),
        }];
    } else {
        page.tracks = songs;
    }
    Box::new(page)
}

fn heard(list: &Heard) -> Vec<&str> {
    match list {
        Heard::Known(songs) => songs.iter().map(|song| song.video_id.as_str()).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_taste_card_reads_likes_and_history_in_either_order() {
    let (mut state, _) = signed_in();
    assert_eq!(*state.taste(), [Heard::Unasked, Heard::Unasked]);
    assert!(state.read_taste());
    assert_eq!(*state.taste(), [Heard::Reading, Heard::Reading]);
    let [liked, recent] = asked_for_taste(&mut state);
    for (request_id, page) in [
        (recent, page_of(&["b", "c"], true)),
        (liked, page_of(&["a"], false)),
    ] {
        state.hear(Event::Page {
            request_id,
            page,
            entries: vec![],
            cursor: None,
        });
    }
    assert_eq!(heard(&state.taste()[0]), ["a"]);
    assert_eq!(heard(&state.taste()[1]), ["b", "c"]);
    state.forget_taste();
    assert_eq!(*state.taste(), [Heard::Unasked, Heard::Unasked]);
}

#[test]
fn taste_reads_flat_tracks_then_playable_shelf_cards_in_order() {
    let (mut state, _) = signed_in();
    assert!(state.read_taste());
    let [_, recent] = asked_for_taste(&mut state);
    let mut page = page_of(&["b", "album", "b", "c"], true);
    page.tracks = vec![song("flat")];
    page.shelves[0].items[1].kind = CatalogItemKind::Album;
    let mut later = page_of(&["b", "d"], true);
    page.shelves.append(&mut later.shelves);
    state.hear(Event::Page {
        request_id: recent,
        page,
        entries: vec![],
        cursor: None,
    });
    // Duplicate IDs within one shelf collapse; the same song on a later day remains.
    assert_eq!(heard(&state.taste()[1]), ["flat", "b", "c", "b", "d"]);
}

#[test]
fn a_taste_card_knows_which_list_failed_and_ignores_an_answer_to_an_earlier_one() {
    let (mut state, _) = signed_in();
    state.read_taste();
    let [old, _] = asked_for_taste(&mut state);
    state.read_taste();
    let [liked, recent] = asked_for_taste(&mut state);
    for request in [old, recent] {
        state.hear(Event::Error {
            code: Code::Unavailable,
            request_id: Some(request),
        });
    }
    assert_eq!(*state.taste(), [Heard::Reading, Heard::Failed]);
    state.forget_taste();
    state.hear(Event::Page {
        request_id: liked,
        page: page_of(&["a"], false),
        entries: vec![],
        cursor: None,
    });
    assert_eq!(*state.taste(), [Heard::Unasked, Heard::Unasked]);
}

#[test]
fn a_guest_has_no_music_to_read_and_an_account_takes_its_own_with_it() {
    let mut state = ShellState::default();
    state.hear(Event::Ready {
        engine: Engine::WKWebView,
    });
    state.take_snapshot(snapshot(1, false));
    commands(&mut state);
    assert!(!state.read_taste());
    assert!(commands(&mut state).is_empty());

    let (mut state, _) = signed_in();
    state.read_taste();
    let [liked, _] = asked_for_taste(&mut state);
    state.take_snapshot(snapshot(2, false));
    state.hear(Event::Page {
        request_id: liked,
        page: page_of(&["a"], false),
        entries: vec![],
        cursor: None,
    });
    assert!(!matches!(state.taste()[0], Heard::Known(_)));
}

#[test]
fn an_artists_pictures_belong_to_one_awaited_request_and_one_card() {
    use super::super::library::PortraitTicket;
    use std::collections::HashSet;
    use uuid::Uuid;

    let artist = "UC0123456789012345678901";
    let page = |banner: &str| CatalogPage {
        artist: Some(goosic_protocol::ArtistHeader {
            banner: Some(banner.into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    // The pending read has the same ticket and scope it sends with the real request.
    let ask = |state: &mut ShellState, session: Uuid| {
        let ticket = PortraitTicket {
            session,
            scope: state.portrait_scope().unwrap(),
            request: Uuid::new_v4(),
        };
        let active = HashSet::from([artist.to_owned()]);
        state.retain_portraits(session, &ticket.scope, &active, &active);
        state
            .library
            .portraits
            .insert(artist.into(), Portrait::Reading(ticket.clone()));
        ticket
    };
    let (mut state, _) = signed_in();
    let first = Uuid::from_u128(701);
    state.read_taste_for(first);
    assert_eq!(state.portrait(artist), None);
    let old = ask(&mut state, first);
    assert!(state.portrait_answered(artist.into(), old.clone(), Some(page("one"))));
    let known = state.portrait(artist).cloned();
    assert!(matches!(&known, Some(Portrait::Known(header)) if header.banner.is_some()));
    assert!(!state.portrait_answered(artist.into(), old.clone(), Some(page("two"))));
    assert!(!state.read_portrait(first, &old.scope, artist));
    assert_eq!(state.portrait(artist).cloned(), known);

    // The source remains useful while recommended, but a pending request for a removed pick
    // cannot repopulate it. Unknown old reads cannot replace a newer read of the same artist.
    let retained = HashSet::from([artist.to_owned()]);
    state.retain_portraits(first, &old.scope, &retained, &HashSet::new());
    assert_eq!(state.portrait(artist).cloned(), known);
    let removed = ask(&mut state, first);
    state.retain_portraits(first, &removed.scope, &retained, &HashSet::new());
    assert_eq!(state.portrait(artist), None);
    assert!(!state.read_portrait(first, &removed.scope, artist));
    assert!(!state.portrait_answered(artist.into(), removed.clone(), Some(page("old"))));
    let newer = ask(&mut state, first);
    assert!(!state.portrait_answered(artist.into(), removed, Some(page("old"))));
    assert!(state.portrait_answered(artist.into(), newer, None));
    assert_eq!(state.portrait(artist), Some(&Portrait::Failed));

    let second = Uuid::from_u128(702);
    state.read_taste_for(second);
    assert!(!state.owns_taste_session(first));
    assert!(state.owns_taste_session(second));
    let current = ask(&mut state, second);
    // An old closing card cannot erase a newer card's portrait requests.
    state.forget_taste_for(first);
    assert!(!state.read_portrait(first, &old.scope, artist));
    assert!(!state.portrait_answered(artist.into(), old, Some(page("old"))));
    assert!(state.portrait_answered(artist.into(), current.clone(), Some(page("new"))));
    state.take_snapshot(snapshot(2, false));
    assert_eq!(state.portrait(artist), None);
    assert!(!state.read_portrait(second, &current.scope, artist));
    assert!(!state.portrait_answered(artist.into(), current, Some(page("new"))));
}
