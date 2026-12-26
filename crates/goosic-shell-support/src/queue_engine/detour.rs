//! A single temporary recording, without replacing the queue or recycling identities.
//! This only changes selection. The caller still requests every playback lease.
use super::*;
use crate::bridge::is_valid_video_id;
use crate::saved_queue::SAVED_QUEUE_LIMIT;

/// A one-shot place in this engine. An equal recording in another row is not this place.
#[derive(Debug)]
pub struct DetourMark {
    origin: u64,
    temporary: u64,
    revision: u64,
    sequence: u64,
}

impl DetourMark {
    pub fn original(&self) -> u64 {
        self.origin
    }

    pub fn temporary(&self) -> u64 {
        self.temporary
    }
}

impl QueueEngine {
    /// No radio or pending transition, undo, repeat or sleep-at-end: their behavior wins.
    pub fn can_detour(&self, origin_video: &str, target_video: &str) -> bool {
        !self.entries.is_empty()
            && self.entries.len() <= SAVED_QUEUE_LIMIT
            && self.station.is_none()
            && self.pending_radio.is_none()
            && self.awaiting_more.is_none()
            && self.cleared.is_none()
            && !self.sleep_at_end
            && self.repeat == RepeatMode::Off
            && is_valid_video_id(origin_video)
            && is_valid_video_id(target_video)
            && !self.refused.contains(target_video)
            && !self.refused.contains(origin_video)
            && target_video != origin_video
            && self
                .current_entry()
                .is_some_and(|e| e.track.video_id == origin_video)
    }

    /// Select one temporary track adjacent to the current entry. The original metadata, order,
    /// source and counters never leave the engine. Nothing contacts a player here.
    pub fn begin_detour(&mut self, origin_video: &str, track: QueueTrack) -> Option<DetourMark> {
        if !self.can_detour(origin_video, &track.video_id) {
            return None;
        }
        let index = self.current?;
        let origin = self.entries[index].id;
        let temporary = self.allocate();
        self.entries.insert(
            index + 1,
            Entry {
                id: temporary,
                track,
            },
        );
        if let Some(order) = &mut self.unshuffled {
            order.insert(0, temporary);
        }
        self.current = Some(index + 1);
        self.play_sequence += 1;
        self.revision += 1;
        Some(DetourMark {
            origin,
            temporary,
            revision: self.revision,
            sequence: self.play_sequence,
        })
    }

    pub fn detour_unchanged(&self, mark: &DetourMark) -> bool {
        self.revision == mark.revision
            && self.play_sequence == mark.sequence
            && self.current_entry().is_some_and(|e| e.id == mark.temporary)
            && self
                .current
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| self.entries.get(i))
                .is_some_and(|e| e.id == mark.origin && !self.refused.contains(&e.track.video_id))
    }

    /// Put the original selection back without emitting playback, radio or preference effects.
    /// This never rolls back monotonic entry, request, play or revision counters.
    pub fn finish_detour(&mut self, mark: &DetourMark) -> bool {
        if !self.detour_unchanged(mark) {
            return false;
        }
        let Some(index) = self.current else {
            return false;
        };
        self.entries.remove(index);
        if let Some(order) = &mut self.unshuffled {
            order.retain(|id| *id != mark.temporary);
        }
        self.current = Some(index - 1);
        self.play_sequence += 1;
        self.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn album(shuffle: bool) -> QueueEngine {
        let mut e = QueueEngine::with_seed(3);
        e.handle(Command::Launch {
            tracks: ["aaaaaaaaaaa", "bbbbbbbbbbb", "bbbbbbbbbbb", "ccccccccccc"]
                .iter()
                .map(|id| QueueTrack::new(*id, "Example"))
                .collect(),
            start: Some(1),
            kind: LaunchKind::Ordered,
            source_title: Some("An album".into()),
            source_key: Some("album:x".into()),
            shuffle: Some(shuffle),
        });
        e
    }

    #[test]
    fn exact_duplicate_entry_and_shuffled_order_return_without_reusing_ids() {
        for shuffle in [false, true] {
            let mut e = album(shuffle);
            let before = e.snapshot();
            let order = e.unshuffled.clone();
            let sequence = e.play_sequence;
            let mark = e
                .begin_detour("bbbbbbbbbbb", QueueTrack::new("ddddddddddd", "Guest song"))
                .unwrap();
            assert_eq!(e.current_entry().unwrap().id, mark.temporary());
            assert!(e.finish_detour(&mark));
            let after = e.snapshot();
            assert_eq!(
                (
                    after.current,
                    after.entries,
                    after.source_key,
                    after.shuffle
                ),
                (
                    before.current,
                    before.entries,
                    before.source_key,
                    before.shuffle
                )
            );
            assert_eq!(e.unshuffled, order);
            assert_eq!(e.play_sequence, sequence + 2);
            assert!(e.next_entry > mark.temporary());
            assert!(!e.finish_detour(&mark));
        }
    }

    #[test]
    fn returning_cannot_overwrite_a_queue_edit_or_another_hearing_of_the_same_entry() {
        for edit in [false, true] {
            let mut e = album(false);
            let mark = e
                .begin_detour("bbbbbbbbbbb", QueueTrack::new("ddddddddddd", "Guest song"))
                .unwrap();
            if edit {
                e.handle(Command::AddToQueue {
                    track: QueueTrack::new("eeeeeeeeeee", "New choice"),
                });
            } else {
                e.handle(Command::Jump {
                    entry: mark.temporary(),
                });
            }
            let changed = e.snapshot();
            assert!(!e.finish_detour(&mark));
            assert_eq!(e.snapshot(), changed);
        }
    }

    #[test]
    fn impossible_origins_and_competing_queue_modes_are_not_mutated() {
        let mut e = album(false);
        assert!(!e.can_detour("aaaaaaaaaaa", "ddddddddddd"));
        assert!(!e.can_detour("bbbbbbbbbbb", "bbbbbbbbbbb"));
        assert!(!e.can_detour("bbbbbbbbbbb", "invalid"));
        e.handle(Command::Refused {
            video_id: "ddddddddddd".into(),
        });
        assert!(!e.can_detour("bbbbbbbbbbb", "ddddddddddd"));
        for command in [
            Command::SetSleepAtEnd { enabled: true },
            Command::CycleRepeat,
            Command::ClearUpcoming { now: 1. },
            Command::StartRadio {
                track: QueueTrack::new("bbbbbbbbbbb", "Station"),
            },
        ] {
            let mut e = album(false);
            e.handle(command);
            let before = e.snapshot();
            assert!(e
                .begin_detour("bbbbbbbbbbb", QueueTrack::new("ddddddddddd", "Guest song"))
                .is_none());
            assert_eq!(e.snapshot(), before);
        }
    }
}
