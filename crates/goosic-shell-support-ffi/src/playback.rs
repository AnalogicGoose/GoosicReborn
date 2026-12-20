//! Playback rules a shell asks about on every sample, slider drag and frame.
//!
//! These take and return plain numbers and flags rather than JSON. They run several times a
//! second, and JSON has no way to carry the NaN a player reports for an unknown length: both
//! shells' encoders refuse it, so a JSON form would have to be guarded at every call. A NaN
//! crosses a C `double` as itself, and each rule here already treats it as "not known".

use std::ffi::c_char;

use goosic_shell_support::{page_swap, playback};

use crate::{borrow, hand_over};

/// The gain, 0 to 1, a volume slider at `position` (0 to 1) plays at, on an audio taper.
#[no_mangle]
pub extern "C" fn goosic_volume_gain(position: f64) -> f64 {
    playback::volume_gain(position)
}

/// The slider position, 0 to 1, that plays at `gain`; the inverse of [`goosic_volume_gain`].
#[no_mangle]
pub extern "C" fn goosic_volume_position(gain: f64) -> f64 {
    playback::volume_position(gain)
}

/// `seconds` as `m:ss`, or `h:mm:ss` past an hour. Free the answer with
/// [`crate::goosic_string_free`].
#[no_mangle]
pub extern "C" fn goosic_time_text(seconds: f64) -> *mut c_char {
    hand_over(playback::time_text(seconds))
}

/// Whether a sample says the track has played through, including the page's pause a moment
/// short of the end when Automix is off.
///
/// # Safety
///
/// `state` must be NUL-terminated or null; null reads as no state at all.
#[no_mangle]
pub unsafe extern "C" fn goosic_track_has_finished(
    state: *const c_char,
    position: f64,
    duration: f64,
    listener_paused: bool,
) -> bool {
    let state = unsafe { borrow(state) }.unwrap_or("");
    playback::has_finished(state, position, duration, listener_paused)
}

/// Whether a sample shows the requested track itself playing.
///
/// # Safety
///
/// `state` must be NUL-terminated or null.
#[no_mangle]
pub unsafe extern "C" fn goosic_track_heard_playing(
    state: *const c_char,
    duration: f64,
    is_advertisement: bool,
) -> bool {
    let state = unsafe { borrow(state) }.unwrap_or("");
    page_swap::heard_playing(state, duration, is_advertisement)
}

/// Whether the page's title names the song that was asked for, so another version of it may
/// stand in.
///
/// # Safety
///
/// Both pointers must be NUL-terminated or null; null never matches.
#[no_mangle]
pub unsafe extern "C" fn goosic_is_same_song(
    requested: *const c_char,
    page: *const c_char,
) -> bool {
    match (unsafe { borrow(requested) }, unsafe { borrow(page) }) {
        (Some(requested), Some(page)) => page_swap::is_same_song(requested, page),
        _ => false,
    }
}

/// What to do about a requested track not yet heard playing: `0` wait, `1` ask the page to play
/// once, `2` give the track up as unplayable, `3` stop watching. A NaN `since_loaded_seconds`
/// waits.
#[no_mangle]
pub extern "C" fn goosic_start_watch(
    since_loaded_seconds: f64,
    heard_playing: bool,
    listener_took_over: bool,
    nudged: bool,
) -> u8 {
    playback::start_watch(
        since_loaded_seconds,
        heard_playing,
        listener_took_over,
        nudged,
    ) as u8
}

/// Whether the player shows that it is loading: a requested track not yet heard, or one the page
/// reports buffering, unless the listener paused.
#[no_mangle]
pub extern "C" fn goosic_player_shows_loading(
    awaiting_start: bool,
    buffering: bool,
    listener_paused: bool,
) -> bool {
    playback::shows_loading(awaiting_start, buffering, listener_paused)
}

/// [`goosic_early_switch_counted`] for a shell that still says only whether the load may be
/// replaced: `may_adopt` false is a choice already replaced as often as it may be.
///
/// Kept so a shell built against the earlier signature keeps compiling while it moves to the
/// counted one; it can go once both shells call that.
///
/// # Safety
///
/// As for [`goosic_early_switch_counted`].
#[no_mangle]
pub unsafe extern "C" fn goosic_early_switch(
    requested_video_id: *const c_char,
    page_video_id: *const c_char,
    page_title: *const c_char,
    may_adopt: bool,
    loaded_video_id: *const c_char,
    chosen_title: *const c_char,
) -> i32 {
    let adoptions = if may_adopt {
        0
    } else {
        page_swap::MAX_ADOPTIONS
    };
    unsafe {
        goosic_early_switch_counted(
            requested_video_id,
            page_video_id,
            page_title,
            adoptions,
            loaded_video_id,
            chosen_title,
        )
    }
}

