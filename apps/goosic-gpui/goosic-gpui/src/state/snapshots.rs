//! Apply service answers on the entity thread. The channel carries typed
//! snapshots only, never a transport error that could quote request contents.
use super::{ShellState, Unavailable};
use goosic_protocol::{AccountsSnapshot, CatalogPage, RequestPayload, SettingsSnapshot};
use goosic_shell_support::{login, navigation::RepeatMode, queue_engine::Command};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(super) enum Read {
    Accounts,
    Settings,
}

pub(super) enum Reply {
    Page(u64, Option<CatalogPage>),
    Radio(u64, Option<CatalogPage>),
    Accounts(Uuid, Option<AccountsSnapshot>),
    Settings(Uuid, Option<SettingsSnapshot>),
}

impl ShellState {
    pub(super) fn read_snapshot(&mut self, kind: Read) -> Result<(), Unavailable> {
        let connection = self.connection.as_ref().ok_or(Unavailable("service"))?;
        let sender = connection.replies.clone();
        let ticket = Uuid::new_v4();
        let command = match kind {
            Read::Accounts => {
                self.accounts_read = Some(ticket);
                "accounts.get"
            }
            Read::Settings => {
                self.settings_read = Some(ticket);
                "settings.get"
            }
        };
        if connection
            .client
            .send(command, RequestPayload::default(), move |result| {
                let payload = result.ok().filter(|r| r.ok).and_then(|r| r.payload);
                let reply = match kind {
                    Read::Accounts => Reply::Accounts(ticket, payload.and_then(|p| p.accounts)),
                    Read::Settings => Reply::Settings(ticket, payload.and_then(|p| p.settings)),
                };
                let _ = sender.unbounded_send(reply);
            })
            .is_none()
        {
            // A closed ServiceClient also invokes its completion with the failure.
            return Err(Unavailable("service"));
        }
        Ok(())
    }

    // An initial guest snapshot must not invalidate an anonymous Home request.
    pub(super) fn account_scope(&self) -> Option<u64> {
        self.accounts
            .as_ref()
            .filter(|s| s.active_account_id.is_some())
            .map(|s| s.epoch)
    }

