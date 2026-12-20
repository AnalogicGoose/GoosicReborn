//! The Mini Player, as Music's is and as the Mac and Windows shells draw it (`docs/UI_DESIGN.md`):
//! a 320 by 154 card with a small cover, the title and its "Artist — Album" line, a thin
//! timeline, and shuffle, previous, play or pause, next and repeat. Pointing at the card swaps
//! the title for the window's controls: Close, More, and a glass capsule with Lyrics, Up Next and
//! Volume. Volume turns the capsule into a slider in place. Lyrics or Up Next grows the window
//! downward to show that pane beneath the transport. Closing it hides it without stopping
//! playback.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use goosic_shell_support::navigation::{PlaybackTransition, RepeatMode};
use goosic_shell_support::playback::{
    displayed_position, is_seekable, now_playing_subtitle, time_text, volume_gain, volume_position,
};
use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::artwork::ArtworkCache;
use crate::playback::Player;
use crate::player_bar::{set_icon, set_text, set_tip, BarActions};
use crate::side_panels::{LyricsPanel, QueuePanel};

const SEEK_SETTLE: Duration = Duration::from_millis(200);
const COVER: i32 = 40;

/// The window's measurements, the same numbers the Mac and Windows mini players use.
pub mod layout {
    use std::time::Duration;

    /// The card alone: cover and title, timeline and transport.
    pub const COLLAPSED_HEIGHT: i32 = 154;
    /// The shortest window that still shows a useful stretch of a pane below the card.
    pub const EXPANDED_MINIMUM_HEIGHT: i32 = 360;
    pub const DEFAULT_EXPANDED_HEIGHT: i32 = 560;
    pub const WIDTH: i32 = 320;
    pub const MINIMUM_WIDTH: i32 = 280;
    /// How long the window takes to grow for a pane or shrink back.
    pub const RESIZE: Duration = Duration::from_millis(320);
    /// How long the controls stay out after the pointer leaves, so crossing the window's edge on
    /// the way to a menu does not make them flicker away and back.
    pub const HIDE_DELAY: Duration = Duration::from_millis(350);

    /// The window's height with or without a pane; `remembered` is the height an open pane last
    /// had, or zero for none yet.
    pub fn height(expanded: bool, remembered: i32) -> i32 {
        if !expanded {
            COLLAPSED_HEIGHT
        } else if remembered <= 0 {
            DEFAULT_EXPANDED_HEIGHT
        } else {
            remembered.max(EXPANDED_MINIMUM_HEIGHT)
        }
    }

    /// The height at `progress` (0 to 1) of a resize from `from` to `to`, eased out so it
    /// settles rather than stops.
    pub fn step(from: i32, to: i32, progress: f64) -> i32 {
        let t = progress.clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        (f64::from(from) + f64::from(to - from) * eased).round() as i32
    }
}

/// What the card shows below its transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Lyrics,
    Queue,
}

pub struct MiniPlayer {
    pub window: gtk::Window,
    pub lyrics: LyricsPanel,
    pub queue: QueuePanel,
    header: gtk::Stack,
    capsule: gtk::Stack,
    more: gtk::MenuButton,
    cover_picture: gtk::Picture,
    cover_note: gtk::Image,
    links: crate::player_bar::TrackLinks,
    title: gtk::Label,
    subtitle: gtk::Label,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    position: gtk::Scale,
    shuffle: gtk::ToggleButton,
    previous: gtk::Button,
    play_pause: gtk::Button,
    next: gtk::Button,
    repeat: gtk::Button,
    lyrics_toggle: gtk::ToggleButton,
    queue_toggle: gtk::ToggleButton,
    volume_button: gtk::Button,
    volume: gtk::Scale,
    mute: gtk::Button,
    pane_box: gtk::Box,
    pane: Cell<Option<Pane>>,
    on_pane: Box<dyn Fn()>,
    remembered_height: Cell<i32>,
    resizing: Rc<RefCell<Option<gtk::TickCallbackId>>>,
    hovering: Cell<bool>,
    focused: Cell<bool>,
    pinned_open: Cell<bool>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    reduce_motion: Cell<bool>,
    cache: Rc<ArtworkCache>,
    shown: RefCell<Option<String>>,
    seeking: Rc<Cell<bool>>,
    updating: Rc<Cell<bool>>,
    me: RefCell<Weak<MiniPlayer>>,
}

