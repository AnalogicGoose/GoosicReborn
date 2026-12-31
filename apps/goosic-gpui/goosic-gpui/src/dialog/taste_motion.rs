//! How the Taste Card moves: its colours open and turn, and its picks rise, trade places and
//! slide, on the card and in the list beside it. What moves is kept here with where it is going,
//! and every change turns from where things are at that moment, so changes made quickly neither
//! jump nor wait for one another.
use super::poster::{Paint, Scene, Strip};
use goosic_gpui_kit::{motion::Course, Motion};
use goosic_shell_support::taste_card::FILLED_TO;
use gpui::RenderImage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How far a pick rises into place in the list, and on the card in the card's own measures.
pub(super) const LIST_RISE: f32 = 12.;
pub(super) const CARD_RISE: f32 = 64.;
/// The colours lead, and then the picks follow one another.
const LEAD: Duration = Duration::from_millis(420);
const STEP: Duration = Duration::from_millis(75);
/// What takes a pick's place comes once the other has begun to go.
const TRADE: Duration = Duration::from_millis(100);

/// After a change the colours stir, and lie still again after this long.
const STIRS: Duration = Duration::from_millis(900);
const CALMS: Duration = Duration::from_millis(5600);
/// One light passes the empty sheet in this long, and then there is a pause.
const PASSES: Duration = Duration::from_millis(3000);
const PAUSES: Duration = Duration::from_millis(900);

/// How often the light and the stirring colours are drawn. Both are soft and slow, and each frame
/// draws the whole window again, so there are no more of them than can be told apart.
pub(super) const LIGHT_FRAME: Duration = Duration::from_millis(45);
pub(super) const STIR_FRAME: Duration = Duration::from_millis(66);

/// When the pick at this place comes, from when the card was filled.
pub(super) fn turn_to_come(place: usize) -> Duration {
    LEAD + STEP * place as u32
}

/// How long the pick at this place still has to wait at `now`: its turn while the card is being
/// filled, and otherwise just long enough to let what was there go.
pub(super) fn wait(filled: Option<Instant>, place: usize, now: Instant) -> Duration {
    let turn = filled.map(|filled| (filled + turn_to_come(place)).saturating_duration_since(now));
    turn.unwrap_or_default().max(TRADE)
}

/// Picks rise all the way only while the card is being filled. Later there are others under them.
pub(super) fn rise(whole: f32, filled: Option<Instant>, now: Instant) -> f32 {
    match filled {
        Some(filled) if now < filled + turn_to_come(FILLED_TO) => whole,
        _ => whole / 2.,
    }
}

/// How far along the light on the empty sheet is, or nothing during the pause.
pub(super) fn passing(since: Duration) -> Option<f32> {
    let round = (PASSES + PAUSES).as_secs_f32();
    let part = since.as_secs_f32() % round / PASSES.as_secs_f32();
    (part < 1.).then(|| smooth(part))
}

/// How long until another light comes, during the pause.
pub(super) fn next_pass(since: Duration) -> Duration {
    let round = (PASSES + PAUSES).as_secs_f32();
    Duration::from_secs_f32(round - since.as_secs_f32() % round)
}

fn smooth(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

// ── The picks ───────────────────────────────────────────────────────────────────────────────

/// What a part of the card or of the list shows.
pub(super) trait Words {
    /// Whether this can take the other's place unseen. Otherwise one gives way to the other.
    fn like(&self, old: &Self) -> bool;
    /// It takes the place of the same words, which may have been moving.
    fn follows(&mut self, _old: &Self, _now: Instant) {}
}

/// A pick, or something else with a place of its own among the picks.
pub(super) struct Part<T> {
    key: String,
    pub(super) what: T,
    at: Course,
    shown: Course,
    lift: Course,
    /// What stands beside the words, which stays when others take their place.
    beside: Course,
    leaving: bool,
}

/// Where a part is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    /// Its place, in whatever its places are measured in.
    pub(super) at: f32,
    pub(super) shown: f32,
    /// How far under its place it still is, or over it as it goes.
    pub(super) lift: f32,
    pub(super) beside: f32,
}

impl<T> Part<T> {
    pub(super) fn pose(&self, now: Instant) -> Pose {
        Pose {
            at: self.at.at(now).0,
            shown: self.shown.at(now).0,
            lift: self.lift.at(now).0,
            beside: self.beside.at(now).0,
        }
    }

