//! Authority for account and playback ownership. No UI or platform playback code belongs here.

use goosic_protocol::{Owner, PlaybackState};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("owner must be claimable")]
    InvalidOwner,
    #[error("another playback owner is already active")]
    OwnerConflict,
    #[error("no playback owner is active")]
    NoActiveOwner,
    #[error("playback generation does not match the active lease")]
    GenerationMismatch,
    #[error("sample sequence must increase monotonically")]
    NonMonotonicSampleSequence,
    #[error("sample owner does not match the active lease")]
    OwnerMismatch,
}

impl CoreError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidOwner => "invalidOwner",
            Self::OwnerConflict => "ownerConflict",
            Self::NoActiveOwner => "noActiveOwner",
            Self::GenerationMismatch => "generationMismatch",
            Self::NonMonotonicSampleSequence => "nonMonotonicSampleSequence",
            Self::OwnerMismatch => "ownerMismatch",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlaybackAuthority {
    state: PlaybackState,
}

impl Default for PlaybackAuthority {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackAuthority {
    pub fn new() -> Self {
        Self {
            state: PlaybackState {
                account_id: None,
                owner: Owner::None,
                generation: 0,
                sample_sequence: 0,
            },
        }
    }

    pub fn state(&self) -> &PlaybackState {
        &self.state
    }

    pub fn change_account(
        &mut self,
        account_id: Option<String>,
        expected_generation: u64,
    ) -> Result<PlaybackState, CoreError> {
        if expected_generation != self.state.generation {
            return Err(CoreError::GenerationMismatch);
        }
        self.state.account_id = account_id;
        self.state.owner = Owner::None;
        self.state.generation = self.state.generation.saturating_add(1);
        self.state.sample_sequence = 0;
        Ok(self.state.clone())
    }

    pub fn claim(
        &mut self,
        owner: Owner,
        expected_generation: u64,
    ) -> Result<PlaybackState, CoreError> {
        if !owner.is_claimable() {
            return Err(CoreError::InvalidOwner);
        }
        if self.state.owner != Owner::None {
            return Err(CoreError::OwnerConflict);
        }
        if expected_generation != self.state.generation {
            return Err(CoreError::GenerationMismatch);
        }
        self.state.owner = owner;
        self.state.generation = self.state.generation.saturating_add(1);
        self.state.sample_sequence = 0;
        Ok(self.state.clone())
    }

    pub fn release(
        &mut self,
        owner: Owner,
        expected_generation: u64,
    ) -> Result<PlaybackState, CoreError> {
        self.validate_lease(owner, expected_generation)?;
        self.state.owner = Owner::None;
        self.state.generation = self.state.generation.saturating_add(1);
        self.state.sample_sequence = 0;
        Ok(self.state.clone())
    }

    /// Records both ordinary audio samples and advertisement markers. A marker is metadata, not
    /// a lifecycle signal: accepting one never releases the owner or changes generation.
    pub fn sample(
        &mut self,
        owner: Owner,
        expected_generation: u64,
        sequence: u64,
        _marker: Option<&str>,
    ) -> Result<PlaybackState, CoreError> {
        self.validate_lease(owner, expected_generation)?;
        if sequence <= self.state.sample_sequence {
            return Err(CoreError::NonMonotonicSampleSequence);
        }
        self.state.sample_sequence = sequence;
        Ok(self.state.clone())
    }