impl MiniPlayer {
    /// `show_in_goosic` brings the main window back with the full player; `on_pane` is told
    /// whenever the pane or the window's visibility changes, so the shell can feed the pane.
    pub fn new(
        app: &gtk::Application,
        actions: Rc<BarActions>,
        cache: Rc<ArtworkCache>,
        lyrics: LyricsPanel,
        queue: QueuePanel,
        show_in_goosic: impl Fn() + 'static,
        on_pane: impl Fn() + 'static,
    ) -> Rc<Self> {
        let seeking = Rc::new(Cell::new(false));
        let updating = Rc::new(Cell::new(false));

        let window = gtk::Window::builder()
            .application(app)
            .title("Mini Player")
            .default_width(layout::WIDTH)
            .default_height(layout::COLLAPSED_HEIGHT)
            .decorated(false)
            .resizable(false)
            .hide_on_close(true)
            .build();
        window.set_size_request(layout::MINIMUM_WIDTH, layout::COLLAPSED_HEIGHT);
        window.add_css_class("goosic-shell");
        window.add_css_class("goosic-mini-player");

        // Show in Goosic hides the card and returns to the full player in the main window.
        let show_in_goosic: Rc<dyn Fn()> = {
            let window = window.downgrade();
            Rc::new(move || {
                if let Some(window) = window.upgrade() {
                    window.set_visible(false);
                }
                show_in_goosic();
            })
        };

        // ── Header at rest: the cover, then the title and its line, which open the album or
        // artist.
        let cover_note = gtk::Image::builder()
            .icon_name("audio-x-generic-symbolic")
            .pixel_size(16)
            .build();
        cover_note.add_css_class("dim-label");
        let cover_picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .build();
        let cover_overlay = gtk::Overlay::builder().child(&cover_note).build();
        cover_overlay.add_overlay(&cover_picture);
        cover_overlay.set_size_request(COVER, COVER);
        cover_overlay.set_overflow(gtk::Overflow::Hidden);
        cover_overlay.add_css_class("goosic-mini-cover");
        // From the keyboard the cover goes back to Goosic; a pointer over the card brings the
        // controls out in its place.
        let cover = gtk::Button::builder()
            .child(&cover_overlay)
            .tooltip_text("Show in Goosic")
            .valign(gtk::Align::Center)
            .has_frame(false)
            .build();
        cover.add_css_class("goosic-mini-cover-button");
        {
            let show = show_in_goosic.clone();
            cover.connect_clicked(move |_| show());
        }

        let title = gtk::Label::builder()
            .label("Nothing playing")
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        title.add_css_class("goosic-mini-title");
        let subtitle = gtk::Label::builder()
            .label("Choose a song in Goosic")
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        subtitle.add_css_class("goosic-mini-subtitle");
        let text_col = gtk::Box::new(gtk::Orientation::Vertical, 1);
        text_col.set_valign(gtk::Align::Center);
        text_col.append(&title);
        text_col.append(&subtitle);
        let links = crate::player_bar::TrackLinks::new(&text_col, &actions);
        links.button.set_direction(gtk::ArrowType::Down);
        links.button.set_valign(gtk::Align::Center);

        let info = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        info.append(&cover);
        info.append(&links.button);

        // ── Header on hover: Close at the leading edge; More and the capsule at the trailing
        // one, where the Mac's mini player keeps them.
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Close")
            .valign(gtk::Align::Center)
            .build();
        close.add_css_class("goosic-mini-circle");
        close.add_css_class("goosic-mini-close");
        {
            let window = window.downgrade();
            close.connect_clicked(move |_| {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            });
        }

        let (popover, menu) = crate::ui::menu_popover();
        {
            let show = show_in_goosic.clone();
            crate::ui::menu_entry(&menu, &popover, "Show in Goosic", move || show());
        }
        crate::ui::menu_separator(&menu);
        {
            let actions = actions.clone();
            crate::ui::menu_entry(&menu, &popover, "Like", move || (actions.like_current)());
        }
        {
            let actions = actions.clone();
            crate::ui::menu_entry(&menu, &popover, "Start Radio", move || (actions.radio)());
        }
        {
            let actions = actions.clone();
            crate::ui::menu_entry(&menu, &popover, "Import Timed Lyrics…", move || {
                (actions.import_lyrics)()
            });
        }
        crate::ui::menu_separator(&menu);
        {
            let actions = actions.clone();
            let window = window.downgrade();
            crate::ui::menu_entry(&menu, &popover, "Full-Screen Player", move || {
                if let Some(window) = window.upgrade() {
                    window.set_visible(false);
                }
                (actions.expand)()
            });
        }
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-horizontal-symbolic")
            .tooltip_text("More")
            .valign(gtk::Align::Center)
            .popover(&popover)
            .build();
        more.add_css_class("goosic-mini-circle");

        let lyrics_toggle = gtk::ToggleButton::builder()
            .icon_name("format-justify-left-symbolic")
            .tooltip_text("Lyrics")
            .build();
        let queue_toggle = gtk::ToggleButton::builder()
            .icon_name("view-list-bullet-symbolic")
            .tooltip_text("Up Next")
            .build();
        let volume_button = gtk::Button::builder()
            .icon_name("audio-volume-high-symbolic")
            .tooltip_text("Volume")
            .build();
        for button in [
            lyrics_toggle.upcast_ref::<gtk::Widget>(),
            queue_toggle.upcast_ref(),
            volume_button.upcast_ref(),
        ] {
            button.add_css_class("goosic-mini-glyph");
        }
        let panes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        panes.append(&lyrics_toggle);
        panes.append(&queue_toggle);
        panes.append(&volume_button);

        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        crate::player_bar::connect_volume_scroll(&volume, &actions);
        volume.set_draw_value(false);
        volume.set_size_request(104, -1);
        volume.set_valign(gtk::Align::Center);
        volume.add_css_class("goosic-mini-volume");
        {
            let (actions, updating) = (actions.clone(), updating.clone());
            volume.connect_change_value(move |_, _, value| {
                if !updating.get() {
                    (actions.volume)(volume_gain(value.clamp(0.0, 1.0)));
                }
                glib::Propagation::Proceed
            });
        }
        let mute = gtk::Button::builder()
            .icon_name("audio-volume-high-symbolic")
            .tooltip_text("Mute")
            .build();
        mute.add_css_class("goosic-mini-glyph");
        {
            let actions = actions.clone();
            mute.connect_clicked(move |_| (actions.mute)());
        }
        let volume_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        volume_row.set_margin_start(8);
        volume_row.append(&volume);
        volume_row.append(&mute);

        // One capsule: Volume replaces the pane buttons inside it, so nothing else moves.
        let capsule = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(180)
            .hhomogeneous(false)
            .interpolate_size(true)
            .build();
        capsule.add_named(&panes, Some("panes"));
        capsule.add_named(&volume_row, Some("volume"));
        capsule.add_css_class("goosic-mini-capsule");
        capsule.set_valign(gtk::Align::Center);

        let trailing = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        trailing.set_halign(gtk::Align::End);
        trailing.set_hexpand(true);
        trailing.append(&more);
        trailing.append(&capsule);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.append(&close);
        controls.append(&trailing);

        let header = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(200)
            .vhomogeneous(true)
            .build();
        header.add_named(&info, Some("info"));
        header.add_named(&controls, Some("controls"));
        // The header is 58 high, as on the Mac and Windows; the cover sits a little below centre.
        header.set_size_request(-1, 58);
        info.set_margin_top(4);
        controls.set_margin_top(4);

        // ── Timeline: a thin bar that thickens under the pointer, with the times beneath.
        let position = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        position.set_draw_value(false);
        position.set_hexpand(true);
        position.add_css_class("goosic-mini-timeline");
        {
            let actions = actions.clone();
            let seeking = seeking.clone();
            let pending: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
            position.connect_change_value(move |_, _, value| {
                seeking.set(true);
                if let Some(previous) = pending.borrow_mut().take() {
                    previous.remove();
                }
                let (actions, seeking, slot) = (actions.clone(), seeking.clone(), pending.clone());
                let source = glib::timeout_add_local_once(SEEK_SETTLE, move || {
                    slot.borrow_mut().take();
                    seeking.set(false);
                    (actions.seek)(value);
                });
                *pending.borrow_mut() = Some(source);
                glib::Propagation::Proceed
            });
        }
        let elapsed = gtk::Label::builder().label("0:00").xalign(0.0).build();
        elapsed.add_css_class("goosic-mini-time");
        let remaining = gtk::Label::builder()
            .label("--:--")
            .xalign(1.0)
            .hexpand(true)
            .build();
        remaining.add_css_class("goosic-mini-time");
        let times = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        times.set_margin_top(4);
        times.append(&elapsed);
        times.append(&remaining);
        let timeline = gtk::Box::new(gtk::Orientation::Vertical, 0);
        timeline.set_margin_top(6);
        timeline.append(&position);
        timeline.append(&times);

        // ── Transport: the player bar's five buttons.
        let glyph = |icon: &str, size: i32, tip: &str| {
            gtk::Button::builder()
                .child(
                    &gtk::Image::builder()
                        .icon_name(icon)
                        .pixel_size(size)
                        .build(),
                )
                .tooltip_text(tip)
                .build()
        };
        let shuffle = gtk::ToggleButton::builder()
            .icon_name("media-playlist-shuffle-symbolic")
            .tooltip_text("Shuffle off")
            .valign(gtk::Align::Center)
            .build();
        shuffle.add_css_class("goosic-mini-secondary");
        let previous = glyph("media-seek-backward-symbolic", 22, "Previous");
        let play_pause = glyph("media-playback-start-symbolic", 28, "Play");
        play_pause.add_css_class("goosic-mini-play");
        let next = glyph("media-seek-forward-symbolic", 22, "Next");
        let repeat = gtk::Button::builder()
            .icon_name("media-playlist-repeat-symbolic")
            .tooltip_text("Repeat off")
            .valign(gtk::Align::Center)
            .build();
        repeat.add_css_class("goosic-mini-secondary");
        {
            let (actions, updating) = (actions.clone(), updating.clone());
            shuffle.connect_toggled(move |_| {
                if !updating.get() {
                    (actions.shuffle)();
                }
            });
        }
        {
            let actions = actions.clone();
            previous.connect_clicked(move |_| (actions.previous)());
        }
        {
            let actions = actions.clone();
            play_pause.connect_clicked(move |_| (actions.toggle_pause)());
        }
        {
            let actions = actions.clone();
            next.connect_clicked(move |_| (actions.next)());
        }
        {
            let actions = actions.clone();
            repeat.connect_clicked(move |_| (actions.repeat)());
        }
        // Five buttons spread evenly across the card, with equal space between each pair.
        let transport = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        transport.add_css_class("goosic-mini-transport");
        transport.set_margin_top(2);
        let items: [&gtk::Widget; 5] = [
            shuffle.upcast_ref(),
            previous.upcast_ref(),
            play_pause.upcast_ref(),
            next.upcast_ref(),
            repeat.upcast_ref(),
        ];
        for (index, item) in items.into_iter().enumerate() {
            if index > 0 {
                let gap = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                gap.set_hexpand(true);
                gap.set_size_request(4, -1);
                transport.append(&gap);
            }
            item.set_valign(gtk::Align::Center);
            transport.append(item);
        }

        // ── The pane below the card, with a grip along its bottom edge to make it taller.
        lyrics.set_immersive(false);
        lyrics.root.set_vexpand(true);
        lyrics.root.set_visible(false);
        queue.root.set_vexpand(true);
        queue.root.set_visible(false);
        let divider = gtk::Separator::new(gtk::Orientation::Horizontal);
        divider.add_css_class("goosic-mini-divider");
        lyrics.root.set_margin_start(8);
        lyrics.root.set_margin_end(8);
        queue.root.set_margin_start(8);
        queue.root.set_margin_end(8);
        let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        grip.set_size_request(-1, 8);
        grip.set_cursor_from_name(Some("ns-resize"));
        let pane_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        pane_box.set_vexpand(true);
        pane_box.set_margin_top(10);
        pane_box.set_visible(false);
        pane_box.append(&divider);
        pane_box.append(&lyrics.root);
        pane_box.append(&queue.root);
        pane_box.append(&grip);

        // The card's own 16-point inset holds the player; the pane's divider runs edge to edge.
        let player = gtk::Box::new(gtk::Orientation::Vertical, 0);
        player.set_margin_start(16);
        player.set_margin_end(16);
        player.set_margin_bottom(6);
        player.append(&header);
        player.append(&timeline);
        player.append(&transport);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("goosic-mini-card");
        card.append(&player);
        card.append(&pane_box);
        // Dragging an empty part of the card moves the window, as a title bar would.
        let handle = gtk::WindowHandle::builder().child(&card).build();
        window.set_child(Some(&handle));

        let mini = Rc::new(Self {
            window,
            lyrics,
            queue,
            header,
            capsule,
            more,
            cover_picture,
            cover_note,
            links,
            title,
            subtitle,
            elapsed,
            remaining,
            position,
            shuffle,
            previous,
            play_pause,
            next,
            repeat,
            lyrics_toggle,
            queue_toggle,
            volume_button,
            volume,
            mute,
            pane_box,
            pane: Cell::new(None),
            on_pane: Box::new(on_pane),
            remembered_height: Cell::new(0),
            resizing: Rc::default(),
            hovering: Cell::new(false),
            focused: Cell::new(false),
            pinned_open: Cell::new(false),
            hide_timer: RefCell::new(None),
            reduce_motion: Cell::new(false),
            cache,
            shown: RefCell::new(None),
            seeking,
            updating,
            me: RefCell::default(),
        });
        *mini.me.borrow_mut() = Rc::downgrade(&mini);
        mini.wire(&card, &grip);
        mini
    }

