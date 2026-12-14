//! Presentation-only lyric sweep, rest and row-motion rules shared by native shells.
//!
//! Swift and C# currently keep tested copies until their rule bridges expose these functions.
//! These spans shape drawing only: `lyrics::word_progress` still uses supplied ends exclusively.

use goosic_protocol::LyricsLine;

pub const ROW_DELAY_MS: u64 = 50;
pub const MAX_DELAYED_ROWS: usize = 10;
pub const ROW_SPRING_PERIOD: f64 = 0.4;
pub const ANCHOR: f64 = 0.36;
pub const PAUSED_COVER_SCALE: f64 = 0.74;
pub const REST_MIN_MS: i64 = 1_000;
pub const INTERLUDE_MIN_MS: i64 = 4_000;
/// How far the presentation may run ahead of the last confirmed playback position, in seconds.
pub const INTERPOLATION_LIMIT_SECONDS: f64 = 1.0;
/// Maximum bridge delivery latency compensated from a page sample's `sampledAt` timestamp.
pub const MAX_SAMPLE_AGE_SECONDS: f64 = 0.5;
/// How early a presented line may stay ahead of a confirmed position without stepping back.
pub const KEEPS_PRESENTED_LEAD_MS: i64 = 250;
/// Narrowest seek-landed tolerance for short seeks (such as clicking an adjacent lyric line).
pub const SHORT_SEEK_MIN_TOLERANCE_SECONDS: f64 = 0.35;

/// One word's drawing span. An inferred span never changes its protocol timing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sweep {
    pub start_ms: f64,
    pub end_ms: f64,
    pub supplied: bool,
}

impl Sweep {
    pub fn progress(self, position_ms: f64) -> f64 {
        if !position_ms.is_finite() || self.end_ms <= self.start_ms {
            return 0.0;
        }
        ((position_ms - self.start_ms) / (self.end_ms - self.start_ms)).clamp(0.0, 1.0)
    }
}

/// Start-only words use the next supplied start, capped at 2.5 seconds. The last uses the
/// supplied line end, or a fixed 450 ms. Equal starts settle over 220 ms.
pub fn sweeps(line: &LyricsLine) -> Vec<Sweep> {
    line.words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            let start_ms = word.at_ms as f64;
            if let Some(end) = word.end_ms.filter(|end| *end > word.at_ms) {
                return Sweep {
                    start_ms,
                    end_ms: end as f64,
                    supplied: true,
                };
            }
            let end_ms = if let Some(next) = line.words.get(index + 1) {
                if next.at_ms > word.at_ms {
                    (next.at_ms as f64).min(start_ms + 2_500.0)
                } else {
                    start_ms + 220.0
                }
            } else if let Some(end) = line.end_ms.filter(|end| *end > word.at_ms) {
                (end as f64).min(start_ms + 2_500.0)
            } else {
                start_ms + 450.0
            };
            Sweep {
                start_ms,
                end_ms,
                supplied: false,
            }
        })
        .collect()
}

/// A supplied end creates a rest only when at least a second remains before the next line.
pub fn rest_start(lines: &[LyricsLine], index: usize) -> Option<i64> {
    let line = lines.get(index)?;
    let end = line.end_ms.filter(|end| *end > line.at_ms)?;
    if lines
        .get(index + 1)
        .is_some_and(|next| next.at_ms.saturating_sub(end) < REST_MIN_MS)
    {
        return None;
    }
    Some(end)
}

/// Provider-marked silence; its row keeps its height outside the active stretch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interlude {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl Interlude {
    pub fn progress(self, position_ms: f64) -> f64 {
        if !position_ms.is_finite() || self.end_ms <= self.start_ms {
            return 0.0;
        }
        ((position_ms - self.start_ms as f64) / (self.end_ms as f64 - self.start_ms as f64))
            .clamp(0.0, 1.0)
    }

    pub fn dot_opacity(self, dot: usize, position_ms: f64) -> f64 {
        0.25 + 0.75 * (self.progress(position_ms) * 3.0 - dot as f64).clamp(0.0, 1.0)
    }

    pub fn scale(self, position_ms: f64, animated: bool) -> f64 {
        if !animated || !position_ms.is_finite() {
            return 1.0;
        }
        let breath = 1.0 + 0.08 * (position_ms / 1_800.0 * std::f64::consts::TAU).sin();
        let remaining = self.end_ms as f64 - position_ms;
        if remaining >= 600.0 {
            return breath;
        }
        let x = (1.0 - remaining / 600.0).clamp(0.0, 1.0);
        breath
            * if x < 0.35 {
                1.0 + 0.25 * x / 0.35
            } else {
                1.25 * (1.0 - (x - 0.35) / 0.65)
            }
    }
}

