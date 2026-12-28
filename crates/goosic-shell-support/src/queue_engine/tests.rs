use super::*;

fn track(id: &str) -> QueueTrack {
    QueueTrack::new(id, format!("Song {id}"))
}

fn tracks(ids: &[&str]) -> Vec<QueueTrack> {
    ids.iter().map(|id| track(id)).collect()
}

fn engine() -> QueueEngine {
    QueueEngine::with_seed(42)
}

fn ordered(engine: &mut QueueEngine, ids: &[&str], start: Option<usize>) -> Outcome {
    engine.handle(Command::Launch {
        tracks: tracks(ids),
        start,
        kind: LaunchKind::Ordered,
        source_title: Some("Album".into()),
        source_key: Some("album:1".into()),
        shuffle: None,
    })
}

fn video_ids(engine: &QueueEngine) -> Vec<String> {
    engine
        .snapshot()
        .entries
        .iter()
        .map(|entry| engine.track(*entry).unwrap().video_id.clone())
        .collect()
}

fn playing(engine: &QueueEngine) -> Option<String> {
    let snapshot = engine.snapshot();
    snapshot.current.map(|index| {
        engine
            .track(snapshot.entries[index])
            .unwrap()
            .video_id
            .clone()
    })
}

#[test]
fn current_entry_id_tracks_the_selected_occurrence_without_a_snapshot() {
    let mut engine = engine();
    let from_snapshot = |engine: &QueueEngine| {
        let snapshot = engine.snapshot();
        snapshot.entries.get(snapshot.current?).copied()
    };
    assert_eq!(engine.current_entry_id(), None);
    let entries = ordered(&mut engine, &["same", "other", "same"], Some(2))
        .snapshot
        .entries;
    assert_eq!(engine.current_entry_id(), Some(entries[2]));
    assert_ne!(entries[2], entries[0]);
    engine.handle(Command::Reorder {
        entries: vec![entries[2], entries[0], entries[1]],
    });
    assert_eq!(engine.current_entry_id(), Some(entries[2]));
    assert_eq!(engine.current_entry_id(), from_snapshot(&engine));
    engine.handle(Command::Jump { entry: entries[0] });
    assert_eq!(engine.current_entry_id(), Some(entries[0]));
    engine.handle(Command::Reset);
    assert_eq!(engine.current_entry_id(), None);
    restore(&mut engine, &["same", "other", "same"], 2);
    assert_eq!(engine.current_entry_id(), from_snapshot(&engine));
    assert!(engine.current_entry_id().is_some());
    // A stale or out-of-range position never falls back to a different occurrence.
    engine.current = Some(engine.entries.len());
    assert_eq!(engine.current_entry_id(), from_snapshot(&engine));
    assert_eq!(engine.current_entry_id(), None);
}

#[test]
fn lightweight_controls_and_rows_match_every_snapshot_in_order() {
    fn check(engine: &QueueEngine) {
        let s = engine.snapshot();
        let c = engine.controls();
        assert_eq!(engine.entry_ids().len(), s.entries.len());
        assert!(engine.entry_ids().eq(s.entries.iter().copied()));
        assert_eq!(engine.revision(), s.revision);
        assert_eq!(engine.source_title(), s.source_title.as_deref());
        assert_eq!(engine.source_key(), s.source_key.as_deref());
        assert_eq!(
            (
                c.len,
                c.current,
                c.shuffle,
                c.repeat,
                c.autoplay,
                c.sleep_at_end
            ),
            (
                s.entries.len(),
                s.current,
                s.shuffle,
                s.repeat,
                s.autoplay,
                s.sleep_at_end
            )
        );
        for i in (0..=s.entries.len()).chain(std::iter::once(usize::MAX)) {
            assert_eq!(engine.entry_id_at(i), s.entries.get(i).copied());
        }
    }
    let mut engine = engine();
    check(&engine);
    let ids = ordered(&mut engine, &["same", "two", "same", "three"], Some(2))
        .snapshot
        .entries;
    check(&engine);
    for change in [
        Command::Jump { entry: ids[0] },
        Command::ToggleShuffle,
        Command::CycleRepeat,
        Command::SetAutoplay { enabled: false },
        Command::SetSleepAtEnd { enabled: true },
        Command::Reorder {
            entries: vec![ids[0], ids[3], ids[1], ids[2]],
        },
        Command::ClearUpcoming { now: 1. },
        Command::UndoClear { now: 2. },
        Command::Reset,
    ] {
        engine.handle(change);
        check(&engine);
    }
}

fn played_video(engine: &QueueEngine, outcome: &Outcome) -> Option<String> {
    outcome.effects.iter().find_map(|effect| match effect {
        Effect::Play { entry } => Some(engine.track(*entry).unwrap().video_id.clone()),
        _ => None,
    })
}

fn radio_request(outcome: &Outcome) -> Option<(u64, String, Option<String>, Option<String>)> {
    outcome.effects.iter().find_map(|effect| match effect {
        Effect::FetchRadio {
            request,
            seed_video_id,
            continuation,
            account_id,
        } => Some((
            *request,
            seed_video_id.clone(),
            continuation.clone(),
            account_id.clone(),
        )),
        _ => None,
    })
}

