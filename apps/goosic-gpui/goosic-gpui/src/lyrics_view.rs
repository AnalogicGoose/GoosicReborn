//! The song's words, following it: the panel beside the page, the full player's column and the
//! mini player's pane (NativeMacLyricsView). The line being sung is lit, word by word when the
//! provider timed the words, and the column keeps it a third of the way down until the listener
//! scrolls away.
//!
//! What is current, when a line rests and where the clock stands between two samples are the
//! shared rules in `lyrics` and `lyrics_motion`; this draws them.

use std::time::{Duration, Instant};

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui_kit::{icon, Button, Icon, Size, Space, TextRole, Theme};
use goosic_protocol::{LyricsDocument, LyricsLine};
use goosic_shell_support::lyrics::active_line_index;
use goosic_shell_support::lyrics_motion::{self as motion, Interlude};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, FontWeight, HighlightStyle, Pixels,
    ScrollHandle, StyledText, Subscription, Task, Window,
};

use crate::player::Player;

/// A letter not yet sung, in the line that is.
const UNSUNG: f32 = 0.4;
/// How often a line sung word by word is drawn.
const SWEEP: Duration = Duration::from_millis(33);
/// How long the column takes to settle on another line.
const SETTLES: Duration = Duration::from_millis(700);

/// The position between two of the player's samples, which arrive about once a second.
#[derive(Clone, Copy)]
struct Clock {
    from: f64,
    rate: f64,
    at: Instant,
    frozen: bool,
    /// The sample it was last set by.
    heard: (f64, bool),
}

impl Clock {
    fn new() -> Self {
        Self {
            from: 0.,
            rate: 1.,
            at: Instant::now(),
            frozen: true,
            heard: (0., false),
        }
    }

    fn seconds(&self, now: Instant) -> f64 {
        let elapsed = now.duration_since(self.at).as_secs_f64();
        motion::display_position(self.from, elapsed, self.frozen, self.rate)
    }

    fn hear(&mut self, position: f64, running: bool, now: Instant) {
        if self.heard == (position, running) {
            return;
        }
        self.heard = (position, running);
        let predicted = self.seconds(now);
        (self.from, self.rate) = motion::reanchor(predicted, position, !running);
        (self.at, self.frozen) = (now, !running);
    }
}

pub struct LyricsView {
    state: Entity<ShellState>,
    player: Entity<Player>,
    /// The full player's: larger, on the artwork, down the window's whole height.
    immersive: bool,
    clock: Clock,
    scroll: ScrollHandle,
    /// The song the scroll position belongs to.
    song: Option<String>,
    follows: bool,
    active: Option<usize>,
    /// The column on its way from one place to another.
    moving: Option<(Pixels, Pixels, Instant)>,
    /// Draws again when something changes next. Dropping it cancels it.
    tick: Option<Task<()>>,
    _player: Subscription,
    _state: Subscription,
}

/// How far a line is from the one being sung, as the Mac dims it.
fn opacity(offset: isize, idle: bool, softened: bool, resting: bool) -> f32 {
    let distance = offset.unsigned_abs() as f32;
    if !softened {
        1.
    } else if offset > 0 || resting && offset == 0 {
        if idle {
            0.62
        } else {
            (0.6 - (distance - 1.) * 0.07).max(0.3)
        }
    } else {
        (0.34 - (distance - 1.) * 0.06).max(0.16)
    }
}

/// The part of a move still to go: a critically damped spring that answers in 400 ms.
fn remaining(elapsed: Duration) -> f32 {
    let t = elapsed.as_secs_f32() * std::f32::consts::TAU / motion::ROW_SPRING_PERIOD as f32;
    (1. + t) * (-t).exp()
}

