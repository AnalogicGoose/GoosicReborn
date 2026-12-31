#[gpui::test]
fn a_song_tried_from_a_search_leaves_a_way_back_to_the_same_moment(cx: &mut gpui::TestAppContext) {
    let (state, player) = playing_one(cx);
    state.update(cx, |s, _| {
        s.enqueue(song("abcdefghijk"), false);
        s.enqueue(song("bbbbbbbbbbb"), false);
        s.take_orders();
    });
    player.update(cx, |p, _| p.manual_lease = true);
    report(&player, at("playing", 47.), cx);
    let before = state.read_with(cx, |s, _| s.queue().entries);

    // Paused, which used to make this impossible, and then a song chosen from a shelf.
    player.update(cx, |p, cx| p.pause(cx));
    state.update(cx, |s, _| s.play_from_shelf(song("ccccccccccc")));
    assert_eq!(carry_out(&state, &player, cx), ["ccccccccccc"]);
    assert_eq!(loaded_at(&told(&player, cx)), Some(0.));
    report(&player, at("playing", 9.), cx);
    let text = state.read_with(cx, |s, _| s.ways_back().remove(0));
    assert!(text.detail.ends_with("0:47 in"), "{text:?}");

    player.update(cx, |p, cx| p.go_back_to_queue(0, cx));
    assert!(carry_out(&state, &player, cx).is_empty(), "played once");
    player.update(cx, |p, cx| {
        let request = p.request;
        let update = Update::Granted {
            request,
            generation: request + 1,
        };
        p.apply(update, cx);
    });
    assert_eq!(loaded_at(&told(&player, cx)), Some(47.));
    state.read_with(cx, |s, _| {
        assert_eq!(s.queue().entries, before);
        assert_eq!(s.current_track().unwrap().video_id, "abcdefghijk");
        // The song that was tried is kept in its turn.
        assert_eq!(s.ways_back().len(), 1);
        assert!(s.ways_back()[0].detail.ends_with("0:09 in"));
    });
}

#[gpui::test]
fn an_advertisement_is_never_left_by_going_back(cx: &mut gpui::TestAppContext) {
    let (state, player) = playing_one(cx);
    state.update(cx, |s, _| {
        s.enqueue(song("abcdefghijk"), false);
        s.play_from_shelf(song("ccccccccccc"));
        s.advertisement = true;
    });
    player.update(cx, |p, cx| p.go_back_to_queue(0, cx));
    state.update(cx, |s, _| {
        assert_eq!(s.current_track().unwrap().video_id, "ccccccccccc");
        assert!(!s.ways_back().is_empty());
        s.advertisement = false;
        s.clear_ways_back();
        assert!(s.go_back_to_queue(0).is_none());
    });
}

#[gpui::test]
fn trying_a_song_that_cannot_play_keeps_the_way_back(cx: &mut gpui::TestAppContext) {
    let (state, _player) = playing_one(cx);
    state.update(cx, |s, _| {
        s.enqueue(song("abcdefghijk"), false);
        s.play_from_shelf(song("ccccccccccc"));
        let waiting = s.ways_back();
        assert_eq!(waiting.len(), 1);
        let mut gone = song("ddddddddddd");
        gone.unavailable = true;
        s.play_from_shelf(gone);
        assert_eq!(s.current_track().unwrap().video_id, "ccccccccccc");
        assert_eq!(s.ways_back(), waiting);
    });
}