fn notices(outcome: &Outcome) -> Vec<String> {
    outcome
        .effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Notice { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn surfaces_decide_between_an_ordered_list_and_a_station() {
    for surface in [
        LaunchSurface::Album,
        LaunchSurface::Playlist,
        LaunchSurface::LikedMusic,
        LaunchSurface::Artist,
        LaunchSurface::Queue,
    ] {
        assert_eq!(launch_kind_for(surface), LaunchKind::Ordered, "{surface:?}");
    }
    assert_eq!(launch_kind_for(LaunchSurface::Search), LaunchKind::Station);
    assert_eq!(launch_kind_for(LaunchSurface::Shelf), LaunchKind::Station);
}

#[test]
fn an_ordered_launch_queues_the_list_and_plays_the_chosen_row() {
    let mut engine = engine();
    let outcome = ordered(&mut engine, &["a", "b", "c"], Some(1));
    assert_eq!(video_ids(&engine), ["a", "b", "c"]);
    assert_eq!(played_video(&engine, &outcome).as_deref(), Some("b"));
    assert_eq!(outcome.added.len(), 3);
    assert_eq!(outcome.snapshot.up_next_text, "From Album · 1 song");
    assert_eq!(outcome.snapshot.source_key.as_deref(), Some("album:1"));
    assert!(
        radio_request(&outcome).is_none(),
        "an album does not start a radio"
    );
}

#[test]
fn a_search_result_starts_a_station_from_that_song_alone() {
    let mut engine = engine();
    let outcome = engine.handle(Command::Launch {
        tracks: tracks(&["dumbai", "dubai", "other"]),
        start: Some(0),
        kind: launch_kind_for(LaunchSurface::Search),
        source_title: Some("Songs".into()),
        source_key: Some("search:dumbai".into()),
        shuffle: None,
    });
    assert_eq!(video_ids(&engine), ["dumbai"]);
    assert_eq!(
        outcome.added,
        [Added {
            input: 0,
            entry: outcome.snapshot.entries[0]
        }]
    );
    assert_eq!(
        outcome.snapshot.source_title.as_deref(),
        Some("Song dumbai radio")
    );
    assert_eq!(outcome.snapshot.source_key, None);
    let (_, seed, continuation, _) =
        radio_request(&outcome).expect("recommendations are asked for");
    assert_eq!(seed, "dumbai");
    assert_eq!(continuation, None);
    assert_eq!(
        outcome.snapshot.up_next_text,
        "From Song dumbai radio · Finding songs like this…"
    );
}

#[test]
fn a_station_from_a_later_row_reports_that_row() {
    let mut engine = engine();
    let outcome = engine.handle(Command::Launch {
        tracks: tracks(&["first", "chosen", "last"]),
        start: Some(1),
        kind: launch_kind_for(LaunchSurface::Search),
        source_title: Some("Songs".into()),
        source_key: Some("search:chosen".into()),
        shuffle: None,
    });
    assert_eq!(video_ids(&engine), ["chosen"]);
    assert_eq!(
        outcome.added,
        [Added {
            input: 1,
            entry: outcome.snapshot.entries[0]
        }],
        "the shell looks the input up in the list it sent"
    );
    assert_eq!(played_video(&engine, &outcome).as_deref(), Some("chosen"));
    let (_, seed, _, _) = radio_request(&outcome).expect("recommendations are asked for");
    assert_eq!(seed, "chosen");
}

#[test]
fn recommendations_extend_the_station_without_repeats() {
    let mut engine = engine();
    let outcome = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&outcome).unwrap();
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["seed", "x", "y", "x", "z", ""]),
        next_cursor: Some("next".into()),
    });
    assert_eq!(video_ids(&engine), ["seed", "x", "y", "z"]);
    assert_eq!(
        loaded
            .added
            .iter()
            .map(|added| added.input)
            .collect::<Vec<_>>(),
        [1, 2, 4]
    );
    assert_eq!(loaded.snapshot.up_next_count, 3);
    assert!(!loaded.snapshot.radio_loading);
}

#[test]
fn a_late_page_for_a_replaced_queue_is_dropped() {
    let mut engine = engine();
    let outcome = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&outcome).unwrap();
    ordered(&mut engine, &["a", "b"], None);
    let late = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["x"]),
        next_cursor: None,
    });
    assert!(late.added.is_empty());
    assert_eq!(video_ids(&engine), ["a", "b"]);
}

#[test]
fn the_radio_keeps_a_few_songs_ahead() {
    let mut engine = engine();
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["a", "b", "c", "d"]),
        next_cursor: Some("p2".into()),
    });
    // Four ahead: nothing to fetch yet.
    assert!(radio_request(&engine.handle(Command::Next)).is_none());
    // Three ahead after the first Next, still enough; two ahead asks for the next page.
    let outcome = engine.handle(Command::Next);
    let (_, seed, continuation, _) = radio_request(&outcome).expect("topped up");
    assert_eq!(seed, "seed");
    assert_eq!(continuation.as_deref(), Some("p2"));
    // A second move while the page is on its way does not ask twice.
    assert!(radio_request(&engine.handle(Command::Next)).is_none());
}

#[test]
fn a_repeated_cursor_ends_the_station() {
    let mut engine = engine();
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    // A short page asks again straight away, with the cursor it carried.
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["a"]),
        next_cursor: Some("same".into()),
    });
    let (request, _, continuation, _) = radio_request(&loaded).expect("topped up");
    assert_eq!(continuation.as_deref(), Some("same"));
    let repeated = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["b"]),
        next_cursor: Some("same".into()),
    });
    assert!(
        radio_request(&repeated).is_none(),
        "an exhausted station is not asked again"
    );
    assert_eq!(video_ids(&engine), ["seed", "a", "b"]);
    engine.handle(Command::Next);
    let outcome = engine.handle(Command::Next);
    assert!(
        radio_request(&outcome).is_none(),
        "an exhausted station is not re-seeded"
    );
    let end = engine.handle(Command::Next);
    assert_eq!(notices(&end), ["The queue has finished."]);
}

#[test]
fn the_end_of_an_ordered_list_continues_with_radio_when_autoplay_is_on() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b"], Some(1));
    let ended = engine.handle(Command::Ended);
    let (request, seed, ..) = radio_request(&ended).expect("autoplay starts a radio");
    assert_eq!(seed, "b");
    assert!(
        played_video(&engine, &ended).is_none(),
        "it waits for the recommendations"
    );
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["a", "r1", "r2"]),
        next_cursor: None,
    });
    assert_eq!(played_video(&engine, &loaded).as_deref(), Some("r1"));
    assert_eq!(video_ids(&engine), ["a", "b", "r1", "r2"]);
}

#[test]
fn something_chosen_while_recommendations_load_stands() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b"], Some(1));
    let (request, ..) = radio_request(&engine.handle(Command::Ended)).unwrap();
    let jump = engine.handle(Command::Jump {
        entry: engine.snapshot().entries[0],
    });
    assert_eq!(played_video(&engine, &jump).as_deref(), Some("a"));
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1"]),
        next_cursor: None,
    });
    assert!(played_video(&engine, &loaded).is_none());
    assert_eq!(playing(&engine).as_deref(), Some("a"));
}

fn an_edit_while_waiting_for_radio(natural: bool, play_next: bool) {
    let mut engine = engine();
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&started).unwrap();
    engine.handle(if natural {
        Command::Ended
    } else {
        Command::Next
    });
    let edited = engine.handle(if play_next {
        Command::PlayNext {
            track: track("manual"),
        }
    } else {
        Command::AddToQueue {
            track: track("manual"),
        }
    });
    assert!(
        played_video(&engine, &edited).is_none(),
        "queue edits do not start a song"
    );
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1", "r2"]),
        next_cursor: None,
    });
    assert_eq!(played_video(&engine, &loaded).as_deref(), Some("manual"));
    assert_eq!(video_ids(&engine), ["seed", "manual", "r1", "r2"]);
    assert_eq!(loaded.snapshot.current, Some(1));
    let next = engine.handle(Command::Next);
    assert_eq!(played_video(&engine, &next).as_deref(), Some("r1"));
}

#[test]
fn radio_pending_order_natural_play_next() {
    an_edit_while_waiting_for_radio(true, true);
}

#[test]
fn radio_pending_order_natural_add_to_queue() {
    an_edit_while_waiting_for_radio(true, false);
}

#[test]
fn radio_pending_order_explicit_play_next() {
    an_edit_while_waiting_for_radio(false, true);
}