impl LyricsView {
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        immersive: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let heard = cx.observe(&player, |view, player, cx| {
            let player = player.read(cx);
            let running = player.is_playing()
                && !player.is_loading()
                && !player.progress.is_some_and(|now| now.advertisement);
            view.clock.hear(player.position(), running, Instant::now());
            cx.notify();
        });
        let changed = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            player,
            immersive,
            clock: Clock::new(),
            scroll: ScrollHandle::new(),
            song: None,
            follows: true,
            active: None,
            moving: None,
            tick: None,
            _player: heard,
            _state: changed,
        }
    }

    /// Follows the song again, for when the column is opened.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        self.follows = true;
        self.active = None;
        cx.notify();
    }

    fn font(&self, window: &Window) -> Pixels {
        if self.immersive {
            let height = f32::from(window.viewport_size().height);
            px((height * 0.048).round().clamp(36., 48.))
        } else {
            px(25.)
        }
    }

    /// Keeps the current line a third of the way down.
    fn scroll_to(&mut self, line: usize, animate: bool, window: &Window) {
        let (view, Some(row)) = (self.scroll.bounds(), self.scroll.bounds_for_item(line)) else {
            // Not laid out yet: the next frame knows where it is.
            self.active = None;
            window.request_animation_frame();
            return;
        };
        let anchor = motion::ANCHOR as f32;
        let to = view.top() + view.size.height * anchor - row.top() - row.size.height * anchor;
        let to = to.clamp(-self.scroll.max_offset().y, px(0.));
        let from = self.scroll.offset().y;
        if animate && (to - from).abs() > px(1.) {
            self.moving = Some((from, to, Instant::now()));
        } else {
            self.moving = None;
            self.scroll.set_offset(gpui::point(px(0.), to));
        }
    }

    fn step(&mut self, window: &Window) {
        let Some((from, to, since)) = self.moving else {
            return;
        };
        let elapsed = since.elapsed();
        let left = if elapsed >= SETTLES {
            self.moving = None;
            0.
        } else {
            window.request_animation_frame();
            remaining(elapsed)
        };
        self.scroll
            .set_offset(gpui::point(px(0.), to + (from - to) * left));
    }

    fn dots(
        &self,
        gap: Interlude,
        active: bool,
        size: Pixels,
        ms: f64,
        theme: &Theme,
    ) -> AnyElement {
        let dot = size * 0.3 * gap.scale(ms, !theme.reduce_motion) as f32;
        div()
            .h(size)
            .flex()
            .items_center()
            .gap(size * 0.18)
            // The row keeps its height, so nothing below it moves when the dots go.
            .when(!active, |row| row.opacity(0.))
            .children((0..3).map(|which| {
                div()
                    .size(dot)
                    .rounded_full()
                    .bg(theme.colors.text_primary)
                    .opacity(gap.dot_opacity(which, ms) as f32)
            }))
            .into_any_element()
    }

    fn line(&self, line: &LyricsLine, sung: Option<f64>, theme: &Theme) -> AnyElement {
        let text = if line.text.trim().is_empty() {
            "♪".to_owned()
        } else {
            line.text.clone()
        };
        let color = theme.colors.text_primary;
        let whole: String = line.words.iter().map(|word| word.text.as_str()).collect();
        let Some(ms) = sung.filter(|_| !line.words.is_empty() && whole == line.text) else {
            return div().child(text).into_any_element();
        };
        let mut highlights = Vec::new();
        let mut at = 0;
        let mut shade = |range: std::ops::Range<usize>, fill: f32| {
            let color = color.opacity(UNSUNG + fill * (1. - UNSUNG));
            highlights.push((range, HighlightStyle::color(color)));
        };
        for (word, sweep) in line.words.iter().zip(motion::sweeps(line)) {
            let progress = sweep.progress(ms) as f32;
            if progress <= 0. || progress >= 1. {
                shade(at..at + word.text.len(), progress.clamp(0., 1.));
            } else {
                let count = word.text.chars().count() as f32;
                for (index, (start, letter)) in word.text.char_indices().enumerate() {
                    let from = at + start;
                    let fill = (progress * count - index as f32).clamp(0., 1.);
                    shade(from..from + letter.len_utf8(), fill);
                }
            }
            at += word.text.len();
        }
        StyledText::new(text)
            .with_highlights(highlights)
            .into_any_element()
    }

    fn column(
        &mut self,
        document: &LyricsDocument,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Instant::now();
        let ms = self.clock.seconds(now) * 1000.;
        let whole = ms.round() as i64;
        let (lines, synced) = (&document.lines, document.synced);
        let mut active = active_line_index(lines, synced, whole);
        if motion::keeps_presented(self.active, active, lines, whole) {
            active = self.active;
        }
        let resting = active
            .and_then(|index| motion::rest_start(lines, index))
            .is_some_and(|start| whole >= start);
        let size = self.font(window);
        if synced && self.follows && active != self.active {
            let jump = self.active.is_none() || theme.reduce_motion;
            self.active = active;
            self.scroll_to(active.unwrap_or(0), !jump, window);
        }
        self.step(window);

        let introduction = motion::introduction(lines, synced);
        let can_seek = synced && self.player.read(cx).can_seek();
        let still = theme.reduce_motion;
        let sweeping = active.is_some_and(|index| !lines[index].words.is_empty()) && !resting;
        let interlude = (active.is_none() && introduction.is_some())
            || active.is_some_and(|index| {
                resting && motion::interlude_after(lines, synced, index).is_some()
                    || motion::empty_line(lines, synced, index).is_some()
            });
        self.tick = None;
        if synced && !self.clock.frozen {
            let wait = if (sweeping || interlude) && !still {
                Some(SWEEP)
            } else {
                motion::upcoming_changes(lines, synced, whole, self.clock.rate)
                    .first()
                    .map(|next| Duration::from_millis((next - whole).max(1) as u64))
            };
            self.tick = wait.map(|wait| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
            });
        }

        let (top, bottom) = motion::padding(
            f32::from(self.scroll.bounds().size.height).into(),
            self.immersive,
        );
        let gap = if self.immersive {
            px(96.) - (size * 7. / 6.).round()
        } else {
            px(22.)
        };
        let idle = resting || active.is_none();
        let softened = synced && self.follows && !theme.increase_contrast;
        let count = lines.len();
        let hover = theme.colors.fill_hover;
        let rows = lines.iter().enumerate().map(|(index, line)| {
            let current = Some(index) == active && !resting;
            let offset = index as isize - active.map_or(-1, |active| active as isize);
            let shade = if synced {
                opacity(offset, idle, softened && !current, resting)
            } else {
                0.85
            };
            let gap_here = motion::empty_line(lines, synced, index);
            let words = match gap_here {
                Some(gap) => self.dots(gap, current, size, ms, &theme),
                None => self.line(line, (current && !still).then_some(ms), theme),
            };
            let at = line.at_ms;
            let label = if line.text.trim().is_empty() {
                "Instrumental".to_owned()
            } else {
                line.text.clone()
            };
            let mut row = div()
                .id(("lyric", index))
                .role(gpui::Role::ListItem)
                .aria_label(label)
                .aria_position_in_set(index + 1)
                .aria_size_of_set(count)
                .aria_selected(current)
                .rounded(px(10.))
                .px(px(10.))
                .py(px(6.))
                .mx(px(-10.))
                .my(px(-6.))
                .opacity(shade)
                .child(words);
            if can_seek {
                row = row
                    .cursor_pointer()
                    .hover(move |row| row.bg(hover).opacity(1.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.follows = true;
                        view.active = None;
                        view.player.update(cx, |player, cx| {
                            player.seek(at.max(0) as f64 / 1000., cx);
                        });
                        cx.notify();
                    }));
            }
            div()
                .flex_none()
                .pb(gap)
                .when(index == 0, |first| {
                    first.children(introduction.map(|gap_first| {
                        div().pb(gap).child(self.dots(
                            gap_first,
                            active.is_none(),
                            size,
                            ms,
                            &theme,
                        ))
                    }))
                })
                .child(row)
                .children(motion::interlude_after(lines, synced, index).map(|rest| {
                    let shown = resting && Some(index) == active;
                    div()
                        .pt(gap)
                        .child(self.dots(rest, shown, size, ms, &theme))
                }))
        });
        let rows: Vec<_> = rows.collect();
        let source = (!document.source.is_empty() || document.truncated).then(|| {
            let mut words = format!("Lyrics from {}", document.source);
            if document.truncated {
                words.push_str(". Only the first part is shown.");
            }
            div()
                .text_size(px(11.))
                .line_height(px(14.))
                .font_weight(FontWeight::NORMAL)
                .text_color(theme.colors.text_secondary)
                .child(words)
        });
        let side = if self.immersive { px(32.) } else { px(18.) };
        div()
            .id("lyrics")
            .role(gpui::Role::List)
            .aria_label("Lyrics")
            .size_full()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|view, _, _, cx| {
                view.moving = None;
                if view.follows {
                    view.follows = false;
                    cx.notify();
                }
            }))
            .pl(side)
            .pr(side + size * 0.45)
            .pt(px(if synced { top as f32 } else { 24. }))
            .pb(px(if synced { bottom as f32 } else { 120. }))
            .text_size(size)
            .line_height(size * 7. / 6.)
            .font_weight(FontWeight::BOLD)
            .text_color(theme.colors.text_primary)
            .children(rows)
            .children(source)
            .into_any_element()
    }

    /// What is said in the words' place.
    fn message(
        &self,
        title: &'static str,
        detail: &'static str,
        action: Option<Button>,
        theme: &Theme,
    ) -> AnyElement {
        let (large, small) = (
            theme.text(TextRole::ShelfTitle),
            theme.text(TextRole::Secondary),
        );
        div()
            .id("lyrics-message")
            .role(gpui::Role::Status)
            .aria_label(title)
            .aria_description(detail)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(Space::S)
            .px(Space::XL)
            .pb(px(110.))
            .child(
                icon(Icon::Lyrics)
                    .size(px(36.))
                    .text_color(theme.colors.text_tertiary),
            )
            .child(
                div()
                    .text_size(large.size)
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_size(small.size)
                    .text_color(small.color)
                    .text_center()
                    .child(detail),
            )
            .children(action)
            .into_any_element()
    }
}

