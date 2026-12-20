//! Window layout, keyboard shortcuts and alternate playback presentations.

use super::*;

/// A shell method a menu or shortcut calls.
type ShellMethod = fn(&Rc<Shell>);

impl Shell {
    pub(super) fn wire_layout(self: &Rc<Self>) {
        // Below the docking width the open sidebar lies over the page, as on Windows: a click on
        // the page folds it back to the rail and goes no further, as Windows' dismiss layer does.
        {
            let weak = Rc::downgrade(self);
            let dismiss = gtk::GestureClick::builder().button(0).build();
            dismiss.set_propagation_phase(gtk::PropagationPhase::Capture);
            dismiss.connect_pressed(move |gesture, _, _, _| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                if shell.overlay_sidebar_open() {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    shell.dismiss_overlay_sidebar();
                }
            });
            self.main.add_controller(dismiss);
        }
        let weak = Rc::downgrade(self);
        self.window.connect_realize(|window| {
            let renderer = window
                .renderer()
                .map(|renderer| renderer.type_().name().to_owned())
                .unwrap_or_default();
            let blur = crate::glass::renderer_blurs(&renderer);
            crate::glass::set_blur_enabled(blur);
            if !blur {
                diag!("goosic: {renderer} draws on the CPU; glass is solid and the backdrop still");
            }
        });
        self.window.connect_realize(move |window| {
            if let Some(surface) = window.surface() {
                let weak = weak.clone();
                surface.connect_layout(move |_, _, _| {
                    let weak = weak.clone();
                    glib::idle_add_local_once(move || {
                        let Some(shell) = weak.upgrade() else {
                            return;
                        };
                        let size = (shell.window.width(), shell.window.height());
                        if size.0 > 0 && size != shell.layout_size.get() {
                            shell.layout_size.set(size);
                            shell.apply_layout();
                        }
                    });
                });
            }
        });
        self.apply_layout();
    }

    pub(super) fn set_sleep_timer(self: &Rc<Self>, minutes: i32) {
        self.sleep_deadline.set(None);
        self.sleep_end_track.borrow_mut().take();
        if minutes == -1 {
            let id = self
                .player
                .borrow()
                .current
                .as_ref()
                .map(|track| track.video_id.clone());
            let Some(id) = id else {
                return self.set_status("Choose a song before setting its sleep timer.");
            };
            *self.sleep_end_track.borrow_mut() = Some(id);
            self.set_status("Goosic will pause at the end of this song.");
        } else if matches!(minutes, 15 | 30 | 45 | 60) {
            self.sleep_deadline.set(Some(
                Instant::now() + std::time::Duration::from_secs(minutes as u64 * 60),
            ));
            self.set_status(&format!("Goosic will pause in {minutes} minutes."));
        } else {
            self.set_status("Sleep timer off.");
        }
        self.keep_clocks();
    }

    /// Whether the once-a-second countdown has anything to watch: a sleep timer, or a Clear Up
    /// Next that can still be undone.
    pub(super) fn countdown_wanted(&self) -> bool {
        self.sleep_deadline.get().is_some() || self.player.borrow().can_undo_clear(Instant::now())
    }

    /// One second of the countdown: hides Undo once its time is up, and pauses when the sleep
    /// timer runs out.
    pub(super) fn count_down(&self) {
        self.queue_panel
            .set_undo_available(self.player.borrow().can_undo_clear(Instant::now()));
        if self
            .sleep_deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= deadline)
            && self.player.borrow().transition() == PlaybackTransition::Idle
        {
            self.sleep_deadline.set(None);
            self.pause_for_sleep();
        }
    }

    pub(super) fn pause_for_sleep(&self) {
        self.pause_as_listener();
        self.set_status("Sleep timer finished. Pause requested.");
    }

    /// The computer is about to sleep. The pause is the listener's own, so WebKit has nothing to
    /// resume on waking and a late playing report cannot undo it.
    pub(super) fn pause_for_system_sleep(&self) {
        let playing = {
            let mut player = self.player.borrow_mut();
            let has_track = player.current.is_some();
            player.sleep_hold.sleeping(has_track);
            player.confirmed && !player.paused
        };
        diag!("goosic: system sleep: paused={playing}");
        self.pause_as_listener();
        if playing {
            self.set_status("Paused because the computer went to sleep.");
        }
    }

    /// The computer woke. A song held at sleep stays paused through the grace that follows.
    pub(super) fn system_woke(&self) {
        let held = {
            let mut player = self.player.borrow_mut();
            player.sleep_hold.woke(hold_clock());
            player.sleep_hold.held
        };
        diag!("goosic: system wake: held={held}");
    }

    /// Play from the desktop's media controls or a headset, over MPRIS. Turned down during the
    /// grace after waking from a sleep that paused the song, since headsets that reconnect on wake
    /// send it without anyone asking.
    pub(super) fn system_play(self: &Rc<Self>) {
        let allowed = {
            let mut player = self.player.borrow_mut();
            if !player.paused {
                return;
            }
            player.sleep_hold.allows_system_play(hold_clock())
        };
        if !allowed {
            diag!("goosic: sleep hold: turned down a Play from the media controls after waking");
            return;
        }
        self.toggle_pause();
    }

    /// Pause from the desktop's media controls. Only ever pauses.
    pub(super) fn system_pause(self: &Rc<Self>) {
        if !self.player.borrow().paused {
            self.toggle_pause();
        }
    }

    fn pause_as_listener(&self) {
        let (owner, generation) = {
            let mut player = self.player.borrow_mut();
            player.listener_paused = true;
            player.start_pending = false;
            (player.lease.owner, player.lease.generation)
        };
        if owner == Owner::OfficialWebView && self.official.is_loaded_for(generation) {
            self.official.pause();
        }
    }

    pub(super) fn apply_layout(&self) {
        let (width, height) = self.layout_size.get();
        let full = self.full_open.get();
        let panel = !full && (self.queue_visible.get() || self.lyrics.borrow().visible);
        // Docking doesn't depend on whether the sidebar is open. Before the first real size the
        // window is unmeasured, so the sidebar keeps its default until it has one.
        let docked = layout::window(width, true, panel).docked;
        if width > 0 {
            let open = match self.sidebar_docked.replace(Some(docked)) {
                Some(was) => layout::expanded_after_resize(was, docked, self.sidebar_open.get()),
                None => docked,
            };
            self.sidebar_open.set(open);
        }
        let geometry = layout::window(width, self.sidebar_open.get(), panel);
        let width = width.max(layout::MIN_WIDTH);
        self.sidebar.set_rail(geometry.rail);
        self.sidebar_glass.set_halign(gtk::Align::Fill);
        self.sidebar_glass.set_width_request(-1);
        // The rail floats in the window's margin, as Windows draws it; a docked sidebar is a flush
        // column, and an open one below the breakpoint lies over the page beside the rail.
        let gap = if geometry.rail { layout::PANEL_GAP } else { 0 };
        let sidebar_width = if geometry.rail {
            layout::RAIL_WIDTH
        } else {
            geometry.sidebar
        };
        self.sidebar_glass.set_margin_start(gap);
        self.sidebar_glass.set_margin_top(gap);
        self.sidebar_glass.set_margin_bottom(gap);
        self.sidebar_glass
            .set_margin_end((width - gap - sidebar_width).max(0));
        self.sidebar_glass.set_kind(if geometry.rail {
            GlassKind::SidebarRail
        } else if geometry.docked {
            GlassKind::Sidebar
        } else {
            GlassKind::SidebarOverlay
        });
        if !geometry.rail && !geometry.docked {
            self.sidebar.root.add_css_class("goosic-sidebar-overlay");
        } else {
            self.sidebar.root.remove_css_class("goosic-sidebar-overlay");
        }
        self.sidebar_glass.set_visible(!full);
        self.main.set_margin_start(geometry.left);
        self.main.set_margin_end(geometry.right);
        // Clearance belongs to the scroll content, so rows pass smoothly behind frosted glass.
        self.main.set_margin_top(0);
        self.main.set_margin_bottom(0);
        self.side_glass.set_width_request(geometry.panel);
        self.side_glass
            .set_margin_bottom(if geometry.stacked_player { 126 } else { 88 });
        self.side_glass.set_visible(panel);
        // The lyric sweep runs only while its panel shows, so a panel that just appeared needs it.
        self.keep_clocks();
        self.bar.set_stacked(geometry.stacked_player);
        self.bar_glass.set_kind(if geometry.stacked_player {
            GlassKind::PlayerStacked
        } else {
            GlassKind::PlayerPill
        });
        self.bar_glass.set_halign(gtk::Align::Fill);
        self.bar_glass.set_margin_start(geometry.player_left);
        self.bar_glass
            .set_margin_end((width - geometry.player_left - geometry.player_width).max(20));
        self.bar_glass
            .set_width_request((geometry.player_width - 28).max(1));
        self.bar_glass.set_visible(!full);
        // The toggle sits at the top of the rail, and of the panel that opens from it.
        let toggle_showing = !full && !(geometry.docked && self.sidebar_open.get());
        self.sidebar_toggle_glass.set_visible(toggle_showing);
        self.sidebar_toggle_glass
            .set_margin_start(layout::PANEL_GAP + (layout::RAIL_WIDTH - 34) / 2);
        self.sidebar_toggle_glass
            .set_margin_top(layout::PANEL_GAP + 10);
        self.main.set_visible(!full);
        self.content.set_visible(true);
        self.full_player.root.set_visible(full);
        if full {
            self.window.add_css_class("goosic-immersive");
            self.find_bar.set_visible(false);
        } else {
            self.window.remove_css_class("goosic-immersive");
        }
        self.sync_appearance();
        let available = (width - geometry.left - geometry.right).max(1);
        let search_inset = ((available - 620) / 2).max(0);
        let navigation_clearance = if geometry.left == 0 { 42 } else { 0 };
        self.search_bar
            .set_margin_start(geometry.left + search_inset + navigation_clearance);
        self.search_bar
            .set_margin_end(geometry.right + search_inset);
        self.find_bar.set_margin_end(geometry.right + 24);
        let search_showing = self.search_bar.is_visible() && !full;
        let search_height = if search_showing {
            self.search_bar
                .measure(
                    gtk::Orientation::Vertical,
                    (available - navigation_clearance).max(1),
                )
                .1
        } else {
            0
        };
        let toolbar_lead = if geometry.left == 0 && toggle_showing {
            42
        } else {
            0
        };
        self.page_toolbar.place(
            geometry.left,
            geometry.right,
            toolbar_lead,
            !full,
            self.find_bar.is_visible(),
        );
        let top = if search_showing {
            search_height + 24
        } else if self.page_toolbar.has_artist_hero() {
            0
        } else if self.page_toolbar.has_page() {
            // The page's artwork starts just under the floating toolbar, as on the Mac.
            crate::page_toolbar::TOP_MARGIN + crate::page_toolbar::BUTTON_SIZE + 14
        } else if geometry.left == 0 {
            42
        } else {
            12
        };
        // The artist's colour lies under the whole window, not only the page's column, so the
        // glass beside and below the page shows the artist rather than the playing cover.
        if self.page_toolbar.has_artist_hero() {
            self.scroller.add_css_class("goosic-artist-page");
            self.content.add_css_class("goosic-artist-backdrop");
        } else {
            self.scroller.remove_css_class("goosic-artist-page");
            self.content.remove_css_class("goosic-artist-backdrop");
        }
        let bar_height = self.bar_glass.measure(gtk::Orientation::Vertical, -1).1;
        ui::set_clearance(&self.rows, top, bar_height + 28);
        self.full_player.layout(
            width,
            height,
            self.lyrics.borrow().visible,
            full && self.queue_visible.get(),
        );
        self.glass.invalidate();
    }

    pub(super) fn toggle_sidebar(self: &Rc<Self>) {
        self.sidebar_open.set(!self.sidebar_open.get());
        self.apply_layout();
    }

    /// Below the docking width the open sidebar is temporary, as on Windows: choosing a
    /// destination or pressing Escape folds it back to the rail. A docked sidebar stays open.
    /// Whether the full sidebar is open over the page below the docking width.
    pub(super) fn overlay_sidebar_open(&self) -> bool {
        self.sidebar_open.get() && self.sidebar_docked.get() == Some(false)
    }

    pub(super) fn dismiss_overlay_sidebar(&self) {
        if self.overlay_sidebar_open() {
            self.sidebar_open.set(false);
            self.apply_layout();
        }
    }

    pub(super) fn toggle_full_player(self: &Rc<Self>) {
        if self.full_open.get() {
            return self.close_full_player();
        }
        self.full_open.set(true);
        self.full_player.root.grab_focus();
        self.sync_side_panels();
        self.refresh_player();
        self.load_lyrics();
    }

    pub(super) fn close_full_player(self: &Rc<Self>) {
        self.full_open.set(false);
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        }
        self.sync_side_panels();
        self.refresh_player();
    }

    pub(super) fn toggle_fullscreen(self: &Rc<Self>) {
        if !self.full_open.get() {
            self.toggle_full_player();
        }
        if self.window.is_fullscreen() {
            self.window.unfullscreen();
        } else {
            self.window.fullscreen();
        }
    }

    pub(super) fn escape(self: &Rc<Self>) {
        if self.find_bar.is_visible() {
            return self.close_find_bar();
        }
        if self.bar.close_volume() {
            return;
        }
        if self.full_open.get() {
            return self.close_full_player();
        }
        self.queue_visible.set(false);
        self.lyrics.borrow_mut().visible = false;
        self.save_preferences(PreferencesPatch {
            queue_visible: Some(false),
            ..Default::default()
        });
        self.sync_side_panels();
        self.dismiss_overlay_sidebar();
    }

    pub(super) fn search_focus(self: &Rc<Self>) {
        self.close_full_player();
        self.navigate(Route::Search);
        fn focus_entry(widget: &gtk::Widget) -> bool {
            if widget.is::<gtk::SearchEntry>() {
                return widget.grab_focus();
            }
            let mut child = widget.first_child();
            while let Some(widget) = child {
                if focus_entry(&widget) {
                    return true;
                }
                child = widget.next_sibling();
            }
            false
        }
        focus_entry(self.search_bar.upcast_ref());
    }

    /// A right-click on the window's empty space opens the same controls the Mac menu bar's
    /// Controls menu and the Windows window menu hold, with the labels that fit what is playing.
    pub(super) fn wire_window_menu(self: &Rc<Self>) {
        let Some(root) = self.window.child() else {
            return;
        };
        let gesture = gtk::GestureClick::builder().button(3).build();
        let weak = Rc::downgrade(self);
        gesture.connect_pressed(move |gesture, _, x, y| {
            let (Some(shell), Some(target)) = (weak.upgrade(), gesture.widget()) else {
                return;
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            // The same SparkGlass menu as every other menu in the app, not GTK's model menu.
            let popover = crate::ui::model_menu(shell.window_menu().upcast_ref(), &target);
            popover.set_parent(&target);
            popover.set_has_arrow(false);
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.connect_closed(|popover| {
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            });
            popover.popup();
        });
        root.add_controller(gesture);
    }

    pub(super) fn window_menu(&self) -> gio::Menu {
        let (paused, has_track, shuffle, repeat) = {
            let player = self.player.borrow();
            (
                player.paused || player.current.is_none(),
                player.current.is_some(),
                player.shuffle,
                player.repeat,
            )
        };
        let section = |items: &[(&str, &str)]| {
            let section = gio::Menu::new();
            for (label, action) in items {
                section.append(Some(label), Some(action));
            }
            section
        };
        let menu = gio::Menu::new();
        menu.append_section(
            None,
            &section(&[
                (if paused { "Play" } else { "Pause" }, "win.play-pause"),
                ("Next", "win.next"),
                ("Previous", "win.previous"),
            ]),
        );
        let mut song = Vec::new();
        if has_track {
            song.push(("Like Song", "win.like"));
        }
        song.push((
            if shuffle {
                "Shuffle: On"
            } else {
                "Shuffle: Off"
            },
            "win.shuffle",
        ));
        song.push((
            match repeat {
                goosic_shell_support::navigation::RepeatMode::Off => "Repeat: Off",
                goosic_shell_support::navigation::RepeatMode::All => "Repeat: All",
                goosic_shell_support::navigation::RepeatMode::One => "Repeat: One",
            },
            "win.repeat",
        ));
        menu.append_section(None, &section(&song));
        menu.append_section(
            None,
            &section(&[
                ("Lyrics", "win.lyrics"),
                ("Queue", "win.queue"),
                ("Mini Player", "win.mini-player"),
                ("Full Player", "win.full-player"),
            ]),
        );
        menu.append_section(
            None,
            &section(&[
                ("Search", "win.search"),
                ("Show or Hide Sidebar", "win.sidebar"),
                ("Settings…", "win.settings"),
                ("Check for Updates…", "win.check-updates"),
            ]),
        );
        menu.append_section(None, &section(&[("Quit Goosic", "app.quit")]));
        menu
    }

    pub(super) fn wire_keyboard(self: &Rc<Self>) {
        type Shortcut = (&'static str, &'static [&'static str], fn(&Rc<Shell>));
        let bindings: &[Shortcut] = &[
            ("next", &["<Control>Right"], Shell::next),
            ("previous", &["<Control>Left"], Shell::previous),
            ("mute", &["<Control>m"], Shell::toggle_muted),
            ("like", &["<Alt><Shift>b"], Shell::like_current_track),
            ("shuffle", &["<Control>s"], Shell::toggle_shuffle),
            ("repeat", &["<Control>r"], Shell::cycle_repeat),
            ("search", &["<Control>f", "<Control>k"], Shell::search_focus),
            ("find-in-list", &["<Control><Shift>f"], Shell::open_find_bar),
            (
                "lyrics",
                &["<Control>l", "<Control><Alt>l"],
                Shell::toggle_lyrics,
            ),
            // Ctrl+Q remains Linux's explicit Quit action.
            (
                "queue",
                &["<Control><Shift>q", "<Control><Alt>u"],
                Shell::toggle_queue,
            ),
            ("mini-player", &["<Control><Alt>m"], Shell::open_mini_player),
            ("back", &["<Alt>Left", "<Control>bracketleft"], Shell::back),
            (
                "full-player",
                &["<Control><Shift><Alt>f"],
                Shell::toggle_full_player,
            ),
            ("fullscreen", &["F11"], Shell::toggle_fullscreen),
            ("escape", &["Escape"], Shell::escape),
            ("sidebar", &["<Control>b"], Shell::toggle_sidebar),
        ];
        let Some(app) = self.window.application() else {
            return;
        };
        for &(name, keys, method) in bindings {
            let action = gio::SimpleAction::new(name, None);
            let call = forward_unit(&Rc::downgrade(self), method);
            action.connect_activate(move |_, _| call());
            self.window.add_action(&action);
            app.set_accels_for_action(&format!("win.{name}"), keys);
        }
        for (name, key, seek, delta) in [
            ("seek-forward", "<Shift>Right", true, 10.0),
            ("seek-back", "<Shift>Left", true, -10.0),
            ("volume-up", "<Control>Up", false, 0.05),
            ("volume-down", "<Control>Down", false, -0.05),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(shell) = weak.upgrade() {
                    let value = {
                        let player = shell.player.borrow();
                        if seek {
                            player.current_time + delta
                        } else {
                            player.volume + delta
                        }
                    };
                    if seek {
                        shell.seek(value);
                    } else {
                        shell.set_volume(value);
                    }
                }
            });
            self.window.add_action(&action);
            app.set_accels_for_action(&format!("win.{name}"), &[key]);
        }
        let settings = gio::SimpleAction::new("settings", None);
        let weak = Rc::downgrade(self);
        settings.connect_activate(move |_, _| {
            if let Some(shell) = weak.upgrade() {
                shell.close_full_player();
                shell.navigate(Route::Settings);
            }
        });
        self.window.add_action(&settings);
        app.set_accels_for_action("win.settings", &["<Control>comma"]);
        // Only the window menu offers these two; Space already plays and pauses.
        let menu_only: [(&str, ShellMethod); 2] = [
            ("play-pause", Shell::toggle_pause),
            ("check-updates", |shell| shell.check_for_updates(true)),
        ];
        for (name, method) in menu_only {
            let action = gio::SimpleAction::new(name, None);
            let call = forward_unit(&Rc::downgrade(self), method);
            action.connect_activate(move |_, _| call());
            self.window.add_action(&action);
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if key != gtk::gdk::Key::space
                || modifiers.intersects(
                    gtk::gdk::ModifierType::CONTROL_MASK
                        | gtk::gdk::ModifierType::ALT_MASK
                        | gtk::gdk::ModifierType::SHIFT_MASK,
                )
            {
                return glib::Propagation::Proceed;
            }
            let Some(shell) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let mut focus = gtk::prelude::GtkWindowExt::focus(&shell.window);
            while let Some(widget) = focus {
                if widget.is::<gtk::Editable>()
                    || widget.is::<gtk::TextView>()
                    || widget.is::<gtk::Button>()
                    || widget.is::<gtk::MenuButton>()
                    || widget.is::<gtk::Range>()
                {
                    return glib::Propagation::Proceed;
                }
                focus = widget.parent();
            }
            shell.toggle_pause();
            glib::Propagation::Stop
        });
        self.window.add_controller(keys);
    }
}