#[test]
fn radio_pending_order_explicit_add_to_queue() {
    an_edit_while_waiting_for_radio(false, false);
}

#[test]
fn radio_pending_order_empty_page_plays_a_manually_queued_song() {
    let mut engine = engine();
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&started).unwrap();
    engine.handle(Command::Next);
    engine.handle(Command::PlayNext {
        track: track("manual"),
    });
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: Vec::new(),
        next_cursor: None,
    });
    assert_eq!(played_video(&engine, &loaded).as_deref(), Some("manual"));
    assert!(!notices(&loaded)
        .iter()
        .any(|notice| notice == "The queue has finished."));
}

#[test]
fn radio_pending_order_failed_page_plays_a_manually_queued_song() {
    let mut engine = engine();
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&started).unwrap();
    engine.handle(Command::Next);
    engine.handle(Command::PlayNext {
        track: track("manual"),
    });
    let failed = engine.handle(Command::RadioFailed { request });
    assert_eq!(played_video(&engine, &failed).as_deref(), Some("manual"));
    assert!(!notices(&failed)
        .iter()
        .any(|notice| notice == "The queue has finished."));
}

#[test]
fn radio_pending_order_personal_failure_plays_manual_and_keeps_anonymous_fallback() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("fixture-a".into()),
    });
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&started).unwrap();
    engine.handle(Command::Next);
    engine.handle(Command::AddToQueue {
        track: track("manual"),
    });
    let failed = engine.handle(Command::RadioFailed { request });
    assert_eq!(played_video(&engine, &failed).as_deref(), Some("manual"));
    let (fallback, _, _, account) = radio_request(&failed).expect("anonymous fallback");
    assert!(account.is_none());
    let stale = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["stale"]),
        next_cursor: None,
    });
    assert!(stale.effects.is_empty() && stale.added.is_empty());
    let loaded = engine.handle(Command::RadioLoaded {
        request: fallback,
        tracks: tracks(&["r1"]),
        next_cursor: None,
    });
    assert!(played_video(&engine, &loaded).is_none());
    assert_eq!(video_ids(&engine), ["seed", "manual", "r1"]);
}

#[test]
fn radio_pending_order_cancelled_natural_wait_does_not_play_manual_song() {
    let mut engine = engine();
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&started).unwrap();
    engine.handle(Command::Ended);
    engine.handle(Command::PlayNext {
        track: track("manual"),
    });
    engine.handle(Command::SetAutoplay { enabled: false });
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1"]),
        next_cursor: None,
    });
    assert!(played_video(&engine, &loaded).is_none());
    assert_eq!(playing(&engine).as_deref(), Some("seed"));
    assert_eq!(video_ids(&engine), ["seed", "manual", "r1"]);
}

#[test]
fn radio_pending_order_account_switch_rejects_old_page_before_playing_manual_song() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("fixture-a".into()),
    });
    let started = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (old, ..) = radio_request(&started).unwrap();
    engine.handle(Command::Next);
    engine.handle(Command::PlayNext {
        track: track("manual"),
    });
    let changed = engine.handle(Command::SetRadioAccount {
        account_id: Some("fixture-b".into()),
    });
    let (request, _, _, account) = radio_request(&changed).unwrap();
    assert_eq!(account.as_deref(), Some("fixture-b"));
    let stale = engine.handle(Command::RadioLoaded {
        request: old,
        tracks: tracks(&["stale"]),
        next_cursor: None,
    });
    assert!(stale.effects.is_empty() && stale.added.is_empty());
    let fresh = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1"]),
        next_cursor: None,
    });
    assert_eq!(played_video(&engine, &fresh).as_deref(), Some("manual"));
    assert_eq!(video_ids(&engine), ["seed", "manual", "r1"]);
}

#[test]
fn autoplay_off_plays_the_list_through_and_then_stops() {
    let mut engine = engine();
    engine.handle(Command::SetAutoplay { enabled: false });
    ordered(&mut engine, &["a", "b"], None);
    let ended = engine.handle(Command::Ended);
    assert_eq!(
        played_video(&engine, &ended).as_deref(),
        Some("b"),
        "autoplay governs radio, not the list the listener chose"
    );
    let ended = engine.handle(Command::Ended);
    assert!(radio_request(&ended).is_none());
    assert_eq!(notices(&ended), ["Track finished. Autoplay is off."]);
}

#[test]
fn turning_autoplay_off_while_radio_is_loading_does_not_start_another_song() {
    for station in [false, true] {
        let mut engine = engine();
        let pending = if station {
            let started = engine.handle(Command::StartRadio { track: track("a") });
            let request = radio_request(&started).unwrap().0;
            engine.handle(Command::Ended);
            request
        } else {
            ordered(&mut engine, &["a"], None);
            radio_request(&engine.handle(Command::Ended)).unwrap().0
        };
        engine.handle(Command::SetAutoplay { enabled: false });
        let loaded = engine.handle(Command::RadioLoaded {
            request: pending,
            tracks: tracks(&["r1", "r2"]),
            next_cursor: None,
        });
        assert!(
            played_video(&engine, &loaded).is_none(),
            "a recommendation cannot start after Autoplay was turned off"
        );
        assert_eq!(playing(&engine).as_deref(), Some("a"));
        assert_eq!(video_ids(&engine), ["a", "r1", "r2"]);
        let next = engine.handle(Command::Next);
        assert_eq!(played_video(&engine, &next).as_deref(), Some("r1"));
    }
}

#[test]
fn explicit_cancellation_keeps_radio_rows_without_auto_advancing() {
    for action in [Command::Next, Command::Ended] {
        let mut engine = engine();
        let start = engine.handle(Command::StartRadio {
            track: track("seed"),
        });
        let (request, ..) = radio_request(&start).unwrap();
        let waiting = engine.handle(action);
        assert!(played_video(&engine, &waiting).is_none());
        engine.cancel_waiting_move();
        let late = engine.handle(Command::RadioLoaded {
            request,
            tracks: tracks(&["recommendation"]),
            next_cursor: None,
        });
        assert!(played_video(&engine, &late).is_none());
        assert_eq!(playing(&engine).as_deref(), Some("seed"));
        assert_eq!(video_ids(&engine), ["seed", "recommendation"]);
        let next = engine.handle(Command::Next);
        assert_eq!(
            played_video(&engine, &next).as_deref(),
            Some("recommendation")
        );
    }
}