impl Render for LyricsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let state = self.state.read(cx);
        // Whatever shows the words asks for them, so nothing is read for a panel nobody opened.
        let current = state.current_track().map(|track| track.video_id.as_str());
        if state.lyrics.video_id.as_deref() != current {
            let state = self.state.clone();
            cx.defer(move |cx| {
                state.update(cx, |state, cx| {
                    state.load_lyrics(false);
                    cx.notify();
                })
            });
        }
        let state = self.state.read(cx);
        let (song, words) = (state.lyrics.video_id.clone(), state.lyrics.words.clone());
        if self.song != song {
            self.song = song;
            self.follows = true;
            self.active = None;
            self.moving = None;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        let retry = || {
            let state = self.state.clone();
            Button::new("retry-lyrics", "Try Again").on_click(move |_, _, cx| {
                state.update(cx, |state, cx| {
                    state.load_lyrics(true);
                    cx.notify();
                });
            })
        };
        let body = match &words {
            Words::Found(document) => self.column(document, &theme, window, cx),
            Words::None => self.message(
                "Lyrics",
                "Choose a song to see its words here.",
                None,
                &theme,
            ),
            Words::Loading => self.message("Lyrics", "Finding the lyrics…", None, &theme),
            Words::Missing => self.message(
                "No Lyrics",
                "No lyrics were found for this song.",
                None,
                &theme,
            ),
            Words::Failed => self.message(
                "Lyrics didn't load",
                "Check your connection, then try again.",
                Some(retry()),
                &theme,
            ),
        };
        let away = !self.follows && matches!(&words, Words::Found(document) if document.synced);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(theme.colors.text_primary)
            .child(body)
            .when(away, |view| {
                view.child(
                    div()
                        .absolute()
                        .right(Space::M)
                        .bottom(if self.immersive {
                            px(96.)
                        } else {
                            Size::PLAYER_BOTTOM_CLEARANCE
                        })
                        .child(Button::new("resume-lyrics", "Resume Lyrics").on_click(
                            cx.listener(|view, _, _, cx| {
                                view.follow(cx);
                            }),
                        )),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_runs_between_samples_and_waits_while_paused() {
        let start = Instant::now();
        let after = |ms: u64| start + Duration::from_millis(ms);
        let mut clock = Clock::new();
        clock.hear(10., true, start);
        assert!((clock.seconds(after(500)) - 10.5).abs() < 0.001);
        // The same sample again, as when the volume moves, does not send it back.
        clock.hear(10., true, after(500));
        assert!((clock.seconds(after(800)) - 10.8).abs() < 0.001);
        // It never runs more than a second past what the page confirmed.
        assert!((clock.seconds(after(9000)) - 11.).abs() < 0.001);
        clock.hear(40., false, after(9000));
        assert_eq!(clock.seconds(after(12000)), 40.);
    }

    #[test]
    fn lines_fade_with_their_distance_and_what_was_sung_fades_more() {
        assert_eq!(opacity(0, false, false, false), 1.);
        assert!(opacity(1, false, true, false) > opacity(3, false, true, false));
        assert!(opacity(1, false, true, false) > opacity(-1, false, true, false));
        assert_eq!(opacity(20, false, true, false), 0.3);
        assert_eq!(opacity(4, true, true, false), 0.62);
    }

    #[test]
    fn the_column_settles() {
        assert_eq!(remaining(Duration::ZERO), 1.);
        assert!(remaining(Duration::from_millis(200)) < 0.2);
        assert!(remaining(SETTLES) < 0.001);
    }
}
