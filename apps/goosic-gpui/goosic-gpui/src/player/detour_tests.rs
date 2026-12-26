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
