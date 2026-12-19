//! Full-window immersive playback presentation, matching `NativeMacFullPlayer.swift`:
//! top-leading close/fullscreen glass capsule, top-trailing volume glass capsule,
//! bottom-trailing Lyrics/Up Next glass capsule, large rounded cover with paused step-back,
//! circular Like/More actions beside title and subtitle, clean white timeline, and monochrome
//! transport over a dark saturated artwork field.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use goosic_shell_support::navigation::{PlaybackTransition, RepeatMode};
use goosic_shell_support::playback::{
    displayed_position, is_seekable, now_playing_subtitle, time_text, volume_gain, volume_position,
};
use gtk::glib;
use gtk::prelude::*;

use crate::artwork::ArtworkCache;
use crate::field::ArtworkField;
use crate::glass::{GlassFrame, GlassGroup, GlassKind};
use crate::layout;
use crate::playback::Player;
use crate::player_bar::{set_icon, set_text, set_tip, BarActions};
use crate::side_panels::LyricsPanel;

const SEEK_SETTLE: Duration = Duration::from_millis(200);
/// Space above the top capsules.
const TOP_INSET: i32 = 18;
/// Space the top capsules take, with the gap below them: what the cover keeps clear of.
const TOP_CHROME: i32 = 82;
/// Space the bottom-trailing Lyrics / Up Next capsule keeps clear of.
const BOTTOM_CHROME: i32 = 68;

pub struct FullPlayer {
    pub root: gtk::Overlay,
    pub lyrics: LyricsPanel,
    field: ArtworkField,
    glass: GlassGroup,
    container: gtk::Box,
    body: gtk::Box,
    cover_column: gtk::Box,
    leading_glass: GlassFrame,
    volume_glass: GlassFrame,
    cover_slot: gtk::Box,
    cover_button: gtk::Button,
    links: crate::player_bar::TrackLinks,
    title: gtk::Label,
    subtitle: gtk::Label,
    like_button: gtk::Button,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    position: gtk::Scale,
    shuffle: gtk::ToggleButton,
    previous: gtk::Button,
    play_pause: gtk::Button,
    next: gtk::Button,
    repeat: gtk::Button,
    volume: gtk::Scale,
    mute: gtk::Button,
    lyrics_toggle: gtk::ToggleButton,
    queue_toggle: gtk::ToggleButton,
    cache: Rc<ArtworkCache>,
    shown: RefCell<Option<String>>,
    queue: RefCell<Option<gtk::Box>>,
    seeking: Rc<Cell<bool>>,
    updating: Rc<Cell<bool>>,
    paused_visual: Rc<Cell<bool>>,
    base_cover_size: Rc<Cell<i32>>,
}

