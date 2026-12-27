fn detour_fixture(cx: &mut gpui::TestAppContext) -> (Entity<ShellState>, Entity<Player>) {
    let (state, player) = playing_one(cx);
    state.update(cx, |s, _| {
        s.start(None, None); // No service; the fixture supplies an actual known guest below.
        s.accounts = Some(goosic_protocol::AccountsSnapshot::default());
        s.accounts_failed = false;
        s.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        s.enqueue(song("abcdefghijk"), false);
        s.enqueue(song("bbbbbbbbbbb"), false);
        s.take_orders();
    });
    player.update(cx, |p, _| p.manual_lease = true);
    report(&player, at("playing", 47.), cx);
    (state, player)
}

fn grant_detour(p: &Entity<Player>, generation: u64, cx: &mut gpui::TestAppContext) {
    p.update(cx, |p, cx| {
        assert!(p.leasing && p.generation.is_none());
        p.apply(
            Update::Granted {
                request: p.request,
                generation,
            },
            cx,
        );
    });
}

#[gpui::test]
fn detour_reclaims_the_original_only_after_its_own_acknowledged_content_ends(
    cx: &mut gpui::TestAppContext,
) {
    let (state, player) = detour_fixture(cx);
    let original = state.read_with(cx, |s, _| (s.queue(), s.queue_to_save()));
    let temporary = song("ccccccccccc");
    player.update(cx, |p, cx| {
        assert!(p.offers_detour(&temporary, cx));
        p.start_detour(&temporary, cx);
    });
    assert!(told(&player, cx)
        .iter()
        .all(|x| !matches!(x, Command::Load { .. })));
    assert_eq!(state.read_with(cx, |s, _| s.queue_to_save()), original.1);
    grant_detour(&player, 2, cx);
    assert_eq!(loaded_at(&told(&player, cx)), Some(0.));
    let mut pre_roll = at("playing", 2.);
    pre_roll.advertisement = true;
    report(&player, pre_roll, cx);
    player.update(cx, |p, cx| assert!(!p.return_from_detour(false, cx)));
    assert!(told(&player, cx)
        .iter()
        .all(|x| !matches!(x, Command::Seek { .. } | Command::Load { .. })));
    report(&player, at("playing", 9.), cx);
    report(&player, at("ended", 200.), cx);
    grant_detour(&player, 3, cx);
    assert_eq!(loaded_at(&told(&player, cx)), Some(47.));
    state.read_with(cx, |s, _| {
        assert_eq!(
            (s.queue().entries, s.queue().current),
            (original.0.entries, original.0.current)
        );
        assert!(!s.detour_pending());
    });
}

#[gpui::test]
fn detour_does_not_restore_past_an_edit_pause_seek_or_changed_identity(
    cx: &mut gpui::TestAppContext,
) {
    let (state, player) = detour_fixture(cx);
    let tmp = song("ccccccccccc");
    player.update(cx, |p, cx| {
        p.seek(80., cx);
        assert!(!p.offers_detour(&tmp, cx));
    });
    report(&player, at("playing", 80.), cx);
    player.update(cx, |p, cx| p.start_detour(&tmp, cx));
    grant_detour(&player, 2, cx);
    report(&player, at("playing", 3.), cx);
    player.update(cx, |p, cx| {
        p.pause(cx);
        assert!(!p.return_from_detour(true, cx));
    });
    state.update(cx, |s, _| s.accounts.as_mut().unwrap().epoch += 1);
    state.read_with(cx, |s, _| {
        assert!(!s.can_return_from_detour(1, 2, "ccccccccccc"));
        assert_eq!(
            s.queue_to_save(),
            None,
            "never write an old profile's checkpoint"
        );
    });
    state.update(cx, |s, _| s.enqueue(song("ddddddddddd"), false));
    state.read_with(cx, |s, _| {
        assert!(!s.detour_pending() && s.queue().entries.len() == 4)
    });
}

#[gpui::test]
fn detour_refusal_restores_selection_but_never_autoplays(cx: &mut gpui::TestAppContext) {
    let (state, player) = detour_fixture(cx);
    player.update(cx, |p, cx| p.start_detour(&song("ccccccccccc"), cx));
    grant_detour(&player, 2, cx);
    told(&player, cx);
    player.update(cx, |p, cx| p.refused(cx));
    assert!(told(&player, cx)
        .iter()
        .all(|c| !matches!(c, Command::Load { .. } | Command::Play { .. })));
    player.read_with(cx, |p, _| {
        assert!(p.generation.is_none() && !p.awaiting_start);
        assert_eq!(p.song.as_ref().unwrap().video_id, "abcdefghijk");
    });
    state.read_with(cx, |s, _| {
        assert!(!s.detour_pending() && s.queue().current == Some(0))
    });
}

