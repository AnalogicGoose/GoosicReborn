use super::*;
use goosic_gpui::state::Playlists;
use goosic_gpui::web_host::protocol::{Engine, Event, OwnPlaylist};
use goosic_protocol::{AccountSummary, AccountsSnapshot};
use gpui::{Context, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
use uuid::Uuid;

struct Fixture(Entity<ShellState>, FocusHandle, gpui::ScrollHandle);
impl Render for Fixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        goosic_gpui_kit::focus_navigation(div().id("fixture").track_focus(&self.1))
            .size_full()
            .track_scroll(&self.2)
            .overflow_y_scroll()
            .child(div().h(px(200.)))
            .child(view(
                &self.0,
                SidebarViewport {
                    scroll: self.2.clone(),
                    player_clearance: px(80.),
                },
            ))
            .child(div().h(px(900.)))
    }
}

fn focused(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        tree["gpui_focus"]
            .as_str()
            .and_then(|id| tree["nodes"][id]["element_id"].as_str())
            .unwrap_or("")
            .to_owned()
    })
}

fn tab_to(id: &str, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        if focused(cx).contains(id) {
            return;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    panic!("Keyboard cannot reach {id}; last stop was {}", focused(cx));
}

fn activate(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    cx.run_until_parked();
}

#[gpui::test]
fn sidebar_restore_defaults_keeps_keyboard_in_the_visible_editor(cx: &mut TestAppContext) {
    use goosic_shell_support::sidebar_visibility::SidebarDestination as K;
    let owner = Uuid::from_u128(42);
    let kept = PinKey::album("MPREfixture").unwrap();
    cx.update(|cx| {
        goosic_gpui_kit::init(cx);
        cx.set_global(Theme::new(false));
        Preferences::hold(cx);
        Preferences::change(cx, |p| {
            p.hidden_sidebar_items.set_shown(K::Explore, false);
            p.hidden_sidebar_items.set_shown(K::Albums, false);
            p.sidebar_playlist_pins
                .insert(owner, Pin::new(kept.clone(), "Fixture album").unwrap());
        });
        show(true, cx);
    });
    let state = cx.new(|_| ShellState::default());
    let scroll = gpui::ScrollHandle::new();
    let fixture_scroll = scroll.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let root = cx.focus_handle();
        window.focus(&root, cx);
        Fixture(state, root, fixture_scroll)
    });
    cx.simulate_resize(gpui::size(px(640.), px(1700.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    tab_to("restore-sidebar-destinations", cx);
    assert!(focused(cx).contains("restore-sidebar-destinations"));
    let restore_y = cx.debug_bounds("sidebar-editor-restore").unwrap().top() - scroll.offset().y;
    cx.simulate_resize(gpui::size(px(640.), px(320.)));
    cx.update(|window, _| {
        scroll.set_offset(gpui::point(px(0.), px(96.) - restore_y));
        window.refresh();
    });
    cx.run_until_parked();
    let visible = scroll.bounds();
    let restore = cx.debug_bounds("sidebar-editor-restore").unwrap();
    assert!(restore.top() >= visible.top() && restore.bottom() <= visible.bottom() - px(80.));
    assert!(cx
        .debug_bounds("sidebar-editor-disclosure")
        .is_none_or(|b| b.bottom() < visible.top()));
    let before = scroll.offset().y;
    // Real Enter/KeyUp on the old, enabled Restore control.
    activate(cx);
    cx.update(|window, cx| {
        let prefs = Preferences::get(cx);
        assert_eq!(prefs.hidden_sidebar_items, Default::default());
        assert!(prefs.sidebar_playlist_pins.contains_key(owner, &kept));
        assert_eq!(prefs.sidebar_playlist_pins.list(owner).len(), 1);
        let tree: serde_json::Value =
            serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let node = tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .find(|node| {
                node["element_id"]
                    .as_str()
                    .is_some_and(|id| id.contains("restore-sidebar-destinations"))
            })
            .expect("Restore remains truthfully disabled");
        assert_eq!(node["aria"]["role"], "Button");
        assert_eq!(node["aria"]["label"], "Restore defaults");
        // GPUI's debug tree omits the disabled bit; a disabled Button exposes no
        // accessibility Focus or Click action.
        assert!(!node["aria"]["on_action"]
            .as_array()
            .is_some_and(|actions| { actions.iter().any(|a| a == "Focus" || a == "Click") }));
    });
    assert!(focused(cx).contains("sidebar-edit-toggle"));
    assert!(scroll.offset().y > before);
    let done = cx.debug_bounds("sidebar-editor-disclosure").unwrap();
    assert!(done.top() >= visible.top() && done.bottom() <= visible.bottom() - px(80.));
}

// Exercise actual keyboard activation, redraw, GPUI tab order and the rendered accessibility
// focus, not a model of positions. No host/windowing service, account or catalog is contacted.
#[gpui::test]
fn sidebar_pin_keyboard_keeps_identity_at_edges_and_after_removal(cx: &mut TestAppContext) {
    let owner = Uuid::from_u128(42);
    cx.update(|cx| {
        goosic_gpui_kit::init(cx);
        cx.set_global(Theme::new(false));
        Preferences::hold(cx);
        Preferences::change(cx, |p| {
            for id in ["PLA", "PLB", "PLC"] {
                p.sidebar_playlist_pins.set(owner, id, true);
            }
        });
        show(true, cx);
    });
    let state = cx.new(|_| {
        let mut state = ShellState::default();
        state.accounts = Some(AccountsSnapshot {
            active_account_id: Some("fixture".into()),
            epoch: 1,
            accounts: vec![AccountSummary {
                id: "fixture".into(),
                webkit_profile_id: owner.to_string(),
                display_name: "Synthetic profile".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        state.library.playlists = ["PLA", "PLB", "PLC"]
            .into_iter()
            .map(|id| OwnPlaylist {
                id: id.into(),
                title: format!("Fixture {id}"),
                subtitle: String::new(),
                thumbnail: None,
            })
            .collect();
        state.library.playlists_are = Playlists::Known;
        assert_eq!(
            sidebar::pin_scope(&state).map(|scope| scope.profile),
            Some(owner)
        );
        state
    });
    let scroll = gpui::ScrollHandle::new();
    let fixture_scroll = scroll.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let root = cx.focus_handle();
        window.focus(&root, cx);
        Fixture(state, root, fixture_scroll)
    });
    cx.simulate_resize(gpui::size(px(640.), px(1700.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let order = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Preferences::get(cx)
                .sidebar_playlist_pins
                .list(owner)
                .iter()
                .map(|pin| pin.key.id().to_owned())
                .collect::<Vec<_>>()
        })
    };

    tab_to("pin-up-playlist-PLB", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLB", "PLA", "PLC"]);
    assert!(
        focused(cx).contains("pin-down-playlist-PLB"),
        "first item has a usable reverse action"
    );

    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLB", "PLC"]);
    assert!(
        focused(cx).contains("pin-down-playlist-PLB"),
        "an interior move keeps its direction"
    );

    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLC", "PLB"]);
    assert!(
        focused(cx).contains("pin-up-playlist-PLB"),
        "last item has a usable reverse action"
    );

    tab_to("pin-off-playlist-PLB", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLC"]);
    assert!(
        focused(cx).contains("pin-up-playlist-PLC"),
        "removing the last item lands on its predecessor"
    );

    tab_to("pin-off-playlist-PLA", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLC"]);
    assert!(
        focused(cx).contains("pin-off-playlist-PLC"),
        "removing the first item lands on its successor"
    );

    // Narrow/short Settings window scrolled to the last pin, with more Settings below:
    // shrinking the pin list alone cannot reveal the disclosure several hundred pixels above.
    let pin_y = cx
        .debug_bounds("sidebar-editor-pin-playlist-PLC")
        .unwrap()
        .top()
        - scroll.offset().y;
    cx.simulate_resize(gpui::size(px(640.), px(320.)));
    cx.update(|window, _| {
        scroll.set_offset(gpui::point(px(0.), px(96.) - pin_y));
        window.refresh();
    });
    cx.run_until_parked();
    let visible = scroll.bounds();
    let pin = cx.debug_bounds("sidebar-editor-pin-playlist-PLC").unwrap();
    assert!(pin.top() >= visible.top() && pin.bottom() <= visible.bottom());
    assert!(cx
        .debug_bounds("sidebar-editor-disclosure")
        .is_none_or(|b| b.bottom() < visible.top()));
    let before = scroll.offset().y;
    activate(cx);
    assert!(order(cx).is_empty());
    assert!(
        scroll.offset().y > before,
        "the editor reveals the keyboard destination"
    );
    let done = cx.debug_bounds("sidebar-editor-disclosure").unwrap();
    assert!(done.top() >= visible.top() && done.bottom() <= visible.bottom() - px(80.));
    assert!(
        focused(cx).contains("sidebar-edit-toggle"),
        "the editor is still operable when empty"
    );
}

// All inputs and profiles are synthetic. Equal titles and the same raw opaque ID
// across an album and an owned playlist are intentionally different typed targets.
#[gpui::test]
fn sidebar_mixed_pins_keep_typed_focus_and_hide_private_rows_on_scope_loss(
    cx: &mut TestAppContext,
) {
    let owner = Uuid::from_u128(42);
    let other = Uuid::from_u128(43);
    let playlist = PinKey::playlist("MPREfixture").unwrap();
    let album = PinKey::album("MPREfixture").unwrap();
    let artist = PinKey::artist("UC0000000000000000000001").unwrap();
    let missing = PinKey::playlist("PLmissing").unwrap();
    cx.update(|cx| {
        goosic_gpui_kit::init(cx);
        cx.set_global(Theme::new(false));
        Preferences::hold(cx);
        Preferences::change(cx, |p| {
            for key in [&playlist, &album, &missing, &artist] {
                let title = if matches!(key, PinKey::Playlist(_)) {
                    "Former private playlist name"
                } else {
                    "Shared title"
                };
                p.sidebar_playlist_pins
                    .insert(owner, Pin::new(key.clone(), title).unwrap());
            }
            p.sidebar_playlist_pins.insert(
                other,
                Pin::new(PinKey::album("MPREother").unwrap(), "Other owner title").unwrap(),
            );
        });
        show(true, cx);
    });
    let snapshot = |id: Uuid, epoch: u64| AccountsSnapshot {
        active_account_id: Some(id.to_string()),
        epoch,
        accounts: vec![AccountSummary {
            id: id.to_string(),
            webkit_profile_id: id.to_string(),
            display_name: "Synthetic listener".into(),
            email: None,
            channel: None,
            avatar_url: None,
        }],
    };
    let state = cx.new(|_| {
        let mut state = ShellState::default();
        state.accounts = Some(snapshot(owner, 1));
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        state.library.playlists = vec![OwnPlaylist {
            id: playlist.id().to_owned(),
            title: "Shared title".into(),
            subtitle: String::new(),
            thumbnail: None,
        }];
        state.library.playlists_are = Playlists::Known;
        state
    });
    let fixture_state = state.clone();
    let (_, cx) = cx.add_window_view(|window, cx| {
        let root = cx.focus_handle();
        window.focus(&root, cx);
        Fixture(fixture_state, root, gpui::ScrollHandle::new())
    });
    cx.simulate_resize(gpui::size(px(880.), px(1800.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let order = |id, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            Preferences::get(cx)
                .sidebar_playlist_pins
                .list(id)
                .iter()
                .map(|pin| pin.key.clone())
                .collect::<Vec<_>>()
        })
    };
    let groups = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter(|node| {
                    node["element_id"]
                        .as_str()
                        .is_some_and(|id| id.contains("pin-controls-"))
                        && node["aria"]["role"] == "Group"
                })
                .filter_map(|node| node["aria"]["label"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        })
    };
    let has_group =
        |label: &str, cx: &mut VisualTestContext| groups(cx).iter().any(|name| name == label);
    assert!(has_group("Pinned playlist: Shared title, 1 of 4", cx));
    assert!(has_group("Pinned album: Shared title, 2 of 4", cx));
    assert!(has_group("Unavailable pinned playlist, 3 of 4", cx));
    assert!(has_group("Pinned artist: Shared title, 4 of 4", cx));
    assert!(!groups(cx)
        .iter()
        .any(|name| name.contains("Former private")));

    // A callback from the older editor frame cannot swap two no-longer-adjacent
    // rows or clear newer pins inserted/reordered by another window.
    let old_scope = state.read_with(cx, |s, _| sidebar::pin_scope(s).unwrap());
    let old_order = order(owner, cx);
    cx.update(|window, cx| {
        Preferences::change(cx, |p| {
            p.sidebar_playlist_pins.swap_keys(owner, &playlist, &artist);
        });
        let transfer = cx.new(|cx| Transfer {
            anchor: cx.focus_handle(),
            landing: None,
        });
        for action in [
            PinEdit::Move(album.clone(), playlist.clone()),
            PinEdit::Clear,
        ] {
            edit(
                &state,
                &old_scope,
                &old_order,
                &action,
                Some(Landing::Done),
                &transfer,
                &ClickEvent::default(),
                window,
                cx,
            );
        }
        assert!(transfer.read(cx).landing.is_none());
    });
    assert_eq!(
        order(owner, cx),
        [
            artist.clone(),
            album.clone(),
            missing.clone(),
            playlist.clone()
        ]
    );
    cx.update(|window, cx| {
        Preferences::change(cx, |p| {
            p.sidebar_playlist_pins.swap_keys(owner, &playlist, &artist);
        });
        window.refresh();
    });
    cx.run_until_parked();

    tab_to("pin-up-album-MPREfixture", cx);
    activate(cx);
    assert_eq!(
        order(owner, cx),
        [
            album.clone(),
            playlist.clone(),
            missing.clone(),
            artist.clone()
        ]
    );
    assert!(focused(cx).contains("pin-down-album-MPREfixture"));
    activate(cx);
    assert_eq!(
        order(owner, cx),
        [
            playlist.clone(),
            album.clone(),
            missing.clone(),
            artist.clone()
        ]
    );
    assert!(focused(cx).contains("pin-down-album-MPREfixture"));
    activate(cx);
    assert_eq!(
        order(owner, cx),
        [
            playlist.clone(),
            missing.clone(),
            album.clone(),
            artist.clone()
        ]
    );

    // Public pins remain visible with a confirmed profile while the owned-playlists
    // list is reloading; no cached/previous library playlist title may survive.
    state.update(cx, |s, cx| {
        s.library.playlists_are = Playlists::Loading;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(has_group("Unavailable pinned playlist, 1 of 4", cx));
    assert!(has_group("Unavailable pinned playlist, 2 of 4", cx));
    assert!(has_group("Pinned album: Shared title, 3 of 4", cx));
    assert!(has_group("Pinned artist: Shared title, 4 of 4", cx));
    assert!(!groups(cx)
        .iter()
        .any(|name| name.starts_with("Pinned playlist:")));
    // Missing playlists can still be removed from this device, without clearing other pins.
    tab_to("pin-off-playlist-PLmissing", cx);
    activate(cx);
    assert_eq!(
        order(owner, cx),
        [playlist.clone(), album.clone(), artist.clone()]
    );
    assert!(focused(cx).contains("pin-up-album-MPREfixture"));

    state.update(cx, |s, cx| {
        s.library.playlists_are = Playlists::Known;
        cx.notify();
    });
    cx.run_until_parked();
    tab_to("pin-off-album-MPREfixture", cx);
    activate(cx);
    assert_eq!(order(owner, cx), [playlist.clone(), artist.clone()]);
    assert!(focused(cx).contains("pin-up-artist-UC0000000000000000000001"));

    // The old editor's visible rows cannot be read or edited as a guest, or while
    // the account status is uncertain. Another confirmed owner sees only their pins.
    state.update(cx, |s, cx| {
        let mut guest = snapshot(owner, 2);
        guest.active_account_id = None;
        s.accounts = Some(guest);
        s.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        cx.notify();
    });
    cx.run_until_parked();
    assert!(groups(cx).is_empty());
    activate(cx);
    assert_eq!(order(owner, cx), [playlist.clone(), artist.clone()]);

    state.update(cx, |s, cx| {
        s.accounts = Some(snapshot(owner, 3));
        s.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        s.accounts_failed = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(groups(cx).is_empty());

    state.update(cx, |s, cx| {
        s.accounts_failed = false;
        s.accounts = Some(snapshot(other, 4));
        s.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(groups(cx), ["Pinned album: Other owner title, 1 of 1"]);
    assert_eq!(order(owner, cx), [playlist, artist]);
    assert_eq!(order(other, cx), [PinKey::album("MPREother").unwrap()]);
}