#[test]
fn an_explicit_next_stays_waiting_when_autoplay_is_turned_off() {
    // A listener may skip before a natural end arrives, or press Next while
    // the engine is already waiting on recommendations from a natural end.
    for moves in [
        [Command::Next, Command::Ended],
        [Command::Ended, Command::Next],
    ] {
        let mut engine = engine();
        let started = engine.handle(Command::StartRadio { track: track("a") });
        let (request, ..) = radio_request(&started).unwrap();
        for command in moves {
            let outcome = engine.handle(command);
            assert!(played_video(&engine, &outcome).is_none());
        }
        engine.handle(Command::SetAutoplay { enabled: false });
        let loaded = engine.handle(Command::RadioLoaded {
            request,
            tracks: tracks(&["r1"]),
            next_cursor: None,
        });
        assert_eq!(played_video(&engine, &loaded).as_deref(), Some("r1"));
        assert!(!loaded.snapshot.autoplay);
    }
}

#[test]
fn next_on_the_last_song_continues_a_running_radio_even_with_autoplay_off() {
    let mut engine = engine();
    engine.handle(Command::SetAutoplay { enabled: false });
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: vec![],
        next_cursor: Some("p2".into()),
    });
    let next = engine.handle(Command::Next);
    assert!(
        radio_request(&next).is_some(),
        "a skip into a running radio continues it"
    );
}

#[test]
fn next_on_the_last_song_does_not_wrap_to_the_top() {
    let mut engine = engine();
    engine.handle(Command::SetAutoplay { enabled: false });
    ordered(&mut engine, &["a", "b"], Some(1));
    let next = engine.handle(Command::Next);
    assert!(played_video(&engine, &next).is_none());
    assert_eq!(notices(&next), ["The queue has finished."]);
}

#[test]
fn repeat_all_wraps_both_ways_and_repeat_one_only_governs_natural_ends() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c"], Some(2));
    engine.handle(Command::CycleRepeat);
    assert_eq!(engine.snapshot().repeat, RepeatMode::All);
    let next = engine.handle(Command::Next);
    assert_eq!(played_video(&engine, &next).as_deref(), Some("a"));
    let previous = engine.handle(Command::Previous { position: 0.0 });
    assert_eq!(played_video(&engine, &previous).as_deref(), Some("c"));
    engine.handle(Command::CycleRepeat);
    assert_eq!(engine.snapshot().repeat, RepeatMode::One);
    let ended = engine.handle(Command::Ended);
    assert_eq!(
        played_video(&engine, &ended).as_deref(),
        Some("c"),
        "reloaded"
    );
    let next = engine.handle(Command::Next);
    assert_eq!(
        played_video(&engine, &next).as_deref(),
        Some("a"),
        "Next still moves"
    );
}

#[test]
fn previous_restarts_a_song_past_its_first_seconds_and_the_first_song() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b"], Some(1));
    let late = engine.handle(Command::Previous { position: 12.0 });
    assert_eq!(late.effects, [Effect::SeekToStart]);
    let early = engine.handle(Command::Previous { position: 1.0 });
    assert_eq!(played_video(&engine, &early).as_deref(), Some("a"));
    let first = engine.handle(Command::Previous { position: 0.0 });
    assert_eq!(
        first.effects,
        [Effect::SeekToStart],
        "never wraps without repeat-all"
    );
}

#[test]
fn every_end_the_shell_reports_moves_the_queue() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c"], None);
    engine.handle(Command::Ended);
    let repeated = engine.handle(Command::Ended);
    assert_eq!(
        played_video(&engine, &repeated).as_deref(),
        Some("c"),
        "the shell's EndGuard reports each hearing's end once"
    );
}

#[test]
fn a_song_replayed_after_its_end_ends_again() {
    // Autoplay off: the queue stops on the last song and the listener plays it again.
    let mut engine = engine();
    engine.handle(Command::SetAutoplay { enabled: false });
    ordered(&mut engine, &["a"], None);
    let stopped = engine.handle(Command::Ended);
    assert_eq!(notices(&stopped), ["Track finished. Autoplay is off."]);
    let replay = engine.handle(Command::Previous { position: 200.0 });
    assert!(replay.effects.contains(&Effect::SeekToStart));
    engine.handle(Command::PlayNext { track: track("b") });
    let ended = engine.handle(Command::Ended);
    assert_eq!(
        played_video(&engine, &ended).as_deref(),
        Some("b"),
        "the replay's end is not swallowed"
    );

    // The sleep timer's stop leaves the song where it was; hearing it again ends it again.
    let mut engine = self::engine();
    ordered(&mut engine, &["a", "b"], None);
    engine.handle(Command::SetSleepAtEnd { enabled: true });
    assert!(engine
        .handle(Command::Ended)
        .effects
        .contains(&Effect::StopForSleep));
    let ended = engine.handle(Command::Ended);
    assert_eq!(played_video(&engine, &ended).as_deref(), Some("b"));
}

#[test]
fn the_sleep_timer_stops_at_the_end_of_the_song() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b"], None);
    engine.handle(Command::SetSleepAtEnd { enabled: true });
    let ended = engine.handle(Command::Ended);
    assert!(ended.effects.contains(&Effect::StopForSleep));
    assert!(played_video(&engine, &ended).is_none());
    assert!(!ended.snapshot.sleep_at_end, "it fires once");
}

#[test]
fn refused_songs_are_left_out_of_lists_unless_chosen_and_out_of_radio() {
    let mut engine = engine();
    engine.handle(Command::Refused {
        video_id: "bad".into(),
    });
    ordered(&mut engine, &["a", "bad", "c"], Some(0));
    assert_eq!(video_ids(&engine), ["a", "c"]);
    ordered(&mut engine, &["a", "bad", "c"], Some(1));
    assert_eq!(
        video_ids(&engine),
        ["a", "bad", "c"],
        "the listener asked for it"
    );

    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["bad", "ok"]),
        next_cursor: None,
    });
    assert_eq!(video_ids(&engine), ["seed", "ok"]);
}

fn disabled(id: &str) -> QueueTrack {
    QueueTrack {
        unavailable: true,
        ..track(id)
    }
}

fn with_a_disabled_song(engine: &mut QueueEngine, start: Option<usize>, shuffle: bool) -> Outcome {
    engine.handle(Command::Launch {
        tracks: vec![track("a"), disabled("off"), track("c")],
        start,
        kind: LaunchKind::Ordered,
        source_title: None,
        source_key: None,
        shuffle: Some(shuffle),
    })
}

#[test]
fn a_disabled_song_never_enters_the_queue() {
    let mut engine = engine();
    with_a_disabled_song(&mut engine, Some(0), false);
    assert_eq!(video_ids(&engine), ["a", "c"]);
    with_a_disabled_song(&mut engine, None, true);
    assert!(!video_ids(&engine).contains(&"off".to_owned()));

    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: vec![disabled("off"), track("ok")],
        next_cursor: None,
    });
    assert_eq!(video_ids(&engine), ["seed", "ok"]);
}

