//! The song's words, following it: the panel beside the page, the full player's column and the
//! mini player's pane (NativeMacLyricsView). The line being sung is lit, word by word when the
//! provider timed the words, and the column keeps it a third of the way down until the listener
//! scrolls away.
//!
//! What is current, when a line rests and where the clock stands between two samples are the
//! shared rules in `lyrics` and `lyrics_motion`; this draws them.

use std::time::{Duration, Instant};

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui_kit::motion::{arrive, follow, follow_after, touched};
use goosic_gpui_kit::{icon, Button, Icon, Motion, Size, Space, TextRole, Theme};
use goosic_protocol::{LyricsDocument, LyricsLine};
use goosic_shell_support::lyrics::active_line_index;
use goosic_shell_support::lyrics_motion::{self as motion, Interlude};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, FontWeight, HighlightStyle,
    Hsla, Pixels, ScrollHandle, SharedString, StyledText, Subscription, Task, Window,
};

use crate::player::Player;

/// A letter not yet sung, in the line that is.
const UNSUNG: f32 = 0.4;
/// How often a line sung word by word is drawn.
const SWEEP: Duration = Duration::from_millis(16);
/// How many letters the light spreads over as it passes.
const FEATHER: f32 = 2.5;
/// The softest a line far from the one being sung is drawn, in points.
const MAX_BLUR: f32 = 2.4;
/// Lines further away than this are out of sight, and are not worth softening.
const SOFTENED_ROWS: usize = 6;
/// How long the column takes to settle on another line.
const SETTLES: Duration = Duration::from_millis(1000);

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

/// How out of focus that line is, in points: what was sung goes further than what is to come.
fn blur(offset: isize, idle: bool, softened: bool, resting: bool) -> f32 {
    let distance = offset.unsigned_abs() as f32;
    let blur = if !softened {
        0.
    } else if offset > 0 || resting && offset == 0 {
        if idle {
            0.
        } else {
            distance * 0.5
        }
    } else {
        0.8 + distance * 0.6
    };
    blur.min(MAX_BLUR)
}

/// A line follows the one above it a beat later, so a change travels down the column.
fn beat(offset: isize) -> Duration {
    Duration::from_millis(motion::row_delay_ms(offset.clamp(0, 6) as usize, 0))
}

