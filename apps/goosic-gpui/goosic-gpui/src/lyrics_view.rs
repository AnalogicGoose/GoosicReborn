//! The song's words, following it: the panel beside the page, the full player's column and the
//! mini player's pane (NativeMacLyricsView). The line being sung is lit, word by word when the
//! provider timed the words, and the column keeps it a third of the way down until the listener
//! scrolls away.
//!
//! What is current, when a line rests and where the clock stands between two samples are the
//! shared rules in `lyrics` and `lyrics_motion`; this draws them.

use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui_kit::motion::{arrive, follow, follow_after, touched, Course};
use goosic_gpui_kit::{icon, Button, Icon, IconButton, Motion, Size, Space, TextRole, Theme};
use goosic_protocol::LyricsDocument;
use goosic_shell_support::lyrics::active_line_index;
use goosic_shell_support::lyrics_motion::{self as motion, Interlude};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, FontWeight, Pixels,
    ScrollHandle, SharedString, Subscription, Task, Window,
};

use crate::full_player::{SIDE_BY_SIDE, SWITCH};
use crate::lyric_text::{Column, Look, LyricText};
use crate::player::Player;
use crate::preferences::Preferences;

/// How often a line sung word by word is drawn.
const SWEEP: Duration = Duration::from_millis(16);
/// The same in Performance mode: the light still crosses the line, in half as many steps.
const PLAIN_SWEEP: Duration = Duration::from_millis(33);
/// The softest a line far from the one being sung is drawn, in points.
const MAX_BLUR: f32 = 3.;
/// Lines further away than this are out of sight, and are not worth softening.
const SOFTENED_ROWS: usize = 6;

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

    /// When the column next needs to draw without a fresh player sample.
    fn next_tick(
        &self,
        document: &LyricsDocument,
        now: Instant,
        sweep: Option<Duration>,
    ) -> Option<Duration> {
        if self.frozen || !document.synced {
            return None;
        }
        // A new sample, not another render, extends the clock's one-second horizon.
        let limit = Duration::from_secs_f64(motion::INTERPOLATION_LIMIT_SECONDS);
        let left = limit.saturating_sub(now.saturating_duration_since(self.at));
        if left.is_zero() {
            return None;
        }
        if let Some(frame) = sweep {
            return Some(frame.min(left));
        }

        let ms = self.seconds(now) * 1000.;
        let next = motion::upcoming_changes(&document.lines, true, ms.round() as i64, self.rate)
            .into_iter()
            .next()?;
        let last = (self.seconds(self.at + limit) * 1000.).round() as i64;
        if next > last {
            return None;
        }
        // Lyric timestamps are media time. A clock slewing toward its last sample needs
        // a correspondingly shorter or longer wall timer.
        let wait = Duration::from_secs_f64((next as f64 - ms) / (1000. * self.rate));
        Some(wait.max(Duration::from_millis(1)).min(left))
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

    /// Waits where the song is while an advertisement plays, whose samples carry its own time.
    fn hold(&mut self, now: Instant) {
        self.hear(self.seconds(now), false, now);
    }
}

/// Everything a row's height depends on.
struct Measure {
    document: Rc<LyricsDocument>,
    size: Pixels,
    /// The column's width in the last frame, and the window's in this one.
    widths: (Pixels, Pixels),
}