impl FullPlayer {
    pub fn new(
        actions: Rc<BarActions>,
        cache: Rc<ArtworkCache>,
        close: impl Fn() + 'static,
        fullscreen: impl Fn() + 'static,
    ) -> Self {
        let seeking = Rc::new(Cell::new(false));
        let updating = Rc::new(Cell::new(false));
        let field = ArtworkField::new(cache.clone());
        let glass = GlassGroup::new();
        {
            let glass = glass.clone();
            field
                .widget
                .set_on_tick(Rc::new(move || glass.invalidate()));
        }
        let underlay: gtk::Widget = field.widget.clone().upcast();

        let container = gtk::Box::new(gtk::Orientation::Vertical, 16);
        container.add_css_class("goosic-full-player");
        container.set_hexpand(true);
        container.set_vexpand(true);

        // Top chrome: leading close + fullscreen + mini player glass capsule, trailing volume glass
        // capsule. Each floats over the window on its own, so the lyrics can pass under them and
        // the gap between them still scrolls the lyrics.

        let leading_capsule = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        leading_capsule.add_css_class("goosic-glass-capsule");
        let close_btn = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text("Close full player (Esc)")
            .build();
        let close_for_cover = Rc::new(close);
        {
            let close_cb = close_for_cover.clone();
            close_btn.connect_clicked(move |_| close_cb());
        }
        let full_btn = gtk::Button::builder()
            .icon_name("view-fullscreen-symbolic")
            .tooltip_text("Toggle full screen (F11)")
            .build();
        full_btn.connect_clicked(move |_| fullscreen());
        let mini_btn = gtk::Button::builder()
            .icon_name("window-new-symbolic")
            .tooltip_text("Mini Player (Ctrl+Alt+M)")
            .build();
        {
            let actions = actions.clone();
            mini_btn.connect_clicked(move |_| (actions.mini_player)());
        }
        leading_capsule.append(&close_btn);
        leading_capsule.append(&full_btn);
        leading_capsule.append(&mini_btn);
        let leading_glass = glass.wrap(&leading_capsule, GlassKind::ClearCapsule, Some(&underlay));

        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        crate::player_bar::connect_volume_scroll(&volume, &actions);
        volume.set_draw_value(false);
        volume.set_width_request(126);
        volume.set_valign(gtk::Align::Center);
        volume.add_css_class("goosic-volume");
        {
            let actions = actions.clone();
            let updating = updating.clone();
            volume.connect_change_value(move |_, _, value| {
                if !updating.get() {
                    (actions.volume)(volume_gain(value.clamp(0.0, 1.0)));
                }
                glib::Propagation::Proceed
            });
        }
        let mute = gtk::Button::builder()
            .icon_name("audio-volume-high-symbolic")
            .tooltip_text("Mute (Ctrl+M)")
            .valign(gtk::Align::Center)
            .build();
        {
            let actions = actions.clone();
            mute.connect_clicked(move |_| (actions.mute)());
        }
        let volume_capsule = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        volume_capsule.add_css_class("goosic-glass-capsule");
        volume_capsule.add_css_class("goosic-full-volume-capsule");
        volume_capsule.append(&volume);
        volume_capsule.append(&mute);
        let volume_glass = glass.wrap(&volume_capsule, GlassKind::ClearCapsule, Some(&underlay));

        for (capsule, side) in [
            (&leading_glass, gtk::Align::Start),
            (&volume_glass, gtk::Align::End),
        ] {
            capsule.set_halign(side);
            capsule.set_valign(gtk::Align::Start);
            capsule.set_margin_top(TOP_INSET);
        }

        // Cover art — clickable to exit full player, matching macOS.
        let cover_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        cover_slot.set_halign(gtk::Align::Center);
        cover_slot.set_valign(gtk::Align::Center);
        cover_slot.add_css_class("goosic-full-cover");
        cover_slot.set_overflow(gtk::Overflow::Hidden);
        cover_slot.append(&placeholder_cover(360));

        let cover_button = gtk::Button::builder()
            .child(&cover_slot)
            .halign(gtk::Align::Center)
            .tooltip_text("Close full player (Esc)")
            .build();
        cover_button.add_css_class("goosic-full-cover-button");
        {
            let close_cb = close_for_cover.clone();
            cover_button.connect_clicked(move |_| close_cb());
        }

        // Track title + "Artist — Album" on left, circular glass Like + More on right.
        let title = gtk::Label::builder()
            .label("Nothing playing")
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .hexpand(true)
            .build();
        title.add_css_class("goosic-full-title");

        let subtitle = gtk::Label::builder()
            .label("Choose a track to begin")
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .hexpand(true)
            .build();
        subtitle.add_css_class("dim-label");
        subtitle.add_css_class("goosic-full-subtitle");

        let text_col = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text_col.set_hexpand(true);
        text_col.set_valign(gtk::Align::Center);
        text_col.append(&title);
        text_col.append(&subtitle);

        let like_button = gtk::Button::builder()
            .icon_name("emote-love-symbolic")
            .tooltip_text("Like")
            .valign(gtk::Align::Center)
            .build();
        like_button.add_css_class("goosic-glass-circle");
        {
            let actions = actions.clone();
            like_button.connect_clicked(move |_| (actions.like_current)());
        }

        let like_glass = glass.wrap(&like_button, GlassKind::ClearCircle, Some(&underlay));
        like_glass.set_valign(gtk::Align::Center);

        let more_menu = build_full_more(&actions);
        more_menu.add_css_class("goosic-glass-circle-menu");
        let more_glass = glass.wrap(&more_menu, GlassKind::ClearCircle, Some(&underlay));
        more_glass.set_valign(gtk::Align::Center);

        let meta_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        meta_row.set_hexpand(true);
        let links = crate::player_bar::TrackLinks::new(&text_col, &actions);
        meta_row.append(&links.button);
        meta_row.append(&like_glass);
        meta_row.append(&more_glass);

        // Progress scrubber + elapsed / -remaining.
        let position = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        position.set_draw_value(false);
        position.set_hexpand(true);
        position.add_css_class("goosic-full-progress");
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
        elapsed.add_css_class("goosic-time");
        let remaining = gtk::Label::builder()
            .label("-0:00")
            .xalign(1.0)
            .hexpand(true)
            .build();
        remaining.add_css_class("goosic-time");
        let times = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        times.append(&elapsed);
        times.append(&remaining);

        let progress_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        progress_box.append(&position);
        progress_box.append(&times);

        // Monochrome transport row: Shuffle · Prev · Play/Pause · Next · Repeat.
        let shuffle = gtk::ToggleButton::builder()
            .icon_name("media-playlist-shuffle-symbolic")
            .tooltip_text("Shuffle")
            .valign(gtk::Align::Center)
            .build();
        shuffle.add_css_class("goosic-full-transport-btn");
        let previous = gtk::Button::builder()
            .child(
                &gtk::Image::builder()
                    .icon_name("media-skip-backward-symbolic")
                    .pixel_size(20)
                    .build(),
            )
            .tooltip_text("Previous")
            .valign(gtk::Align::Center)
            .build();
        previous.add_css_class("goosic-full-transport-btn");
        let play_pause = gtk::Button::builder()
            .child(
                &gtk::Image::builder()
                    .icon_name("media-playback-start-symbolic")
                    .pixel_size(28)
                    .build(),
            )
            .tooltip_text("Play")
            .valign(gtk::Align::Center)
            .build();
        play_pause.add_css_class("goosic-full-play-btn");
        let next = gtk::Button::builder()
            .child(
                &gtk::Image::builder()
                    .icon_name("media-skip-forward-symbolic")
                    .pixel_size(20)
                    .build(),
            )
            .tooltip_text("Next")
            .valign(gtk::Align::Center)
            .build();
        next.add_css_class("goosic-full-transport-btn");
        let repeat = gtk::Button::builder()
            .icon_name("media-playlist-repeat-symbolic")
            .tooltip_text("Repeat off")
            .valign(gtk::Align::Center)
            .build();
        repeat.add_css_class("goosic-full-transport-btn");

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

        let transport = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        transport.set_homogeneous(true);
        transport.set_hexpand(true);
        transport.add_css_class("goosic-full-transport");
        transport.append(&shuffle);
        transport.append(&previous);
        transport.append(&play_pause);
        transport.append(&next);
        transport.append(&repeat);

        let controls_col = gtk::Box::new(gtk::Orientation::Vertical, 12);
        controls_col.set_halign(gtk::Align::Center);
        controls_col.set_width_request(360);
        controls_col.append(&meta_row);
        controls_col.append(&progress_box);
        controls_col.append(&transport);

        let cover_column = gtk::Box::new(gtk::Orientation::Vertical, 18);
        cover_column.set_hexpand(true);
        cover_column.set_valign(gtk::Align::Center);
        cover_column.set_halign(gtk::Align::Center);
        cover_column.append(&cover_button);
        cover_column.append(&controls_col);

        let lyrics = LyricsPanel::new({
            let actions = actions.clone();
            move |pos| (actions.seek)(pos)
        });
        lyrics.set_immersive(true);
        lyrics.root.add_css_class("goosic-full-lyrics");
        lyrics.root.set_hexpand(true);
        lyrics.root.set_vexpand(true);

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 48);
        body.set_vexpand(true);
        body.set_hexpand(true);
        body.append(&cover_column);
        body.append(&lyrics.root);
        container.append(&body);