pub fn introduction(lines: &[LyricsLine], synced: bool) -> Option<Interlude> {
    let first = lines.first()?;
    (synced && first.at_ms >= INTERLUDE_MIN_MS).then_some(Interlude {
        start_ms: 0,
        end_ms: first.at_ms,
    })
}

pub fn empty_line(lines: &[LyricsLine], synced: bool, index: usize) -> Option<Interlude> {
    let line = lines.get(index)?;
    let next = lines.get(index + 1)?;
    (synced
        && line.text.trim().is_empty()
        && next.at_ms.saturating_sub(line.at_ms) >= INTERLUDE_MIN_MS)
        .then_some(Interlude {
            start_ms: line.at_ms,
            end_ms: next.at_ms,
        })
}

pub fn interlude_after(lines: &[LyricsLine], synced: bool, index: usize) -> Option<Interlude> {
    let line = lines.get(index)?;
    let next = lines.get(index + 1)?;
    let end = line.end_ms.filter(|end| *end > line.at_ms)?;
    (synced && !line.text.trim().is_empty() && next.at_ms.saturating_sub(end) >= INTERLUDE_MIN_MS)
        .then_some(Interlude {
            start_ms: end,
            end_ms: next.at_ms,
        })
}

pub fn row_delay_ms(order: usize, leader: usize) -> u64 {
    ROW_DELAY_MS * order.saturating_sub(leader).min(MAX_DELAYED_ROWS) as u64
}

pub fn covered(seconds: f64) -> f64 {
    if seconds <= 0.0 {
        return 0.0;
    }
    let omega = std::f64::consts::TAU / ROW_SPRING_PERIOD;
    1.0 - (1.0 + omega * seconds) * (-omega * seconds).exp()
}

pub fn padding(viewport: f64, immersive: bool) -> (f64, f64) {
    let least: f64 = if immersive { 160.0 } else { 120.0 };
    (
        least.max(viewport * ANCHOR),
        least.max(viewport * (1.0 - ANCHOR)),
    )
}

pub fn target(row_top: f64, row_height: f64, viewport: f64, scrollable: f64) -> f64 {
    (row_top + row_height * ANCHOR - viewport * ANCHOR).clamp(0.0, scrollable.max(0.0))
}

/// How old a bridge sample is when received, clamped so clock skew or stalled messages never shift
/// the presentation clock by more than half a second. Frozen samples carry zero age.
pub fn sample_age_seconds(now_ms: f64, sampled_at_ms: Option<f64>, frozen: bool) -> f64 {
    if frozen || !now_ms.is_finite() {
        return 0.0;
    }
    let Some(sampled_at_ms) = sampled_at_ms.filter(|value| value.is_finite() && *value >= 0.0)
    else {
        return 0.0;
    };
    ((now_ms - sampled_at_ms) / 1_000.0).clamp(0.0, MAX_SAMPLE_AGE_SECONDS)
}

/// The presentation position in seconds: `confirmed` carried forward at `rate`, bounded to
/// [`INTERPOLATION_LIMIT_SECONDS`] of elapsed wall time, and frozen while playback cannot advance.
pub fn display_position(confirmed: f64, elapsed_seconds: f64, frozen: bool, rate: f64) -> f64 {
    if frozen || !elapsed_seconds.is_finite() {
        return confirmed;
    }
    confirmed + elapsed_seconds.clamp(0.0, INTERPOLATION_LIMIT_SECONDS) * rate
}

/// Where the presentation clock continues from when a new position is confirmed: within 0.3 s it
/// keeps what was shown and slews smoothly, closing 60% of the gap over the next second.
pub fn reanchor(predicted: f64, confirmed: f64, frozen: bool) -> (f64, f64) {
    let error = confirmed - predicted;
    if frozen || !predicted.is_finite() || error.abs() >= 0.3 {
        return (confirmed, 1.0);
    }
    (predicted, 1.0 + error * 0.6)
}

