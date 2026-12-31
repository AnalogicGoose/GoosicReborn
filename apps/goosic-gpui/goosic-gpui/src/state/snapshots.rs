//! Apply service answers on the entity thread. The channel carries typed
//! snapshots only, never a transport error that could quote request contents.
use super::lyrics::LyricsAnswer;
use super::{ShellState, Unavailable};
use goosic_protocol::{AccountsSnapshot, CatalogPage, RequestPayload, SettingsSnapshot};
use goosic_shell_support::{navigation::RepeatMode, queue_engine::Command};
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
    /// A change of account, answered or refused.
    AccountChanged(Option<AccountsSnapshot>),
    Lyrics(u64, LyricsAnswer),
    /// The album of the song with this video id; no page when it could not be asked.
    Album(String, Option<CatalogPage>),
    /// The songs Quick Search asked for.
    Quick(u64, Option<CatalogPage>),
    /// An artist's public page, read for the pictures at its head.
    Portrait(String, super::library::PortraitTicket, Option<CatalogPage>),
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
            Reply::Album(video_id, page) => self.album_answered(video_id, page),
            Reply::Quick(ticket, page) => self.quick_answered(ticket, page),
            Reply::Accounts(ticket, answer) if self.accounts_read == Some(ticket) => {
                self.accounts_read = None;
                match answer {
                    Some(snapshot) => {
                        if !self.take_snapshot(snapshot) {
                            return false;
                        }
                    }
                    None => {
                        self.accounts_failed = true;
                        self.bind_profile();
                    }
                }
                self.start_when_known();
            }
            Reply::AccountChanged(answer) => self.account_changed(answer),
            Reply::Portrait(id, ticket, page) => return self.portrait_answered(id, ticket, page),
            Reply::Lyrics(ticket, answer) => return self.lyrics_answered(ticket, answer),
            Reply::Settings(ticket, answer) if self.settings_read == Some(ticket) => {
                self.settings_read = None;
                let Some(settings) = answer else {
                    self.settings_failed = true;
                    self.start_when_known();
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
                self.start_when_known();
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
    fn a_change_to_the_same_account_keeps_its_page_and_the_one_on_its_way() {
        let mut state = ShellState::default();
        let mut account = active(1);
        assert!(apply(&mut state, account.clone()));
        let first = state.begin_page("charts".into(), Direction::Push);
        account.epoch = 2;
        account.accounts[0].avatar_url = Some("https://yt3.ggpht.com/new=s88".into());
        assert!(apply(&mut state, account.clone()));
        assert!(state.apply_reply(Reply::Page(first, Some(CatalogPage::default()))));
        assert!(state.page.is_some());
        account.epoch = 3;
        assert!(apply(&mut state, account));
        assert_eq!(state.page_epoch, state.account_scope());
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
    fn account_failure_is_not_guest_and_does_not_replace_last_saved_account() {
        let mut state = ShellState::default();
        let fail = |state: &mut ShellState| {
            let ticket = Uuid::new_v4();
            state.accounts_read = Some(ticket);
            assert!(state.apply_reply(Reply::Accounts(ticket, None)));
        };

        state.hear(crate::web_host::protocol::Event::Ready {
            engine: crate::web_host::protocol::Engine::WKWebView,
        });
        assert!(!state.account_metadata_available());
        fail(&mut state);
        assert!(state.accounts_failed && !state.account_metadata_available());
        assert!(state.sign_in().is_err());
        assert!(state.accounts.is_none());
        state.retry_accounts();
        assert!(state.accounts_failed && !state.accounts_refreshing());

        assert!(apply(&mut state, AccountsSnapshot::default()));
        assert!(state.account_metadata_available() && !state.signed_in());

        let known = active(2);
        assert!(apply(&mut state, known.clone()));
        assert!(state.account_metadata_available() && state.signed_in());

        fail(&mut state);
        assert!(!state.account_metadata_available());
        assert_eq!(state.accounts, Some(known.clone()));
        assert_eq!(state.account().unwrap().display_name, "Example");
        assert!(state.sign_in().is_err());
        assert!(state.sign_in_again().is_err());
        assert!(state.switch_account(None).is_err());
        assert!(state.remove_account(&known.accounts[0].id).is_err());

        // A stale service response cannot recover the metadata, but a current
        // snapshot at exactly the same epoch must clear a transient failure.
        assert!(!apply(&mut state, active(1)));
        assert!(!state.account_metadata_available());
        assert_eq!(state.accounts, Some(known.clone()));
        assert!(apply(&mut state, known.clone()));
        assert!(state.account_metadata_available());
        assert_eq!(state.accounts, Some(known));
    }

    fn queue_fixture(id: &str, video_id: &str) -> goosic_shell_support::catalog::Track {
        goosic_shell_support::catalog::Track {
            id: id.into(),
            title: format!("Fixture {id}"),
            subtitle: String::new(),
            artist: "Fixture artist".into(),
            artist_id: None,
            album: "Fixture album".into(),
            album_id: None,
            duration: "3:00".into(),
            video_id: video_id.into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn queue_checkpoint(account: Option<&str>) -> String {
        use goosic_shell_support::saved_queue::SavedQueue;
        SavedQueue::around(
            account,
            &[
                queue_fixture("first", "aaaaaaaaaaa"),
                queue_fixture("duplicate-one", "bbbbbbbbbbb"),
                queue_fixture("duplicate-two", "bbbbbbbbbbb"),
            ],
            2,
            Some("Fixture album"),
            Some("album:fixture"),
        )
        .unwrap()
        .to_json()
    }

    fn unknown_start(checkpoint: &str) -> ShellState {
        let mut state = ShellState::default();
        state.start(None, Some(checkpoint.into()));
        assert!(
            state.started,
            "service failure still allows anonymous browsing"
        );
        assert!(!state.account_metadata_available());
        state
    }

    fn no_play(state: &mut ShellState) {
        assert!(!state
            .take_orders()
            .iter()
            .any(|order| matches!(order, crate::state::Order::Play(_))));
    }

    #[test]
    fn unknown_account_preserves_private_checkpoint_on_quit_and_recovers_silently() {
        let known = active(2);
        let checkpoint = queue_checkpoint(known.active_account_id.as_deref());
        let mut state = unknown_start(&checkpoint);
        assert!(state.queue().entries.is_empty());
        assert_eq!(state.saved_queue.as_deref(), Some(checkpoint.as_str()));
        assert_eq!(state.queue_version(), None);
        assert_eq!(
            state.queue_to_save(),
            None,
            "quitting before recovery cannot overwrite the checkpoint"
        );
        state.clear_upcoming(1.0);
        assert_eq!(
            state.saved_queue.as_deref(),
            Some(checkpoint.as_str()),
            "empty Clear is disabled/no-op"
        );

        let ticket = Uuid::new_v4();
        state.accounts_read = Some(ticket);
        assert!(state.apply_reply(Reply::Accounts(ticket, None)));
        assert_eq!(state.saved_queue.as_deref(), Some(checkpoint.as_str()));
        assert_eq!(state.queue_to_save(), None);

        assert!(apply(&mut state, known));
        assert!(state.account_metadata_available());
        assert_eq!(state.current_track().unwrap().id, "duplicate-two");
        assert_eq!(state.queue().current, Some(2));
        assert!(state.saved_queue.is_none());
        let saved = state.queue_to_save().unwrap().unwrap();
        assert_eq!(saved, checkpoint);
        no_play(&mut state);
    }

    #[test]
    fn the_queues_left_are_there_after_a_restart_for_the_same_listener() {
        let mut state = unknown_start("");
        assert!(apply(&mut state, AccountsSnapshot::default()));
        let songs = [
            ("one", "aaaaaaaaaaa"),
            ("two", "bbbbbbbbbbb"),
            ("three", "ccccccccccc"),
        ];
        for (name, id) in songs {
            let version = state.queue_version();
            state.play_from_shelf(queue_fixture(name, id));
            assert_ne!(state.queue_version(), version);
        }
        let version = state.queue_version();
        state.left_song("bbbbbbbbbbb", Some(3.5));
        assert_ne!(state.queue_version(), version, "where they were is written");
        let before = state.ways_back();
        assert_eq!(before.len(), 2, "however briefly each played");
        assert!(before[0].detail.ends_with("0:03 in"), "{before:?}");
        let text = state.queue_to_save().unwrap().unwrap();

        let mut again = unknown_start(&text);
        assert!(again.ways_back().is_empty());
        assert!(apply(&mut again, AccountsSnapshot::default()));
        assert_eq!(again.ways_back(), before);
        assert_eq!(again.queue_to_save(), Some(Some(text.clone())));
        no_play(&mut again);
        let (song, position) = again.go_back_to_queue(0).unwrap();
        assert_eq!(
            (song.video_id.as_str(), position),
            ("bbbbbbbbbbb", Some(3.5))
        );
        assert_eq!(again.current_track().unwrap().video_id, "bbbbbbbbbbb");
        assert_eq!(again.ways_back().len(), 2);

        let mut other = unknown_start(&text);
        assert!(apply(&mut other, active(7)));
        assert!(other.ways_back().is_empty(), "they are somebody else's");

        again.clear_ways_back();
        let text = again.queue_to_save().unwrap().unwrap();
        let mut cleared = unknown_start(&text);
        assert!(apply(&mut cleared, AccountsSnapshot::default()));
        assert!(cleared.ways_back().is_empty(), "Clear lasts");

        let version = again.queue_version();
        again.undo_ways_back();
        assert_eq!(again.ways_back().len(), 2);
        assert_ne!(again.queue_version(), version, "so does Undo");
        again.clear_ways_back();
        assert!(apply(&mut again, active(7)));
        again.undo_ways_back();
        assert!(again.ways_back().is_empty(), "they are somebody else's");
    }

    #[test]
    fn clear_up_next_survives_restart_and_explicit_autoplay_on_rearms_the_save() {
        use goosic_shell_support::saved_queue::SavedQueue;
        let checkpoint = SavedQueue::around(
            None,
            &[
                queue_fixture("first", "aaaaaaaaaaa"),
                queue_fixture("second", "bbbbbbbbbbb"),
                queue_fixture("third", "ccccccccccc"),
            ],
            1,
            None,
            None,
        )
        .unwrap()
        .to_json();
        let mut state = unknown_start(&checkpoint);
        assert!(apply(&mut state, AccountsSnapshot::default()));
        state.clear_upcoming(1.0);
        assert_eq!(state.queue().entries.len(), 2);
        assert!(state.queue().autoplay);
        let text = state.queue_to_save().unwrap().unwrap();
        assert!(SavedQueue::from_json(&text).unwrap().cleared_on_purpose);
        let mut resumed = unknown_start(&text);
        assert!(apply(&mut resumed, AccountsSnapshot::default()));
        no_play(&mut resumed);
        let queue = resumed.queue();
        assert_eq!(resumed.current_track().unwrap().id, "second");
        assert!(queue.undo_deadline.is_none());
        resumed.jump_to(queue.entries[queue.current.unwrap()]);
        resumed.move_track(true, true, 0.0);
        assert!(
            !resumed.queue().radio,
            "finished deliberately cleared queue stays finished"
        );
        let before = resumed.queue_version();
        let revision = resumed.queue().revision;
        resumed.set_autoplay(false);
        assert_eq!(
            resumed.queue_version(),
            before,
            "turning off doesn't release the clear"
        );
        resumed.set_autoplay(true);
        assert_ne!(
            resumed.queue_version(),
            before,
            "save must re-arm without content changes"
        );
        assert_eq!(resumed.queue().revision, revision);
        let text = resumed.queue_to_save().unwrap().unwrap();
        assert!(!SavedQueue::from_json(&text).unwrap().cleared_on_purpose);
        let mut restarted = unknown_start(&text);
        assert!(apply(&mut restarted, AccountsSnapshot::default()));
        no_play(&mut restarted);
        assert!(!restarted.queue.cleared_on_purpose());
    }

    #[test]
    fn guest_checkpoint_requires_confirmed_guest_and_mismatch_never_restores() {
        let checkpoint = queue_checkpoint(None);
        let mut state = unknown_start(&checkpoint);
        assert!(state.queue().entries.is_empty());
        assert_eq!(state.queue_to_save(), None);
        assert!(apply(&mut state, AccountsSnapshot::default()));
        assert!(state.account_metadata_available() && !state.signed_in());
        assert_eq!(state.current_track().unwrap().id, "duplicate-two");
        assert_eq!(state.queue_to_save(), Some(Some(checkpoint)));
        no_play(&mut state);

        let known = active(3);
        let private = queue_checkpoint(known.active_account_id.as_deref());
        for mismatch in [AccountsSnapshot::default(), active(4)] {
            let mut state = unknown_start(&private);
            assert!(state.queue_to_save().is_none());
            assert!(apply(&mut state, mismatch));
            assert!(state.account_metadata_available());
            assert!(state.queue().entries.is_empty());
            assert!(state.saved_queue.is_none());
            assert_eq!(state.queue_to_save(), Some(None));
            no_play(&mut state);
        }
        let mut state = unknown_start(&queue_checkpoint(None));
        assert!(apply(&mut state, active(5)));
        assert!(state.queue().entries.is_empty());
        assert_eq!(state.queue_to_save(), Some(None));
        no_play(&mut state);
    }

    #[test]
    fn a_new_queue_chosen_while_identity_is_unknown_wins_over_the_checkpoint() {
        let mut state = unknown_start(&queue_checkpoint(None));
        state.enqueue(queue_fixture("fresh", "ccccccccccc"), false);
        assert_eq!(state.current_track().unwrap().id, "fresh");
        assert!(state.saved_queue.is_none());
        assert_eq!(state.queue_to_save(), None, "still not a confirmed guest");
        assert_eq!(
            state.queue_version(),
            None,
            "no debounce write until confirmed"
        );
        let before = state.queue();
        state.take_orders(); // The explicit choice was allowed, not a restore.
        assert!(apply(&mut state, AccountsSnapshot::default()));
        assert_eq!(state.current_track().unwrap().id, "fresh");
        assert_eq!(state.queue().revision, before.revision);
        assert!(
            state.queue_version().is_some(),
            "confirmation re-arms the save without a queue edit"
        );
        let saved = goosic_shell_support::saved_queue::SavedQueue::from_json(
            &state.queue_to_save().unwrap().unwrap(),
        )
        .unwrap();
        assert_eq!(saved.tracks[0].id, "fresh");
        no_play(&mut state);

        // Discovering a signed-in account still resets the anonymous queue;
        // the previously saved private checkpoint must not then reappear.
        let known = active(6);
        let mut state = unknown_start(&queue_checkpoint(known.active_account_id.as_deref()));
        state.enqueue(queue_fixture("fresh", "ccccccccccc"), false);
        assert!(state.saved_queue.is_none());
        assert_eq!(state.queue_to_save(), None);
        state.take_orders();
        assert!(apply(&mut state, known));
        assert!(state.queue().entries.is_empty());
        assert_eq!(state.queue_to_save(), Some(None));
        no_play(&mut state);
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
