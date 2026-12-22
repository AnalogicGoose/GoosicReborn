use super::super::{Order, Place, Playlists, Section, ShellState, LIKED_MUSIC};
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
    assert_eq!(commands(&mut state).len(), 4);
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