    fn courses(&mut self) -> [&mut Course; 4] {
        [
            &mut self.at,
            &mut self.shown,
            &mut self.lift,
            &mut self.beside,
        ]
    }

    fn leave(&mut self, rise: f32, now: Instant) {
        self.leaving = true;
        self.shown.turn(0., Motion::Symbol, Duration::ZERO, now);
        self.beside.turn(0., Motion::Symbol, Duration::ZERO, now);
        self.lift
            .turn(-rise / 2., Motion::Symbol, Duration::ZERO, now);
    }
}

/// The parts that are there, in order, and those still on their way out.
pub(super) struct Parts<T> {
    here: Vec<Part<T>>,
    gone: Vec<Part<T>>,
    /// How far a new one rises.
    pub(super) rise: f32,
}

impl<T: Words> Parts<T> {
    pub(super) fn new(rise: f32) -> Self {
        Self {
            here: Vec::new(),
            gone: Vec::new(),
            rise,
        }
    }

    /// Those that stay, in order.
    pub(super) fn here(&self) -> &[Part<T>] {
        &self.here
    }

    pub(super) fn here_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.here.iter_mut().map(|part| &mut part.what)
    }

    /// All of them, for whatever they hold to be let go.
    pub(super) fn into_all(self) -> Vec<T> {
        let all = self.here.into_iter().chain(self.gone);
        all.map(|part| part.what).collect()
    }

    /// Those on their way out, which lie under the others.
    pub(super) fn gone(&self) -> &[Part<T>] {
        &self.gone
    }

    /// These are the parts now, each with its key and its place. One that was there moves there,
    /// even if it was leaving; a new one rises after `wait`, and the rest leave. Gives back what
    /// is no longer drawn.
    pub(super) fn arrange(
        &mut self,
        next: Vec<(String, T, f32)>,
        wait: impl Fn(usize) -> Duration,
        now: Instant,
    ) -> Vec<T> {
        let mut before: Vec<_> = self.here.drain(..).chain(self.gone.drain(..)).collect();
        let mut replaced = Vec::new();
        for (place, (key, mut what, at)) in next.into_iter().enumerate() {
            let same = |old: &Part<T>| old.key == key && what.like(&old.what);
            if let Some(found) = before.iter().position(same) {
                let mut part = before.remove(found);
                what.follows(&part.what, now);
                replaced.push(std::mem::replace(&mut part.what, what));
                part.leaving = false;
                part.at.turn(at, Motion::Settle, Duration::ZERO, now);
                for course in [&mut part.shown, &mut part.beside] {
                    course.turn(1., Motion::Settle, Duration::ZERO, now);
                }
                part.lift.turn(0., Motion::Settle, Duration::ZERO, now);
                self.here.push(part);
                continue;
            }
            // The same pick in other words, or set on other lines: they cross on the way.
            let other = before.iter_mut().find(|old| old.key == key);
            let (from, lift, wait) = match other {
                Some(old) => {
                    let from = old.at.at(now).0;
                    old.at.turn(at, Motion::Settle, Duration::ZERO, now);
                    old.lift = Course::resting(old.lift.at(now).0);
                    (from, 0., Duration::ZERO)
                }
                None => (at, self.rise, wait(place)),
            };
            let seat = |old: &&Part<T>| !old.leaving && old.at.to() == at;
            let beside = before.iter().find(seat).map(|old| old.beside);
            let mut part = Part {
                key,
                what,
                at: Course::resting(from),
                shown: Course::resting(0.),
                lift: Course::resting(lift),
                beside: beside.unwrap_or(Course::resting(0.)),
                leaving: false,
            };
            part.at.turn(at, Motion::Settle, Duration::ZERO, now);
            part.shown.turn(1., Motion::Settle, wait, now);
            part.beside.turn(1., Motion::Settle, wait, now);
            part.lift.turn(0., Motion::Settle, wait, now);
            self.here.push(part);
        }
        for mut part in before {
            if !part.leaving {
                part.leave(self.rise, now);
            }
            self.gone.push(part);
        }
        replaced.extend(self.sweep(now));
        replaced
    }

    /// Those not kept begin to leave, before what takes their place is ready.
    pub(super) fn keep(&mut self, kept: impl Fn(&str) -> bool, now: Instant) {
        let (here, mut going) = std::mem::take(&mut self.here)
            .into_iter()
            .partition(|part| kept(&part.key));
        self.here = here;
        for part in &mut going {
            part.leave(self.rise, now);
        }
        self.gone.append(&mut going);
    }

    /// Everything is where it is going at once.
    pub(super) fn settle(&mut self) -> Vec<T> {
        for course in self.here.iter_mut().flat_map(Part::courses) {
            *course = Course::resting(course.to());
        }
        self.gone.drain(..).map(|part| part.what).collect()
    }

    /// Takes out what can no longer be seen.
    pub(super) fn sweep(&mut self, now: Instant) -> Vec<T> {
        let (gone, out): (Vec<_>, Vec<_>) = std::mem::take(&mut self.gone)
            .into_iter()
            .partition(|part| part.shown.at(now).0 > 0.);
        self.gone = gone;
        out.into_iter().map(|part| part.what).collect()
    }

    pub(super) fn moves(&self, now: Instant) -> bool {
        let still = |part: &Part<T>| {
            [part.at, part.shown, part.lift, part.beside]
                .iter()
                .all(|course| course.at(now).1)
        };
        !self.gone.is_empty() || !self.here.iter().all(still)
    }
}

