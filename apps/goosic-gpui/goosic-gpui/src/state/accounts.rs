//! Who is signed in. The web host holds the sign-in itself; the service keeps what the account is
//! called and which one is active; this keeps the two in step.
//!
//! One change runs at a time, and always in the same order: playback is quiet and its lease given
//! back before Rust is asked to change the account, and the host changes profile only after Rust
//! has. A sign-in is finished only once the host has kept its profile, and nothing of the session
//! it renews is deleted before that. A change that fails leaves the account that was there.
use super::playing::Order;
use super::{ShellState, Unavailable};
use crate::web_host::protocol::{Command, Event, LoginState, StagedAccount};
use goosic_protocol::{AccountSummary, AccountUpsert, AccountsSnapshot, RequestPayload};
use goosic_shell_support::{bridge::GUEST_PROFILE_ID, login, queue_engine};
use std::num::NonZeroU64;

/// What the host was last heard to be.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Host {
    #[default]
    Starting,
    Ready,
    Gone,
}

#[derive(Debug, Clone)]
pub(super) enum Work {
    /// The sign-in window is open. Nothing has changed, and music may go on.
    SigningIn {
        request: NonZeroU64,
        renewing: Option<AccountSummary>,
    },
    /// The new account is being stored.
    Storing(SignedIn),
    /// Playback is stopping, or Rust is changing the account.
    Changing(Change),
    /// Rust has made the account active, as this snapshot says, and the host is keeping its profile.
    Keeping(SignedIn, AccountsSnapshot),
}

#[derive(Debug, Clone)]
pub(super) struct SignedIn {
    request: NonZeroU64,
    id: String,
    name: String,
    /// What was stored under this id before, when an ended session is renewed.
    previous: Option<AccountSummary>,
}

#[derive(Debug, Clone)]
pub(super) enum Change {
    SignIn(SignedIn),
    /// Back to the account that was active before a new one whose profile was not kept.
    Undo(SignedIn),
    /// To an account, or to the guest.
    Switch(Option<String>),
    Remove(AccountSummary),
}

fn upsert(account: &AccountSummary) -> AccountUpsert {
    AccountUpsert {
        id: Some(account.id.clone()),
        webkit_profile_id: account.webkit_profile_id.clone(),
        display_name: account.display_name.clone(),
        email: account.email.clone(),
        channel: account.channel.clone(),
        avatar_url: account.avatar_url.clone(),
    }
}

impl ShellState {
    pub fn account(&self) -> Option<&AccountSummary> {
        self.accounts.as_ref().and_then(login::active_account)
    }

    pub fn signed_in(&self) -> bool {
        self.account().is_some()
    }

    /// The account can answer: it is signed in and its session has not ended.
    pub(super) fn personal(&self) -> bool {
        self.signed_in() && !self.session_expired
    }

    /// A change of account is under way, so its controls wait.
    pub fn account_busy(&self) -> bool {
        self.work.is_some()
    }

    /// Playback has been told to stop for a change of account.
    pub(super) fn changing_account(&self) -> bool {
        matches!(
            self.work,
            Some(Work::Storing(_) | Work::Changing(_) | Work::Keeping(..))
        )
    }

    fn may_change_account(&mut self) -> Result<(), Unavailable> {
        if self.work.is_some() {
            return Err(Unavailable("account"));
        }
        if self.advertisement {
            self.say("Accounts can change once the advertisement finishes.");
            return Err(Unavailable("advertisement"));
        }
        Ok(())
    }

    /// ShellViewModel.Account.cs:347 SignInAsync. The window is the host's own.
    pub fn sign_in(&mut self) -> Result<(), Unavailable> {
        self.begin_sign_in(None)
    }

    /// Renews the active account's ended session. It keeps its id and its place in the list.
    pub fn sign_in_again(&mut self) -> Result<(), Unavailable> {
        let account = self.account().cloned();
        self.begin_sign_in(account)
    }

    fn begin_sign_in(&mut self, renewing: Option<AccountSummary>) -> Result<(), Unavailable> {
        self.may_change_account()?;
        if self.host != Host::Ready {
            self.say("Goosic can't open the sign-in window right now.");
            return Err(Unavailable("web host"));
        }
        let request = self.next_request();
        self.work = Some(Work::SigningIn { request, renewing });
        self.tell_host(Command::Begin {
            request_id: request,
        });
        self.say("Sign in to YouTube Music in the window that opened.");
        Ok(())
    }