#[test]
fn choosing_a_disabled_song_says_why_and_leaves_the_music_alone() {
    let mut engine = engine();
    ordered(&mut engine, &["x", "y"], Some(0));
    let before = engine.snapshot();
    let chosen = with_a_disabled_song(&mut engine, Some(1), true);
    let others = [
        Command::StartRadio {
            track: disabled("off"),
        },
        Command::PlayNext {
            track: disabled("off"),
        },
        Command::AddToQueue {
            track: disabled("off"),
        },
    ]
    .map(|command| engine.handle(command));
    for outcome in std::iter::once(&chosen).chain(&others) {
        assert_eq!(
            notices(outcome),
            ["“Song off” isn’t available on YouTube Music."]
        );
        assert_eq!(outcome.effects.len(), 1, "nothing but the notice");
        assert_eq!(outcome.snapshot, before);
    }
}

#[test]
fn recently_played_songs_are_kept_out_of_recommendations() {
    let mut engine = engine();
    ordered(&mut engine, &["old"], None);
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["old", "new"]),
        next_cursor: None,
    });
    assert_eq!(video_ids(&engine), ["seed", "new"]);
}

#[test]
fn a_launch_with_nothing_playable_says_so() {
    let mut engine = engine();
    let outcome = ordered(&mut engine, &["", ""], None);
    assert_eq!(notices(&outcome), ["Nothing here can be played."]);
    assert!(outcome.snapshot.entries.is_empty());
}

#[test]
fn shuffle_reorders_what_is_left_and_restores_it() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c", "d", "e", "f"], Some(1));
    let toggled = engine.handle(Command::ToggleShuffle);
    assert_eq!(
        toggled.effects,
        [Effect::SavePreferences {
            shuffle: true,
            repeat: RepeatMode::Off
        }]
    );
    let shuffled = video_ids(&engine);
    assert_eq!(
        &shuffled[..2],
        ["a", "b"],
        "history and the playing song stay put"
    );
    let mut rest = shuffled[2..].to_vec();
    rest.sort();
    assert_eq!(rest, ["c", "d", "e", "f"]);
    assert_eq!(playing(&engine).as_deref(), Some("b"));

    engine.handle(Command::ToggleShuffle);
    assert_eq!(video_ids(&engine), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(playing(&engine).as_deref(), Some("b"));
}

#[test]
fn a_shuffled_launch_leads_with_the_chosen_song() {
    let mut engine = engine();
    engine.handle(Command::Configure {
        shuffle: true,
        repeat: RepeatMode::Off,
        autoplay: true,
    });
    let outcome = ordered(&mut engine, &["a", "b", "c", "d"], Some(2));
    assert_eq!(played_video(&engine, &outcome).as_deref(), Some("c"));
    assert_eq!(
        outcome.snapshot.current,
        Some(0),
        "nothing plays before the chosen song"
    );
    assert_eq!(video_ids(&engine).len(), 4);
}

#[test]
fn a_shuffle_play_button_turns_shuffle_on_and_starts_anywhere() {
    let mut engine = engine();
    let outcome = engine.handle(Command::Launch {
        tracks: tracks(&["a", "b", "c"]),
        start: None,
        kind: LaunchKind::Ordered,
        source_title: None,
        source_key: None,
        shuffle: Some(true),
    });
    assert!(outcome.snapshot.shuffle);
    assert_eq!(outcome.snapshot.current, Some(0));
    assert!(played_video(&engine, &outcome).is_some());
    assert!(
        outcome.effects.contains(&Effect::SavePreferences {
            shuffle: true,
            repeat: RepeatMode::Off
        }),
        "the button changed the preference, so it is stored"
    );
}

#[test]
fn a_play_button_plays_in_order_and_a_row_keeps_the_preference() {
    let mut engine = engine();
    engine.handle(Command::Configure {
        shuffle: true,
        repeat: RepeatMode::Off,
        autoplay: true,
    });
    let launch = |shuffle| Command::Launch {
        tracks: tracks(&["a", "b", "c", "d"]),
        start: None,
        kind: LaunchKind::Ordered,
        source_title: None,
        source_key: None,
        shuffle,
    };
    let played = engine.handle(launch(Some(false)));
    assert!(!played.snapshot.shuffle);
    assert_eq!(video_ids(&engine), ["a", "b", "c", "d"]);
    assert_eq!(playing(&engine).as_deref(), Some("a"));
    assert!(played
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::SavePreferences { shuffle: false, .. })));

    engine.handle(Command::ToggleShuffle);
    let row = engine.handle(launch(None));
    assert!(row.snapshot.shuffle, "a row leaves the preference alone");
    assert!(!row
        .effects
        .iter()
        .any(|effect| matches!(effect, Effect::SavePreferences { .. })));
}

#[test]
fn play_next_and_add_to_queue_place_the_song_and_keep_the_unshuffled_order() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c"], Some(0));
    let next = engine.handle(Command::PlayNext { track: track("n") });
    assert_eq!(notices(&next), ["\u{201C}Song n\u{201D} plays next."]);
    engine.handle(Command::AddToQueue { track: track("z") });
    assert_eq!(video_ids(&engine), ["a", "n", "b", "c", "z"]);

    // With nothing playing, the song simply plays.
    let mut empty = super::QueueEngine::with_seed(3);
    let outcome = empty.handle(Command::AddToQueue {
        track: track("solo"),
    });
    assert_eq!(played_video(&empty, &outcome).as_deref(), Some("solo"));
}

#[test]
fn the_playing_song_cannot_be_removed() {
    let mut engine = engine();
    let outcome = ordered(&mut engine, &["a", "b", "c"], Some(1));
    let entries = outcome.snapshot.entries;
    let refused = engine.handle(Command::Remove { entry: entries[1] });
    assert_eq!(
        notices(&refused),
        ["The track that is playing stays in the queue."]
    );
    let removed = engine.handle(Command::Remove { entry: entries[0] });
    assert_eq!(removed.snapshot.current, Some(0));
    assert_eq!(video_ids(&engine), ["b", "c"]);
}

#[test]
fn reordering_keeps_the_playing_entry_playing() {
    let mut engine = engine();
    let outcome = ordered(&mut engine, &["a", "b", "c"], Some(1));
    let e = outcome.snapshot.entries;
    let moved = engine.handle(Command::Reorder {
        entries: vec![e[2], e[0], e[1]],
    });
    assert_eq!(moved.snapshot.current, Some(2));
    assert_eq!(playing(&engine).as_deref(), Some("b"));
    // Not a permutation of the queue: ignored.
    let bogus = engine.handle(Command::Reorder {
        entries: vec![e[0], e[0], e[1]],
    });
    assert_eq!(bogus.snapshot.revision, moved.snapshot.revision);
}

