//! Going back to the queue the last choice replaced, at the place in the song it was left at.
use super::*;

/// A seek request is not proof the host landed there. Observe content time, not pre-roll or
/// suspended wall time. Give one notice, without introducing any automatic seek/reload.
pub(super) struct Landing {
    target: f64,
    began: Option<f64>,
}

impl Landing {
    fn observed(&mut self, progress: Progress) -> Option<bool> {
        if !progress.playing()
            || progress.advertisement
            || progress.buffering
            || !progress.position.is_finite()
            || !progress.duration.is_finite()
            || progress.duration <= 0.
        {
            return None;
        }
        if (progress.position - self.target).abs() <= 3. {
            return Some(true);
        }
        let began = self.began.get_or_insert(progress.position);
        (self.target >= progress.duration || progress.position - *began >= 6.).then_some(false)
    }
}

impl Player {
    /// The song playing now gives way to another, so a queue left with it learns where it was.
    pub(super) fn note_leaving(&self, cx: &mut Context<Self>) {
        let Some(song) = &self.song else { return };
        let position = self.place.kept();
        self.state.update(cx, |state, cx| {
            state.left_song(&song.video_id, position);
            cx.notify();
        });
    }

    /// Claims a new lease like any other song. The seek waits for content after any pre-roll.
    pub fn go_back_to_queue(&mut self, place: usize, cx: &mut Context<Self>) {
        if self.account_transition_in_progress(cx) {
            return;
        }
        let back = self.state.update(cx, |state, cx| {
            let back = state.go_back_to_queue(place);
            cx.notify();
            back
        });
        let Some((song, position)) = back else { return };
        // What was playing is kept in its turn, with its place.
        self.note_leaving(cx);
        self.place.reset();
        if let Some(position) = position {
            self.place.move_to(position);
        }
        self.claim(song, cx);
        self.landing = position.map(|target| Landing {
            target,
            began: None,
        });
    }

    pub(super) fn observe_landing(&mut self, progress: Progress, cx: &mut Context<Self>) {
        let landed = self.landing.as_mut().and_then(|l| l.observed(progress));
        if let Some(landed) = landed {
            self.landing = None;
            if !landed {
                self.state.update(cx, |state, cx| {
                    state.say("Goosic couldn’t return to your place in this song.");
                    cx.notify();
                });
            }
        }
    }
}