impl Measure {
    fn holds_for(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.document, &other.document)
            && self.size == other.size
            && self.widths == other.widths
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
    /// Interaction identity for the document painted here, independent of its animation.
    seek_document: Option<Weak<LyricsDocument>>,
    seek_revision: u64,
    follows: bool,
    active: Option<usize>,
    /// The column on its way to another place, and since when.
    moving: Option<Course>,
    /// What the heights of the rows held by `scroll` were measured for.
    measured: Option<Measure>,
    /// Rows are measured at the new text size before a followed line is anchored again.
    reanchor_after_resize: bool,
    /// The listener chose to be where the song is, and is taken there.
    returns: bool,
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

/// The last row uses the greatest beat delay; rows above the active one do not wait.
fn final_beat(count: usize, active: Option<usize>) -> Duration {
    beat(count.saturating_sub(active.map_or(0, |index| index + 1)) as isize)
}

/// Whether even the row that sets off last, `delay` behind the column, is within half a device pixel
/// of its place and is staying there. Drawing any longer shows nothing.
fn at_rest(going: &Course, now: Instant, delay: Duration, scale: f32) -> bool {
    let last = now.checked_sub(delay).unwrap_or(now);
    going.rests(last, 0.5 / scale)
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
            let now = Instant::now();
            if player.progress.is_some_and(|last| last.advertisement) {
                view.clock.hold(now);
            } else {
                let running = player.is_playing() && !player.is_loading();
                view.clock.hear(player.position(), running, now);
            }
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
            seek_document: None,
            seek_revision: 0,
            follows: true,
            active: None,
            moving: None,
            measured: None,
            reanchor_after_resize: false,
            returns: false,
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

    /// Follows the song again from where the column is, for when a line is chosen in it. The column
    /// glides there.
    fn come_back(&mut self) {
        self.follows = true;
        self.returns = true;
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
            // The next line may come before the last one has settled.
            let now = Instant::now();
            let here = Course::resting(from.into());
            let mut going = self.moving.unwrap_or(here);
            going.turn(to.into(), Motion::LyricsLine, Duration::ZERO, now);
            self.moving = Some(going);
        } else {
            self.moving = None;
            self.scroll.set_offset(gpui::point(px(0.), to));
        }
    }

    fn step(&mut self, delay: Duration, reduce_motion: bool, window: &Window) {
        let Some(going) = self.moving else {
            return;
        };
        let now = Instant::now();
        let at = if reduce_motion || at_rest(&going, now, delay, window.scale_factor()) {
            self.moving = None;
            going.to()
        } else {
            window.request_animation_frame();
            going.at(now).0
        };
        self.scroll.set_offset(gpui::point(px(0.), px(at)));
    }