/// A strip of the card, whose words may still be on their way from one size to another.
pub(super) struct Cut {
    pub(super) strip: Strip,
    size: Course,
}

impl Cut {
    pub(super) fn new(strip: Strip) -> Self {
        let size = Course::resting(strip.font);
        Self { strip, size }
    }

    /// How large it is drawn, beside how large it was made.
    pub(super) fn scale(&self, now: Instant) -> f32 {
        self.size.at(now).0 / self.strip.font
    }

    pub(super) fn moves(&self, now: Instant) -> bool {
        !self.size.at(now).1
    }

    pub(super) fn settle(&mut self) {
        self.size = Course::resting(self.strip.font);
    }
}

impl Words for Cut {
    fn like(&self, old: &Self) -> bool {
        self.strip.lines == old.strip.lines
    }

    fn follows(&mut self, old: &Self, now: Instant) {
        self.size = old.size;
        self.size
            .turn(self.strip.font, Motion::Settle, Duration::ZERO, now);
    }
}

// ── The colours ─────────────────────────────────────────────────────────────────────────────

/// The colours of the card, which turn from one card's to the next's.
pub(super) struct Colours {
    from: [Paint; 4],
    to: [Paint; 4],
    turned: Course,
    open: Course,
    /// When they were last stirred, and how much they still were then.
    stirred: Option<(Instant, f32)>,
    /// What their slow round is counted from, so that a second stir goes on from the first.
    began: Instant,
}

impl Colours {
    /// Colours that have yet to open.
    pub(super) fn new(paints: [Paint; 4], now: Instant) -> Self {
        Self {
            from: paints,
            to: paints,
            turned: Course::resting(1.),
            open: Course::resting(0.),
            stirred: None,
            began: now,
        }
    }

    fn paints(&self, now: Instant) -> [Paint; 4] {
        let (part, turned) = self.turned.at(now);
        if turned {
            return self.to;
        }
        std::array::from_fn(|at| {
            std::array::from_fn(|tone| {
                let (from, to) = (self.from[at][tone], self.to[at][tone]);
                from + (to - from) * part
            })
        })
    }

    /// Opens on these colours, or turns to them, and is stirred by it unless that is left out.
    pub(super) fn turn(&mut self, paints: [Paint; 4], stirs: bool, now: Instant) {
        if self.to != paints {
            self.from = self.paints(now);
            self.to = paints;
            self.turned = Course::resting(0.);
            self.turned.turn(1., Motion::Backdrop, Duration::ZERO, now);
        }
        self.open.turn(1., Motion::Bloom, Duration::ZERO, now);
        if stirs {
            self.stirred = Some((now, self.stir(now)));
        }
    }

    /// The last pick is gone, and the colours with it.
    pub(super) fn close(&mut self, now: Instant) {
        self.open.turn(0., Motion::Backdrop, Duration::ZERO, now);
    }

    pub(super) fn settle(&mut self) {
        for course in [&mut self.turned, &mut self.open] {
            *course = Course::resting(course.to());
        }
        self.stirred = None;
    }

    /// How far they are from lying still, from 0 to 1.
    fn stir(&self, now: Instant) -> f32 {
        let Some((at, from)) = self.stirred else {
            return 0.;
        };
        let since = now.saturating_duration_since(at);
        if since < STIRS {
            let part = since.as_secs_f32() / STIRS.as_secs_f32();
            return from + (1. - from) * smooth(part);
        }
        1. - smooth((since - STIRS).as_secs_f32() / CALMS.as_secs_f32())
    }

