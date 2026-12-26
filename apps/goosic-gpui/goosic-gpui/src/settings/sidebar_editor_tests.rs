use super::*;
use goosic_gpui::state::Playlists;
use goosic_gpui::web_host::protocol::{Engine, Event, OwnPlaylist};
use goosic_protocol::{AccountSummary, AccountsSnapshot};
use gpui::{Context, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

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
        assert_eq!(sidebar::pin_scope(&state), Some(owner));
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
                .to_vec()
        })
    };

    tab_to("pin-up-PLB", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLB", "PLA", "PLC"]);
    assert!(
        focused(cx).contains("pin-down-PLB"),
        "first item has a usable reverse action"
    );

    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLB", "PLC"]);
    assert!(
        focused(cx).contains("pin-down-PLB"),
        "an interior move keeps its direction"
    );

    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLC", "PLB"]);
    assert!(
        focused(cx).contains("pin-up-PLB"),
        "last item has a usable reverse action"
    );

    tab_to("pin-off-PLB", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLA", "PLC"]);
    assert!(
        focused(cx).contains("pin-up-PLC"),
        "removing the last item lands on its predecessor"
    );

    tab_to("pin-off-PLA", cx);
    activate(cx);
    assert_eq!(order(cx), ["PLC"]);
    assert!(
        focused(cx).contains("pin-off-PLC"),
        "removing the first item lands on its successor"
    );

    // Narrow/short Settings window scrolled to the last pin, with more Settings below:
    // shrinking the pin list alone cannot reveal the disclosure several hundred pixels above.
    let pin_y = cx.debug_bounds("sidebar-editor-pin-PLC").unwrap().top() - scroll.offset().y;
    cx.simulate_resize(gpui::size(px(640.), px(320.)));
    cx.update(|window, _| {
        scroll.set_offset(gpui::point(px(0.), px(96.) - pin_y));
        window.refresh();
    });
    cx.run_until_parked();
    let visible = scroll.bounds();
    let pin = cx.debug_bounds("sidebar-editor-pin-PLC").unwrap();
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