    /// ShellViewModel.Account.cs:423 SwitchAccountAsync. No account is the guest.
    pub fn switch_account(&mut self, account_id: Option<String>) -> Result<(), Unavailable> {
        if account_id.as_deref() == self.account().map(|account| account.id.as_str()) {
            return Ok(());
        }
        self.may_change_account()?;
        self.quiet(Change::Switch(account_id));
        Ok(())
    }

    /// ShellViewModel.Account.cs:480 SignOutAsync
    pub fn sign_out(&mut self) -> Result<(), Unavailable> {
        let id = self.account().ok_or(Unavailable("account"))?.id.clone();
        self.remove_account(&id)
    }

    /// Forgets an account and deletes its sign-in from this computer.
    pub fn remove_account(&mut self, id: &str) -> Result<(), Unavailable> {
        self.may_change_account()?;
        let account = self
            .accounts
            .iter()
            .flat_map(|snapshot| &snapshot.accounts)
            .find(|account| account.id == id)
            .cloned()
            .ok_or(Unavailable("account"))?;
        self.quiet(Change::Remove(account));
        Ok(())
    }

    fn quiet(&mut self, change: Change) {
        self.work = Some(Work::Changing(change));
        self.orders.retain(|order| !matches!(order, Order::Play(_)));
        self.orders.push(Order::Quiet);
    }

    /// The player has stopped and nothing holds the lease, which is at `generation`. Nothing when
    /// that could not be settled.
    pub fn quieted(&mut self, generation: Option<u64>) {
        let Some(Work::Changing(change)) = &self.work else {
            return;
        };
        let account_id = match change {
            Change::SignIn(signed_in) => Some(signed_in.id.clone()),
            Change::Undo(_) => self.account().map(|account| account.id.clone()),
            Change::Switch(target) => target.clone(),
            Change::Remove(account) => Some(account.id.clone()),
        };
        let command = match change {
            Change::Remove(_) => "accounts.remove",
            _ => login::activation_command(account_id.as_deref()),
        };
        let payload = RequestPayload {
            account_id,
            generation,
            ..Default::default()
        };
        if generation.is_none() || !self.ask_accounts(command, payload) {
            self.account_changed(None);
        }
    }

    /// Sends an account command whose answer comes back as `Reply::AccountChanged`.
    fn ask_accounts(&mut self, command: &str, payload: RequestPayload) -> bool {
        let Some(connection) = &self.connection else {
            return false;
        };
        let replies = connection.replies.clone();
        // A closed client answers too, with its failure.
        connection.client.send(command, payload, move |result| {
            let accounts = result
                .ok()
                .filter(|answer| answer.ok)
                .and_then(|answer| answer.payload)
                .and_then(|payload| payload.accounts);
            let _ = replies.unbounded_send(super::snapshots::Reply::AccountChanged(accounts));
        });
        true
    }

    /// Rust's answer to the change under way, or nothing when it refused.
    pub(super) fn account_changed(&mut self, answer: Option<AccountsSnapshot>) {
        match (self.work.take(), answer) {
            (Some(Work::Storing(signed_in)), Some(snapshot)) => {
                // A renewed account is active already, and its new profile is not the host's to
                // open until the sign-in is committed.
                if signed_in.previous.is_none() {
                    self.take_snapshot(snapshot);
                }
                self.quiet(Change::SignIn(signed_in));
            }
            (Some(Work::Storing(signed_in) | Work::Changing(Change::SignIn(signed_in))), None) => {
                self.abandon(signed_in);
            }
            (Some(Work::Changing(Change::SignIn(signed_in))), Some(snapshot)) => {
                let request_id = signed_in.request;
                self.work = Some(Work::Keeping(signed_in, snapshot));
                if self.host == Host::Ready {
                    self.tell_host(Command::Commit { request_id });
                } else {
                    self.not_kept();
                }
            }
            // Whether or not Rust went back, the new account has no sign-in to keep.
            (Some(Work::Changing(Change::Undo(signed_in))), _) => self.forget(signed_in),
            (Some(Work::Changing(change)), Some(snapshot)) => {
                self.move_to(snapshot);
                match change {
                    Change::SignIn(_) | Change::Undo(_) => {}
                    Change::Switch(None) => self.say("Browsing as a guest."),
                    Change::Switch(Some(_)) => {
                        let name = self.account().map(|account| account.display_name.clone());
                        self.say(format!("Switched to {}.", name.unwrap_or_default()));
                    }
                    Change::Remove(account) => {
                        self.say(format!("Signed out of {}.", account.display_name));
                        self.erase(account.webkit_profile_id);
                    }
                }
            }
            (Some(Work::Changing(change)), None) => {
                self.say(match change {
                    Change::Remove(_) => "Goosic couldn't sign out. Try again.",
                    _ => "Goosic couldn't switch accounts. Try again.",
                });
                let _ = self.refresh_accounts();
            }
            (work, _) => self.work = work,
        }
    }