    pub(super) fn open(&self, now: Instant) -> f32 {
        self.open.at(now).0
    }

    /// Closed, and not about to open.
    pub(super) fn is_shut(&self, now: Instant) -> bool {
        self.open.to() == 0. && self.open.at(now).1
    }

    /// Opening, closing or turning, which wants every frame.
    pub(super) fn moves(&self, now: Instant) -> bool {
        !(self.turned.at(now).1 && self.open.at(now).1)
    }

    /// Only stirring, which is so slow that fewer do.
    pub(super) fn stirs(&self, now: Instant) -> bool {
        self.stir(now) > 0.
    }

    pub(super) fn scene(&self, now: Instant) -> Scene {
        // Each goes its own slow round, no two in step.
        const ROUNDS: [(f32, f32, f32); 3] = [(7.3, 0.4, 1.), (9.1, 2.3, -1.), (8.2, 4.1, 1.)];
        const AWAY: f32 = 130.;
        const REACH: f32 = 90.;
        let stir = self.stir(now);
        let since = now.saturating_duration_since(self.began).as_secs_f32();
        Scene {
            paints: self.paints(now),
            open: self.open(now),
            sway: ROUNDS.map(|(seconds, start, way)| {
                let (sin, cos) = (start + way * since / seconds * std::f32::consts::TAU).sin_cos();
                (stir * AWAY * cos, stir * AWAY * sin, stir * REACH * sin)
            }),
        }
    }
}

// ── The photograph ──────────────────────────────────────────────────────────────────────────

/// How much nearer a photograph is as it comes. It settles back to the card's own measure.
const NEAR: f32 = 1.07;

struct Shot {
    artist: String,
    top: f32,
    picture: Arc<RenderImage>,
    shown: Course,
    near: Course,
}

/// The card's photograph, and any it is still taking the place of, which lie under it.
#[derive(Default)]
pub(super) struct Photos(Vec<Shot>);

impl Photos {
    /// This is the photograph now, for words that begin at `top`. The same one again is not seen
    /// to come: only what melts under the words is another. Gives back what is no longer drawn.
    pub(super) fn show(
        &mut self,
        artist: &str,
        top: f32,
        picture: Arc<RenderImage>,
        now: Instant,
    ) -> Vec<Arc<RenderImage>> {
        let mut near = Course::resting(NEAR);
        near.turn(1., Motion::Bloom, Duration::ZERO, now);
        if let Some(last) = self.0.last_mut().filter(|last| last.artist == artist) {
            if last.top == top {
                last.shown.turn(1., Motion::Backdrop, Duration::ZERO, now);
                return vec![std::mem::replace(&mut last.picture, picture)];
            }
            near = last.near;
        }
        let mut shown = Course::resting(0.);
        shown.turn(1., Motion::Backdrop, Duration::ZERO, now);
        self.0.push(Shot {
            artist: artist.to_owned(),
            top,
            picture,
            shown,
            near,
        });
        Vec::new()
    }

    /// The card has no photograph now, and its colours come through.
    pub(super) fn leave(&mut self, now: Instant) {
        for shot in &mut self.0 {
            shot.shown.turn(0., Motion::Backdrop, Duration::ZERO, now);
        }
    }

    /// Takes out what is wholly under another, or gone.
    pub(super) fn sweep(&mut self, now: Instant) -> Vec<Arc<RenderImage>> {
        let covers = |shot: &Shot| shot.shown.at(now) == (1., true);
        let over = self.0.iter().rposition(covers).unwrap_or(0);
        let (gone, here): (Vec<_>, Vec<_>) = std::mem::take(&mut self.0)
            .into_iter()
            .enumerate()
            .partition(|(at, shot)| *at < over || shot.shown.at(now) == (0., true));
        self.0 = here.into_iter().map(|(_, shot)| shot).collect();
        gone.into_iter().map(|(_, shot)| shot.picture).collect()
    }

    pub(super) fn settle(&mut self) {
        for shot in &mut self.0 {
            for course in [&mut shot.shown, &mut shot.near] {
                *course = Course::resting(course.to());
            }
        }
    }

    pub(super) fn moves(&self, now: Instant) -> bool {
        let still = |shot: &Shot| shot.shown.at(now).1 && shot.near.at(now).1;
        !self.0.iter().all(still)
    }

