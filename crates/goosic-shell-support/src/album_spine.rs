//! Read-only projection of an album's track order and remaining listening time.
//! Never changes playback or estimates unknown durations.

use goosic_protocol::Owner;

use crate::catalog::Track;
use crate::lyrics::duration_seconds;
use crate::media::MediaSnapshot;
use crate::navigation::{PlaybackTransition, RepeatMode};
use crate::queue_engine::Snapshot;

/// One weight per visible catalog track, in canonical order. All weights are equal
/// unless every duration is known and the page is complete.
#[derive(Debug, PartialEq, Eq)]
pub struct AlbumSpine {
    pub weights: Vec<u32>,
    pub duration_weighted: bool,
    pub current: Option<usize>,
    /// Seconds until the end of this album, not the end of radio or repeat.
    /// Only present for an exact, unmodified ordered album queue and a confirmed sample.
    pub remaining_seconds: Option<u64>,
}

impl AlbumSpine {
    /// Only an ordinal or displayed minute change warrants invalidating the album page.
    pub fn display_stamp(&self) -> (Option<usize>, Option<u64>) {
        (
            self.current,
            self.remaining_seconds.map(|seconds| seconds.div_ceil(60)),
        )
    }
}

pub struct AlbumQueue<'a> {
    pub snapshot: &'a Snapshot,
    /// The entry IDs translated by the shell to their catalog video IDs, in queue order.
    /// A missing entry prevents an exact match.
    pub video_ids: &'a [Option<&'a str>],
    pub route: &'a str,
}

fn known_duration(track: &Track) -> Option<u32> {
    // Unlike an elapsed display, an estimate must not treat malformed seconds as valid.
    let mut parts = track.duration.split(':');
    parts.next()?;
    if !parts.all(|part| part.trim().parse::<u32>().is_ok_and(|n| n < 60)) {
        return None;
    }
    duration_seconds(&track.duration).filter(|seconds| *seconds > 0)
}