    /// Moves to the account Rust has made active.
    fn move_to(&mut self, snapshot: AccountsSnapshot) {
        self.session_expired = false;
        let same = self.account().map(|a| a.webkit_profile_id.clone())
            == login::active_account(&snapshot).map(|a| a.webkit_profile_id.clone());
        self.take_snapshot(snapshot);
        if same {
            // The lease went back, so the queue has nothing playing.
            self.go_home();
        }
    }

    /// The host has kept the new profile, so the sign-in is done and an old one can go.
    fn kept(&mut self) {
        let Some(Work::Keeping(signed_in, snapshot)) = self.work.take() else {
            return;
        };
        self.move_to(snapshot);
        if let Some(old) = signed_in.previous {
            self.erase(old.webkit_profile_id);
        }
        self.say(format!("Signed in as {}.", signed_in.name));
    }

    /// The host could not keep the new profile, which is gone. Rust has it active already.
    fn not_kept(&mut self) {
        match self.work.take() {
            // The same account, so its earlier profile is all there is to put back.
            Some(Work::Keeping(signed_in, _)) if signed_in.previous.is_some() => {
                self.forget(signed_in)
            }
            Some(Work::Keeping(signed_in, _)) => self.quiet(Change::Undo(signed_in)),
            work => self.work = work,
        }
    }

    /// Whether the host is keeping the profile of this request.
    fn keeping(&self, request_id: NonZeroU64) -> bool {
        matches!(&self.work, Some(Work::Keeping(signed_in, _)) if signed_in.request == request_id)
    }

    /// A sign-in that could not be stored or activated keeps nothing.
    fn abandon(&mut self, signed_in: SignedIn) {
        self.tell_host(Command::Cancel {
            request_id: signed_in.request,
        });
        self.forget(signed_in);
    }

    /// Takes back what was stored of a sign-in that did not finish.
    fn forget(&mut self, signed_in: SignedIn) {
        self.say("Goosic couldn't finish signing in. Try again.");
        if let Some(connection) = &self.connection {
            let (command, payload) = match &signed_in.previous {
                Some(previous) => (
                    "accounts.upsert",
                    RequestPayload {
                        account: Some(upsert(previous)),
                        ..Default::default()
                    },
                ),
                None => (
                    "accounts.remove",
                    RequestPayload {
                        account_id: Some(signed_in.id),
                        ..Default::default()
                    },
                ),
            };
            connection.client.send(command, payload, |_| {});
        }
        let _ = self.refresh_accounts();
    }

    fn erase(&mut self, webkit_profile_id: String) {
        self.tell_host(Command::Erase { webkit_profile_id });
    }

    fn staged(&mut self, request: NonZeroU64, account: StagedAccount) {
        let renewing = match &self.work {
            Some(Work::SigningIn {
                request: asked,
                renewing,
            }) if *asked == request => renewing.clone(),
            // Nobody is waiting for it any more.
            _ => {
                return self.tell_host(Command::Cancel {
                    request_id: request,
                })
            }
        };
        let (new_id, webkit_profile_id, name) = account.into_parts();
        let id = renewing.as_ref().map_or(new_id, |old| old.id.clone());
        self.work = Some(Work::Storing(SignedIn {
            request,
            id: id.clone(),
            name: name.clone(),
            previous: renewing,
        }));
        let payload = RequestPayload {
            account: Some(AccountUpsert {
                id: Some(id),
                webkit_profile_id,
                display_name: name,
                email: None,
                channel: None,
                avatar_url: None,
            }),
            ..Default::default()
        };
        if !self.ask_accounts("accounts.upsert", payload) {
            self.account_changed(None);
        }
    }

    /// The host staged this sign-in, and Rust was asked to store it.
    #[cfg(test)]
    pub(super) fn stored_for_test(
        &mut self,
        request: NonZeroU64,
        id: &str,
        name: &str,
        previous: Option<AccountSummary>,
    ) {
        self.work = Some(Work::Storing(SignedIn {
            request,
            id: id.into(),
            name: name.into(),
            previous,
        }));
    }