/// What to do when the page switched to `page_video_id` before `requested_video_id` was heard:
/// `0` ignore it (the load is no longer current), `1` treat the track as refused, `2` adopt the
/// page's video, which is another version of the chosen song, in the requested one's place.
/// `adoptions` is how many versions were already loaded in place of the listener's choice; a
/// choice is replaced at most `MAX_ADOPTIONS` times.
///
/// # Safety
///
/// Every pointer must be NUL-terminated or null; `loaded_video_id` null means nothing is loaded.
#[no_mangle]
pub unsafe extern "C" fn goosic_early_switch_counted(
    requested_video_id: *const c_char,
    page_video_id: *const c_char,
    page_title: *const c_char,
    adoptions: u32,
    loaded_video_id: *const c_char,
    chosen_title: *const c_char,
) -> i32 {
    let (Some(requested), Some(page)) = (unsafe { borrow(requested_video_id) }, unsafe {
        borrow(page_video_id)
    }) else {
        return 0;
    };
    let switch = page_swap::EarlySwitch {
        requested_video_id: requested,
        page_video_id: page,
        page_title: unsafe { borrow(page_title) }.unwrap_or(""),
        adoptions,
    };
    let loaded = unsafe { borrow(loaded_video_id) };
    let chosen = unsafe { borrow(chosen_title) }.unwrap_or("");
    match page_swap::decide_early_switch(&switch, loaded, chosen) {
        page_swap::EarlySwitchDecision::Ignore => 0,
        page_swap::EarlySwitchDecision::Refused => 1,
        page_swap::EarlySwitchDecision::Adopt { .. } => 2,
    }
}

/// Where the position line sits for a seek to `target` asked for `elapsed_seconds` ago, when
/// the player reports `confirmed`. Writes the position to draw through `shown` and answers
/// whether the seek is settled and can be forgotten.
///
/// # Safety
///
/// `shown` must be null or point to a writable `double`.
#[no_mangle]
pub unsafe extern "C" fn goosic_seek_settle(
    confirmed: f64,
    target: f64,
    elapsed_seconds: f64,
    shown: *mut f64,
) -> bool {
    let answer = playback::settle_seek(confirmed, target, elapsed_seconds);
    if !shown.is_null() {
        unsafe { *shown = answer.shown };
    }
    answer.settled
}

/// A song's stall watch and its recovery, owned by the caller between [`goosic_stall_watch_new`]
/// and [`goosic_stall_watch_free`]. Linux uses the same two rules directly.
///
/// Every shell feeds it each sample it believes. It answers what to do, and holds the sentence to
/// show while the page has stopped delivering the song.
pub struct GoosicStallWatch {
    watch: playback::PlaybackWatch,
    recovery: playback::StallRecovery,
}

/// What [`goosic_stall_watch_observe`] asks of the shell.
const STALL_NOTHING: u8 = 0;
const STALL_RESEEK: u8 = 1;
const STALL_RELOAD: u8 = 2;
const STALL_SAY_STOPPED: u8 = 3;
const STALL_RECOVERED: u8 = 4;

/// Creates a stall watch. Hand it back to [`goosic_stall_watch_free`] exactly once.
#[no_mangle]
pub extern "C" fn goosic_stall_watch_new() -> *mut GoosicStallWatch {
    Box::into_raw(Box::new(GoosicStallWatch {
        watch: playback::PlaybackWatch::default(),
        recovery: playback::StallRecovery::default(),
    }))
}

/// Frees a stall watch. Null is accepted and ignored.
///
/// # Safety
///
/// `watch` must have come from [`goosic_stall_watch_new`] and must not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn goosic_stall_watch_free(watch: *mut GoosicStallWatch) {
    if !watch.is_null() {
        drop(unsafe { Box::from_raw(watch) });
    }
}