    pub(super) fn apply_reply(&mut self, reply: Reply) -> bool {
        match reply {
            Reply::Page(ticket, page) if self.current_page_request(ticket) => {
                self.finish_page(ticket, page);
            }
            Reply::Radio(request, page) => self.radio_answered(request, page),
            Reply::Accounts(ticket, answer) if self.accounts_read == Some(ticket) => {
                self.accounts_read = None;
                let Some(snapshot) = answer else {
                    self.accounts_failed = true;
                    return true;
                };
                let old = self.accounts.as_ref();
                if !login::accepts_snapshot_epoch(
                    snapshot.epoch,
                    old.map_or(0, |s| s.epoch),
                    old.is_none(),
                ) {
                    return false;
                }
                let active = login::active_account(&snapshot);
                if snapshot.active_account_id.is_some() && active.is_none() {
                    self.accounts_failed = true;
                    return true;
                }
                let previous = old.and_then(login::active_account);
                if previous.map(|a| (&a.id, &a.webkit_profile_id))
                    != active.map(|a| (&a.id, &a.webkit_profile_id))
                {
                    self.pending = None;
                    self.page = None;
                    self.page_failed = false;
                    self.failed = None;
                    self.advertisement = false;
                    self.page_epoch = None;
                    self.next_cursor = None;
                    self.history.clear();
                    self.route.clear();
                    self.player = None;
                    self.lyrics = None;
                    self.dispatch(Command::Reset, Vec::new());
                    self.orders.clear();
                    self.dispatch(
                        Command::SetRadioAccount {
                            account_id: snapshot.active_account_id.clone(),
                        },
                        Vec::new(),
                    );
                }
                self.accounts = Some(snapshot);
                self.accounts_failed = false;
            }
            Reply::Settings(ticket, answer) if self.settings_read == Some(ticket) => {
                self.settings_read = None;
                let Some(settings) = answer else {
                    self.settings_failed = true;
                    return true;
                };
                if self.settings.is_none() {
                    self.dispatch(
                        Command::Configure {
                            shuffle: settings.shuffle,
                            repeat: RepeatMode::from_raw(&settings.repeat_mode)
                                .unwrap_or(RepeatMode::Off),
                            autoplay: settings.autoplay,
                        },
                        Vec::new(),
                    );
                }
                self.settings = Some(settings);
                self.settings_failed = false;
                // Home can arrive before the settings that say what to leave out of it.
                self.page = self.page.take().map(|page| self.shown(page));
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::navigation::Direction;
    use goosic_protocol::AccountSummary;

    fn active(epoch: u64) -> AccountsSnapshot {
        let id = Uuid::new_v4().to_string();
        AccountsSnapshot {
            active_account_id: Some(id.clone()),
            epoch,
            accounts: vec![AccountSummary {
                id,
                webkit_profile_id: Uuid::new_v4().to_string(),
                display_name: "Example".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        }
    }

    fn apply(state: &mut ShellState, snapshot: AccountsSnapshot) -> bool {
        let ticket = Uuid::new_v4();
        state.accounts_read = Some(ticket);
        state.apply_reply(Reply::Accounts(ticket, Some(snapshot)))
    }

    #[test]
    fn guest_discovery_keeps_home_but_a_new_account_discards_pending_work() {
        let mut state = ShellState::default();
        let first = state.begin_page("home".into(), Direction::Push);
        assert!(apply(&mut state, AccountsSnapshot::default()));
        assert!(state.apply_reply(Reply::Page(first, Some(CatalogPage::default()))));
        let next = state.begin_page("charts".into(), Direction::Push);
        assert!(apply(&mut state, active(2)));
        assert!(state.page.is_none());
        assert!(!state.apply_reply(Reply::Page(next, Some(CatalogPage::default()))));
        assert!(state.history.is_empty() && state.route.is_empty());
    }

    #[test]
    fn late_and_incomplete_account_responses_cannot_replace_the_last_good_snapshot() {
        let mut state = ShellState::default();
        let expected = active(4);
        assert!(apply(&mut state, expected.clone()));
        assert!(!apply(&mut state, active(3)));
        assert!(!state.apply_reply(Reply::Accounts(Uuid::new_v4(), Some(active(5)))));
        let mut malformed = active(6);
        malformed.accounts.clear();
        assert!(apply(&mut state, malformed));
        assert!(state.accounts_failed);
        assert_eq!(state.accounts, Some(expected));
    }

    #[test]
    fn settings_initialise_the_shared_queue_and_survive_a_failed_refresh() {
        let mut state = ShellState::default();
        assert!(state.load_settings().is_err());
        assert!(state.refresh_accounts().is_err());
        let settings: SettingsSnapshot = serde_json::from_value(serde_json::json!({
            "theme":"system","volume":0.25,"muted":true,"autoplay":false,
            "lastRoute":"home","queueVisible":false,"shuffle":true,"repeatMode":"one",
            "importedFromLegacy":false,"legacyAvailable":false
        }))
        .unwrap();
        let ticket = Uuid::new_v4();
        state.settings_read = Some(ticket);
        assert!(!state.apply_reply(Reply::Settings(Uuid::new_v4(), None)));
        assert!(state.apply_reply(Reply::Settings(ticket, Some(settings.clone()))));
        let queue = state.queue.snapshot();
        assert!(queue.shuffle && !queue.autoplay);
        assert_eq!(queue.repeat, RepeatMode::One);
        state.settings_read = Some(ticket);
        assert!(state.apply_reply(Reply::Settings(ticket, None)));
        assert!(state.settings_failed);
        assert_eq!(state.settings, Some(settings));
    }
}