        // Bottom-trailing glass capsule for switching Lyrics / Up Next (macOS `paneButton`).
        let lyrics_toggle = gtk::ToggleButton::builder()
            .icon_name("chat-message-new-symbolic")
            .tooltip_text("Lyrics")
            .valign(gtk::Align::Center)
            .build();
        lyrics_toggle.add_css_class("goosic-pane-toggle");
        let queue_toggle = gtk::ToggleButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text("Up Next")
            .valign(gtk::Align::Center)
            .build();
        queue_toggle.add_css_class("goosic-pane-toggle");
        {
            let (actions, updating) = (actions.clone(), updating.clone());
            lyrics_toggle.connect_toggled(move |_| {
                if !updating.get() {
                    (actions.lyrics)();
                }
            });
        }
        {
            let (actions, updating) = (actions.clone(), updating.clone());
            queue_toggle.connect_toggled(move |_| {
                if !updating.get() {
                    (actions.queue)();
                }
            });
        }
        let pane_capsule = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        pane_capsule.add_css_class("goosic-glass-capsule");
        pane_capsule.add_css_class("goosic-pane-capsule");
        pane_capsule.append(&lyrics_toggle);
        pane_capsule.append(&queue_toggle);
        let pane_glass = glass.wrap(&pane_capsule, GlassKind::ClearCapsule, Some(&underlay));
        pane_glass.set_halign(gtk::Align::End);
        pane_glass.set_valign(gtk::Align::End);
        pane_glass.set_margin_end(20);
        pane_glass.set_margin_bottom(18);