/// Starts watching a new load. `new_song` is true when the listener or the queue chose the song,
/// and false for the reload the watch itself asked for, which keeps the song's recovery.
///
/// # Safety
///
/// `watch` must be null or a live pointer from [`goosic_stall_watch_new`].
#[no_mangle]
pub unsafe extern "C" fn goosic_stall_watch_begin_load(
    watch: *mut GoosicStallWatch,
    new_song: bool,
) {
    let Some(watch) = (unsafe { watch.as_mut() }) else {
        return;
    };
    watch.watch.reset();
    if new_song {
        watch.recovery.reset();
    }
}

/// Feeds one believed sample. Answers `0` nothing to do, `1` seek to `*position_out`, `2` load the
/// same song again and seek back to `*position_out` once it plays (a non-positive value means
/// start over), `3` say the song stopped, with [`goosic_stall_watch_message`], and stop showing it
/// as loading, `4` the song is back, so take that sentence away.
///
/// # Safety
///
/// `watch` must be null or a live pointer from [`goosic_stall_watch_new`]; `state` must be
/// NUL-terminated or null; `position_out` must be null or point to a writable `double`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn goosic_stall_watch_observe(
    watch: *mut GoosicStallWatch,
    state: *const c_char,
    position: f64,
    duration: f64,
    is_advertisement: bool,
    listener_paused: bool,
    pause_requested: bool,
    position_out: *mut f64,
) -> u8 {
    let Some(watch) = (unsafe { watch.as_mut() }) else {
        return STALL_NOTHING;
    };
    let state = unsafe { borrow(state) }.unwrap_or("");
    let now = std::time::Instant::now();
    let change = watch.watch.observe(
        &playback::WatchSample {
            state,
            position,
            duration,
            is_advertisement,
            listener_paused,
            pause_requested,
        },
        now,
    );
    let stalled = watch.watch.interruption() == Some(playback::PlaybackInterruption::Stalled);
    let step = watch
        .recovery
        .step(stalled, is_advertisement, position, now);
    let write = |value: f64| {
        if let Some(out) = unsafe { position_out.as_mut() } {
            *out = value;
        }
    };
    match (step, change) {
        (playback::StallStep::Reseek { position }, _) => {
            write(position);
            STALL_RESEEK
        }
        (playback::StallStep::Reload { position }, _) => {
            write(playback::resume_position(position).unwrap_or(0.0));
            STALL_RELOAD
        }
        (playback::StallStep::GiveUp, _) => STALL_SAY_STOPPED,
        (_, playback::WatchChange::Interrupted(playback::PlaybackInterruption::StoppedByPage)) => {
            STALL_SAY_STOPPED
        }
        // A stall with recovery spent says so too, as an advertisement's stall does: neither is
        // seeked or reloaded.
        (_, playback::WatchChange::Interrupted(playback::PlaybackInterruption::Stalled))
            if is_advertisement || watch.recovery.gave_up() =>
        {
            STALL_SAY_STOPPED
        }
        (_, playback::WatchChange::Recovered) => STALL_RECOVERED,
        _ => STALL_NOTHING,
    }
}

