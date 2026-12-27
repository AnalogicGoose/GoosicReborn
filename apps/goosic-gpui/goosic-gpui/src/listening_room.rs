//! A second, movable listening surface. One session plays the music; this window only
//! shows a confirmed recording and asks the existing player/queue to perform actions.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    focus_navigation, picture, themed, Button, Icon, IconButton, Radius, Size, Space, TextRole,
    Theme,
};
use goosic_shell_support::catalog::Track;
use gpui::{div, prelude::*, px, App, Context, Entity, FocusHandle, Subscription, Window};
use uuid::Uuid;

use crate::covers::Covers;
use crate::page::track_cover_source;
use crate::player::Player;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    scope: Uuid,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Idle,
    Waiting,
    Advertisement,
    Song {
        target: Target,
        paused: bool,
        toggle: bool,
        skip: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Previous,
    Play,
    Pause,
    Next,
}

impl Face {
    fn allows(self, drawn: Target, press: Press) -> bool {
        let Self::Song {
            target,
            paused,
            toggle,
            skip,
        } = self
        else {
            return false;
        };
        if drawn != target {
            return false;
        }
        match press {
            Press::Play => toggle && paused,
            Press::Pause => toggle && !paused,
            Press::Next | Press::Previous => skip,
        }
    }
}

pub struct ListeningRoom {
    state: Entity<ShellState>,
    player: Entity<Player>,
    scope: Option<Uuid>,
    face: Face,
    // Cache only the current row's key, not a queue snapshot on every player tick.
    queue_id: Option<String>,
    // Never retain an old picture beneath a waiting/ad view.
    song: Option<Track>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl ListeningRoom {
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        scope: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let queue_id = state
            .read(cx)
            .current_track()
            .map(|track| track.video_id.clone());
        let (face, song) = Self::snapshot(
            scope,
            queue_id.as_deref(),
            state.read(cx),
            player.read(cx),
            cx,
        );
        let song = song.cloned();
        let subscriptions = [
            cx.observe(&state, |room, _, cx| {
                room.queue_id = room
                    .state
                    .read(cx)
                    .current_track()
                    .map(|track| track.video_id.clone());
                room.refresh(cx);
            }),
            cx.observe(&player, |room, _, cx| room.refresh(cx)),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            state,
            player,
            scope,
            face,
            queue_id,
            song,
            focus,
            _subscriptions: subscriptions,
        }
    }

    pub fn present(&mut self, scope: Option<Uuid>, cx: &mut Context<Self>) {
        self.scope = scope;
        self.refresh(cx);
    }

    fn snapshot<'p>(
        scope: Option<Uuid>,
        queue_id: Option<&str>,
        state: &ShellState,
        player: &'p Player,
        cx: &App,
    ) -> (Face, Option<&'p Track>) {
        let Some(scope) = scope.filter(|offered| Some(*offered) == state.inbox_profile()) else {
            return (Face::Waiting, None);
        };
        if state.advertisement || player.progress.is_some_and(|sample| sample.advertisement) {
            return (Face::Advertisement, None);
        }
        if player.song.is_none() || player.problem.is_some() {
            return (Face::Idle, None);
        }
        if player.is_loading() {
            return (Face::Waiting, None);
        }
        match (
            player.presentation_generation(cx),
            player.acknowledged_song(cx),
        ) {
            (Some(generation), Some(track)) => (
                Face::Song {
                    target: Target { scope, generation },
                    paused: !player.is_playing(),
                    toggle: player.can_toggle(),
                    skip: state.can_change_track() && queue_id == Some(track.video_id.as_str()),
                },
                Some(track),
            ),
            _ => (Face::Waiting, None),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (face, track) = Self::snapshot(
            self.scope,
            self.queue_id.as_deref(),
            self.state.read(cx),
            self.player.read(cx),
            cx,
        );
        // Normal playback clock updates don't copy strings, fetch another image, or redraw.
        if self.face != face || self.song.as_ref() != track {
            self.song = track.cloned();
            self.face = face;
            cx.notify();
        }
    }

    fn press(&mut self, drawn: Target, press: Press, cx: &mut Context<Self>) {
        let player = self.player.read(cx);
        let state = self.state.read(cx);
        let queue_id = state.current_track().map(|track| track.video_id.as_str());
        let (now, _) = Self::snapshot(self.scope, queue_id, state, player, cx);
        if !now.allows(drawn, press) {
            return;
        }
        let position = player.position();
        match press {
            Press::Play | Press::Pause => self.player.update(cx, |player, cx| player.toggle(cx)),
            Press::Previous | Press::Next => self.state.update(cx, |state, cx| {
                state.move_track(press == Press::Next, false, position);
                cx.notify();
            }),
        }
    }

    fn control(&self, target: Target, action: Press, cx: &mut Context<Self>) -> IconButton {
        let (id, icon, label, glyph) = match action {
            Press::Previous => ("room-previous", Icon::Previous, "Previous song", 20.),
            Press::Play => ("room-play", Icon::Play, "Play", 28.),
            Press::Pause => ("room-pause", Icon::Pause, "Pause", 28.),
            Press::Next => ("room-next", Icon::Next, "Next song", 20.),
        };
        IconButton::new(id, icon, label)
            .size(px(44.))
            .glyph_size(px(glyph))
            .disabled(!self.face.allows(target, action))
            .on_click(cx.listener(move |room, _, _, cx| room.press(target, action, cx)))
    }
}