        let root = gtk::Overlay::new();
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.set_visible(false);
        root.set_child(Some(&field.widget));
        root.add_overlay(&container);
        root.add_overlay(&leading_glass);
        root.add_overlay(&volume_glass);
        root.add_overlay(&pane_glass);

        Self {
            root,
            lyrics,
            field,
            glass,
            container,
            body,
            cover_column,
            leading_glass,
            volume_glass,
            cover_slot,
            cover_button,
            links,
            title,
            subtitle,
            like_button,
            elapsed,
            remaining,
            position,
            shuffle,
            previous,
            play_pause,
            next,
            repeat,
            volume,
            mute,
            lyrics_toggle,
            queue_toggle,
            cache,
            shown: RefCell::new(None),
            queue: RefCell::new(None),
            seeking,
            updating,
            paused_visual: Rc::new(Cell::new(false)),
            base_cover_size: Rc::new(Cell::new(360)),
        }
    }

    pub fn mount_queue(&self, panel: &gtk::Box) {
        if panel.parent().as_ref() != Some(self.body.upcast_ref()) {
            if let Some(parent) = panel.parent().and_downcast::<gtk::Box>() {
                parent.remove(panel);
            }
            self.body.append(panel);
        }
        *self.queue.borrow_mut() = Some(panel.clone());
    }

    pub fn set_panels(&self, lyrics: bool, queue: bool) {
        self.updating.set(true);
        self.lyrics_toggle.set_active(lyrics);
        self.queue_toggle.set_active(queue);
        self.updating.set(false);
    }

    pub fn layout(&self, width: i32, height: i32, lyrics: bool, queue: bool) {
        let auxiliary = lyrics || queue;
        let split = width >= 880 && auxiliary;
        self.body.set_orientation(if split {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        });
        let h_margin = if width >= 900 { 44 } else { 20 };
        self.leading_glass.set_margin_start(h_margin);
        self.volume_glass.set_margin_end(h_margin);
        // Side by side, the cover's and the lyrics' columns take the Mac's widths and sit in the
        // middle as one group; stacked, each takes the full width.
        let cover = layout::cover_size(width, height);
        let columns = split.then(|| layout::full_split(width, cover));
        let inset = columns.map_or(h_margin, |columns| columns.inset);
        self.container.set_margin_start(inset);
        self.container.set_margin_end(inset);
        self.body
            .set_spacing(columns.map_or(14, |columns| columns.gutter));
        self.body.set_halign(if split {
            gtk::Align::Center
        } else {
            gtk::Align::Fill
        });
        self.cover_column
            .set_width_request(columns.map_or(-1, |columns| columns.player));
        self.cover_column.set_hexpand(!split);
        // Lyrics take the whole column; Up Next stops at the Mac's 520.
        let trailing_width = |limit: i32| columns.map_or(-1, |columns| columns.lyrics.min(limit));
        self.lyrics.root.set_width_request(trailing_width(i32::MAX));
        self.lyrics.root.set_hexpand(!split);
        if let Some(panel) = self.queue.borrow().as_ref() {
            panel.set_width_request(trailing_width(520));
        }
        // Beside the cover the lyrics take the window's full height, passing under the top
        // capsules and fading out toward the bottom edge, as Music's do. The cover column keeps
        // clear of the chrome itself.
        let (top, bottom) = if split {
            (0, 0)
        } else {
            (TOP_CHROME, BOTTOM_CHROME)
        };
        self.container.set_margin_top(top);
        self.container.set_margin_bottom(bottom);
        self.cover_column.set_margin_top(TOP_CHROME - top);
        self.cover_column.set_margin_bottom(BOTTOM_CHROME - bottom);
        self.lyrics.set_full_height(split);
        self.lyrics.root.set_visible(lyrics);

        let size = columns.map_or(cover, |columns| cover.min(columns.player));
        self.base_cover_size.set(size);
        self.cover_button.set_visible(!auxiliary || split);
        self.apply_cover_size();

        self.cover_column.set_valign(if auxiliary && !split {
            gtk::Align::End
        } else {
            gtk::Align::Center
        });
        // Up Next keeps clear of the top and bottom capsules beside the cover, as the Mac's sits
        // in the middle three quarters of the window; the lyrics may pass under them.
        if let Some(panel) = self.queue.borrow().as_ref() {
            panel.set_margin_top(if split { TOP_CHROME } else { 0 });
            panel.set_margin_bottom(if split { BOTTOM_CHROME } else { 0 });
        }
        let trailing = if queue {
            self.queue.borrow().clone()
        } else {
            Some(self.lyrics.root.clone())
        };
        self.body.reorder_child_after(
            &self.cover_column,
            if auxiliary && !split {
                trailing.as_ref()
            } else {
                None
            },
        );
        self.cover_column.set_vexpand(!auxiliary || split);
    }

    pub fn set_appearance(&self, reduce_motion: bool, high_contrast: bool) {
        self.field.set_options(reduce_motion, high_contrast);
        self.glass.set_appearance(false, high_contrast);
        self.lyrics
            .set_appearance(false, high_contrast, reduce_motion);
    }

    fn apply_cover_size(&self) {
        crate::artwork::size_cover_slot(
            &self.cover_slot,
            self.base_cover_size.get(),
            self.paused_visual.get(),
        );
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
        let full_sub = match track {
            Some(track) if !track.artist.is_empty() && !track.album.is_empty() => {
                format!("{} — {}", track.artist, track.album)
            }
            _ => now_playing_subtitle(track),
        };
        set_text(&self.subtitle, &full_sub);
        self.like_button.set_sensitive(track.is_some());

        let idle = player.transition() == PlaybackTransition::Idle;
        let playing = player.confirmed && !player.paused;
        let paused_state = player.confirmed && player.paused;
        if self.paused_visual.replace(paused_state) != paused_state {
            self.apply_cover_size();
        }
        crate::player_bar::show_play_state(&self.play_pause, player.loading(), playing);
        self.play_pause
            .set_sensitive(idle && (loaded || !player.queue.is_empty()));
        let can_skip = idle && !player.queue.is_empty() && !player.advertisement;
        self.previous.set_sensitive(can_skip);
        self.next.set_sensitive(can_skip);

        self.position.set_sensitive(is_seekable(
            player.duration,
            player.lease.owner,
            player.advertisement,
        ));
        if !self.seeking.get() {
            let shown =
                displayed_position(player.current_time, player.pending_seek, Instant::now());
            let total = player.duration.max(1.0);
            let adj = self.position.adjustment();
            adj.set_upper(total);
            adj.set_value(shown);
            set_text(&self.elapsed, &time_text(shown));
            set_text(
                &self.remaining,
                &if player.duration > 0.0 {
                    format!("-{}", time_text((player.duration - shown).max(0.0)))
                } else {
                    "--:--".to_owned()
                },
            );
        }

        let pos = if player.muted {
            0.0
        } else {
            volume_position(player.volume)
        };
        self.volume.set_value(pos);
        self.volume.set_sensitive(idle);
        set_icon(
            &self.mute,
            if player.muted || player.volume <= 0.001 {
                "audio-volume-muted-symbolic"
            } else {
                "audio-volume-high-symbolic"
            },
        );
        self.mute.set_sensitive(idle);

        self.shuffle.set_active(player.shuffle);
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

        let remote = track.and_then(|track| track.thumbnail.as_deref());
        self.field.update(remote);
        if self.shown.borrow().as_deref() != remote {
            *self.shown.borrow_mut() = remote.map(str::to_owned);
            while let Some(child) = self.cover_slot.first_child() {
                self.cover_slot.remove(&child);
            }
            let size = self.base_cover_size.get().max(1);
            let overlay = placeholder_cover(size);
            if let Some(picture) = overlay.last_child().and_downcast::<gtk::Picture>() {
                crate::artwork::follow_cover_shape(
                    &self.cover_slot,
                    &picture,
                    self.base_cover_size.clone(),
                    self.paused_visual.clone(),
                );
                self.cache.show_high_res_picture(remote, &picture);
            }
            self.cover_slot.append(&overlay);
            self.apply_cover_size();
        }
        self.glass.invalidate();
        self.updating.set(false);
    }
}