pub fn project(
    tracks: &[Track],
    complete: bool,
    queue: Option<&AlbumQueue<'_>>,
    media: Option<&MediaSnapshot>,
) -> AlbumSpine {
    let durations = complete
        .then(|| {
            tracks
                .iter()
                .map(known_duration)
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    let confirmed = media.filter(|sample| {
        sample.owner == Owner::OfficialWebView
            && sample.is_ready
            && !sample.is_advertisement
            && sample.transition == PlaybackTransition::Idle
    });
    let current = confirmed.and_then(|sample| {
        let id = &sample.track.as_ref()?.video_id;
        let mut matches = tracks.iter().enumerate().filter(|(_, t)| &t.video_id == id);
        let (at, _) = matches.next()?;
        matches.next().is_none().then_some(at)
    });
    let remaining_seconds = (|| {
        let lengths = durations.as_ref()?;
        let at = current?;
        let queue = queue?;
        let state = queue.snapshot;
        if state.source_key.as_deref() != Some(queue.route)
            || state.shuffle
            || state.radio
            || state.sleep_at_end
            || state.repeat != RepeatMode::Off
            || state.current != Some(at)
            || state.entries.len() != tracks.len()
            || queue.video_ids.len() != tracks.len()
            || !queue
                .video_ids
                .iter()
                .zip(tracks)
                .all(|(id, track)| *id == Some(track.video_id.as_str()))
        {
            return None;
        }
        let sample = confirmed?;
        // A substituted recording might have a different length. Do not tell a listener
        // how long an album will take when the confirmed recording disagrees.
        let expected = f64::from(lengths[at]);
        if !sample.duration.is_finite()
            || sample.duration <= 0.
            || (sample.duration - expected).abs() > 2.
            || !sample.current_time.is_finite()
            || sample.current_time < 0.
            || sample.current_time > sample.duration
        {
            return None;
        }
        let later: u64 = lengths[at + 1..].iter().map(|n| u64::from(*n)).sum();
        Some(later + (sample.duration - sample.current_time).ceil() as u64)
    })();
    AlbumSpine {
        duration_weighted: durations.is_some(),
        weights: durations.unwrap_or_else(|| vec![1; tracks.len()]),
        current,
        remaining_seconds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue_engine::QueueEngine;

    fn track(id: &str, duration: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: duration.into(),
            video_id: id.into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn sample(t: &Track) -> MediaSnapshot {
        MediaSnapshot {
            track: Some(t.clone()),
            current_time: 15.,
            duration: 60.,
            is_paused: true,
            owner: Owner::OfficialWebView,
            is_advertisement: false,
            has_queue: true,
            transition: PlaybackTransition::Idle,
            volume: 0.5,
            is_muted: false,
            is_ready: true,
        }
    }

    fn state() -> Snapshot {
        let mut state = QueueEngine::default().snapshot();
        state.entries = vec![1, 2, 3];
        state.current = Some(1);
        state.source_key = Some("album:a".into());
        state
    }

    fn plan(
        tracks: &[Track],
        complete: bool,
        snapshot: &Snapshot,
        ids: &[Option<&str>],
        sample: &MediaSnapshot,
    ) -> AlbumSpine {
        project(
            tracks,
            complete,
            Some(&AlbumQueue {
                snapshot,
                video_ids: ids,
                route: "album:a",
            }),
            Some(sample),
        )
    }

    #[test]
    fn exact_order_and_acknowledged_position_are_required_for_remaining_time() {
        let tracks = [track("a", "2:00"), track("b", "1:00"), track("c", "3:00")];
        let ids = [Some("a"), Some("b"), Some("c")];
        let sample = sample(&tracks[1]);
        let state = state();
        let plan = plan(&tracks, true, &state, &ids, &sample);
        assert_eq!(plan.weights, vec![120, 60, 180]);
        assert_eq!(plan.current, Some(1));
        assert_eq!(plan.remaining_seconds, Some(225));
        assert!(plan.duration_weighted);
    }

    #[test]
    fn page_invalidation_changes_only_at_a_displayed_minute_or_track_boundary() {
        let mut spine = AlbumSpine {
            weights: vec![60, 180],
            duration_weighted: true,
            current: Some(0),
            remaining_seconds: Some(132),
        };
        let stamp = spine.display_stamp();
        spine.remaining_seconds = Some(121);
        assert_eq!(spine.display_stamp(), stamp);
        spine.remaining_seconds = Some(120);
        assert_ne!(spine.display_stamp(), stamp);
        spine.remaining_seconds = None;
        assert_eq!(spine.display_stamp(), (Some(0), None));
        spine.current = Some(1);
        assert_eq!(spine.display_stamp(), (Some(1), None));
    }

    #[test]
    fn partial_and_unknown_lengths_use_equal_weights_without_estimating() {
        let mut tracks = [track("a", "2:00"), track("b", "1:00"), track("c", "3:00")];
        let ids = [Some("a"), Some("b"), Some("c")];
        let sample = sample(&tracks[1]);
        let state = state();
        let partial = plan(&tracks, false, &state, &ids, &sample);
        assert_eq!(partial.weights, vec![1, 1, 1]);
        assert!(!partial.duration_weighted);
        assert_eq!(partial.remaining_seconds, None);
        for bad in ["", "bad", "0:00", "1:70", "1:"] {
            tracks[2].duration = bad.into();
            let unknown = plan(&tracks, true, &state, &ids, &sample);
            assert_eq!(unknown.weights, vec![1, 1, 1]);
            assert_eq!(unknown.remaining_seconds, None);
        }
    }

    #[test]
    fn edited_repeat_shuffled_and_radio_queues_never_claim_a_remaining_time() {
        let tracks = [track("a", "2:00"), track("b", "1:00"), track("c", "3:00")];
        let ids = [Some("a"), Some("b"), Some("c")];
        let sample = sample(&tracks[1]);
        for alternate in [
            [Some("c"), Some("b"), Some("a")],
            [Some("a"), Some("b"), None],
        ] {
            assert_eq!(
                plan(&tracks, true, &state(), &alternate, &sample).remaining_seconds,
                None
            );
        }
        for modify in [
            |s: &mut Snapshot| s.shuffle = true,
            |s: &mut Snapshot| s.repeat = RepeatMode::One,
            |s: &mut Snapshot| s.radio = true,
            |s: &mut Snapshot| s.source_key = Some("playlist:x".into()),
            |s: &mut Snapshot| s.current = Some(0),
        ] {
            let mut q = state();
            modify(&mut q);
            assert_eq!(
                plan(&tracks, true, &q, &ids, &sample).remaining_seconds,
                None
            );
        }
    }

    #[test]
    fn pending_ad_and_ambiguous_samples_do_not_highlight_or_estimate() {
        let tracks = [track("a", "2:00"), track("b", "1:00"), track("c", "3:00")];
        let ids = [Some("a"), Some("b"), Some("c")];
        for edit in [
            |s: &mut MediaSnapshot| s.is_ready = false,
            |s: &mut MediaSnapshot| s.is_advertisement = true,
            |s: &mut MediaSnapshot| s.transition = PlaybackTransition::Claiming,
        ] {
            let mut m = sample(&tracks[1]);
            edit(&mut m);
            let p = plan(&tracks, true, &state(), &ids, &m);
            assert_eq!(p.current, None);
            assert_eq!(p.remaining_seconds, None);
        }
        let mut duplicate = tracks.clone();
        duplicate[2] = tracks[1].clone();
        assert_eq!(
            project(&duplicate, true, None, Some(&sample(&tracks[1]))).current,
            None
        );
        let mut altered = sample(&tracks[1]);
        altered.duration = 180.;
        assert_eq!(
            plan(&tracks, true, &state(), &ids, &altered).remaining_seconds,
            None
        );
    }
}