/// Line starts and rests reachable before the clock hits [`INTERPOLATION_LIMIT_SECONDS`] at `rate`.
///
/// Scaling the horizon by `rate` guarantees no scheduled change fires after a slowed clock has
/// already frozen at the one-second limit, while a slightly fast clock still catches lines it
/// reaches before one second has elapsed.
pub fn upcoming_changes(lines: &[LyricsLine], synced: bool, after_ms: i64, rate: f64) -> Vec<i64> {
    if !synced || !rate.is_finite() || rate <= 0.0 {
        return Vec::new();
    }
    let horizon = (INTERPOLATION_LIMIT_SECONDS * rate * 1_000.0).round() as i64;
    let limit = after_ms.saturating_add(horizon.max(0));
    let mut moments = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.at_ms > after_ms && line.at_ms <= limit {
            moments.push(line.at_ms);
        }
        if let Some(end) = rest_start(lines, index) {
            if end > after_ms && end <= limit {
                moments.push(end);
            }
        }
    }
    moments.sort_unstable();
    moments.dedup();
    moments
}

/// Whether a line already shown should stay current when a confirmation lands just short of it.
///
/// Allows advancing past equal-timestamp or rapid consecutive lines so an early confirmation does
/// not flick back to an earlier line and jump forward again.
pub fn keeps_presented(
    presented: Option<usize>,
    confirmed: Option<usize>,
    lines: &[LyricsLine],
    position_ms: i64,
) -> bool {
    let Some(presented) = presented else {
        return false;
    };
    let Some(line) = lines.get(presented) else {
        return false;
    };
    let advanced = match confirmed {
        Some(confirmed) => presented > confirmed,
        None => true,
    };
    if !advanced {
        return false;
    }
    let lead = line.at_ms.saturating_sub(position_ms);
    lead > 0 && lead <= KEEPS_PRESENTED_LEAD_MS
}