fn placeholder_cover(size: i32) -> gtk::Overlay {
    let icon = gtk::Image::builder()
        .icon_name("audio-x-generic-symbolic")
        .pixel_size(64)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    icon.add_css_class("dim-label");
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .width_request(size)
        .height_request(size)
        .build();
    let overlay = gtk::Overlay::builder().child(&icon).build();
    overlay.add_overlay(&picture);
    overlay
}

fn build_full_more(actions: &Rc<BarActions>) -> gtk::MenuButton {
    use crate::ui::{menu_entry, menu_separator};
    let (popover, list) = crate::ui::menu_popover();
    list.set_size_request(220, -1);
    for (label, action) in [("Start Radio", 0), ("Stop Playback", 1)] {
        let actions = actions.clone();
        menu_entry(&list, &popover, label, move || match action {
            0 => (actions.radio)(),
            _ => (actions.stop)(),
        });
    }
    menu_separator(&list);
    let sleep_heading = gtk::Label::builder()
        .label("Sleep Timer")
        .xalign(0.0)
        .margin_start(10)
        .margin_top(4)
        .margin_bottom(2)
        .build();
    sleep_heading.add_css_class("dim-label");
    sleep_heading.add_css_class("goosic-menu-heading");
    list.append(&sleep_heading);
    for (label, minutes) in [
        ("15 Minutes", 15),
        ("30 Minutes", 30),
        ("45 Minutes", 45),
        ("1 Hour", 60),
        ("End of Song", -1),
        ("Turn Off Sleep Timer", 0),
    ] {
        let actions = actions.clone();
        menu_entry(&list, &popover, label, move || (actions.sleep)(minutes));
    }
    menu_separator(&list);
    {
        let actions = actions.clone();
        menu_entry(&list, &popover, "Import Timed Lyrics…", move || {
            (actions.import_lyrics)()
        });
    }
    {
        let actions = actions.clone();
        menu_entry(&list, &popover, "Mini Player", move || {
            (actions.mini_player)()
        });
    }
    gtk::MenuButton::builder()
        .icon_name("view-more-horizontal-symbolic")
        .tooltip_text("More playback actions")
        .valign(gtk::Align::Center)
        .popover(&popover)
        .build()
}