    /// Whether a line is close enough to what is seen for its motion to matter. The others keep
    /// their place in the column and are drawn at rest, which nobody sees.
    fn is_near(&self, line: usize) -> bool {
        let view = self.scroll.bounds();
        let Some(row) = self.scroll.bounds_for_item(line) else {
            return true;
        };
        let top = row.top() + self.scroll.offset().y;
        let ahead = view.size.height;
        top < view.bottom() + ahead && top + row.size.height > view.top() - ahead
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

    /// The queue may already have moved on while either the old document or the old
    /// playable lease is still presented. A line must belong to both, right now.
    fn can_seek_document(&self, document: &Rc<LyricsDocument>, cx: &App) -> bool {
        let state = self.state.read(cx);
        let player = self.player.read(cx);
        let Some(track) = state.current_track() else {
            return false;
        };
        document.synced
            && !state.changing_account()
            && state.lyrics.video_id.as_deref() == Some(track.video_id.as_str())
            && player.song.as_ref().map(|song| song.video_id.as_str())
                == Some(track.video_id.as_str())
            && matches!(&state.lyrics.words, Words::Found(current) if Rc::ptr_eq(current, document))
            && player.can_seek()
    }

    fn column(
        &mut self,
        document: &Rc<LyricsDocument>,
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
        let size = px(Preferences::get(cx)
            .lyric_text_size
            .points(self.immersive, window.viewport_size().height.into()));
        let resized = self.measured.as_ref().is_some_and(|last| last.size != size);
        let recenter = std::mem::replace(&mut self.reanchor_after_resize, resized);
        if resized {
            // The scroll handle still has the old rows. Drop any old motion and let the
            // measurement pass below request a frame before consulting the new geometry.
            self.moving = None;
        }
        let returns = std::mem::take(&mut self.returns);
        let elsewhere = active != self.active || recenter || returns;
        if !resized && synced && self.follows && elsewhere {
            let jump = self.active.is_none() || recenter || theme.reduce_motion;
            self.active = active;
            self.scroll_to(active.unwrap_or(0), !jump, window);
        }
        self.step(final_beat(lines.len(), active), theme.reduce_motion, window);

        let introduction = motion::introduction(lines, synced);
        let can_seek = self.can_seek_document(document, cx);
        let still = theme.reduce_motion;
        let sweeping = active.is_some_and(|index| !lines[index].words.is_empty()) && !resting;
        let interlude = (active.is_none() && introduction.is_some())
            || active.is_some_and(|index| {
                resting && motion::interlude_after(lines, synced, index).is_some()
                    || motion::empty_line(lines, synced, index).is_some()
            });
        let sweep = ((sweeping || interlude) && !still).then_some(if theme.performance {
            PLAIN_SWEEP
        } else {
            SWEEP
        });
        self.tick = self.clock.next_tick(document, now, sweep).map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
        });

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
        // Softening and light are many copies of each letter, which Performance mode goes without.
        let effects = !theme.increase_contrast && !theme.performance;
        let softened = synced && self.follows && !theme.increase_contrast;
        let count = lines.len();
        let hover = theme.colors.fill_hover;
        let moving = self.moving;
        // The column fades towards its ends rather than stopping at them.
        let edges = (synced && !theme.increase_contrast).then(|| Column {
            bounds: self.scroll.bounds(),
            immersive: self.immersive,
        });
        // A row far from what is seen is an empty one of the height it was last given, unless
        // something that heights depend on has changed: then every row is laid out, and once more
        // in the next frame, which knows the column's new width. A screen reader is told of all.
        let measure = Measure {
            document: document.clone(),
            size,
            widths: (
                self.scroll.bounds().size.width,
                window.viewport_size().width,
            ),
        };
        let known = (self.measured.as_ref()).is_some_and(|last| last.holds_for(&measure));
        if !known {
            self.measured = Some(measure);
            window.request_animation_frame();
        }
        let spared = known && !window.is_a11y_active();
        let mut rows = Vec::with_capacity(count);
        let seek_revision = self.seek_revision;
        let row_key = SharedString::from(format!("lyric-document-{seek_revision}"));
        for (index, line) in lines.iter().enumerate() {
            let seen = self.is_near(index);
            if spared && !seen {
                if let Some(row) = self.scroll.bounds_for_item(index) {
                    rows.push(div().flex_none().h(row.size.height));
                    continue;
                }
            }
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
            let (touch, watch) = seen.then(|| touched(&id, window, cx)).unzip();
            let reveal = touch.filter(|_| can_seek).map_or(0., |touch| touch.hover);
            let mut eased = |name: &'static str, to: f32| {
                let id = (name, index);
                if seen {
                    follow_after(id, to, Motion::LyricsLine, beat(offset), window, cx)
                } else {
                    to
                }
            };
            let shade = eased("lyric-shade", shade);
            let radius = eased(
                "lyric-blur",
                blur(offset, idle, soften && near && effects, resting),
            );
            // White light needs something darker than itself to be seen on.
            let lit = current && synced && theme.dark && effects;
            let glow = eased("lyric-glow", if lit { 1. } else { 0. });
            let swept = current
                && self.follows
                && !still
                && !theme.increase_contrast
                && !line.words.is_empty();
            let level = eased("lyric-level", if swept { 1. } else { 0. });
            let shade = shade + (1. - shade) * reveal;
            let radius = radius * (1. - reveal);
            // Each row below the current one sets off a beat after the one above it.
            let lag = moving.map_or(px(0.), |going| {
                let then = now.checked_sub(beat(offset)).unwrap_or(now);
                px(going.at(then).0 - going.at(now).0)
            });
            let words = match motion::empty_line(lines, synced, index) {
                Some(gap) => {
                    let id = ("lyric-rest", index);
                    self.dots(gap, current, size, ms, theme, id, window, cx)
                }
                None => {
                    let look = Look {
                        color: theme.colors.text_primary,
                        shade,
                        blur: radius,
                        glow,
                        level,
                        position_ms: ms,
                    };
                    LyricText::new(line, look, edges).into_any_element()
                }
            };
            let at = line.at_ms;
            let label = if line.text.trim().is_empty() {
                "Instrumental".to_owned()
            } else {
                line.text.clone()
            };
            let mut row = div()
                .id(ElementId::NamedInteger(row_key.clone(), index as u64))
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
                .children(watch)
                .child(words);
            if can_seek {
                let document = document.clone();
                row = row
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if view.seek_revision != seek_revision
                            || !view.can_seek_document(&document, cx)
                        {
                            return;
                        }
                        view.come_back();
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
            // A column keeps the row's negative margin inside the box. Outside it the box would stand
            // higher than an empty one does in its place.
            rows.push(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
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
            .font_family(if size >= px(24.) {
                goosic_gpui_kit::display_font()
            } else {
                goosic_gpui_kit::ui_font()
            })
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
        // The enclosing pane already keeps clear of the playback controls. A
        // fixed bottom inset moved the empty state into the mini player's header
        // at short heights, including on a failed lookup with a Retry button.
        div()
            .id("lyrics-message")
            .debug_selector(|| "lyrics-message-viewport".into())
            .role(gpui::Role::Status)
            .aria_label(title)
            .aria_description(detail)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(Space::S)
            .px(Space::XL)
            .child(
                div()
                    .debug_selector(|| "lyrics-message-icon".into())
                    .size(px(36.))
                    .flex_none()
                    .child(
                        icon(Icon::Lyrics)
                            .size(px(36.))
                            .text_color(theme.colors.text_tertiary),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "lyrics-message-title".into())
                    .flex_none()
                    .max_w_full()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(FontWeight::BOLD)
                    .text_center()
                    .child(title),
            )
            .child(
                div()
                    .debug_selector(|| "lyrics-message-detail".into())
                    .flex_none()
                    .max_w_full()
                    .text_size(small.size)
                    .line_height(small.line_height)
                    .text_color(small.color)
                    .text_center()
                    .child(detail),
            )
            .children(action.map(|action| {
                div()
                    .debug_selector(|| "lyrics-message-retry".into())
                    .flex_none()
                    .child(action)
            }))
            .into_any_element()
    }
}

impl Render for LyricsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let state = self.state.read(cx);
        // Whatever shows the words asks for them, so nothing is read for a panel nobody opened.
        if state.lyrics_are_behind() {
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
        let song_changed = self.song != song;
        let document = match &words {
            Words::Found(document) => Some(Rc::downgrade(document)),
            _ => None,
        };
        let same_document = match (&self.seek_document, &document) {
            (Some(old), Some(new)) => Weak::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if song_changed || !same_document {
            self.seek_revision = self.seek_revision.wrapping_add(1);
            self.seek_document = document;
        }
        if song_changed {
            self.song = song;
            self.reanchor_after_resize = false;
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
                Some(retry()),
                &theme,
            ),
            Words::Off => self.message(
                "Lyrics are off",
                "Lyrics are turned off for now.",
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
            Words::Off => "off",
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
            .when(matches!(words, Words::Found(_)), |view| {
                let size = Preferences::get(cx).lyric_text_size;
                let wide = window.viewport_size().width >= SIDE_BY_SIDE;
                let (right, bottom) = match self.immersive {
                    // On a line with the switch in the corner, which is this wide.
                    true if wide => (SWITCH + Space::S, Space::XL + px(3.)),
                    true => (Space::M, Space::M),
                    false => (Space::M, Size::PLAYER_BOTTOM_CLEARANCE),
                };
                view.child(
                    div()
                        .absolute()
                        .right(right)
                        .bottom(bottom)
                        .flex()
                        .items_center()
                        .gap(Space::S)
                        .when(away, |buttons| {
                            buttons.child(arrive(
                                "resume",
                                px(12.),
                                Button::new("resume-lyrics", "Resume Lyrics").on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.come_back();
                                        cx.notify();
                                    }),
                                ),
                            ))
                        })
                        .child(
                            div().debug_selector(|| "lyrics-size".into()).child(
                                IconButton::new(
                                    "lyrics-size",
                                    Icon::TextSize,
                                    format!("Text size: {}", size.label()),
                                )
                                .glyph_size(px(20.))
                                .on_click(|_, _, cx| {
                                    Preferences::change(cx, |kept| {
                                        kept.lyric_text_size = kept.lyric_text_size.next()
                                    });
                                    // The words can be open in more than one window.
                                    cx.refresh_windows();
                                }),
                            ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Progress;

    fn boundary(at_ms: i64) -> LyricsDocument {
        LyricsDocument {
            source: "Fixture".into(),
            synced: true,
            truncated: false,
            lines: vec![goosic_protocol::LyricsLine {
                at_ms,
                end_ms: None,
                text: "Fixture row".into(),
                words: vec![],
            }],
        }
    }

    #[test]
    fn without_fresh_samples_the_column_only_schedules_reachable_changes() {
        let mut clock = Clock::new();
        let start = Instant::now();
        clock.hear(10., true, start);
        let elapsed = |ms| start + Duration::from_millis(ms);
        // The clock ends at 11.000. A line at 11.001 must not wake it every millisecond.
        assert_eq!(clock.next_tick(&boundary(11_001), elapsed(995), None), None);
        assert_eq!(
            clock.next_tick(&boundary(11_000), elapsed(995), None),
            Some(Duration::from_millis(5))
        );
        // A timed-word sweep gets a last frame at the cap, then sleeps until another sample.
        assert_eq!(
            clock.next_tick(&boundary(10_995), elapsed(995), Some(SWEEP)),
            Some(Duration::from_millis(5))
        );
        assert_eq!(
            clock.next_tick(&boundary(10_995), elapsed(1000), Some(SWEEP)),
            None
        );
        clock.hear(11., true, elapsed(1000));
        assert_eq!(
            clock.next_tick(&boundary(11_100), elapsed(1000), None),
            Some(Duration::from_millis(100))
        );
        clock.hear(11., false, elapsed(1020));
        assert_eq!(
            clock.next_tick(&boundary(11_100), elapsed(1021), Some(SWEEP)),
            None
        );
    }

    /// A song with a line at ten seconds and another just past eleven, and its player.
    fn song_with_lyrics(cx: &mut gpui::TestAppContext) -> (Entity<ShellState>, Entity<Player>) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            Preferences::hold(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        state.update(cx, |state, _| {
            let fixture = goosic_shell_support::catalog::Track {
                id: "fixture".into(),
                title: "Fixture".into(),
                subtitle: String::new(),
                artist: String::new(),
                artist_id: None,
                album: String::new(),
                album_id: None,
                duration: String::new(),
                video_id: "fixture".into(),
                explicit: false,
                unavailable: false,
                is_video: false,
                thumbnail: None,
            };
            state.play_from_shelf(fixture);
            let mut document = boundary(10_000);
            document.lines.extend(boundary(11_001).lines);
            state.lyrics.video_id = Some("fixture".into());
            state.lyrics.words = Words::Found(document.into());
        });
        (state, player)
    }

    #[gpui::test]
    fn old_lyric_line_cannot_seek_a_corrected_document_or_another_song(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = song_with_lyrics(cx);
        let song = state.read_with(cx, |state, _| state.current_track().unwrap().clone());
        player.update(cx, |player, cx| {
            player.show(Some(&song), cx);
            player.accept(1, Progress::at("paused", 25.), cx);
        });
        assert!(player.read_with(cx, |player, _| player.can_seek()));
        let original = Rc::new(boundary(10_000));
        let mut revised = boundary(40_000);
        revised.lines[0].text = "Corrected row".into();
        let revised = Rc::new(revised);
        state.update(cx, |state, cx| {
            state.lyrics.words = Words::Found(original.clone());
            cx.notify();
        });
        let (view, cx) =
            cx.add_window_view(|_, cx| LyricsView::new(state.clone(), player.clone(), false, cx));
        cx.simulate_resize(gpui::size(px(450.), px(520.)));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let node = |label: &str, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| {
                let json = window.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                let id = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .find(|node| {
                        node["aria"]["role"] == "ListItem" && node["aria"]["label"] == label
                    })
                    .expect("rendered lyric line")["accesskit_id"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                accesskit::NodeId(id)
            })
        };
        let activate = |id, cx: &mut gpui::VisualTestContext| {
            cx.simulate_accessibility_action(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id,
                data: None,
            });
            cx.run_until_parked();
        };
        let position =
            |cx: &mut gpui::VisualTestContext| player.read_with(cx, |player, _| player.position());
        assert!(view.read_with(cx, |view, cx| view.can_seek_document(&original, cx)));
        let stale = node("Fixture row", cx);
        state.update(cx, |state, cx| {
            state.lyrics.words = Words::Found(revised.clone());
            cx.notify();
        });
        cx.run_until_parked();
        let corrected = node("Corrected row", cx);
        assert_ne!(stale, corrected);
        activate(stale, cx);
        assert_eq!(position(cx), 25.);

        // Before any repaint, the queue can have moved on from the displayed document.
        let mut another = song.clone();
        another.id = "another".into();
        another.video_id = "another".into();
        state.update(cx, |state, _| state.play_from_shelf(another));
        assert_eq!(
            state.read_with(cx, |state, _| state
                .current_track()
                .unwrap()
                .video_id
                .clone()),
            "another"
        );
        assert!(!view.read_with(cx, |view, cx| view.can_seek_document(&revised, cx)));
        activate(corrected, cx);
        assert_eq!(position(cx), 25.);

        // Restore a matching song and document; current lines must still seek normally.
        state.update(cx, |state, cx| {
            state.play_from_shelf(song.clone());
            state.lyrics.video_id = Some(song.video_id.clone());
            state.lyrics.words = Words::Found(revised.clone());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(view.read_with(cx, |view, cx| view.can_seek_document(&revised, cx)));
        let live = node("Corrected row", cx);
        activate(live, cx);
        assert_eq!(position(cx), 40.);

        // A quiet account switch begins before the current document or player lease
        // disappear. No line from the departing account can seek during this interval.
        state.update(cx, |state, _| {
            state.accounts = Some(goosic_protocol::AccountsSnapshot::default());
            state.accounts_failed = false;
            assert!(state.switch_account(Some("synthetic-next".into())).is_ok());
            assert!(state.changing_account());
        });
        assert!(!view.read_with(cx, |view, cx| view.can_seek_document(&revised, cx)));
        activate(live, cx);
        assert_eq!(position(cx), 40.);
    }

    #[gpui::test]
    fn lyrics_wait_for_the_song_while_an_advertisement_plays(cx: &mut gpui::TestAppContext) {
        let (state, player) = song_with_lyrics(cx);
        let heard = player.clone();
        let (view, cx) = cx.add_window_view(|_, cx| LyricsView::new(state, player, false, cx));
        let mut report = |position, advertisement| {
            heard.update(cx, |player, cx| {
                let mut progress = Progress::at("playing", position);
                progress.advertisement = advertisement;
                player.progress = Some(progress);
                cx.notify();
            });
            cx.run_until_parked();
            view.read_with(cx, |view, _| {
                (view.clock.from, view.clock.frozen, view.active)
            })
        };
        // The advertisement passes the first line's time before the song has begun.
        for position in [0.5, 10.5, 12.] {
            assert_eq!(report(position, true), (0., true, None));
        }
        assert_eq!(report(0.5, false).2, None);
        assert_eq!(report(10., false).2, Some(0));
        // One in the middle leaves the words where the song stopped.
        let (at, frozen, active) = report(2., true);
        assert!(at >= 10. && frozen && active == Some(0));
        assert_eq!(report(3., true), (at, true, Some(0)));
    }

    #[gpui::test]
    fn stalled_lyrics_stay_on_the_last_reachable_row_without_a_timer(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = song_with_lyrics(cx);
        let (view, cx) = cx.add_window_view(|_, cx| LyricsView::new(state, player, false, cx));
        view.update(cx, |view, cx| {
            // One second of clock motion is allowed; the second row is one millisecond beyond it.
            view.clock
                .hear(10., true, Instant::now() - Duration::from_secs(3));
            cx.notify();
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.active, Some(0));
            assert!(
                view.tick.is_none(),
                "no wall-clock timer can reach the second row"
            );
        });
        // While paused on a line, resize all the real measured rows; no clock tick or
        // new player event is needed. Do not resume following if the listener was exploring.
        let queue = view.read_with(cx, |v, cx| v.state.read(cx).queue());
        for (size, points, following) in [
            (crate::lyric_text_size::LyricTextSize::Large, 30., true),
            (
                crate::lyric_text_size::LyricTextSize::ExtraLarge,
                35.,
                false,
            ),
        ] {
            if !following {
                view.update(cx, |v, cx| {
                    v.follows = false;
                    cx.notify();
                });
            }
            cx.update(|_, cx| {
                Preferences::change(cx, |p| p.lyric_text_size = size);
                cx.refresh_windows();
            });
            cx.run_until_parked();
            view.read_with(cx, |v, cx| {
                assert_eq!(v.measured.as_ref().unwrap().size, px(points));
                assert_eq!(v.follows, following);
                assert_eq!(v.active, Some(0));
                assert_eq!(v.state.read(cx).queue(), queue);
            });
        }
        // The button in the lyrics goes round the sizes, from the largest back to the first.
        for points in [25., 30.] {
            let at = cx.debug_bounds("lyrics-size").expect("beside the words");
            cx.simulate_click(at.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            view.read_with(cx, |v, _| {
                assert_eq!(v.measured.as_ref().unwrap().size, px(points));
                assert!(!v.follows, "the size does not move what is being read");
            });
        }
    }

    /// Sixty lines five seconds apart, with the song at `seconds`, in a view that moves.
    fn long_song(
        seconds: f64,
        cx: &mut gpui::TestAppContext,
    ) -> (Entity<LyricsView>, &mut gpui::VisualTestContext) {
        let (state, player) = song_with_lyrics(cx);
        cx.update(|cx| cx.global_mut::<Theme>().reduce_motion = false);
        state.update(cx, |state, _| {
            let mut document = boundary(0);
            document.lines = (0..60)
                .flat_map(|line| boundary(line * 5_000).lines)
                .collect();
            state.lyrics.words = Words::Found(document.into());
        });
        let (view, cx) = cx.add_window_view(|_, cx| LyricsView::new(state, player, true, cx));
        view.update(cx, |view, cx| {
            view.clock.hear(seconds, false, Instant::now());
            cx.notify();
        });
        cx.run_until_parked();
        (view, cx)
    }

    /// A line out of sight is drawn as an empty box. When that took another place than the line, one
    /// at the edge of what is drawn moved the column, which made it a line again, and so on: the
    /// words shook for as long as it lay there.
    #[gpui::test]
    fn a_line_out_of_sight_takes_the_place_it_has_in_sight(cx: &mut gpui::TestAppContext) {
        let (view, cx) = long_song(150., cx);
        // The first frames give every line its height, and the boxes come after them.
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
        let (near, tops) = view.read_with(cx, |view, _| {
            let top = |line| view.scroll.bounds_for_item(line).unwrap().top();
            let near: Vec<_> = (0..60).map(|line| view.is_near(line)).collect();
            (near, (0..60).map(top).collect::<Vec<_>>())
        });
        assert!(near.contains(&true) && near.contains(&false));
        let every = tops[1] - tops[0];
        for (line, at) in tops.windows(2).enumerate() {
            let apart = at[1] - at[0];
            assert!(
                (apart - every).abs() < px(0.6),
                "{line}: {apart:?} {every:?}"
            );
        }
    }

    #[gpui::test]
    fn the_words_keep_still_wherever_the_column_stops(cx: &mut gpui::TestAppContext) {
        let (view, cx) = long_song(150., cx);
        let mut frame = |away: Option<f32>| {
            view.update(cx, |view, _| {
                if let Some(away) = away {
                    view.follows = false;
                    view.scroll
                        .set_offset(gpui::point(px(0.), px(-2500. - away)));
                }
            });
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            // Within the column, which slides into place when it first appears.
            view.read_with(cx, |view, _| {
                view.scroll.bounds_for_item(30).unwrap().top() - view.scroll.bounds().top()
            })
        };
        for away in 0..110 {
            frame(Some(away as f32));
            let stops = [frame(None), frame(None), frame(None)];
            let shakes = stops.windows(2).any(|at| (at[1] - at[0]).abs() > px(2.));
            assert!(!shakes, "{away}: {stops:?}");
        }
    }

    #[gpui::test]
    fn the_column_glides_to_a_line_that_is_chosen(cx: &mut gpui::TestAppContext) {
        let (view, cx) = long_song(150., cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.active, Some(30));
            assert!(view.moving.is_none(), "it opens where the song is");
        });
        // Scrolled away, then back to the line that is sung, and on to another.
        for (away, seconds, line) in [(200., 150., 30), (0., 160., 32)] {
            let from = view.update(cx, |view, cx| {
                let at = view.scroll.offset().y + px(away);
                view.scroll.set_offset(gpui::point(px(0.), at));
                view.clock.hear(seconds, false, Instant::now());
                view.moving = None;
                view.come_back();
                cx.notify();
                at
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            view.read_with(cx, |view, _| {
                assert_eq!((view.active, view.follows), (Some(line), true));
                assert!(view.moving.is_some());
                assert!(
                    (view.scroll.offset().y - from).abs() < px(60.),
                    "it does not jump"
                );
            });
        }
    }

    #[test]
    fn a_line_or_rest_uses_the_slewing_clocks_wall_time() {
        let start = Instant::now();
        let mut clock = Clock::new();
        clock.hear(10., true, start);
        for (rate, boundary_ms) in [(0.85, 10_850), (1.15, 11_150)] {
            clock.rate = rate;
            assert_eq!(
                clock.next_tick(&boundary(boundary_ms), start, None),
                Some(Duration::from_secs(1))
            );
        }
    }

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
    fn the_column_stops_at_visual_rest_instead_of_running_for_a_fixed_second() {
        let start = Instant::now();
        let going = |way: f32| {
            let mut going = Course::resting(way);
            going.turn(0., Motion::LyricsLine, Duration::ZERO, start);
            going
        };
        let then = start + Duration::from_millis(500);
        assert!(at_rest(&going(10.), then, Duration::ZERO, 1.));
        assert!(!at_rest(&going(-1000.), then, Duration::ZERO, 1.));
        assert!(at_rest(&going(0.4), start, Duration::ZERO, 1.));
        assert!(!at_rest(&going(0.4), start, Duration::ZERO, 2.));
        // One that is passing through its place is not at rest there.
        let mut turned = going(1000.);
        let middle = start + Duration::from_millis(100);
        turned.turn(
            turned.at(middle).0,
            Motion::LyricsLine,
            Duration::ZERO,
            middle,
        );
        assert!(!at_rest(&turned, middle, Duration::ZERO, 1.));
    }

    #[test]
    fn the_last_staggered_row_decides_when_scroll_motion_can_rest() {
        let delay = final_beat(20, Some(0));
        assert_eq!(delay, beat(6));
        assert_eq!(final_beat(2, Some(1)), Duration::ZERO);
        assert_eq!(final_beat(2, None), beat(2));
        let start = Instant::now();
        let mut going = Course::resting(10.);
        going.turn(0., Motion::LyricsLine, Duration::ZERO, start);
        let settled = start + Duration::from_millis(500);
        assert!(at_rest(&going, settled, Duration::ZERO, 1.));
        assert!(!at_rest(&going, start + delay / 2, delay, 1.));
        assert!(at_rest(&going, settled + delay, delay, 1.));
    }

    #[gpui::test]
    fn reduce_motion_settles_a_scroll_already_in_flight(cx: &mut gpui::TestAppContext) {
        let (state, player) = song_with_lyrics(cx);
        let (view, cx) = cx.add_window_view(|_, cx| LyricsView::new(state, player, false, cx));
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            let mut going = Course::resting(-1000.);
            going.turn(0., Motion::LyricsLine, Duration::ZERO, Instant::now());
            view.moving = Some(going);
            cx.notify();
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(view.moving.is_none()));
    }
}