#[gpui::test]
fn pre_grant_detour_refusal_restores_only_the_entry_and_place(cx: &mut gpui::TestAppContext) {
    let (state, player) = detour_fixture(cx);
    let original = state.read_with(cx, |s, _| s.queue());
    player.update(cx, |p, cx| p.start_detour(&song("ccccccccccc"), cx));
    // The bare fixture has no Session to consume the startup notice. Account
    // for exactly that order before the refusal; no transport order is allowed.
    state.update(cx, |s, _| {
        assert_eq!(
            s.take_orders(),
            [goosic_gpui::state::Order::Say(
                "Detour started. Your queue will return after this song.".into()
            )]
        );
    });
    assert!(told(&player, cx)
        .iter()
        .all(|c| !matches!(c, Command::Load { .. } | Command::Play { .. })));
    player.update(cx, |p, cx| {
        assert!(p.awaiting_start && p.generation.is_none() && p.leasing);
        p.apply(Update::Refused { request: p.request }, cx);
        assert_eq!(p.song.as_ref().unwrap().video_id, "abcdefghijk");
        assert!(p.generation.is_none() && !p.awaiting_start && !p.leasing);
        assert!(p.place.is_kept());
    });
    state.update(cx, |s, _| {
        let now = s.queue();
        assert_eq!(
            (now.entries, now.current),
            (original.entries, original.current)
        );
        assert!(!s.detour_pending());
        assert_eq!(s.take_orders(), [], "refusal cannot issue any state order");
    });
    assert!(told(&player, cx).iter().all(|c| !matches!(
        c,
        Command::Load { .. } | Command::Play { .. } | Command::Seek { .. }
    )));
    // No command above asked for playback. An explicit Play is the only thing
    // that can ask for another lease and load the original at its saved place.
    player.update(cx, |p, cx| p.toggle(cx));
    grant_detour(&player, 2, cx);
    let commands = told(&player, cx);
    assert_eq!(loaded_at(&commands), Some(47.));
    assert!(commands
        .iter()
        .any(|c| matches!(c,Command::Load {video_id,..} if video_id == "abcdefghijk")));
}

#[gpui::test]
fn ungranted_detour_rejection_does_not_restore_across_request_account_or_queue(
    cx: &mut gpui::TestAppContext,
) {
    let (state, player) = detour_fixture(cx);
    let temp = song("ccccccccccc");
    player.update(cx, |p, cx| p.start_detour(&temp, cx));
    let request = player.read_with(cx, |p, _| p.request);
    state.update(cx, |s, _| {
        let held = s.queue();
        assert!(s
            .reject_detour_claim(request.wrapping_sub(1), &temp.video_id)
            .is_none());
        assert!(s.reject_detour_claim(request, "different").is_none());
        assert_eq!(s.queue(), held);
        assert!(s.detour_pending());
        s.accounts.as_mut().unwrap().epoch += 1;
    });
    told(&player, cx);
    player.update(cx, |p, cx| {
        p.apply(Update::Refused { request }, cx);
        assert_eq!(p.song.as_ref().unwrap().video_id, temp.video_id);
        assert!(p.generation.is_none());
    });
    assert!(told(&player, cx)
        .iter()
        .all(|c| !matches!(c, Command::Load { .. } | Command::Play { .. })));
    state.update(cx, |s, _| {
        assert_eq!(s.current_track().unwrap().video_id, temp.video_id);
        s.enqueue(song("ddddddddddd"), false);
        let edited = s.queue();
        assert!(s.reject_detour_claim(request, &temp.video_id).is_none());
        assert_eq!(s.queue(), edited);
    });
}

#[gpui::test]
fn detour_still_returns_after_a_stopped_temporary_song_is_retried(cx: &mut gpui::TestAppContext) {
    let (state, player) = detour_fixture(cx);
    let temporary = song("ccccccccccc");
    player.update(cx, |p, cx| p.start_detour(&temporary, cx));
    grant_detour(&player, 2, cx);
    told(&player, cx);
    player.update(cx, |p, cx| p.keep("The song did not start", cx));
    player.update(cx, |p, cx| p.toggle(cx));
    grant_detour(&player, 3, cx);
    report(&player, at("playing", 9.), cx);
    report(&player, at("ended", 200.), cx);
    grant_detour(&player, 4, cx);
    assert_eq!(loaded_at(&told(&player, cx)), Some(47.));
    state.read_with(cx, |s, _| assert!(!s.detour_pending()));
}
