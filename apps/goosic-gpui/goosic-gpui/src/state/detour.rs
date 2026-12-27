//! The shared engine owns entry identity and order. This adapter binds its one-shot mark
//! to a confirmed profile and hearing, keeps rich metadata and protects the disk checkpoint.
use super::{playing::queued, Order, ShellState};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::queue_engine::{Command, DetourMark};

#[derive(Debug, PartialEq, Eq)]
struct Scope {
    profile: uuid::Uuid,
    epoch: u64,
    account: Option<String>,
}

pub(super) struct Detour {
    mark: DetourMark,
    scope: Scope,
    request: u64,
    original_generation: u64,
    position: f64,
    checkpoint: String,
}

impl ShellState {
    fn detour_scope(&self) -> Option<Scope> {
        let accounts = self.accounts.as_ref()?;
        Some(Scope {
            profile: self.inbox_profile()?,
            epoch: accounts.epoch,
            account: accounts.active_account_id.clone(),
        })
    }

    fn detour_transport_clear(&self) -> bool {
        !self.advertisement
            && !self.orders.iter().any(|o| {
                matches!(
                    o,
                    Order::Play(_) | Order::Quiet | Order::SeekToStart | Order::StopForSleep
                )
            })
    }

    pub fn can_begin_detour(&self, origin: &str, target: &str) -> bool {
        self.detour.is_none()
            && self.detour_transport_clear()
            && self.detour_scope().is_some()
            && self.queue_version().is_some()
            && self.queue.can_detour(origin, target)
    }

    /// The player supplies only a real lease and an observed content time, never a slider value.
    pub fn begin_detour(
        &mut self,
        origin: &str,
        track: &Track,
        position: f64,
        generation: u64,
        new_request: u64,
    ) -> bool {
        if !position.is_finite() || position < 0. || !self.can_begin_detour(origin, &track.video_id)
        {
            return false;
        }
        let Some(scope) = self.detour_scope() else {
            return false;
        };
        if !goosic_shell_support::on_air::accepted_sample(
            Some(generation),
            self.player.as_ref(),
            scope.account.as_deref(),
            false,
        ) {
            return false;
        }
        let Some(checkpoint) = self.queue_to_save().flatten() else {
            return false;
        };
        let Some(mark) = self.queue.begin_detour(origin, queued(track)) else {
            return false;
        };
        self.cancel_deferred_play();
        self.entries.insert(mark.temporary(), track.clone());
        self.detour = Some(Detour {
            mark,
            scope,
            request: new_request,
            original_generation: generation,
            position,
            checkpoint,
        });
        true
    }

    pub fn detour_pending(&self) -> bool {
        self.detour.is_some()
    }

    fn detour_selection_matches(&self, request: u64, video: &str) -> bool {
        self.detour.as_ref().is_some_and(|d| {
            self.detour_transport_clear()
                && d.request == request
                && self.detour_scope().as_ref() == Some(&d.scope)
                && self.queue.detour_unchanged(&d.mark)
                && self
                    .entries
                    .get(&d.mark.temporary())
                    .is_some_and(|t| t.video_id == video)
        })
    }

    /// Moves the detour to the request that is loading its temporary song again. Anything
    /// else claimed leaves the mark where it was.
    pub fn retry_detour(&mut self, previous: u64, request: u64, video: &str) {
        let same = self.detour.as_ref().is_some_and(|d| {
            d.request == previous
                && self.queue.detour_unchanged(&d.mark)
                && self
                    .entries
                    .get(&d.mark.temporary())
                    .is_some_and(|t| t.video_id == video)
        });
        if let Some(detour) = self.detour.as_mut().filter(|_| same) {
            detour.request = request;
        }
    }

    pub fn can_return_from_detour(&self, request: u64, generation: u64, video: &str) -> bool {
        self.detour_selection_matches(request, video)
            && self
                .detour
                .as_ref()
                .is_some_and(|d| generation > d.original_generation)
    }

    /// Negative result of the exact pending lease request, before there was ever
    /// a new generation. This can roll back a selection, never authorize a play.
    pub fn reject_detour_claim(&mut self, request: u64, video: &str) -> Option<(Track, f64)> {
        if !self.detour_selection_matches(request, video) {
            return None;
        }
        self.restore_detour_selection()
    }

    pub fn return_from_detour(
        &mut self,
        request: u64,
        generation: u64,
        video: &str,
    ) -> Option<(Track, f64)> {
        if !self.can_return_from_detour(request, generation, video) {
            return None;
        }
        self.restore_detour_selection()
    }

    fn restore_detour_selection(&mut self) -> Option<(Track, f64)> {
        let detour = self.detour.take()?;
        if !self.queue.finish_detour(&detour.mark) {
            return None;
        }
        self.entries.remove(&detour.mark.temporary());
        self.cancel_deferred_play();
        Some((self.current_track()?.clone(), detour.position))
    }

    /// A listener choosing Keep, Next, a new queue or new queue settings wins. The temporary
    /// song becomes an ordinary queue entry in this case; no old queue overwrites that choice.
    pub fn keep_detour(&mut self) {
        self.detour = None;
    }

    /// A host loss is not permission to play anything. Return the *selection* only, without
    /// producing a playback order; never put a departed account's metadata in a different one.
    pub(super) fn unwind_detour(&mut self) {
        if let Some(detour) = self.detour.take() {
            if self.queue.finish_detour(&detour.mark) {
                self.entries.remove(&detour.mark.temporary());
            }
        }
    }

    pub(super) fn supersede_detour(&mut self, command: &Command) {
        match command {
            Command::Snapshot
            | Command::RadioLoaded { .. }
            | Command::RadioFailed { .. }
            | Command::Refused { .. }
            | Command::SetRadioAccount { .. } => {}
            _ => self.keep_detour(),
        }
    }

    pub(super) fn detour_checkpoint_entry(&self) -> Option<u64> {
        self.detour.as_ref().map(|d| d.mark.original())
    }

    pub(super) fn detour_checkpoint(&self) -> Option<Option<String>> {
        let detour = self.detour.as_ref()?;
        Some(
            (self.detour_scope().as_ref() == Some(&detour.scope))
                .then(|| detour.checkpoint.clone()),
        )
    }
}