/// Whether a pending seek has landed for lyric following, tightening the tolerance for short seeks
/// (such as clicking an adjacent lyric line) so stale pre-seek samples do not undo the seek.
pub fn lyrics_seek_settled(
    confirmed: f64,
    target: f64,
    origin: Option<f64>,
    elapsed_seconds: f64,
) -> bool {
    let waited = !elapsed_seconds.is_finite()
        || elapsed_seconds < 0.0
        || elapsed_seconds >= crate::playback::SEEK_SETTLE_WINDOW.as_secs_f64();
    if waited || !target.is_finite() || !confirmed.is_finite() {
        return true;
    }
    let max_tolerance = crate::playback::SEEK_LANDED_TOLERANCE_SECONDS;
    let tolerance = match origin.filter(|value| value.is_finite()) {
        Some(origin) => {
            ((target - origin).abs() * 0.5).clamp(SHORT_SEEK_MIN_TOLERANCE_SECONDS, max_tolerance)
        }
        None => max_tolerance,
    };
    (confirmed - target).abs() < tolerance
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::LyricsWord;

    fn line(at_ms: i64, end_ms: Option<i64>, text: &str) -> LyricsLine {
        LyricsLine {
            at_ms,
            end_ms,
            text: text.into(),
            words: vec![],
        }
    }

    #[test]
    fn sweeps_preserve_supplied_ends_and_bound_start_only_words() {
        let mut line = line(0, Some(8_000), "abcd");
        line.words = [
            (0, Some(500), "a"),
            (500, None, "b"),
            (500, None, "c"),
            (5_000, None, "d"),
        ]
        .into_iter()
        .map(|(at_ms, end_ms, text)| LyricsWord {
            at_ms,
            end_ms,
            text: text.into(),
        })
        .collect();
        let spans = sweeps(&line);
        assert_eq!(
            spans.iter().map(|span| span.end_ms).collect::<Vec<_>>(),
            [500.0, 720.0, 3_000.0, 7_500.0]
        );
        assert!(spans[0].supplied);
        assert!(!spans[1].supplied);
        assert_eq!(spans[0].progress(250.0), 0.5);
        assert_eq!(spans[0].progress(f64::NAN), 0.0);
        line.end_ms = None;
        assert_eq!(sweeps(&line)[3].end_ms, 5_450.0);
    }

    #[test]
    fn rests_and_dots_require_provider_marked_silence() {
        let mut lines = vec![line(4_000, Some(6_000), "sung"), line(10_000, None, "next")];
        assert_eq!(rest_start(&lines, 0), Some(6_000));
        let gap = interlude_after(&lines, true, 0).unwrap();
        assert_eq!(gap.dot_opacity(0, 6_000.0), 0.25);
        assert_eq!(gap.dot_opacity(2, 10_000.0), 1.0);
        assert_eq!(gap.scale(10_000.0, false), 1.0);
        assert!(gap.scale(10_000.0, true).abs() < 1e-12);
        assert!(introduction(&lines, true).is_some());
        assert!(introduction(&lines, false).is_none());
        lines[1].at_ms = 6_999;
        assert_eq!(rest_start(&lines, 0), None);
        lines[1].at_ms = 7_000;
        assert_eq!(rest_start(&lines, 0), Some(6_000));
        assert_eq!(interlude_after(&lines, true, 0), None);
        lines[0].end_ms = None;
        assert_eq!(rest_start(&lines, 0), None);
        lines[0].text.clear();
        lines[1].at_ms = 8_000;
        assert!(empty_line(&lines, true, 0).is_some());
    }

    #[test]
    fn rows_match_native_spring_and_anchor_cases() {
        assert_eq!(row_delay_ms(2, 3), 0);
        assert_eq!(row_delay_ms(4, 3), 50);
        assert_eq!(row_delay_ms(30, 3), 500);
        assert!((covered(0.1) - 0.466).abs() < 0.01);
        assert!((covered(0.34) - 0.97).abs() < 0.01);
        assert_eq!(padding(500.0, true), (180.0, 320.0));
        assert_eq!(target(400.0, 100.0, 500.0, 1_000.0), 256.0);
        assert_eq!(target(0.0, 100.0, 500.0, 0.0), 0.0);
    }

    #[test]
    fn sample_age_clamps_delivery_latency_and_ignores_frozen_samples() {
        assert!((sample_age_seconds(10_080.0, Some(10_000.0), false) - 0.08).abs() < 1e-9);
        assert_eq!(sample_age_seconds(15_000.0, Some(10_000.0), false), 0.5);
        assert_eq!(sample_age_seconds(9_500.0, Some(10_000.0), false), 0.0);
        assert_eq!(sample_age_seconds(10_080.0, Some(10_000.0), true), 0.0);
        assert_eq!(sample_age_seconds(10_080.0, None, false), 0.0);
    }

    #[test]
    fn upcoming_changes_respect_clock_slew_rate() {
        let lines = vec![
            line(1_000, None, "A"),
            line(1_900, None, "B"),
            line(2_100, None, "C"),
        ];
        // At 1.0x, only 1_900 falls within 1 s after 1_000.
        assert_eq!(upcoming_changes(&lines, true, 1_000, 1.0), vec![1_900]);
        // At 0.85x, 1_900 is past the 850 ms reachable before the 1 s freeze.
        assert!(upcoming_changes(&lines, true, 1_000, 0.85).is_empty());
        // At 1.15x, 2_100 is reached before 1 s has elapsed.
        assert_eq!(
            upcoming_changes(&lines, true, 1_000, 1.15),
            vec![1_900, 2_100]
        );
    }

    #[test]
    fn keeps_presented_survives_equal_timestamp_lines() {
        let lines = vec![
            line(1_000, None, "One"),
            line(5_000, None, "Voice A"),
            line(5_000, None, "Voice B"),
        ];
        // Presenting index 2 when confirmed falls 50 ms short (index 0) must not flick back.
        assert!(keeps_presented(Some(2), Some(0), &lines, 4_950));
        // A genuine step back outside the 250 ms lead still steps back.
        assert!(!keeps_presented(Some(2), Some(0), &lines, 4_500));
    }

    #[test]
    fn short_lyric_seeks_ignore_stale_pre_seek_samples() {
        // Seeking from 11.2 s back to 10.0 s: a stale 11.25 s sample must not settle the seek.
        assert!(!lyrics_seek_settled(11.25, 10.0, Some(11.2), 0.1));
        assert!(lyrics_seek_settled(10.05, 10.0, Some(11.2), 0.2));
        // Long seeks retain the full 1.5 s tolerance.
        assert!(lyrics_seek_settled(61.2, 60.0, Some(10.0), 0.2));
        assert!(!lyrics_seek_settled(10.5, 60.0, Some(10.0), 0.2));
        // Past the 1 s settle window every seek settles.
        assert!(lyrics_seek_settled(11.25, 10.0, Some(11.2), 1.0));
    }
}