    fn wire(self: &Rc<Self>, card: &gtk::Box, grip: &gtk::Box) {
        let weak = Rc::downgrade(self);

        let motion = gtk::EventControllerMotion::new();
        {
            let weak = weak.clone();
            motion.connect_enter(move |_, _, _| {
                if let Some(mini) = weak.upgrade() {
                    mini.hovering.set(true);
                    mini.refresh_reveal();
                }
            });
        }
        {
            let weak = weak.clone();
            motion.connect_leave(move |_| {
                if let Some(mini) = weak.upgrade() {
                    mini.hovering.set(false);
                    mini.refresh_reveal();
                }
            });
        }
        card.add_controller(motion);

        // Keyboard focus brings the controls out too, because the keyboard cannot hover.
        let focus = gtk::EventControllerFocus::new();
        {
            let weak = weak.clone();
            focus.connect_contains_focus_notify(move |focus| {
                if let Some(mini) = weak.upgrade() {
                    mini.focused
                        .set(focus.contains_focus() && mini.window.gets_focus_visible());
                    mini.refresh_reveal();
                }
            });
        }
        card.add_controller(focus);
        {
            let weak = weak.clone();
            self.window.connect_focus_visible_notify(move |window| {
                if let Some(mini) = weak.upgrade() {
                    mini.focused
                        .set(window.gets_focus_visible() && GtkWindowExt::focus(window).is_some());
                    mini.refresh_reveal();
                }
            });
        }
        // Coming back from the More menu re-checks whether the pointer is still over the card.
        {
            let weak = weak.clone();
            self.more.connect_active_notify(move |_| {
                if let Some(mini) = weak.upgrade() {
                    mini.refresh_reveal();
                }
            });
        }

        let keys = gtk::EventControllerKey::new();
        {
            let weak = weak.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                let Some(mini) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if key == gdk::Key::Escape && mini.capsule_shows_volume() {
                    mini.show_volume(false);
                    mini.volume_button.grab_focus();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        self.window.add_controller(keys);

        {
            let weak = weak.clone();
            self.volume_button.connect_clicked(move |_| {
                if let Some(mini) = weak.upgrade() {
                    mini.show_volume(true);
                }
            });
        }
        for (toggle, pane) in [
            (self.lyrics_toggle.clone(), Pane::Lyrics),
            (self.queue_toggle.clone(), Pane::Queue),
        ] {
            let weak = weak.clone();
            toggle.connect_toggled(move |button| {
                let Some(mini) = weak.upgrade() else {
                    return;
                };
                if mini.updating.get() {
                    return;
                }
                let wanted = if button.is_active() {
                    Some(pane)
                } else if mini.pane.get() == Some(pane) {
                    None
                } else {
                    mini.pane.get()
                };
                mini.set_pane(wanted);
            });
        }

        // A drag on the grip at the bottom of an open pane makes the window taller or shorter.
        let press = gtk::GestureClick::new();
        {
            let weak = weak.clone();
            press.connect_pressed(move |gesture, _, x, y| {
                let Some(mini) = weak.upgrade() else {
                    return;
                };
                let Some(toplevel) = mini.window.surface().and_downcast::<gdk::Toplevel>() else {
                    return;
                };
                let Some(device) = gesture.device() else {
                    return;
                };
                let point = gesture
                    .widget()
                    .and_then(|grip| {
                        grip.compute_point(
                            &mini.window,
                            &gtk::graphene::Point::new(x as f32, y as f32),
                        )
                    })
                    .unwrap_or_else(|| gtk::graphene::Point::new(x as f32, y as f32));
                toplevel.begin_resize(
                    gdk::SurfaceEdge::South,
                    Some(&device),
                    gesture.current_button() as i32,
                    f64::from(point.x()),
                    f64::from(point.y()),
                    gesture.current_event_time(),
                );
            });
        }
        grip.add_controller(press);
        {
            let weak = weak.clone();
            self.window.connect_default_height_notify(move |window| {
                if let Some(mini) = weak.upgrade() {
                    let animating = mini.resizing.borrow().is_some();
                    let height = window.default_height();
                    if mini.pane.get().is_some()
                        && !animating
                        && height >= layout::EXPANDED_MINIMUM_HEIGHT
                    {
                        mini.remembered_height.set(height);
                    }
                }
            });
        }

        // The shell feeds the pane only while the window is up.
        {
            let weak = weak.clone();
            self.window.connect_show(move |_| {
                if let Some(mini) = weak.upgrade() {
                    (mini.on_pane)();
                }
            });
        }
        self.window.connect_hide(move |_| {
            if let Some(mini) = weak.upgrade() {
                mini.hovering.set(false);
                mini.show_volume(false);
                mini.refresh_reveal();
                (mini.on_pane)();
            }
        });
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// The pane the shell should fill: the open one while the window is up.
    pub fn visible_pane(&self) -> Option<Pane> {
        self.pane.get().filter(|_| self.window.is_visible())
    }

    pub fn set_appearance(&self, reduce_motion: bool, high_contrast: bool) {
        self.reduce_motion.set(reduce_motion);
        let fade = if reduce_motion { 0 } else { 200 };
        self.header.set_transition_duration(fade);
        self.capsule.set_transition_duration(fade);
        self.lyrics
            .set_appearance(false, high_contrast, reduce_motion);
        if high_contrast {
            self.window.add_css_class("goosic-high-contrast");
        } else {
            self.window.remove_css_class("goosic-high-contrast");
        }
    }

    /// Keeps the controls out in place of the title, as a pointer over the card does. For
    /// pictures and tests, which have no pointer.
    #[cfg(test)]
    pub fn set_revealed(&self, revealed: bool) {
        self.pinned_open.set(revealed);
        self.refresh_reveal();
    }

    fn capsule_shows_volume(&self) -> bool {
        self.capsule.visible_child_name().as_deref() == Some("volume")
    }

    pub fn show_volume(&self, volume: bool) {
        let page = if volume { "volume" } else { "panes" };
        if self.capsule.visible_child_name().as_deref() != Some(page) {
            self.capsule.set_visible_child_name(page);
        }
        if volume {
            self.volume.grab_focus();
        }
    }

    fn refresh_reveal(&self) {
        let wanted = self.hovering.get()
            || self.focused.get()
            || self.pinned_open.get()
            || self.more.is_active();
        if let Some(timer) = self.hide_timer.borrow_mut().take() {
            timer.remove();
        }
        if wanted {
            self.header.set_visible_child_name("controls");
            return;
        }
        if self.header.visible_child_name().as_deref() != Some("controls") {
            return;
        }
        // Leaving puts the title back after a moment, so a pointer crossing the edge does not
        // flicker the controls away and back.
        let weak = self.me.borrow().clone();
        let timer = glib::timeout_add_local_once(layout::HIDE_DELAY, move || {
            if let Some(mini) = weak.upgrade() {
                mini.hide_timer.borrow_mut().take();
                mini.show_volume(false);
                mini.header.set_visible_child_name("info");
            }
        });
        *self.hide_timer.borrow_mut() = Some(timer);
    }

    /// Opens, swaps or closes the pane below the card, growing or shrinking the window from its
    /// top edge.
    pub fn set_pane(&self, pane: Option<Pane>) {
        let was = self.pane.replace(pane);
        self.updating.set(true);
        self.lyrics_toggle.set_active(pane == Some(Pane::Lyrics));
        self.queue_toggle.set_active(pane == Some(Pane::Queue));
        self.updating.set(false);
        if pane.is_some() {
            self.lyrics.root.set_visible(pane == Some(Pane::Lyrics));
            self.queue.root.set_visible(pane == Some(Pane::Queue));
        }
        if was.is_some() != pane.is_some() {
            if pane.is_some() {
                self.pane_box.set_visible(true);
                self.window.set_resizable(true);
            } else if self.window.default_height() >= layout::EXPANDED_MINIMUM_HEIGHT {
                self.remembered_height.set(self.window.default_height());
            }
            let target = layout::height(pane.is_some(), self.remembered_height.get());
            self.resize_to(target, pane.is_none());
        }
        (self.on_pane)();
    }

    fn resize_to(&self, target: i32, collapsing: bool) {
        if let Some(id) = self.resizing.borrow_mut().take() {
            id.remove();
        }
        let width = self.window.default_width().max(layout::MINIMUM_WIDTH);
        let from = if self.window.is_mapped() {
            self.window.height().max(1)
        } else {
            self.window.default_height()
        };
        let finish = move |mini: &MiniPlayer| {
            if collapsing {
                mini.pane_box.set_visible(false);
                mini.lyrics.root.set_visible(false);
                mini.queue.root.set_visible(false);
                mini.window
                    .set_size_request(layout::MINIMUM_WIDTH, layout::COLLAPSED_HEIGHT);
                mini.window.set_resizable(false);
            } else {
                mini.window
                    .set_size_request(layout::MINIMUM_WIDTH, layout::EXPANDED_MINIMUM_HEIGHT);
            }
            mini.window.set_default_size(width, target);
        };
        if self.reduce_motion.get() || !self.window.is_mapped() || from == target {
            finish(self);
            return;
        }
        let weak = self.me.borrow().clone();
        let started = Instant::now();
        let slot = self.resizing.clone();
        let id = self.window.add_tick_callback(move |window, _| {
            let Some(mini) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let progress = started.elapsed().as_secs_f64() / layout::RESIZE.as_secs_f64();
            if progress >= 1.0 {
                slot.borrow_mut().take();
                finish(&mini);
                return glib::ControlFlow::Break;
            }
            window.set_default_size(width, layout::step(from, target, progress));
            glib::ControlFlow::Continue
        });
        *self.resizing.borrow_mut() = Some(id);
    }

    pub fn update(&self, player: &Player, loaded: bool) {
        self.updating.set(true);
        self.links.update(player);
        let track = player.current.as_ref();
        set_text(
            &self.title,
            if player.advertisement {
                "Advertisement"
            } else {
                track.map_or("Nothing playing", |t| t.title.as_str())
            },
        );
        set_text(
            &self.subtitle,
            &if track.is_some() {
                now_playing_subtitle(track)
            } else {
                "Choose a song in Goosic".to_owned()
            },
        );

        let idle = player.transition() == PlaybackTransition::Idle;
        let playing = player.confirmed && !player.paused;
        crate::player_bar::show_play_state(&self.play_pause, player.loading(), playing);
        self.play_pause
            .set_sensitive(idle && (loaded || !player.queue.is_empty()));
        let can_skip = idle && !player.queue.is_empty() && !player.advertisement;
        self.previous.set_sensitive(can_skip);
        self.next.set_sensitive(can_skip);

        self.shuffle.set_active(player.shuffle);
        set_tip(
            &self.shuffle,
            if player.shuffle {
                "Shuffle on"
            } else {
                "Shuffle off"
            },
        );
        let (icon, tip) = match player.repeat {
            RepeatMode::Off => ("media-playlist-repeat-symbolic", "Repeat off"),
            RepeatMode::All => ("media-playlist-repeat-symbolic", "Repeat all"),
            RepeatMode::One => ("media-playlist-repeat-song-symbolic", "Repeat one"),
        };
        set_icon(&self.repeat, icon);
        set_tip(&self.repeat, tip);
        if player.repeat == RepeatMode::Off {
            self.repeat.remove_css_class("goosic-control-active");
        } else {
            self.repeat.add_css_class("goosic-control-active");
        }

        let seekable = is_seekable(player.duration, player.lease.owner, player.advertisement);
        self.position.set_sensitive(seekable);
        if !self.seeking.get() {
            let shown =
                displayed_position(player.current_time, player.pending_seek, Instant::now());
            let total = player.duration.max(1.0);
            let adj = self.position.adjustment();
            adj.set_upper(total);
            adj.set_value(shown.min(total));
            if player.duration > 0.0 {
                set_text(&self.elapsed, &time_text(shown));
                set_text(
                    &self.remaining,
                    &format!("−{}", time_text((player.duration - shown).max(0.0))),
                );
            } else {
                set_text(&self.elapsed, "--:--");
                set_text(&self.remaining, "--:--");
            }
        }

        let muted = player.muted || player.volume <= 0.001;
        self.volume.set_value(if player.muted {
            0.0
        } else {
            volume_position(player.volume)
        });
        self.volume.set_sensitive(idle);
        let speaker = if muted {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
        };
        set_icon(&self.mute, speaker);
        set_tip(&self.mute, if player.muted { "Unmute" } else { "Mute" });
        set_icon(&self.volume_button, speaker);
        self.mute.set_sensitive(idle);

        let remote = track.and_then(|t| t.thumbnail.as_deref());
        if self.shown.borrow().as_deref() != remote {
            *self.shown.borrow_mut() = remote.map(str::to_owned);
            self.cover_picture.set_paintable(None::<&gdk::Paintable>);
            self.cache.show_picture(remote, &self.cover_picture);
        }
        self.cover_note.set_visible(remote.is_none());
        self.updating.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::layout::*;

    #[test]
    fn the_card_is_its_own_height_and_a_pane_grows_it_to_a_useful_one() {
        assert_eq!(height(false, 0), COLLAPSED_HEIGHT);
        assert_eq!(height(false, 700), COLLAPSED_HEIGHT);
        assert_eq!(height(true, 0), DEFAULT_EXPANDED_HEIGHT);
        assert_eq!(height(true, 200), EXPANDED_MINIMUM_HEIGHT);
        assert_eq!(height(true, 640), 640);
    }

    #[test]
    fn a_resize_starts_where_it_was_and_settles_on_its_target() {
        assert_eq!(step(154, 560, 0.0), 154);
        assert_eq!(step(154, 560, 1.0), 560);
        assert_eq!(step(154, 560, 2.0), 560);
        // Eased out: past halfway by the halfway point.
        assert!(step(154, 560, 0.5) > (154 + 560) / 2);
        assert_eq!(step(560, 154, 1.0), 154);
    }
}