impl Render for ListeningRoom {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().with_appearance(true);
        let size = window.viewport_size();
        // The default/tall room remains centered. A shallow landscape window has room for
        // a cover beside the recording; don't squeeze it above the same 44-point controls.
        let beside = matches!(self.face, Face::Song { .. })
            && self.song.is_some()
            && size.width >= px(640.)
            && size.height <= px(480.);
        let face = if beside {
            let stage = size.height - Space::L * 2. - Size::CONTROL_HEIGHT - Space::S * 3.;
            stage.min((size.width - Space::L * 2. - Space::XL) / 2.)
        } else {
            (size.height - px(255.)).min(size.width - Space::XL * 2.)
        }
        .clamp(px(48.), px(500.));
        let heading = theme.text(if size.width > px(720.) {
            TextRole::ArtistName
        } else {
            TextRole::CollectionTitle
        });
        let secondary = theme.text(TextRole::ShelfTitle);
        let mut content = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .map(|body| {
                if beside {
                    body.flex_row().gap(Space::XL)
                } else {
                    body.flex_col().gap(Space::S)
                }
            });
        let (title, detail, status) = match (&self.face, self.song.as_ref()) {
            (Face::Song { paused, .. }, Some(song)) => {
                let tall = if song.is_video {
                    face * (9. / 16.)
                } else {
                    face
                };
                let art = track_cover_source(
                    song.thumbnail.as_deref(),
                    song.is_video,
                    face,
                    window.scale_factor(),
                );
                content = content.child(
                    div()
                        .debug_selector(|| "room-artwork".into())
                        .flex_none()
                        .w(face)
                        .h(tall)
                        .child(picture(art, (face, tall), Radius::ARTWORK, &theme)),
                );
                (
                    song.title.as_str(),
                    song.artist.as_str(),
                    if *paused { "Paused" } else { "Playing" },
                )
            }
            (Face::Advertisement, _) => ("Advertisement", "Music will continue when it ends.", ""),
            (Face::Waiting, _) => (
                "Waiting for music",
                "Choose Listening Room again from the player if you switched profiles.",
                "",
            ),
            _ => ("Nothing playing", "Choose a song in Goosic.", ""),
        };
        let mut recording = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(Space::S)
            .map(|column| {
                if beside {
                    column.flex_1().max_w(px(440.)).items_start()
                } else {
                    column.w_full().items_center()
                }
            })
            .child(
                div()
                    .id("room-recording")
                    .debug_selector(|| "room-recording".into())
                    .role(gpui::Role::Group)
                    .aria_label(title.to_owned())
                    .aria_description(format!("{detail} {status}").trim().to_owned())
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .font_family(heading.family)
                            .text_size(heading.size)
                            .line_height(heading.line_height)
                            .font_weight(heading.weight)
                            .map(|label| {
                                if beside {
                                    label.line_clamp(2)
                                } else {
                                    label.text_center().truncate()
                                }
                            })
                            .child(title.to_owned()),
                    )
                    .when(!detail.is_empty(), |col| {
                        col.child(
                            div()
                                .w_full()
                                .when(!beside, |label| label.text_center())
                                .text_size(secondary.size)
                                .text_color(theme.colors.text_secondary)
                                .line_clamp(2)
                                .child(detail.to_owned()),
                        )
                    }),
            );
        if let Face::Song { target, paused, .. } = self.face {
            recording = recording.child(
                div()
                    .debug_selector(|| "room-transport".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .gap(Space::S)
                    .child(self.control(target, Press::Previous, cx))
                    .child(self.control(
                        target,
                        if paused { Press::Play } else { Press::Pause },
                        cx,
                    ))
                    .child(self.control(target, Press::Next, cx)),
            );
        }
        let content = content.child(recording);
        let fullscreen = window.is_fullscreen();
        let root = focus_navigation(
            div()
                .id("listening-room")
                .debug_selector(|| "listening-room".into())
                .track_focus(&self.focus)
                .size_full()
                .font_family(goosic_gpui_kit::UI_FONT)
                .bg(theme.colors.background)
                .text_color(theme.colors.text_primary)
                .flex()
                .flex_col()
                .p(Space::L)
                .gap(Space::S)
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_color(theme.colors.text_secondary)
                                .child("Listening Room"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(Space::S)
                                .child(
                                    IconButton::new(
                                        "room-fullscreen",
                                        Icon::FullPlayer,
                                        if fullscreen {
                                            "Exit full screen"
                                        } else {
                                            "Enter full screen"
                                        },
                                    )
                                    .on_click(|_, window, _| window.toggle_fullscreen()),
                                )
                                .child(
                                    Button::new("room-close", "Close")
                                        .on_click(|_, window, _| window.remove_window()),
                                ),
                        ),
                )
                .child(content),
        );
        themed(
            theme,
            div()
                .size_full()
                .image_cache(Covers::shared(cx))
                .child(root),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_display_only_follows_acknowledged_music_from_its_opening_profile(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::player::Progress;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::AccountsSnapshot;
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let (state, player) = cx.update(|cx| {
            let state = cx.new(|_| ShellState::default());
            // No host or audio is started: a healthy synthetic player is supplied so
            // this fixture tests acceptance gates, not the missing-host error screen.
            let player = cx.new(|cx| {
                let mut player = Player::new(None, state.clone(), cx);
                player.problem = None;
                player
            });
            (state, player)
        });
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot::default());
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            cx.notify();
        });
        let scope = state
            .read_with(cx, |s, _| s.inbox_profile())
            .expect("confirmed guest");
        let (s, p) = (state.clone(), player.clone());
        let (view, cx) =
            cx.add_window_view(|window, cx| ListeningRoom::new(s, p, Some(scope), window, cx));
        let track = Track {
            id: "room-fixture".into(),
            video_id: "room-fixture".into(),
            title: "Evening Water".into(),
            subtitle: String::new(),
            artist: "The Harbor Lights".into(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: "3:00".into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        };
        player.update(cx, |p, cx| p.show(Some(&track), cx));
        cx.run_until_parked();
        view.read_with(cx, |r, _| {
            assert_eq!(r.face, Face::Waiting);
            assert!(r.song.is_none());
        });
        player.update(cx, |p, cx| p.accept(1, Progress::at("playing", 2.), cx));
        cx.run_until_parked();
        let playing = view.read_with(cx, |r, _| {
            assert!(matches!(r.face, Face::Song { paused: false, .. }));
            assert_eq!(r.song.as_ref().unwrap().title, "Evening Water");
            r.face
        });
        player.update(cx, |p, cx| p.accept(2, Progress::at("playing", 15.), cx));
        cx.run_until_parked();
        view.read_with(cx, |r, _| assert_eq!(r.face, playing));
        player.update(cx, |p, cx| p.accept(3, Progress::at("paused", 15.), cx));
        cx.run_until_parked();
        view.read_with(cx, |r, _| {
            assert!(matches!(r.face, Face::Song { paused: true, .. }))
        });
        let mut ad = Progress::at("playing", 16.);
        ad.advertisement = true;
        player.update(cx, |p, cx| p.accept(4, ad, cx));
        cx.run_until_parked();
        view.read_with(cx, |r, _| {
            assert_eq!(r.face, Face::Advertisement);
            assert!(r.song.is_none());
        });
        player.update(cx, |p, cx| p.accept(5, Progress::at("playing", 17.), cx));
        cx.run_until_parked();
        // A lost Rust sample cannot leave the last song on a shared display.
        state.update(cx, |s, cx| {
            s.player = None;
            cx.notify();
        });
        cx.run_until_parked();
        view.read_with(cx, |r, _| {
            assert_eq!(r.face, Face::Waiting);
            assert!(r.song.is_none());
        });
        player.update(cx, |p, cx| {
            p.accept_for_account(
                Some("another-account".into()),
                6,
                Progress::at("playing", 18.),
                cx,
            )
        });
        cx.run_until_parked();
        view.read_with(cx, |r, _| assert!(r.song.is_none()));
        player.update(cx, |p, cx| p.accept(7, Progress::at("playing", 19.), cx));
        cx.run_until_parked();
        view.update(cx, |r, cx| r.present(Some(Uuid::from_u128(9)), cx));
        view.read_with(cx, |r, _| {
            assert_eq!(r.face, Face::Waiting);
            assert!(r.song.is_none());
        });
    }

    #[test]
    fn a_button_cannot_control_a_new_lease_profile_or_non_music_surface() {
        let drawn = Target {
            scope: Uuid::from_u128(1),
            generation: 42,
        };
        let playing = Face::Song {
            target: drawn,
            paused: false,
            toggle: true,
            skip: true,
        };
        assert!(playing.allows(drawn, Press::Pause));
        assert!(!playing.allows(drawn, Press::Play));
        assert!(playing.allows(drawn, Press::Next));
        for p in [Press::Next, Press::Previous, Press::Pause, Press::Play] {
            assert!(!playing.allows(
                Target {
                    generation: 43,
                    ..drawn
                },
                p
            ));
            assert!(!playing.allows(
                Target {
                    scope: Uuid::from_u128(2),
                    ..drawn
                },
                p
            ));
            for unavailable in [Face::Waiting, Face::Idle, Face::Advertisement] {
                assert!(!unavailable.allows(drawn, p));
            }
        }
        let paused = Face::Song {
            target: drawn,
            paused: true,
            toggle: true,
            skip: false,
        };
        assert!(paused.allows(drawn, Press::Play));
        assert!(!paused.allows(drawn, Press::Pause));
        assert!(!paused.allows(drawn, Press::Next));
    }
}