#[test]
fn clearing_keeps_history_and_can_be_undone_once_in_time() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c", "d"], Some(1));
    let cleared = engine.handle(Command::ClearUpcoming { now: 100.0 });
    assert_eq!(video_ids(&engine), ["a", "b"]);
    assert_eq!(cleared.snapshot.undo_deadline, Some(110.0));
    assert!(!cleared.snapshot.can_clear);

    let late = engine.handle(Command::UndoClear { now: 111.0 });
    assert!(late.effects.is_empty());
    let undone = engine.handle(Command::UndoClear { now: 105.0 });
    assert_eq!(notices(&undone), ["Restored Up Next"]);
    assert_eq!(video_ids(&engine), ["a", "b", "c", "d"]);
    assert_eq!(undone.snapshot.undo_deadline, None);
}

#[test]
fn any_other_change_ends_the_undo() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c"], Some(0));
    engine.handle(Command::ClearUpcoming { now: 0.0 });
    let added = engine.handle(Command::AddToQueue { track: track("x") });
    assert_eq!(added.snapshot.undo_deadline, None);
    engine.handle(Command::UndoClear { now: 1.0 });
    assert_eq!(video_ids(&engine), ["a", "x"]);
}

#[test]
fn undo_does_not_reappear_after_leaving_and_returning_to_the_cleared_song() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c", "d"], Some(1));
    let cleared = engine.handle(Command::ClearUpcoming { now: 100.0 });
    assert_eq!(cleared.snapshot.undo_deadline, Some(110.0));

    // Returning to the beginning of the same song is not a change of entry.
    let restarted = engine.handle(Command::Previous { position: 12.0 });
    assert_eq!(restarted.snapshot.undo_deadline, Some(110.0));
    assert_eq!(restarted.effects, [Effect::SeekToStart]);

    let left = engine.handle(Command::Previous { position: 1.0 });
    assert_eq!(playing(&engine).as_deref(), Some("a"));
    assert_eq!(left.snapshot.undo_deadline, None);
    assert_eq!(left.snapshot.revision, cleared.snapshot.revision);

    let back = engine.handle(Command::Next);
    assert_eq!(playing(&engine).as_deref(), Some("b"));
    assert_eq!(back.snapshot.revision, cleared.snapshot.revision);
    assert_eq!(back.snapshot.undo_deadline, None);
    assert!(engine
        .handle(Command::UndoClear { now: 104.0 })
        .effects
        .is_empty());
    assert_eq!(video_ids(&engine), ["a", "b"]);

    // Expiring Undo must not release the deliberate-clear autoplay latch.
    let ended = engine.handle(Command::Ended);
    assert!(radio_request(&ended).is_none());
    assert_eq!(video_ids(&engine), ["a", "b"]);
}

#[test]
fn clearing_drops_a_pending_radio_page() {
    let mut engine = engine();
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["a"]),
        next_cursor: Some("p2".into()),
    });
    // One ahead, so the radio has asked for more.
    let pending = engine.snapshot().radio_loading;
    assert!(pending);
    let cleared = engine.handle(Command::ClearUpcoming { now: 0.0 });
    assert!(!cleared.snapshot.radio_loading);
    assert!(!cleared.snapshot.radio);
}

#[test]
fn a_personal_radio_falls_back_to_the_catalog_once() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("acct".into()),
    });
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, _, _, account) = radio_request(&first).unwrap();
    assert_eq!(account.as_deref(), Some("acct"));
    let failed = engine.handle(Command::RadioFailed { request });
    let (request, seed, _, account) = radio_request(&failed).expect("retried anonymously");
    assert_eq!(seed, "seed");
    assert_eq!(account, None);
    let failed = engine.handle(Command::RadioFailed { request });
    assert_eq!(notices(&failed), ["Could not load recommendations."]);
}

#[test]
fn an_account_change_replaces_a_personal_station_at_the_end() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("one".into()),
    });
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: vec![],
        next_cursor: Some("p".into()),
    });
    engine.handle(Command::SetRadioAccount {
        account_id: Some("two".into()),
    });
    let next = engine.handle(Command::Next);
    let (_, seed, continuation, account) = radio_request(&next).unwrap();
    assert_eq!(seed, "seed");
    assert_eq!(continuation, None, "another account's cursor is never sent");
    assert_eq!(account.as_deref(), Some("two"));
}

#[test]
fn an_account_change_restarts_a_personal_station_for_the_new_reader() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("one".into()),
    });
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&first).unwrap();
    engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1", "r2", "r3", "r4"]),
        next_cursor: Some("p".into()),
    });
    engine.handle(Command::SetRadioAccount {
        account_id: Some("two".into()),
    });
    // A skip that tops the station up asks with the new account, from the seed.
    let mut asked = None;
    for _ in 0..3 {
        if let Some(found) = radio_request(&engine.handle(Command::Next)) {
            asked = Some(found);
            break;
        }
    }
    let (_, seed, continuation, account) = asked.expect("the station tops up");
    assert_eq!(seed, "seed");
    assert_eq!(continuation, None, "another account's cursor is never sent");
    assert_eq!(account.as_deref(), Some("two"));
}

#[test]
fn an_account_change_mid_request_cancels_the_old_fetch_for_the_next_move() {
    let mut engine = engine();
    engine.handle(Command::SetRadioAccount {
        account_id: Some("one".into()),
    });
    let first = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (old_request, ..) = radio_request(&first).unwrap();
    assert!(first.snapshot.radio_loading);

    // Switching accounts cancels the old in-flight fetch without issuing a new one immediately,
    // so an account transition cannot fetch against a stale profile or strand callers.
    let switched = engine.handle(Command::SetRadioAccount {
        account_id: Some("two".into()),
    });
    assert!(radio_request(&switched).is_none());
    assert!(!switched.snapshot.radio_loading);

    // The old account's late reply is ignored and leaves the engine ready for the new account.
    let stale = engine.handle(Command::RadioLoaded {
        request: old_request,
        tracks: tracks(&["from-one"]),
        next_cursor: Some("old-cursor".into()),
    });
    assert_eq!(video_ids(&engine), ["seed"]);
    assert!(!stale.snapshot.radio_loading);

    // The next move asks the new account from the seed.
    let next = engine.handle(Command::Next);
    let (request, seed, continuation, account) = radio_request(&next).expect("asked new account");
    assert_eq!(seed, "seed");
    assert_eq!(continuation, None);
    assert_eq!(account.as_deref(), Some("two"));
    let loaded = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["r1"]),
        next_cursor: None,
    });
    assert_eq!(video_ids(&engine), ["seed", "r1"]);
    assert_eq!(played_video(&engine, &loaded).as_deref(), Some("r1"));
}