    /// Everything the web host says that is not about the song playing.
    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Ready { .. } => {
                self.host = Host::Ready;
                self.open_profile = None;
                self.bind_profile();
            }
            Event::Staged {
                request_id,
                account,
            } => self.staged(request_id, account),
            Event::Login { request_id, state } if self.keeping(request_id) => {
                if state == LoginState::SignedIn {
                    self.kept();
                } else {
                    self.not_kept();
                }
            }
            Event::Login { request_id, state } => {
                let ours = matches!(&self.work,
                    Some(Work::SigningIn { request, .. }) if *request == request_id);
                if ours && state != LoginState::SignedIn {
                    self.work = None;
                    self.say(if state == LoginState::Cancelled {
                        "Sign-in was cancelled."
                    } else {
                        "Sign-in didn't finish. Try again."
                    });
                }
            }
            Event::Page {
                request_id,
                page,
                entries,
                cursor,
            } => self.personal_page(request_id, *page, entries, cursor),
            Event::Changed {
                request_id,
                playlist_id,
                playlists,
            } => self.personal_changed(request_id, playlist_id, playlists),
            Event::Error {
                code,
                request_id: Some(request_id),
            } => {
                if matches!(&self.work,
                    Some(Work::SigningIn { request, .. }) if *request == request_id)
                {
                    self.work = None;
                    self.say("Goosic can't open the sign-in window right now.");
                }
                if self.keeping(request_id) {
                    self.not_kept();
                }
                self.personal_failed(request_id, code);
            }
            _ => {}
        }
    }

    /// The host exited. What it was asked will not be answered.
    pub fn host_gone(&mut self) {
        self.host = Host::Gone;
        self.open_profile = None;
        self.waiting.clear();
        if matches!(self.work, Some(Work::SigningIn { .. })) {
            self.work = None;
        }
        self.not_kept();
        self.fail_personal();
    }

    /// Another host is starting in its place.
    pub fn host_starting(&mut self) {
        self.host = Host::Starting;
    }

    pub(super) fn tell_host(&mut self, command: Command) {
        self.orders.push(Order::Host(command));
    }

    /// Whether the playback host is up and has said so.
    pub fn host_is_ready(&self) -> bool {
        self.host == Host::Ready
    }

    pub(super) fn next_request(&mut self) -> NonZeroU64 {
        self.last_request += 1;
        NonZeroU64::new(self.last_request).expect("counted from one")
    }

    /// Opens the active account's profile, or the guest's, once it is known which. Until then
    /// nothing opens: a song must not play as someone else.
    pub(super) fn bind_profile(&mut self) {
        if self.host != Host::Ready || (self.accounts.is_none() && !self.accounts_failed) {
            return;
        }
        let wanted = self
            .account()
            .map_or(GUEST_PROFILE_ID.to_string(), |account| {
                account.webkit_profile_id.clone()
            });
        if self.open_profile.as_ref() == Some(&wanted) {
            return;
        }
        if let Some(webkit_profile_id) = self.open_profile.replace(wanted.clone()) {
            self.tell_host(Command::Close { webkit_profile_id });
        }
        self.tell_host(Command::Open {
            webkit_profile_id: wanted,
        });
        for command in std::mem::take(&mut self.waiting) {
            self.tell_host(command);
        }
    }

    /// Takes up a snapshot, unless it is older than the one held or names an account it does not
    /// hold. A different active account starts the shell over.
    pub(super) fn take_snapshot(&mut self, snapshot: AccountsSnapshot) -> bool {
        let old = self.accounts.as_ref();
        if !login::accepts_snapshot_epoch(snapshot.epoch, old.map_or(0, |s| s.epoch), old.is_none())
        {
            return false;
        }
        let active = login::active_account(&snapshot);
        if snapshot.active_account_id.is_some() && active.is_none() {
            self.accounts_failed = true;
            self.bind_profile();
            return true;
        }
        let previous = old.and_then(login::active_account);
        let changed = previous.map(|a| (&a.id, &a.webkit_profile_id))
            != active.map(|a| (&a.id, &a.webkit_profile_id));
        let active_id = snapshot.active_account_id.clone();
        if changed {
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
            self.lyrics.clear();
            self.session_expired = false;
            self.forget_library();
            self.dispatch(queue_engine::Command::Reset, Vec::new());
            self.orders
                .retain(|order| matches!(order, Order::Host(_) | Order::Quiet));
        }
        self.accounts = Some(snapshot);
        self.accounts_failed = false;
        self.bind_profile();
        if changed {
            self.dispatch(
                queue_engine::Command::SetRadioAccount {
                    account_id: active_id,
                },
                Vec::new(),
            );
            self.read_library();
            if self.started {
                self.go_home();
            }
        }
        true
    }
}