    fn validate_lease(&self, owner: Owner, expected_generation: u64) -> Result<(), CoreError> {
        if self.state.owner == Owner::None {
            return Err(CoreError::NoActiveOwner);
        }
        if self.state.owner != owner {
            return Err(CoreError::OwnerMismatch);
        }
        if self.state.generation != expected_generation {
            return Err(CoreError::GenerationMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_owner_can_be_active_and_generation_is_a_lease() {
        let mut authority = PlaybackAuthority::new();
        let claimed = authority.claim(Owner::OfficialWebView, 0).unwrap();
        assert_eq!(claimed.owner, Owner::OfficialWebView);
        assert_eq!(claimed.generation, 1);
        assert_eq!(
            authority.claim(Owner::OfficialWebView, 1),
            Err(CoreError::OwnerConflict),
            "a second claim while the lease is held is refused even with the current generation"
        );
        assert_eq!(
            authority.release(Owner::OfficialWebView, 0),
            Err(CoreError::GenerationMismatch)
        );
        assert_eq!(
            authority.release(Owner::OfficialWebView, 1).unwrap().owner,
            Owner::None
        );
    }

    #[test]
    fn account_change_resets_owner_generation_and_sequence() {
        let mut authority = PlaybackAuthority::new();
        let claimed = authority.claim(Owner::OfficialWebView, 0).unwrap();
        authority
            .sample(Owner::OfficialWebView, claimed.generation, 9, None)
            .unwrap();
        let reset = authority
            .change_account(Some("account-2".into()), claimed.generation)
            .unwrap();
        assert_eq!(reset.owner, Owner::None);
        assert_eq!(reset.sample_sequence, 0);
        assert_eq!(reset.generation, claimed.generation + 1);
        assert_eq!(reset.account_id.as_deref(), Some("account-2"));
    }

    #[test]
    fn account_change_requires_current_generation_and_handoff_restarts_sequence() {
        let mut authority = PlaybackAuthority::new();
        let first = authority.claim(Owner::OfficialWebView, 0).unwrap();
        authority
            .sample(Owner::OfficialWebView, first.generation, 8, None)
            .unwrap();
        assert_eq!(
            authority.change_account(Some("stale".into()), first.generation - 1),
            Err(CoreError::GenerationMismatch)
        );
        let released = authority
            .release(Owner::OfficialWebView, first.generation)
            .unwrap();
        let second = authority
            .claim(Owner::OfficialWebView, released.generation)
            .unwrap();
        assert_eq!(
            authority
                .sample(Owner::OfficialWebView, second.generation, 1, None)
                .unwrap()
                .sample_sequence,
            1
        );
    }

    #[test]
    fn samples_increase_and_advertisement_marker_does_not_teardown() {
        let mut authority = PlaybackAuthority::new();
        let claimed = authority.claim(Owner::OfficialWebView, 0).unwrap();
        let marked = authority
            .sample(
                Owner::OfficialWebView,
                claimed.generation,
                1,
                Some("advertisement"),
            )
            .unwrap();
        assert_eq!(marked.owner, Owner::OfficialWebView);
        assert_eq!(marked.generation, claimed.generation);
        assert_eq!(
            authority.sample(Owner::OfficialWebView, claimed.generation, 1, None),
            Err(CoreError::NonMonotonicSampleSequence)
        );
    }

    #[test]
    fn nothing_but_a_real_owner_can_be_claimed() {
        let mut authority = PlaybackAuthority::new();
        assert_eq!(
            authority.claim(Owner::None, 0),
            Err(CoreError::InvalidOwner)
        );
        assert_eq!(
            authority.state().generation,
            0,
            "a refused claim moves nothing"
        );
    }

    #[test]
    fn a_claim_with_a_stale_generation_is_refused_and_moves_nothing() {
        let mut authority = PlaybackAuthority::new();
        let before = authority.state().clone();
        assert_eq!(
            authority.claim(Owner::OfficialWebView, 7),
            Err(CoreError::GenerationMismatch)
        );
        assert_eq!(authority.state(), &before);
    }

    #[test]
    fn release_and_samples_need_an_active_owner() {
        let mut authority = PlaybackAuthority::new();
        assert_eq!(
            authority.release(Owner::OfficialWebView, 0),
            Err(CoreError::NoActiveOwner)
        );
        assert_eq!(
            authority.sample(Owner::OfficialWebView, 0, 1, None),
            Err(CoreError::NoActiveOwner)
        );
    }

    #[test]
    fn a_sample_from_a_previous_lease_is_refused() {
        let mut authority = PlaybackAuthority::new();
        let first = authority.claim(Owner::OfficialWebView, 0).unwrap();
        let released = authority
            .release(Owner::OfficialWebView, first.generation)
            .unwrap();
        let second = authority
            .claim(Owner::OfficialWebView, released.generation)
            .unwrap();
        assert_eq!(
            authority.sample(Owner::OfficialWebView, first.generation, 1, None),
            Err(CoreError::GenerationMismatch),
            "a late sample from the old lease must not count toward the new one"
        );
        assert_eq!(authority.state().sample_sequence, 0);
        assert!(authority
            .sample(Owner::OfficialWebView, second.generation, 1, None)
            .is_ok());
    }

    #[test]
    fn an_account_change_ends_the_lease_it_interrupts() {
        let mut authority = PlaybackAuthority::new();
        let claimed = authority.claim(Owner::OfficialWebView, 0).unwrap();
        let changed = authority.change_account(None, claimed.generation).unwrap();
        assert_eq!(
            authority.sample(Owner::OfficialWebView, claimed.generation, 1, None),
            Err(CoreError::NoActiveOwner)
        );
        assert!(authority
            .claim(Owner::OfficialWebView, changed.generation)
            .is_ok());
    }

    #[test]
    fn a_sample_may_skip_ahead_but_never_go_back() {
        let mut authority = PlaybackAuthority::new();
        let lease = authority
            .claim(Owner::OfficialWebView, 0)
            .unwrap()
            .generation;
        authority
            .sample(Owner::OfficialWebView, lease, 5, None)
            .unwrap();
        authority
            .sample(Owner::OfficialWebView, lease, 500, None)
            .unwrap();
        assert_eq!(
            authority.sample(Owner::OfficialWebView, lease, 499, None),
            Err(CoreError::NonMonotonicSampleSequence)
        );
        assert_eq!(authority.state().sample_sequence, 500);
    }

    #[test]
    fn the_generation_saturates_rather_than_wrapping_to_an_old_lease() {
        let mut authority = PlaybackAuthority::new();
        authority.state.generation = u64::MAX - 1;
        let claimed = authority
            .claim(Owner::OfficialWebView, u64::MAX - 1)
            .unwrap();
        assert_eq!(claimed.generation, u64::MAX);
        let released = authority.release(Owner::OfficialWebView, u64::MAX).unwrap();
        assert_eq!(released.generation, u64::MAX, "never wraps back to zero");
    }

    #[test]
    fn error_codes_are_distinct_and_stable() {
        let all = [
            (CoreError::InvalidOwner, "invalidOwner"),
            (CoreError::OwnerConflict, "ownerConflict"),
            (CoreError::NoActiveOwner, "noActiveOwner"),
            (CoreError::GenerationMismatch, "generationMismatch"),
            (
                CoreError::NonMonotonicSampleSequence,
                "nonMonotonicSampleSequence",
            ),
            (CoreError::OwnerMismatch, "ownerMismatch"),
        ];
        for (error, code) in &all {
            assert_eq!(error.code(), *code);
            assert!(!error.to_string().is_empty());
        }
        let mut codes: Vec<_> = all.iter().map(|(error, _)| error.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
    }

    /// A long, seeded walk of every operation with right and wrong arguments, checked against
    /// the rules the authority promises: the generation never goes back, every accepted
    /// transition moves it except a sample, a refusal changes nothing, and a sample counts only
    /// for the lease it names.
    #[test]
    fn a_random_walk_never_breaks_the_lease_rules() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        let mut authority = PlaybackAuthority::new();
        let mut accepted = 0;
        for _ in 0..20_000 {
            let before = authority.state().clone();
            // Mostly the right generation, sometimes one either side of it.
            let generation = match next(4) {
                0 => before.generation.wrapping_sub(1),
                1 => before.generation + 1,
                _ => before.generation,
            };
            let owner = if next(8) == 0 {
                Owner::None
            } else {
                Owner::OfficialWebView
            };
            let (result, is_sample) = match next(4) {
                0 => (authority.claim(owner, generation), false),
                1 => (authority.release(owner, generation), false),
                2 => (
                    authority.change_account(Some(format!("a{}", next(3))), generation),
                    false,
                ),
                _ => {
                    let sequence = before.sample_sequence + next(3);
                    (authority.sample(owner, generation, sequence, None), true)
                }
            };
            let after = authority.state().clone();
            match result {
                Ok(state) => {
                    accepted += 1;
                    assert_eq!(state, after, "the answer is the new state");
                    if is_sample {
                        assert_eq!(after.generation, before.generation);
                        assert!(after.sample_sequence > before.sample_sequence);
                        assert_eq!(after.owner, before.owner);
                    } else {
                        assert_eq!(after.generation, before.generation + 1);
                        assert_eq!(after.sample_sequence, 0);
                    }
                }
                Err(_) => assert_eq!(after, before, "a refusal changes nothing"),
            }
            if after.owner == Owner::None {
                assert_eq!(after.sample_sequence, 0, "no samples without an owner");
            }
        }
        assert!(
            accepted > 1_000,
            "the walk exercised accepted transitions ({accepted})"
        );
    }
}