/// The sentence to show while the page has stopped delivering the song, or null when there is
/// none: no interruption, or a stall Goosic is still bringing back. Free it with
/// [`crate::goosic_string_free`].
///
/// # Safety
///
/// `watch` must be null or a live pointer from [`goosic_stall_watch_new`].
#[no_mangle]
pub unsafe extern "C" fn goosic_stall_watch_message(
    watch: *const GoosicStallWatch,
    is_advertisement: bool,
) -> *mut c_char {
    let Some(watch) = (unsafe { watch.as_ref() }) else {
        return std::ptr::null_mut();
    };
    match watch.watch.interruption() {
        Some(playback::PlaybackInterruption::Stalled)
            if !is_advertisement && !watch.recovery.gave_up() =>
        {
            std::ptr::null_mut()
        }
        Some(kind) => hand_over(kind.message(is_advertisement).to_owned()),
        None => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};

    use super::*;
    use crate::goosic_string_free;

    #[test]
    fn a_stall_watch_seeks_reloads_and_then_says_so() {
        let watch = goosic_stall_watch_new();
        let playing = c"playing";
        let mut position = -1.0;
        let feed = |at: f64, out: &mut f64| unsafe {
            goosic_stall_watch_observe(watch, playing.as_ptr(), at, 200.0, false, false, false, out)
        };
        assert_eq!(feed(10.0, &mut position), STALL_NOTHING);
        // Nothing is seen to stall in a single call, since the watch times the clock itself; the
        // timing is the shared crate's tests. A message is absent while nothing is wrong.
        assert!(unsafe { goosic_stall_watch_message(watch, false) }.is_null());
        unsafe { goosic_stall_watch_begin_load(watch, true) };
        unsafe { goosic_stall_watch_begin_load(std::ptr::null_mut(), true) };
        assert_eq!(
            unsafe {
                goosic_stall_watch_observe(
                    std::ptr::null_mut(),
                    playing.as_ptr(),
                    1.0,
                    1.0,
                    false,
                    false,
                    false,
                    std::ptr::null_mut(),
                )
            },
            STALL_NOTHING
        );
        unsafe { goosic_stall_watch_free(watch) };
        unsafe { goosic_stall_watch_free(std::ptr::null_mut()) };
    }

    #[test]
    fn the_scalar_rules_answer_through_the_c_abi() {
        assert!((goosic_volume_gain(0.5) - 0.125).abs() < 1e-12);
        assert!((goosic_volume_position(0.125) - 0.5).abs() < 1e-12);
        assert_eq!(goosic_volume_gain(f64::NAN), 0.0);

        let text = goosic_time_text(3_725.0);
        assert_eq!(unsafe { CStr::from_ptr(text) }.to_str().unwrap(), "1:02:05");
        unsafe { goosic_string_free(text) };

        let paused = CString::new("paused").unwrap();
        assert!(unsafe { goosic_track_has_finished(paused.as_ptr(), 228.8, 229.0, false) });
        assert!(!unsafe { goosic_track_has_finished(paused.as_ptr(), 228.8, 229.0, true) });
        assert!(!unsafe { goosic_track_has_finished(std::ptr::null(), 229.0, 229.0, false) });
        let playing = CString::new("playing").unwrap();
        assert!(unsafe { goosic_track_heard_playing(playing.as_ptr(), 230.0, false) });
        assert!(!unsafe { goosic_track_heard_playing(playing.as_ptr(), f64::NAN, false) });

        let chosen = CString::new("Hold On, We're Going Home").unwrap();
        let video = CString::new("Hold On, We're Going Home (Official Video)").unwrap();
        assert!(unsafe { goosic_is_same_song(chosen.as_ptr(), video.as_ptr()) });
        assert!(!unsafe { goosic_is_same_song(chosen.as_ptr(), std::ptr::null()) });

        let requested = CString::new("song0000001").unwrap();
        let version = CString::new("video000001").unwrap();
        let other = CString::new("Moment 4 Life").unwrap();
        let switch = |title: &CString, may_adopt: bool, loaded: *const c_char| unsafe {
            goosic_early_switch(
                requested.as_ptr(),
                version.as_ptr(),
                title.as_ptr(),
                may_adopt,
                loaded,
                chosen.as_ptr(),
            )
        };
        assert_eq!(switch(&video, true, requested.as_ptr()), 2);
        assert_eq!(switch(&video, false, requested.as_ptr()), 1);
        assert_eq!(switch(&other, true, requested.as_ptr()), 1);
        assert_eq!(switch(&video, true, version.as_ptr()), 0);
        assert_eq!(switch(&video, true, std::ptr::null()), 0);

        // A version swapped back once more is still adopted; a page going round is refused.
        let counted = |adoptions: u32| unsafe {
            goosic_early_switch_counted(
                requested.as_ptr(),
                version.as_ptr(),
                video.as_ptr(),
                adoptions,
                requested.as_ptr(),
                chosen.as_ptr(),
            )
        };
        assert_eq!(counted(0), 2);
        assert_eq!(counted(1), 2);
        assert_eq!(counted(2), 1);

        let mut shown = 0.0;
        assert!(!unsafe { goosic_seek_settle(30.0, 120.0, 0.3, &mut shown) });
        assert_eq!(shown, 120.0);
        assert!(unsafe { goosic_seek_settle(119.5, 120.0, 0.3, &mut shown) });
        assert_eq!(shown, 119.5);
        assert!(unsafe { goosic_seek_settle(1.0, 2.0, 0.0, std::ptr::null_mut()) });

        assert_eq!(goosic_start_watch(1.0, false, false, false), 0);
        assert_eq!(goosic_start_watch(4.0, false, false, false), 1);
        assert_eq!(goosic_start_watch(20.0, false, false, true), 2);
        assert_eq!(goosic_start_watch(60.0, true, false, false), 3);
        assert!(goosic_player_shows_loading(true, false, false));
        assert!(!goosic_player_shows_loading(true, false, true));
    }
}