    /// Nothing under it can be seen.
    pub(super) fn covers(&self, now: Instant) -> bool {
        self.0.iter().any(|shot| shot.shown.at(now) == (1., true))
    }

    /// Each picture with how much of it is there and how near it is, the lowest first.
    pub(super) fn seen(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (Arc<RenderImage>, f32, f32)> + '_ {
        let one = move |shot: &Shot| {
            let shown = shot.shown.at(now).0.clamp(0., 1.);
            (shot.picture.clone(), shown, shot.near.at(now).0)
        };
        self.0.iter().map(one)
    }

    pub(super) fn into_all(self) -> Vec<Arc<RenderImage>> {
        self.0.into_iter().map(|shot| shot.picture).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Words for &str {
        fn like(&self, old: &Self) -> bool {
            self == old
        }
    }

    const RED: [Paint; 4] = [[200., 0., 0.]; 4];
    const BLUE: [Paint; 4] = [[0., 0., 200.]; 4];

    fn list(names: &[&'static str]) -> Vec<(String, &'static str, f32)> {
        let one = |(at, name): (usize, &&'static str)| (name.to_string(), *name, at as f32);
        names.iter().enumerate().map(one).collect()
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn poses(parts: &Parts<&str>, now: Instant) -> Vec<Pose> {
        parts.here().iter().map(|part| part.pose(now)).collect()
    }

    const RESTS: Pose = Pose {
        at: 0.,
        shown: 1.,
        lift: 0.,
        beside: 1.,
    };

    #[test]
    fn picks_come_one_after_another_and_come_to_rest() {
        let start = Instant::now();
        let mut parts = Parts::new(10.);
        let wait = |place| wait(Some(start), place, start);
        parts.arrange(list(&["a", "b", "c"]), wait, start);
        let shown = |now| {
            poses(&parts, now)
                .iter()
                .map(|p| p.shown)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(start + LEAD), [0., 0., 0.]);
        let later = shown(start + LEAD + ms(150));
        assert!(later[0] > later[1] && later[1] > later[2]);
        assert!(parts.moves(start + ms(500)));
        let end = start + ms(3000);
        assert!(!parts.moves(end));
        assert_eq!(poses(&parts, end)[0], RESTS);
        // One that is ready late does not wait for its turn again.
        assert_eq!(super::wait(Some(start), 0, start + ms(900)), TRADE);
    }

    #[test]
    fn a_swap_moves_only_what_changed() {
        let start = Instant::now();
        let mut parts = Parts::new(10.);
        parts.arrange(list(&["a", "b", "c"]), |_| ms(0), start);
        parts.settle();
        assert!(!parts.moves(start));
        parts.arrange(list(&["a", "x", "c"]), |_| ms(0), start);
        let now = start + ms(60);
        let poses = poses(&parts, now);
        assert_eq!((poses[0].shown, poses[2].lift), (1., 0.));
        assert!(poses[1].lift > 0. && poses[1].shown < 1.);
        // Its buttons stay, for the pointer and the keyboard are on one of them.
        assert_eq!(poses[1].beside, 1.);
        let going = parts.gone()[0].pose(now);
        assert!(going.lift < 0. && going.shown < 1.);
        assert_eq!(parts.sweep(start + ms(1000)), ["b"]);
    }

    #[test]
    fn the_picks_under_one_that_goes_slide_up() {
        let start = Instant::now();
        let mut parts = Parts::new(10.);
        parts.arrange(list(&["a", "b", "c"]), |_| ms(0), start);
        parts.settle();
        parts.arrange(list(&["b", "c"]), |_| ms(0), start);
        assert_eq!(poses(&parts, start)[0].at, 1.);
        let at = poses(&parts, start + ms(120))[0].at;
        assert!(at > 0. && at < 1.);
        assert_eq!(poses(&parts, start + ms(2000))[0], RESTS);
    }

    #[test]
    fn changing_back_and_forth_never_jumps() {
        let start = Instant::now();
        let mut parts = Parts::new(10.);
        parts.arrange(list(&["a"]), |_| ms(0), start);
        parts.settle();
        let mut now = start;
        for step in 0..12 {
            let next = if step % 2 == 0 { "x" } else { "a" };
            let find = |parts: &Parts<&str>, now| {
                let mut all = parts.here().iter().chain(parts.gone());
                all.find(|part| part.what == next).map(|p| p.pose(now))
            };
            now += ms(90);
            let before = find(&parts, now);
            parts.arrange(list(&[next]), |_| ms(0), now);
            if let Some(before) = before {
                let after = find(&parts, now).unwrap();
                for (before, after) in [
                    (before.at, after.at),
                    (before.shown, after.shown),
                    (before.lift, after.lift),
                    (before.beside, after.beside),
                ] {
                    assert!((before - after).abs() < 0.001, "{before} to {after}");
                }
            }
            assert!(parts.here().len() + parts.gone().len() <= 2);
        }
        assert!(!parts.settle().is_empty());
        assert_eq!(poses(&parts, now)[0], RESTS);
    }

    #[test]
    fn what_is_about_to_be_replaced_leaves_at_once() {
        let start = Instant::now();
        let mut parts = Parts::new(10.);
        parts.arrange(list(&["a", "b"]), |_| ms(0), start);
        parts.settle();
        parts.keep(|key| key == "a", start);
        assert_eq!((parts.here().len(), parts.gone().len()), (1, 1));
        assert!(parts.gone()[0].pose(start + ms(100)).shown < 1.);
    }

    #[test]
    fn colours_turn_from_where_they_are_and_lie_still_again() {
        let start = Instant::now();
        let mut colours = Colours::new(RED, start);
        assert_eq!(colours.scene(start).open, 0.);
        colours.turn(RED, true, start);
        let now = start + ms(2000);
        assert!(!colours.moves(now) && colours.stirs(now));
        colours.turn(BLUE, true, now);
        let halfway = now + ms(300);
        let before = colours.scene(halfway);
        assert!(before.paints[0][0] > 0. && before.paints[0][2] > 0.);
        colours.turn(RED, true, halfway);
        assert_eq!(colours.scene(halfway), before);
        let end = halfway + STIRS + CALMS;
        assert!(!colours.moves(end) && !colours.stirs(end));
        let scene = colours.scene(end);
        assert_eq!((scene.paints, scene.open), (RED, 1.));
        assert_eq!(scene.sway, [(0., 0., 0.); 3]);
    }

    #[test]
    fn without_motion_colours_are_where_they_are_going() {
        let start = Instant::now();
        let mut colours = Colours::new(RED, start);
        colours.turn(BLUE, true, start);
        colours.settle();
        assert!(!colours.moves(start) && !colours.stirs(start));
        assert_eq!(colours.scene(start).paints, BLUE);
        colours.close(start);
        colours.settle();
        assert!(colours.is_shut(start));
    }

    #[test]
    fn a_photograph_settles_and_the_next_one_comes_over_it() {
        let picture = || {
            let frame = image::Frame::new(image::RgbaImage::new(1, 1));
            Arc::new(RenderImage::new([frame]))
        };
        let start = Instant::now();
        let mut photos = Photos::default();
        assert!(photos.show("a", 600., picture(), start).is_empty());
        let (_, shown, near) = photos.seen(start).next().unwrap();
        assert_eq!((shown, near), (0., NEAR));
        assert!(photos.moves(start) && !photos.covers(start));
        // Other words under the same photograph do not bring it nearer again.
        let soon = start + ms(500);
        let near = photos.seen(soon).next().unwrap().2;
        photos.show("a", 700., picture(), soon);
        assert_eq!(photos.seen(soon).last().unwrap().2, near);
        let rests = soon + ms(3000);
        assert!(photos.covers(rests) && !photos.moves(rests));
        assert_eq!(photos.sweep(rests).len(), 1);
        // Only the drawing is another.
        assert_eq!(photos.show("a", 700., picture(), rests).len(), 1);
        assert!(!photos.moves(rests));
        photos.show("b", 700., picture(), rests);
        assert_eq!(photos.seen(rests).last().unwrap().2, NEAR);
        photos.leave(rests + ms(100));
        let end = rests + ms(3000);
        assert_eq!(photos.sweep(end).len(), 2);
        assert!(photos.into_all().is_empty());
    }

    #[test]
    fn a_light_passes_and_then_there_is_a_pause() {
        assert_eq!(passing(Duration::ZERO), Some(0.));
        assert!(passing(PASSES / 2).is_some_and(|part| (part - 0.5).abs() < 0.01));
        assert_eq!(passing(PASSES + PAUSES / 2), None);
        assert_eq!(passing(PASSES + PAUSES), Some(0.));
    }
}