#[test]
fn account_switch_resumes_an_ended_track_waiting_for_radio() {
    let mut q = engine();
    q.handle(Command::SetRadioAccount {
        account_id: Some("one".into()),
    });
    let first = q.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (old, ..) = radio_request(&first).unwrap();
    q.handle(Command::Ended);
    let switched = q.handle(Command::SetRadioAccount {
        account_id: Some("two".into()),
    });
    let (new, _, cursor, account) = radio_request(&switched).unwrap();
    assert_ne!(old, new);
    assert_eq!(cursor, None);
    assert_eq!(account.as_deref(), Some("two"));
    let stale = q.handle(Command::RadioLoaded {
        request: old,
        tracks: tracks(&["stale"]),
        next_cursor: None,
    });
    assert!(stale.snapshot.radio_loading);
    assert_eq!(video_ids(&q), ["seed"]);
    let loaded = q.handle(Command::RadioLoaded {
        request: new,
        tracks: tracks(&["fresh"]),
        next_cursor: None,
    });
    assert_eq!(played_video(&q, &loaded).as_deref(), Some("fresh"));
}

#[test]
fn autoplay_does_not_refill_a_cleared_up_next() {
    let mut engine = engine();
    ordered(&mut engine, &["a", "b", "c"], None);
    assert!(engine.snapshot().autoplay);
    engine.handle(Command::ClearUpcoming { now: 0.0 });
    let ended = engine.handle(Command::Ended);
    assert!(
        radio_request(&ended).is_none(),
        "a deliberate clear stays clear"
    );
    assert_eq!(notices(&ended), ["The queue has finished."]);
    let skipped = engine.handle(Command::Next);
    assert!(radio_request(&skipped).is_none());

    // Something new is a new listening context, and autoplay is back.
    ordered(&mut engine, &["d"], None);
    let ended = engine.handle(Command::Ended);
    assert!(radio_request(&ended).is_some());
}

#[test]
fn enabling_autoplay_or_queueing_resumes_autoplay_after_clear() {
    let mut q = engine();
    ordered(&mut q, &["a", "b"], None);
    q.handle(Command::ClearUpcoming { now: 0.0 });
    q.handle(Command::SetAutoplay { enabled: true });
    let ended = q.handle(Command::Ended);
    assert!(
        radio_request(&ended).is_some(),
        "turning autoplay on after Clear resumes autoplay"
    );

    let mut q = engine();
    ordered(&mut q, &["a", "b"], None);
    q.handle(Command::ClearUpcoming { now: 0.0 });
    q.handle(Command::PlayNext { track: track("c") });
    q.handle(Command::Next);
    let ended = q.handle(Command::Ended);
    assert!(
        radio_request(&ended).is_some(),
        "queueing with PlayNext after Clear resumes autoplay"
    );

    let mut q = engine();
    ordered(&mut q, &["a", "b"], None);
    q.handle(Command::ClearUpcoming { now: 0.0 });
    q.handle(Command::AddToQueue { track: track("d") });
    q.handle(Command::Next);
    let ended = q.handle(Command::Ended);
    assert!(
        radio_request(&ended).is_some(),
        "queueing with AddToQueue after Clear resumes autoplay"
    );
}

#[test]
fn reset_forgets_the_queue_but_not_the_preferences() {
    let mut engine = engine();
    engine.handle(Command::CycleRepeat);
    ordered(&mut engine, &["a"], None);
    let reset = engine.handle(Command::Reset);
    assert!(reset.snapshot.entries.is_empty());
    assert_eq!(reset.snapshot.current, None);
    assert_eq!(reset.snapshot.repeat, RepeatMode::All);
    assert_eq!(reset.snapshot.up_next_text, "Nothing after this");
}