/// Eight copies around a circle.
fn ring(radius: f32) -> impl Iterator<Item = (f32, f32)> {
    (0..8).map(move |step| {
        let (sin, cos) = (step as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        (cos * radius, sin * radius)
    })
}

/// `text` out of focus by `radius`, as opaque as `shade`. There is no blur for text to go
/// through, so it is drawn a few times around where it belongs, which costs a few glyphs each.
fn soft(text: &str, color: Hsla, shade: f32, radius: f32) -> AnyElement {
    if radius < 0.15 {
        return div()
            .text_color(color.opacity(shade))
            .child(text.to_owned())
            .into_any_element();
    }
    let spots: Vec<_> = ring(radius * 0.75).chain([(0., 0.)]).collect();
    // Drawn over one another they come to `shade`, however few of them overlap.
    let each = 1. - (1. - shade.min(0.98)).powf(1. / spots.len() as f32);
    div()
        .relative()
        .text_color(color.opacity(each))
        .children(spots.into_iter().enumerate().map(|(index, (x, y))| {
            let copy = div().relative().left(px(x)).top(px(y));
            // The first is laid out in the line's place, and the others over it.
            let copy = if index == 0 {
                copy
            } else {
                copy.absolute().w_full()
            };
            copy.child(text.to_owned())
        }))
        .into_any_element()
}

/// Light around the line being sung, `glow` of the way lit.
fn glowing(text: &str, glow: f32, line: AnyElement) -> AnyElement {
    if glow <= 0.01 {
        return line;
    }
    div()
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .text_color(gpui::white().opacity(0.028 * glow))
                .children([3., 6.].into_iter().flat_map(ring).map(|(x, y)| {
                    let copy = div().absolute().w_full().left(px(x)).top(px(y));
                    copy.child(text.to_owned())
                })),
        )
        .child(div().relative().child(line))
        .into_any_element()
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
        id: (&'static str, usize),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let shown = if active { 1. } else { 0. };
        let shown = follow(id, shown, Motion::LyricsLine, window, cx);
        let dot = size * 0.3 * gap.scale(ms, !theme.reduce_motion) as f32;
        div()
            .h(size)
            .flex()
            .items_center()
            .gap(size * 0.18)
            // The row keeps its height, so nothing below it moves when the dots go.
            .opacity(shown)
            .children((0..3).map(|which| {
                div()
                    .size(dot)
                    .rounded_full()
                    .bg(theme.colors.text_primary)
                    .opacity(gap.dot_opacity(which, ms) as f32)
            }))
            .into_any_element()
    }

    fn line(
        &self,
        line: &LyricsLine,
        sung: Option<f64>,
        (shade, radius, glow): (f32, f32, f32),
        theme: &Theme,
    ) -> AnyElement {
        let text = if line.text.trim().is_empty() {
            "♪".to_owned()
        } else {
            line.text.clone()
        };
        let color = theme.colors.text_primary;
        let whole: String = line.words.iter().map(|word| word.text.as_str()).collect();
        let Some(ms) = sung.filter(|_| !line.words.is_empty() && whole == line.text) else {
            return glowing(&text, glow, soft(&text, color, shade, radius));
        };
        let mut highlights = Vec::new();
        let mut at = 0;
        let mut shade = |range: std::ops::Range<usize>, fill: f32| {
            let color = color.opacity(shade * (UNSUNG + fill * (1. - UNSUNG)));
            highlights.push((range, HighlightStyle::color(color)));
        };
        for (word, sweep) in line.words.iter().zip(motion::sweeps(line)) {
            let progress = sweep.progress(ms) as f32;
            if progress <= 0. || progress >= 1. {
                shade(at..at + word.text.len(), progress.clamp(0., 1.));
            } else {
                let count = word.text.chars().count() as f32 + FEATHER - 1.;
                for (index, (start, letter)) in word.text.char_indices().enumerate() {
                    let from = at + start;
                    let fill = ((progress * count - index as f32) / FEATHER).clamp(0., 1.);
                    shade(from..from + letter.len_utf8(), fill);
                }
            }
            at += word.text.len();
        }
        let words = StyledText::new(text.clone()).with_highlights(highlights);
        glowing(&text, glow, words.into_any_element())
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
        let moving = self.moving;
        let mut rows = Vec::with_capacity(count);
        for (index, line) in lines.iter().enumerate() {
            let current = Some(index) == active && !resting;
            let offset = index as isize - active.map_or(-1, |active| active as isize);
            let near = offset.unsigned_abs() <= SOFTENED_ROWS;
            let soften = softened && !current;
            let shade = if synced {
                opacity(offset, idle, soften, resting)
            } else {
                0.85
            };
            let id: ElementId = ("lyric", index).into();
            let (touch, watch) = touched(&id, window, cx);
            let reveal = if can_seek { touch.hover } else { 0. };
            let mut eased = |name: &'static str, to: f32| {
                let id = (name, index);
                follow_after(id, to, Motion::LyricsLine, beat(offset), window, cx)
            };
            let shade = eased("lyric-shade", shade);
            let radius = eased("lyric-blur", blur(offset, idle, soften && near, resting));
            // White light needs something darker than itself to be seen on.
            let lit = current && synced && theme.dark && !theme.increase_contrast;
            let glow = eased("lyric-glow", if lit { 1. } else { 0. });
            let shade = shade + (1. - shade) * reveal;
            let radius = radius * (1. - reveal);
            // Each row below the current one sets off a beat after the one above it.
            let lag = moving.map_or(px(0.), |(from, to, since)| {
                let elapsed = since.elapsed();
                let behind = remaining(elapsed.saturating_sub(beat(offset))) - remaining(elapsed);
                (from - to) * behind
            });
            let words = match motion::empty_line(lines, synced, index) {
                Some(gap) => {
                    let id = ("lyric-rest", index);
                    self.dots(gap, current, size, ms, theme, id, window, cx)
                }
                None => {
                    let sung = (current && !still).then_some(ms);
                    self.line(line, sung, (shade, radius, glow), theme)
                }
            };
            let at = line.at_ms;
            let label = if line.text.trim().is_empty() {
                "Instrumental".to_owned()
            } else {
                line.text.clone()
            };
            let mut row = div()
                .id(id)
                .role(gpui::Role::ListItem)
                .aria_label(label)
                .aria_position_in_set(index + 1)
                .aria_size_of_set(count)
                .aria_selected(current)
                .relative()
                .top(lag)
                .rounded(px(10.))
                .px(px(10.))
                .py(px(6.))
                .mx(px(-10.))
                .my(px(-6.))
                .bg(hover.opacity(reveal))
                .child(watch)
                .child(words);
            if can_seek {
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.follows = true;
                        view.active = None;
                        view.player.update(cx, |player, cx| {
                            player.seek(at.max(0) as f64 / 1000., cx);
                        });
                        cx.notify();
                    }));
            }
            let mut before = None;
            if let Some(first) = introduction.filter(|_| index == 0) {
                let id = ("lyric-introduction", 0);
                let dots = self.dots(first, active.is_none(), size, ms, theme, id, window, cx);
                before = Some(div().pb(gap).child(dots));
            }
            let after = motion::interlude_after(lines, synced, index).map(|rest| {
                let shown = resting && Some(index) == active;
                let id = ("lyric-interlude", index);
                let dots = self.dots(rest, shown, size, ms, theme, id, window, cx);
                div().pt(gap).child(dots)
            });
            rows.push(
                div()
                    .flex_none()
                    .pb(gap)
                    .children(before)
                    .child(row)
                    .children(after),
            );
        }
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
            .restrict_scroll_to_axis()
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
        let which = match &words {
            Words::Found(_) => "found",
            Words::None => "none",
            Words::Loading => "loading",
            Words::Missing => "missing",
            Words::Failed => "failed",
        };
        let song = self.song.as_deref().unwrap_or_default();
        let arrives = SharedString::from(format!("{which}-{song}"));
        let away = !self.follows && matches!(&words, Words::Found(document) if document.synced);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(theme.colors.text_primary)
            .child(arrive(arrives, px(22.), body).fills())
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
                        .child(arrive(
                            "resume",
                            px(12.),
                            Button::new("resume-lyrics", "Resume Lyrics").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.follow(cx);
                                },
                            )),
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
    fn what_was_sung_is_softer_and_what_is_sung_is_sharp() {
        assert_eq!(blur(0, false, false, false), 0.);
        assert!(blur(-1, false, true, false) > blur(1, false, true, false));
        assert_eq!(blur(2, true, true, false), 0.);
        assert_eq!(blur(-30, false, true, false), MAX_BLUR);
        // Only what is below the current line waits.
        assert_eq!(beat(-3), Duration::ZERO);
        assert_eq!(beat(2), Duration::from_millis(100));
        assert_eq!(beat(60), beat(6));
    }

    #[test]
    fn the_column_settles() {
        assert_eq!(remaining(Duration::ZERO), 1.);
        assert!(remaining(Duration::from_millis(200)) < 0.2);
        assert!(remaining(SETTLES) < 0.001);
    }
}
