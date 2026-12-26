//! Verified account scope for local sidebar shortcuts. The owned playlist catalog is a separate
//! prerequisite for playlist activation; public album and artist pins need no library request.
use goosic_shell_support::sidebar_pins::PinScope;

use super::ShellState;

impl ShellState {
    pub fn sidebar_pin_scope(&self) -> Option<PinScope> {
        PinScope::confirmed(self.accounts.as_ref()?, self.inbox_profile())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        state::Playlists,
        web_host::protocol::{Engine, Event},
    };
    use goosic_protocol::{AccountSummary, AccountsSnapshot};
    use goosic_shell_support::bridge::GUEST_PROFILE_ID;
    use uuid::Uuid;

    #[test]
    fn the_pin_scope_needs_live_verified_identity_not_an_owned_playlist_catalog() {
        let profile = Uuid::from_u128(9);
        let mut state = ShellState::default();
        assert!(state.sidebar_pin_scope().is_none());
        state.hear(Event::Ready {
            engine: Engine::WKWebView,
        });
        state.take_snapshot(AccountsSnapshot::default());
        assert_eq!(state.inbox_profile(), Some(GUEST_PROFILE_ID));
        assert!(state.sidebar_pin_scope().is_none());
        state.take_snapshot(AccountsSnapshot {
            epoch: 1,
            active_account_id: Some("synthetic".into()),
            accounts: vec![AccountSummary {
                id: "synthetic".into(),
                webkit_profile_id: profile.to_string(),
                display_name: "Fixture".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        state.library.playlists_are = Playlists::Failed;
        let original = state.sidebar_pin_scope().unwrap();
        assert_eq!(original.profile, profile);
        assert_eq!(original.epoch, 1);
        assert_eq!(original.account_id, "synthetic");
        state.accounts_read = Some(Uuid::from_u128(3));
        assert!(state.sidebar_pin_scope().is_none());
        state.accounts_read = None;
        state.accounts_failed = true;
        assert!(state.sidebar_pin_scope().is_none());
        state.accounts_failed = false;
        state.session_expired = true;
        assert!(state.sidebar_pin_scope().is_none());
        state.session_expired = false;
        state.open_profile = Some(GUEST_PROFILE_ID.to_string());
        assert!(state.sidebar_pin_scope().is_none());
        state.open_profile = Some(profile.to_string());
        assert_eq!(state.sidebar_pin_scope(), Some(original));
        state.host_gone();
        assert!(state.sidebar_pin_scope().is_none());
    }
}
