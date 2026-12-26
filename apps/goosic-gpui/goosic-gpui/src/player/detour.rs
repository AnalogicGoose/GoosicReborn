//! A detour changes the ordinary player's queue selection. There is never a second audio path.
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
    fn detour_source(&self, target: &Track, cx: &gpui::App) -> Option<(String, f64, u64)> {
        let generation = self.generation?;
        let progress = self.progress?;
        let song = self.acknowledged_song(cx)?;
        if !self.has_host()
            || !self.system_ready(generation, cx, false)
            || !self.is_playing()
            || self.hold.held
            || self.sleep_at.is_some()
            || !self.can_seek()
            || self.problem.is_some()
            || self.detour_landing.is_some()
            || !progress.position.is_finite()
            || progress.position < 0.
            || progress.position >= progress.duration
            || !self
                .state
                .read(cx)
                .can_begin_detour(&song.video_id, &target.video_id)
        {
            return None;
        }
        Some((song.video_id.clone(), progress.position, generation))
    }

    pub fn offers_detour(&self, target: &Track, cx: &gpui::App) -> bool {
        self.detour_source(target, cx).is_some()
    }

    pub fn start_detour(&mut self, track: &Track, cx: &mut Context<Self>) {
        let Some((origin, position, generation)) = self.detour_source(track, cx) else {
            self.detour_notice(
                "Start a detour while an ordered queue is playing and its position is known.",
                cx,
            );
            return;
        };
        let Some(new_request) = self.request.checked_add(1) else {
            return;
        };
        let accepted = self.state.update(cx, |s, cx| {
            let ok = s.begin_detour(&origin, track, position, generation, new_request);
            if ok {
                s.say("Detour started. Your queue will return after this song.");
                cx.notify();
            }
            ok
        });
        if accepted {
            self.play(track.clone(), cx);
        }
    }

    pub(super) fn detour_notice(&self, text: &'static str, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.say(text);
            cx.notify();
        });
    }

    fn detour_return_allowed(&self, cx: &gpui::App, finished: bool) -> bool {
        let (Some(generation), Some(song), Some(progress)) =
            (self.generation, self.acknowledged_song(cx), self.progress)
        else {
            return false;
        };
        if self.listener_paused
            || self.hold.held
            || self.leasing
            || self.quieting
            || !self.profile_open
            || self.seeking.is_some()
            || self.sleep_at.is_some()
            || progress.buffering
            || progress.advertisement
            || self.awaiting_start
            || self.recovery.recovering()
            || self.problem.is_some()
        {
            return false;
        }
        let state = self.state.read(cx);
        let accepted = goosic_shell_support::on_air::accepted_sample(
            Some(generation),
            state.player.as_ref(),
            state
                .accounts
                .as_ref()
                .and_then(|a| a.active_account_id.as_deref()),
            false,
        );
        accepted
            && state.can_return_from_detour(self.request, generation, &song.video_id)
            && if finished {
                self.end.handled && matches!(progress.state, "ended" | "playing")
            } else {
                self.system_ready(generation, cx, false) && progress.playing()
            }
    }

    pub fn offers_detour_return(&self, cx: &gpui::App) -> bool {
        self.detour_return_allowed(cx, false)
    }

    /// A normal return claims a new lease and passes only the accepted original content time
    /// to SongPlace. OfficialSeek defers an actual seek until content after any pre-roll.
    pub fn return_from_detour(&mut self, finished: bool, cx: &mut Context<Self>) -> bool {
        if !self.detour_return_allowed(cx, finished) {
            return false;
        }
        let (Some(song), Some(generation)) = (&self.song, self.generation) else {
            return false;
        };
        let result = self.state.update(cx, |state, cx| {
            let result = state.return_from_detour(self.request, generation, &song.video_id);
            if result.is_some() {
                cx.notify();
            }
            result
        });
        let Some((original, position)) = result else {
            return false;
        };
        self.place.move_to(position);
        self.claim(original, cx);
        self.detour_landing = playback::resume_position(position).map(|target| Landing {
            target,
            began: None,
        });
        true
    }

    pub(super) fn observe_detour_return(&mut self, progress: Progress, cx: &mut Context<Self>) {
        if let Some(ok) = self
            .detour_landing
            .as_mut()
            .and_then(|l| l.observed(progress))
        {
            self.detour_landing = None;
            if !ok {
                self.detour_notice(
                    "The player didn't confirm your saved position. Use the timeline to adjust it.",
                    cx,
                );
            }
        }
    }

    /// A rejected claim has no generation. It is a response to a specific pending
    /// request, not a refusal sample, and cannot grant another lease or move to Next.
    pub(super) fn reject_pending_detour(&mut self, request: u64, cx: &mut Context<Self>) -> bool {
        if self.generation.is_some()
            || request != self.request
            || !self.awaiting_start
            || self.quieting
        {
            return false;
        }
        let Some(song) = &self.song else { return false };
        let result = self.state.update(cx, |state, cx| {
            let result = state.reject_detour_claim(request, &song.video_id);
            if result.is_some() {
                cx.notify();
            }
            result
        });
        if let Some((original, position)) = result {
            self.select_refused_original(original, position, cx);
            true
        } else {
            false
        }
    }

    fn select_refused_original(&mut self, original: Track, position: f64, cx: &mut Context<Self>) {
        self.stop(
            "Detour unavailable. Press Play to return to your queue.",
            cx,
        );
        self.song = Some(original);
        self.place.move_to(position);
    }

    /// A refused detour must not advance into the next song or restart audio. Return the
    /// original selection and position silently only for this very hearing and confirmed profile.
    pub(super) fn refuse_detour(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.state.read(cx).detour_pending() {
            return false;
        }
        let result = self
            .song
            .as_ref()
            .zip(self.generation)
            .and_then(|(song, generation)| {
                self.state.update(cx, |state, cx| {
                    let result = state.return_from_detour(self.request, generation, &song.video_id);
                    if result.is_some() {
                        cx.notify();
                    }
                    result
                })
            });
        if let Some((original, position)) = result {
            self.release();
            self.select_refused_original(original, position, cx);
        } else {
            self.detour_notice("Detour stopped. Nothing else was started.", cx);
        }
        true
    }
}