#[test]
fn commands_and_outcomes_speak_camel_case_json() {
    let command: Command = serde_json::from_str(
        r#"{"type":"launch","tracks":[{"videoId":"a","title":"A"}],"start":0,"kind":"station","sourceTitle":"Songs"}"#,
    )
    .unwrap();
    assert!(matches!(
        command,
        Command::Launch {
            kind: LaunchKind::Station,
            ..
        }
    ));
    let command: Command =
        serde_json::from_str(r#"{"type":"radioLoaded","request":3,"tracks":[],"nextCursor":"c"}"#)
            .unwrap();
    assert!(matches!(command, Command::RadioLoaded { request: 3, .. }));
    let mut engine = engine();
    let outcome = engine.handle(command);
    let json = serde_json::to_value(&outcome).unwrap();
    assert_eq!(json["snapshot"]["repeat"], "off");
    assert_eq!(json["snapshot"]["upNextText"], "Nothing after this");
    let effect = serde_json::to_value(Effect::FetchRadio {
        request: 1,
        seed_video_id: "s".into(),
        continuation: None,
        account_id: None,
    })
    .unwrap();
    assert_eq!(effect["type"], "fetchRadio");
    assert_eq!(effect["seedVideoId"], "s");
}

fn restore(engine: &mut QueueEngine, ids: &[&str], current: usize) -> Outcome {
    engine.handle(Command::Restore {
        tracks: tracks(ids),
        current,
        source_title: Some("Album".into()),
        source_key: Some("album:1".into()),
        cleared_on_purpose: false,
    })
}

#[test]
fn a_restored_queue_is_positioned_but_nothing_plays_until_asked() {
    let mut engine = engine();
    let restored = restore(&mut engine, &["a", "b", "c"], 1);
    assert!(restored.effects.is_empty(), "no Play, no radio, no notice");
    assert_eq!(restored.added.len(), 3);
    assert_eq!(video_ids(&engine), ["a", "b", "c"]);
    assert_eq!(playing(&engine).as_deref(), Some("b"));
    assert_eq!(restored.snapshot.up_next_text, "From Album · 1 song");
    assert_eq!(restored.snapshot.source_key.as_deref(), Some("album:1"));
    assert!(!restored.snapshot.radio);

    // Play is the shell asking for the entry it is on; Next moves on from it.
    let entry = restored.snapshot.entries[1];
    let played = engine.handle(Command::Jump { entry });
    assert_eq!(played_video(&engine, &played).as_deref(), Some("b"));
    let next = engine.handle(Command::Next);
    assert_eq!(played_video(&engine, &next).as_deref(), Some("c"));
}

#[test]
fn a_queue_chosen_this_session_wins_over_a_restored_one() {
    let mut engine = engine();
    ordered(&mut engine, &["x"], None);
    let restored = restore(&mut engine, &["a", "b"], 0);
    assert!(restored.added.is_empty());
    assert_eq!(video_ids(&engine), ["x"]);

    let mut engine = self::engine();
    restore(&mut engine, &["a", "b"], 0);
    let again = restore(&mut engine, &["c"], 0);
    assert!(again.added.is_empty(), "only one restore takes");
    assert_eq!(video_ids(&engine), ["a", "b"]);

    let mut engine = self::engine();
    let empty = restore(&mut engine, &[], 0);
    assert!(empty.effects.is_empty() && empty.snapshot.entries.is_empty());
    assert_eq!(empty.snapshot.current, None);
}

#[test]
fn restoring_drops_refused_rows_and_keeps_the_cursor_on_its_occurrence() {
    let mut engine = engine();
    engine.handle(Command::Refused {
        video_id: "a".into(),
    });
    restore(&mut engine, &["a", "x", "b", "x", "c"], 3);
    assert_eq!(video_ids(&engine), ["x", "b", "x", "c"]);
    assert_eq!(
        engine.snapshot().current,
        Some(2),
        "the second x, not the first"
    );

    let mut engine = self::engine();
    engine.handle(Command::Refused {
        video_id: "x".into(),
    });
    let restored = restore(&mut engine, &["a", "x", "b", "x", "c"], 3);
    assert_eq!(video_ids(&engine), ["a", "b", "c"]);
    assert_eq!(playing(&engine).as_deref(), Some("c"), "the next kept row");
    let inputs: Vec<usize> = restored.added.iter().map(|added| added.input).collect();
    assert_eq!(inputs, [0, 2, 4], "each entry names its row in the command");

    let mut engine = self::engine();
    engine.handle(Command::Refused {
        video_id: "c".into(),
    });
    restore(&mut engine, &["a", "b", "c"], 2);
    assert_eq!(playing(&engine).as_deref(), Some("b"), "the last kept row");
}

#[test]
fn a_restored_queue_keeps_its_order_under_shuffle() {
    let mut engine = engine();
    engine.handle(Command::Configure {
        shuffle: true,
        repeat: RepeatMode::Off,
        autoplay: true,
    });
    restore(&mut engine, &["a", "b", "c", "d"], 1);
    assert_eq!(video_ids(&engine), ["a", "b", "c", "d"]);
    engine.handle(Command::AddToQueue { track: track("e") });
    engine.handle(Command::ToggleShuffle);
    assert_eq!(video_ids(&engine), ["a", "b", "c", "d", "e"]);
}

#[test]
fn a_restored_queue_that_runs_out_continues_with_radio_only_when_played() {
    let mut engine = engine();
    let restored = restore(&mut engine, &["a"], 0);
    assert!(radio_request(&restored).is_none());
    let entry = restored.snapshot.entries[0];
    engine.handle(Command::Jump { entry });
    let ended = engine.handle(Command::Ended);
    assert!(
        radio_request(&ended).is_some(),
        "autoplay carries on from it"
    );
}

#[test]
fn a_restore_command_speaks_camel_case_json() {
    let command: Command = serde_json::from_str(
        r#"{"type":"restore","tracks":[{"videoId":"a","title":"A"}],"current":0,"sourceTitle":"Mix"}"#,
    )
    .unwrap();
    assert!(matches!(
        command,
        Command::Restore {
            current: 0,
            source_key: None,
            cleared_on_purpose: false,
            ..
        }
    ));
}

fn upcoming(e: &QueueEngine) -> Vec<String> {
    let queue = e.snapshot();
    queue.entries[queue.current.unwrap() + 1..]
        .iter()
        .map(|id| e.track(*id).unwrap().video_id.clone())
        .collect()
}

#[test]
fn songs_moved_to_the_top_keep_their_places_when_shuffle_changes() {
    let mut e = engine();
    ordered(&mut e, &["a", "b", "c", "d", "e", "f", "g", "h"], Some(1));
    // "g" is dragged to the top, then "z" is asked for next, so it goes before "g".
    let mut entries = e.snapshot().entries;
    let g = entries.remove(6);
    entries.insert(2, g);
    e.handle(Command::Reorder { entries });
    e.handle(Command::PlayNext { track: track("z") });
    assert_eq!(upcoming(&e), ["z", "g", "c", "d", "e", "f", "h"]);

    let heard = e.snapshot().entries[..2].to_vec();
    e.handle(Command::ToggleShuffle);
    let shuffled = upcoming(&e);
    assert_eq!(shuffled[..2], ["z", "g"]);
    assert_ne!(shuffled[2..], ["c", "d", "e", "f", "h"]);
    assert_eq!(e.snapshot().entries[..2], heard);

    // One more is moved up while it is shuffled, and it stays when shuffle goes off again.
    let mut entries = e.snapshot().entries;
    let last = entries.pop().unwrap();
    entries.insert(2, last);
    e.handle(Command::Reorder { entries });
    let first = upcoming(&e)[0].clone();
    e.handle(Command::ToggleShuffle);
    let mut rest = vec!["c", "d", "e", "f", "h"];
    rest.retain(|id| *id != first);
    assert_eq!(upcoming(&e)[..3], [first.as_str(), "z", "g"]);
    assert_eq!(upcoming(&e)[3..], rest);
}

#[test]
fn a_song_moved_down_or_further_on_is_shuffled_with_the_rest() {
    assert_eq!(moved(&[1, 2, 3, 4], &[1, 4, 2, 3]), Some((4, true)));
    assert_eq!(moved(&[1, 2, 3, 4], &[1, 3, 4, 2]), Some((2, false)));
    assert_eq!(moved(&[1, 2, 3, 4], &[4, 3, 2, 1]), None);
    let mut e = engine();
    ordered(&mut e, &["a", "b", "c", "d", "e"], Some(0));
    // Moved up, but not to the top: "b" still comes before it.
    let mut entries = e.snapshot().entries;
    let last = entries.pop().unwrap();
    entries.insert(2, last);
    e.handle(Command::Reorder { entries });
    assert_eq!(e.after_placed(), Some(1));
    e.handle(Command::PlayNext { track: track("z") });
    assert_eq!(e.after_placed(), Some(2));
    // Taken back down again, it is no longer kept.
    let mut entries = e.snapshot().entries;
    let z = entries.remove(1);
    entries.push(z);
    e.handle(Command::Reorder { entries });
    assert_eq!(e.after_placed(), Some(1));
}

#[test]
fn a_radio_reply_cannot_restart_playback_after_the_sleep_timer_stops_it() {
    let mut engine = engine();
    let start = engine.handle(Command::StartRadio {
        track: track("seed"),
    });
    let (request, ..) = radio_request(&start).unwrap();
    engine.handle(Command::SetSleepAtEnd { enabled: true });

    // Next is waiting for radio when the last song actually ends.
    let waiting = engine.handle(Command::Next);
    assert!(waiting.snapshot.radio_loading);
    assert!(played_video(&engine, &waiting).is_none());
    let ended = engine.handle(Command::Ended);
    assert!(ended.effects.contains(&Effect::StopForSleep));

    // The page can still populate Up Next, but cannot start it.
    let late = engine.handle(Command::RadioLoaded {
        request,
        tracks: tracks(&["recommendation"]),
        next_cursor: None,
    });
    assert_eq!(played_video(&engine, &late), None);
    assert_eq!(playing(&engine).as_deref(), Some("seed"));
    assert_eq!(video_ids(&engine), ["seed", "recommendation"]);
    let explicit = engine.handle(Command::Next);
    assert_eq!(
        played_video(&engine, &explicit).as_deref(),
        Some("recommendation")
    );
}
