//! The account's own side of YouTube Music: what it read and what it changed, through the web
//! host. Nothing is shown as changed before the account says it is, because YouTube Music answers
//! a change it refuses much like one it makes.
use super::accounts::Host;
use super::navigation::{answered, Direction};
use super::place::{bare_playlist, Section};
use super::playing::queued;
use super::snapshots::Reply;
use super::{Place, ShellState, Unavailable};
use crate::web_host::protocol::{
    Change, Code, Command, OwnPlaylist, Privacy, Rating, Reader, Shape,
};
use goosic_protocol::{ArtistHeader, CatalogPage};
use goosic_shell_support::catalog::{Card, CardAction, PageView, Track};
use goosic_shell_support::navigation::{EntityReference, Route};
use goosic_shell_support::queue_engine;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU64;

/// The account's list of what it liked.
pub const LIKED_MUSIC: &str = "LM";

/// A menu/dialog's verified account, not whichever profile is live on a later redraw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistIntent {
    account: String,
    profile: uuid::Uuid,
    epoch: u64,
}

/// What a request to the host was for.
#[derive(Debug, Clone)]
pub(super) enum Asked {
    Page {
        ticket: u64,
        place: Place,
    },
    /// The next part of the page on screen.
    More(u64),
    Radio(u64),
    /// The first part of Liked Music, for the hearts it lights.
    Likes,
    Playlists,
    Change(Change, String),
    /// The account's own picture.
    Picture,
    /// Whether the account has Premium.
    Membership,
    /// One of the two lists a Taste Card is filled from.
    Taste(Source),
    /// One of the lists Quick Search looks through.
    Shelf(Section),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Liked,
    Recent,
}

/// One list of the account's music, read for a Taste Card.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Heard {
    #[default]
    Unasked,
    Reading,
    /// The first part of the list, the newest first. Empty when there is nothing in it.
    Known(Vec<Track>),
    Failed,
}

/// A verified, in-memory portrait authorization. Guest cards may still use public links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortraitScope {
    pub profile: uuid::Uuid,
    pub epoch: u64,
    pub account_id: Option<String>,
}

impl PortraitScope {
    pub fn same_account(&self, other: &Self) -> bool {
        self.profile == other.profile && self.account_id == other.account_id
    }
}

/// One particular read in one card session, not merely the artist ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortraitTicket {
    pub(super) session: uuid::Uuid,
    pub(super) scope: PortraitScope,
    pub(super) request: uuid::Uuid,
}

/// The pictures at the head of an artist's page, read for a Taste Card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Portrait {
    Reading(PortraitTicket),
    Known(ArtistHeader),
    Failed,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Playlists {
    #[default]
    Unknown,
    Loading,
    Known,
    Failed,
}

/// What this session knows of the account's library.
#[derive(Default)]
pub struct Library {
    pub playlists: Vec<OwnPlaylist>,
    pub playlists_are: Playlists,
    /// Whether the account has Premium; nothing until its page has said so clearly.
    pub premium: Option<bool>,
    /// The last line logged about an advertisement on this account.
    pub(super) advertisement_note: Option<String>,
    ratings: HashMap<String, Rating>,
    saved: HashMap<String, bool>,
    subscriptions: HashMap<String, bool>,
    /// Liked Music and what was played lately, only while a Taste Card is open.
    pub taste: [Heard; 2],
    /// The library's albums and artists, once Quick Search has asked for them.
    pub(super) shelves: HashMap<Section, Vec<Card>>,
    /// By the artist's id, for as long.
    pub(super) portraits: HashMap<String, Portrait>,
    pub(super) portrait_session: Option<uuid::Uuid>,
    portrait_wanted: HashSet<String>,
}

impl ShellState {
    pub(super) fn forget_library(&mut self) {
        self.library = Library::default();
        self.copies.clear();
        // What was asked for one account must never reach the next one's profile.
        self.waiting.clear();
        self.fail_personal();
    }

    /// Reads what every screen may need of a newly active account.
    pub(super) fn read_library(&mut self) {
        if self.personal() {
            self.load_user_playlists();
            self.read(liked_music(), None, Asked::Likes);
            self.ask_host(Asked::Picture, |request_id| Command::Picture { request_id });
            self.ask_host(Asked::Membership, |request_id| Command::Membership {
                request_id,
            });
        }
    }

    /// Asks the active account's reader. False, with nothing sent, when there is none.
    pub(super) fn read(&mut self, reader: Reader, cursor: Option<NonZeroU64>, for_: Asked) -> bool {
        self.ask_host(for_, |request_id| Command::Read {
            request_id,
            reader,
            cursor,
        })
    }

    fn ask_host(&mut self, asked: Asked, command: impl FnOnce(NonZeroU64) -> Command) -> bool {
        if !self.personal() || self.host == Host::Gone {
            return false;
        }
        let request = self.next_request();
        self.asked.insert(request, asked);
        let command = command(request);
        if self.open_profile.is_some() {
            self.tell_host(command);
        } else {
            self.waiting.push(command);
        }
        true
    }

    /// Nothing asked so far will be answered.
    pub(super) fn fail_personal(&mut self) {
        let asked = std::mem::take(&mut self.asked);
        for (_, asked) in asked {
            self.not_answered(asked);
        }
    }

    pub(super) fn personal_failed(&mut self, request: NonZeroU64, code: Code) {
        let Some(asked) = self.asked.remove(&request) else {
            return;
        };
        if code == Code::SignedOut && !self.session_expired {
            self.session_expired = true;
            self.library = Library::default();
            self.copies.clear();
            self.say("Your YouTube Music session ended. Sign in again from the account menu.");
        }
        let more = matches!(asked, Asked::More(ticket) if self.current_page_request(ticket));
        self.not_answered(asked);
        // The host let the cursor go. Asking with it again would be refused every time.
        if more && code == Code::InvalidCommand && self.lose_way_on() {
            self.refresh_page();
        }
    }

    fn not_answered(&mut self, asked: Asked) {
        match asked {
            Asked::Page { ticket, place } => {
                // What the public catalog also has, it can still answer.
                if self.current_page_request(ticket) && !self.read_catalog(ticket, &place) {
                    self.finish_page(ticket, None);
                }
            }
            Asked::More(ticket) => {
                self.finish_page(ticket, None);
            }
            Asked::Radio(request) => {
                self.dispatch(queue_engine::Command::RadioFailed { request }, Vec::new())
            }
            Asked::Playlists => self.library.playlists_are = Playlists::Failed,
            Asked::Change(change, _) => {
                self.changing.retain(|one| *one != change);
                if !self.session_expired {
                    self.say("YouTube Music didn't make that change. Try again.");
                }
            }
            Asked::Taste(source) => self.library.taste[source as usize] = Heard::Failed,
            Asked::Shelf(section) => {
                self.library.shelves.remove(&section);
            }
            Asked::Likes | Asked::Picture | Asked::Membership => {}
        }
    }

    pub(super) fn personal_page(
        &mut self,
        request: NonZeroU64,
        page: CatalogPage,
        entries: Vec<Option<String>>,
        cursor: Option<NonZeroU64>,
    ) {
        match self.asked.remove(&request) {
            Some(Asked::Page { ticket, place }) => {
                let empty = page.tracks.is_empty() && page.shelves.is_empty();
                // An entity the account will not serve comes back valid and empty. The public
                // catalog may still have it.
                if empty
                    && matches!(place, Place::Entity { .. })
                    && self.current_page_request(ticket)
                    && self.read_catalog(ticket, &place)
                {
                    return;
                }
                if place.is_liked_music() {
                    self.learn_likes(&page);
                }
                self.finish_personal(ticket, page, entries, cursor);
            }
            Some(Asked::More(ticket)) => {
                self.finish_personal(ticket, page, entries, cursor);
            }
            Some(Asked::Radio(request)) => {
                let mut page = page;
                page.next_cursor = cursor.map(|handle| handle.to_string());
                self.radio_answered(request, Some(page));
            }
            Some(Asked::Likes) => self.learn_likes(&page),
            Some(Asked::Shelf(section)) => {
                let page = one_grid(PageView::from_wire(&page));
                let cards = page.shelves.into_iter().flat_map(|shelf| shelf.cards);
                self.library.shelves.insert(section, cards.collect());
            }
            Some(Asked::Taste(source)) => {
                self.library.taste[source as usize] = Heard::Known(songs(&page));
            }
            _ => {}
        }
    }

    /// The account's picture as its own page shows it. One that is new is kept with the account.
    pub(super) fn personal_picture(&mut self, request: NonZeroU64, picture: Option<String>) {
        let asked = self.asked.remove(&request);
        if let (Some(Asked::Picture), Some(picture)) = (asked, picture) {
            self.keep_picture(picture);
        }
    }

    pub(super) fn personal_membership(&mut self, request: NonZeroU64, premium: Option<bool>) {
        if let Some(Asked::Membership) = self.asked.remove(&request) {
            self.library.premium = premium;
        }
    }

    fn learn_likes(&mut self, page: &CatalogPage) {
        for id in page
            .tracks
            .iter()
            .filter_map(|track| track.video_id.clone())
        {
            // A choice made since is newer than the page.
            self.library.ratings.entry(id).or_insert(Rating::Like);
        }
    }

    // ---- For a Taste Card -------------------------------------------------------------------

    /// Reads Liked Music and the listening history afresh. False, with nothing asked, for a guest.
    pub fn read_taste(&mut self) -> bool {
        self.forget_taste();
        for (source, reader) in [
            (Source::Liked, Some(liked_music())),
            (Source::Recent, Place::History.personal_reader()),
        ] {
            let sent = reader.is_some_and(|reader| self.read(reader, None, Asked::Taste(source)));
            self.library.taste[source as usize] = if sent { Heard::Reading } else { Heard::Failed };
        }
        self.personal()
    }

    /// Liked Music, and what was played lately.
    pub fn taste(&self) -> &[Heard; 2] {
        &self.library.taste
    }

    /// A public catalog read still belongs to the currently verified card account.
    pub fn portrait_scope(&self) -> Option<PortraitScope> {
        use goosic_shell_support::{bridge::GUEST_PROFILE_ID, sidebar_pins::PinScope};
        let profile = self.inbox_profile()?;
        let snapshot = self.accounts.as_ref()?;
        if profile == GUEST_PROFILE_ID && snapshot.active_account_id.is_none() {
            return Some(PortraitScope {
                profile,
                epoch: snapshot.epoch,
                account_id: None,
            });
        }
        let confirmed = PinScope::confirmed(snapshot, Some(profile))?;
        Some(PortraitScope {
            profile: confirmed.profile,
            epoch: confirmed.epoch,
            account_id: Some(confirmed.account_id),
        })
    }

    /// One dialog's new read. An older dialog's release must not clear a newer one.
    pub fn read_taste_for(&mut self, session: uuid::Uuid) -> bool {
        let asked = self.read_taste();
        self.library.portrait_session = Some(session);
        asked
    }

    /// A superseded dialog must not observe the newer dialog's portrait or taste data.
    pub fn owns_taste_session(&self, session: uuid::Uuid) -> bool {
        self.library.portrait_session == Some(session)
    }

    pub fn forget_taste_for(&mut self, session: uuid::Uuid) {
        if self.library.portrait_session == Some(session) {
            self.forget_taste();
        }
    }

    /// Lets both lists go. An answer still on its way is ignored.
    pub fn forget_taste(&mut self) {
        self.asked
            .retain(|_, asked| !matches!(asked, Asked::Taste(_)));
        self.library.taste = Default::default();
        self.library.portraits.clear();
        self.library.portrait_session = None;
        self.library.portrait_wanted.clear();
    }

    /// Keep returned public metadata only for picks still available in this card.
    /// Outstanding reads are useful only while the corresponding row or lead is wanted.
    pub fn retain_portraits(
        &mut self,
        session: uuid::Uuid,
        scope: &PortraitScope,
        retained: &HashSet<String>,
        wanted: &HashSet<String>,
    ) {
        if self.library.portrait_session != Some(session)
            || self.portrait_scope().as_ref() != Some(scope)
        {
            return;
        }
        if self.library.portrait_wanted != *wanted {
            self.library.portrait_wanted.clone_from(wanted);
        }
        self.library.portraits.retain(|id, portrait| {
            retained.contains(id)
                && match portrait {
                    Portrait::Reading(ticket) => {
                        ticket.session == session && ticket.scope == *scope && wanted.contains(id)
                    }
                    _ => true,
                }
        });
    }

    /// Reads an artist's public page for its pictures, from the same anonymous catalog as opening
    /// it. The caller must still have the same card and verified account, and a current pick.
    pub fn read_portrait(&mut self, session: uuid::Uuid, scope: &PortraitScope, id: &str) -> bool {
        if self.library.portrait_session != Some(session)
            || self.portrait_scope().as_ref() != Some(scope)
            || !self.library.portrait_wanted.contains(id)
            || !matches!(self.portrait(id), None | Some(Portrait::Failed))
        {
            return false;
        }
        let place = Place::Entity {
            entity: EntityReference::Artist(id.to_owned()),
            title: String::new(),
        };
        let ticket = PortraitTicket {
            session,
            scope: scope.clone(),
            request: uuid::Uuid::new_v4(),
        };
        let sent = self.connection.as_ref().and_then(|connection| {
            let (command, request) = place.read()?;
            let (replies, id, ticket) = (connection.replies.clone(), id.to_owned(), ticket.clone());
            connection.client.send(command, request, move |result| {
                let page = result.ok().and_then(answered);
                let _ = replies.unbounded_send(Reply::Portrait(id, ticket, page));
            })
        });
        let now = match sent {
            Some(_) => Portrait::Reading(ticket),
            None => Portrait::Failed,
        };
        self.library.portraits.insert(id.to_owned(), now);
        true
    }

    pub fn portrait(&self, id: &str) -> Option<&Portrait> {
        self.library.portraits.get(id)
    }

    /// A response can update only its exact still-awaited read, never a new read
    /// for the same artist after a pick was removed or the card was reopened.
    pub(super) fn portrait_answered(
        &mut self,
        id: String,
        ticket: PortraitTicket,
        page: Option<CatalogPage>,
    ) -> bool {
        if self.library.portrait_session != Some(ticket.session)
            || self.portrait_scope().as_ref() != Some(&ticket.scope)
            || !self.library.portrait_wanted.contains(&id)
            || !matches!(self.portrait(&id), Some(Portrait::Reading(waiting)) if *waiting == ticket)
        {
            return false;
        }
        self.library.portraits.insert(
            id,
            match page {
                Some(page) => Portrait::Known(page.artist.unwrap_or_default()),
                None => Portrait::Failed,
            },
        );
        true
    }

    pub(super) fn fetch_personal_radio(
        &mut self,
        request: u64,
        video_id: String,
        cursor: Option<String>,
    ) -> bool {
        let cursor = match cursor.map(|text| text.parse()) {
            None => None,
            Some(Ok(handle)) => Some(handle),
            Some(Err(_)) => return false,
        };
        self.read(Reader::Radio { video_id }, cursor, Asked::Radio(request))
    }

    // ---- Changes ----------------------------------------------------------------------------

    /// Asks for one change, and says `done` once the account has made it.
    fn change(&mut self, change: Change, done: String) -> Result<(), Unavailable> {
        if self.switched_off().library_edits {
            self.say("Changing your library is turned off for now.");
            return Err(Unavailable("switchedOff"));
        }
        if self.changing.contains(&change) {
            return Ok(());
        }
        let sent = {
            let change = change.clone();
            self.ask_host(Asked::Change(change.clone(), done), |request_id| {
                Command::Change { request_id, change }
            })
        };
        if !sent {
            self.say(if self.session_expired {
                "Your YouTube Music session ended. Sign in again to change your library."
            } else {
                "Sign in to change your library."
            });
            return Err(Unavailable("account"));
        }
        self.changing.push(change);
        Ok(())
    }

    /// Whether this playlist's or artist's own change is on its way, so its button waits.
    pub fn is_changing(&self, id: &str) -> bool {
        self.changing.iter().any(|change| match change {
            Change::RatePlaylist { playlist_id, .. } => playlist_id == bare_playlist(id),
            Change::SetSubscription { channel_id, .. } => channel_id == id,
            _ => false,
        })
    }

    pub(super) fn personal_changed(
        &mut self,
        request: NonZeroU64,
        playlist_id: Option<String>,
        playlists: Vec<OwnPlaylist>,
    ) {
        let (change, done) = match self.asked.remove(&request) {
            Some(Asked::Playlists) => {
                self.library.playlists = playlists;
                self.library.playlists_are = Playlists::Known;
                return;
            }
            Some(Asked::Change(change, done)) => (change, done),
            _ => return,
        };
        self.changing.retain(|one| *one != change);
        self.say(done);
        let page = self.page_playlist().map(str::to_owned);
        let on_page = |id: &str| page.as_deref() == Some(id);
        match change {
            Change::RateTrack { video_id, status } => {
                if on_page(LIKED_MUSIC) && status != Rating::Like {
                    self.drop_rows(&video_id);
                }
                self.library.ratings.insert(video_id, status);
                self.copies.remove(&liked_music_place().key());
            }
            Change::RatePlaylist { playlist_id, saved } => {
                self.library.saved.insert(playlist_id, saved);
                self.library_changed();
            }
            Change::SetSubscription {
                channel_id,
                subscribed,
            } => {
                self.library.subscriptions.insert(channel_id, subscribed);
                self.library_changed();
            }
            Change::AddToPlaylist { playlist_id, .. } => {
                self.copies.retain(|key, _| !is_playlist(key, &playlist_id));
                // The new entry's authoritative identity is not in the acknowledgement. Read the
                // visible playlist again, and replace any already-in-flight read of its old list.
                self.after_playlist_edit(&playlist_id, true);
            }
            Change::RemoveFromPlaylist {
                playlist_id,
                set_video_id,
                ..
            } => {
                self.copies.retain(|key, _| !is_playlist(key, &playlist_id));
                if on_page(&playlist_id) {
                    if let (Some(row), Some(page)) =
                        (self.entry_row(&set_video_id), self.page.as_mut())
                    {
                        page.tracks.remove(row);
                        self.row_entries.remove(row);
                        self.rows_changed();
                    }
                }
                self.after_playlist_edit(&playlist_id, false);
            }
            Change::MovePlaylistItem {
                playlist_id,
                set_video_id,
                successor_set_video_id,
            } => {
                self.copies.retain(|key, _| !is_playlist(key, &playlist_id));
                if on_page(&playlist_id) {
                    self.move_row(&set_video_id, successor_set_video_id.as_deref());
                }
                self.after_playlist_edit(&playlist_id, false);
            }
            Change::CreatePlaylist { title, .. } => {
                self.refresh_user_playlists_after_edit();
                self.library_changed();
                if let Some(id) = playlist_id {
                    self.created = Some((id, title));
                }
            }
            Change::RenamePlaylist { playlist_id, title } => {
                if on_page(&playlist_id) {
                    if let Some(page) = &mut self.page {
                        page.title = title;
                    }
                }
                self.refresh_user_playlists_after_edit();
                self.library_changed();
            }
            Change::DeletePlaylist { playlist_id } => {
                self.library.playlists.retain(|one| one.id != playlist_id);
                self.refresh_user_playlists_after_edit();
                self.library_changed();
                self.history.retain(|key| !is_playlist(key, &playlist_id));
                if on_page(&playlist_id) {
                    let _ =
                        self.browse(Place::Library(Section::Playlists).key(), Direction::Replace);
                }
            }
            Change::SetPlaylistPrivacy { .. } | Change::ListUserPlaylists {} => {}
        }
    }

    /// The library's lists are out of date. The one on screen is read again behind the listener.
    fn library_changed(&mut self) {
        self.copies
            .retain(|key, _| !matches!(Place::parse(key), Some(Place::Library(_))));
        if matches!(Place::parse(&self.route), Some(Place::Library(_))) {
            self.refresh_page();
        }
    }

    fn drop_rows(&mut self, video_id: &str) {
        let Some(page) = &mut self.page else { return };
        let before = page.tracks.len();
        while let Some(row) = page.tracks.iter().position(|one| one.video_id == video_id) {
            page.tracks.remove(row);
            self.row_entries.remove(row);
        }
        if page.tracks.len() != before {
            self.rows_changed();
        }
    }

    fn entry_row(&self, set_video_id: &str) -> Option<usize> {
        self.row_entries
            .iter()
            .position(|entry| entry.as_deref() == Some(set_video_id))
    }

    fn move_row(&mut self, set_video_id: &str, before: Option<&str>) {
        let Some(from) = self.entry_row(set_video_id) else {
            return;
        };
        let Some(page) = &mut self.page else { return };
        let (track, entry) = (page.tracks.remove(from), self.row_entries.remove(from));
        let to = before
            .and_then(|id| {
                self.row_entries
                    .iter()
                    .position(|entry| entry.as_deref() == Some(id))
            })
            .unwrap_or(self.row_entries.len());
        page.tracks.insert(to, track);
        self.row_entries.insert(to, entry);
        self.rows_changed();
    }

    /// A listing started before an acknowledged create, rename or delete can return the old
    /// snapshot after the edit. Only the fresh request may change these playlists or their status.
    fn refresh_user_playlists_after_edit(&mut self) {
        self.asked.retain(|_, job| !matches!(job, Asked::Playlists));
        self.library.playlists_are = Playlists::Unknown;
        self.load_user_playlists();
    }

    /// ShellViewModel.Account.cs:830 LoadUserPlaylistsAsync
    pub fn load_user_playlists(&mut self) {
        if self.library.playlists_are == Playlists::Loading {
            return;
        }
        let sent = self.ask_host(Asked::Playlists, |request_id| Command::Change {
            request_id,
            change: Change::ListUserPlaylists {},
        });
        if sent {
            self.library.playlists_are = Playlists::Loading;
        }
    }

    /// ShellViewModel.Account.cs:886 RateAsync
    pub fn rate(&mut self, track: &Track, status: Rating) -> Result<(), Unavailable> {
        let title = &track.title;
        let done = match status {
            Rating::Like => format!("Added “{title}” to your liked music."),
            Rating::Dislike => format!("You won't be recommended “{title}” as often."),
            Rating::Indifferent => format!("Removed your rating from “{title}”."),
        };
        let video_id = track.video_id.clone();
        self.change(Change::RateTrack { video_id, status }, done)
    }

    /// Chooses a rating, or takes it back when it is already the one chosen.
    /// ShellViewModel.Account.cs:912 ToggleNowPlayingRatingAsync
    pub fn toggle_rating(&mut self, track: &Track, status: Rating) -> Result<(), Unavailable> {
        let chosen = self.rating_of(&track.video_id) == status;
        self.rate(track, if chosen { Rating::Indifferent } else { status })
    }

    /// ShellViewModel.Account.cs:908 RatingOf. What this session has learned; a song it has not
    /// is not known to be liked.
    pub fn rating_of(&self, video_id: &str) -> Rating {
        self.library
            .ratings
            .get(video_id)
            .copied()
            .unwrap_or(Rating::Indifferent)
    }

    /// ShellViewModel.Account.cs:923 AddToPlaylistAsync
    pub fn add_to_playlist(
        &mut self,
        playlist: &OwnPlaylist,
        track: &Track,
    ) -> Result<(), Unavailable> {
        self.change(
            Change::AddToPlaylist {
                playlist_id: bare_playlist(&playlist.id).to_owned(),
                video_id: track.video_id.clone(),
            },
            format!("Saved “{}” to {}.", track.title, playlist.title),
        )
    }

    pub fn playlist_intent(&self) -> Option<PlaylistIntent> {
        Some(PlaylistIntent {
            account: self.account()?.id.clone(),
            profile: self.inbox_profile()?,
            epoch: self.accounts.as_ref()?.epoch,
        })
    }

    pub fn playlist_intent_live(&self, intent: &PlaylistIntent) -> bool {
        self.playlist_intent().as_ref() == Some(intent)
    }

    fn check_playlist_intent(
        &mut self,
        intent: Option<&PlaylistIntent>,
    ) -> Result<(), Unavailable> {
        if intent.is_some_and(|intent| self.playlist_intent_live(intent)) {
            Ok(())
        } else {
            self.say("The account changed or is unavailable. Open the playlist action again.");
            Err(Unavailable("account"))
        }
    }

    pub fn add_to_playlist_for(
        &mut self,
        intent: &PlaylistIntent,
        playlist_id: &str,
        track: &Track,
    ) -> Result<(), Unavailable> {
        self.check_playlist_intent(Some(intent))?;
        let Some(playlist) = self.own_playlist(playlist_id).cloned() else {
            self.say("This playlist is no longer available. Open the playlist action again.");
            return Err(Unavailable("playlist"));
        };
        if track.video_id.trim().is_empty() {
            self.say("The selected song is no longer available.");
            return Err(Unavailable("song"));
        }
        self.add_to_playlist(&playlist, track)
    }

    pub fn create_playlist_for(
        &mut self,
        intent: Option<&PlaylistIntent>,
        title: &str,
        privacy: Privacy,
        first: Option<&Track>,
    ) -> Result<(), Unavailable> {
        self.check_playlist_intent(intent)?;
        if first.is_some_and(|track| track.video_id.trim().is_empty()) {
            self.say("The selected song is no longer available.");
            return Err(Unavailable("song"));
        }
        self.create_playlist(title, privacy, first)
    }

    /// The playlist on screen, by its bare id.
    pub fn page_playlist(&self) -> Option<&str> {
        self.shown_playlist.as_deref()
    }

    /// The playlist on screen is one this account may edit, and holds entries it can name.
    pub fn can_edit_page(&self) -> bool {
        self.page_playlist()
            .is_some_and(|id| self.owns_playlist(id))
            && self.row_entries.iter().any(Option::is_some)
    }

    /// Removes the song at this row, and only this occurrence of it.
    /// ShellViewModel.Account.cs:930 RemoveFromPagePlaylistAsync
    /// ShellViewModel.PlaylistEditing.cs:123 RemoveSelectedAsync
    pub fn remove_from_page_playlist(&mut self, row: usize) -> Result<(), Unavailable> {
        let (playlist_id, track, set_video_id) = self.page_entry(row)?;
        let done = format!("Removed “{}” from this playlist.", track.title);
        self.change(
            Change::RemoveFromPlaylist {
                playlist_id,
                video_id: track.video_id,
                set_video_id,
            },
            done,
        )
    }

    fn page_entry(&self, row: usize) -> Result<(String, Track, String), Unavailable> {
        let found = (|| {
            Some((
                self.page_playlist()
                    .filter(|id| self.owns_playlist(id))?
                    .to_owned(),
                self.page.as_ref()?.tracks.get(row)?.clone(),
                self.row_entries.get(row)?.clone()?,
            ))
        })();
        found.ok_or(Unavailable("playlist entry"))
    }

    /// The server's absent successor means the end of the complete playlist, not a missing entry
    /// ID or the end of its loaded portion. Recheck the current view even for a stale menu click.
    fn move_successor(&self, row: usize, up: bool) -> Result<Option<String>, Unavailable> {
        if self.is_reordered() {
            return Err(Unavailable("playlist view changed"));
        }
        let page = self.page.as_ref().ok_or(Unavailable("playlist page"))?;
        if self.row_entries.len() != page.tracks.len() {
            return Err(Unavailable("playlist entries"));
        }
        let complete_end = !page.truncated
            && self.next_cursor.is_none()
            && !self.page_cut_short
            && !self
                .settings
                .as_ref()
                .is_some_and(|settings| settings.hide_explicit);
        goosic_shell_support::playlist_move::successor(&self.row_entries, row, up, complete_end)
            .map(|target| target.map(str::to_owned))
            .ok_or(Unavailable("move target"))
    }

    pub fn can_move_in_page_playlist(&self, row: usize, up: bool) -> bool {
        self.page_entry(row).is_ok() && self.move_successor(row, up).is_ok()
    }

    /// ShellViewModel.PlaylistEditing.cs:169 MoveSelectedAsync
    pub fn move_in_page_playlist(&mut self, row: usize, up: bool) -> Result<(), Unavailable> {
        let (playlist_id, track, set_video_id) = self.page_entry(row)?;
        let successor = match self.move_successor(row, up) {
            Ok(successor) => successor,
            Err(error) => {
                self.say("The playlist order changed or is incomplete. Refresh the list and choose again.");
                return Err(error);
            }
        };
        let done = format!("Moved “{}”.", track.title);
        self.change(
            Change::MovePlaylistItem {
                playlist_id,
                set_video_id,
                successor_set_video_id: successor,
            },
            done,
        )
    }

    /// ShellViewModel.Account.cs:951 CreatePlaylistAsync
    pub fn create_playlist(
        &mut self,
        title: &str,
        privacy: Privacy,
        first: Option<&Track>,
    ) -> Result<(), Unavailable> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return Err(Unavailable("name"));
        }
        let done = match first {
            Some(track) => format!("Saved “{}” to the new playlist {title}.", track.title),
            None => format!("Created “{title}”."),
        };
        self.change(
            Change::CreatePlaylist {
                title,
                privacy,
                video_ids: first.iter().map(|track| track.video_id.clone()).collect(),
            },
            done,
        )
    }

    /// The playlist just created, once.
    pub fn take_created(&mut self) -> Option<(String, String)> {
        self.created.take()
    }

    /// ShellViewModel.Account.cs:964 RenamePagePlaylistAsync
    pub fn rename_playlist(&mut self, id: &str, title: &str) -> Result<(), Unavailable> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return Err(Unavailable("name"));
        }
        let done = format!("Renamed to “{title}”.");
        let playlist_id = bare_playlist(id).to_owned();
        self.change(Change::RenamePlaylist { playlist_id, title }, done)
    }

    /// ShellViewModel.Account.cs:979 SetPagePlaylistPrivacyAsync
    pub fn set_playlist_privacy(&mut self, id: &str, privacy: Privacy) -> Result<(), Unavailable> {
        let word = match privacy {
            Privacy::Private => "private",
            Privacy::Unlisted => "unlisted",
            Privacy::Public => "public",
        };
        let playlist_id = bare_playlist(id).to_owned();
        self.change(
            Change::SetPlaylistPrivacy {
                playlist_id,
                privacy,
            },
            format!("This playlist is now {word}."),
        )
    }

    /// There is no way back upstream; the screen confirms first.
    /// ShellViewModel.Account.cs:986 DeletePlaylistAsync
    pub fn delete_playlist(&mut self, id: &str, title: &str) -> Result<(), Unavailable> {
        let playlist_id = bare_playlist(id).to_owned();
        self.change(
            Change::DeletePlaylist { playlist_id },
            format!("Deleted “{title}”."),
        )
    }

    /// Saves a playlist someone else made to the library, or removes it.
    /// ShellViewModel.Account.cs:1003 SavePlaylistAsync
    pub fn save_playlist(&mut self, id: &str, title: &str, saved: bool) -> Result<(), Unavailable> {
        let done = if saved {
            format!("Saved “{title}” to your library.")
        } else {
            format!("Removed “{title}” from your library.")
        };
        let playlist_id = bare_playlist(id).to_owned();
        self.change(Change::RatePlaylist { playlist_id, saved }, done)
    }

    pub fn is_saved(&self, playlist: &str) -> bool {
        let known = self.library.saved.get(bare_playlist(playlist));
        known.copied().unwrap_or(false)
    }

    /// ShellViewModel.Account.cs:1025 FollowArtistAsync
    pub fn follow_artist(
        &mut self,
        channel_id: &str,
        name: &str,
        subscribed: bool,
    ) -> Result<(), Unavailable> {
        let done = if subscribed {
            format!("Subscribed to {name}.")
        } else {
            format!("Unsubscribed from {name}.")
        };
        let channel_id = channel_id.to_owned();
        self.change(
            Change::SetSubscription {
                channel_id,
                subscribed,
            },
            done,
        )
    }

    pub fn is_subscribed(&self, channel_id: &str) -> bool {
        let known = self.library.subscriptions.get(channel_id);
        known.copied().unwrap_or(false)
    }

    /// Liked Music is the account's own list, and is neither saved nor removed.
    pub fn is_liked_playlist(&self, id: &str) -> bool {
        bare_playlist(id) == LIKED_MUSIC
    }

    /// ShellViewModel.Account.cs:1062 OwnsPlaylist
    pub fn owns_playlist(&self, id: &str) -> bool {
        self.own_playlist(id).is_some()
    }

    pub fn own_playlist(&self, id: &str) -> Option<&OwnPlaylist> {
        let bare = bare_playlist(id);
        self.library
            .playlists
            .iter()
            .find(|one| bare_playlist(&one.id) == bare)
    }

    /// ShellViewModel.Account.cs:564 ShowLibrarySectionAsync
    /// The live version of each destination captured at menu opening, in that exact
    /// order. Use the same canonical IDs and first-match rule as own_playlist, but
    /// index the current list once rather than scanning it for every menu row.
    pub fn known_owned_playlist_rows<'a>(
        &'a self,
        ids: &'a [String],
    ) -> impl Iterator<Item = (&'a str, Option<&'a OwnPlaylist>)> + 'a {
        let mut known = HashMap::new();
        if self.library.playlists_are == Playlists::Known {
            for playlist in &self.library.playlists {
                known.entry(bare_playlist(&playlist.id)).or_insert(playlist);
            }
        }
        ids.iter().map(move |id| {
            (
                id.as_str(),
                known.get(bare_playlist(id)).copied(),
            )
        })
    }

    /// ShellViewModel.Settings.cs:153 OpenLibrarySectionAsync
    pub fn show_library_section(&mut self, section: Section) -> Result<(), Unavailable> {
        let here = matches!(
            Place::parse(self.loading().unwrap_or(&self.route)),
            Some(Place::Library(_))
        );
        // The library's lists are one page: Back leaves it.
        let direction = if here {
            Direction::Replace
        } else {
            Direction::Push
        };
        self.browse(Place::Library(section).key(), direction)
    }
}

pub(super) fn is_playlist(key: &str, id: &str) -> bool {
    matches!(Place::parse(key), Some(Place::Entity { entity: EntityReference::Playlist(one), .. })
        if bare_playlist(&one) == id)
}

pub(super) fn liked_music_place() -> Place {
    Place::Entity {
        entity: EntityReference::Playlist(LIKED_MUSIC.into()),
        title: "Liked Music".into(),
    }
}

/// The songs of a page in their order, whether it lists them or shelves them by day.
fn songs(page: &CatalogPage) -> Vec<Track> {
    let PageView {
        mut tracks,
        shelves,
        ..
    } = PageView::from_wire(page);
    for shelf in shelves {
        tracks.extend(
            shelf
                .cards
                .into_iter()
                .filter_map(|card| match card.action {
                    Some(CardAction::Play(track)) => Some(*track),
                    _ => None,
                }),
        );
    }
    tracks
}

fn liked_music() -> Reader {
    Reader::Browse {
        browse_id: format!("VL{LIKED_MUSIC}"),
        shape: Shape::Tracks,
    }
}

impl Place {
    /// The account's own reader for this place, when it has the better answer.
    pub(super) fn personal_reader(&self) -> Option<Reader> {
        let (browse_id, shape) = match self {
            Place::Route(Route::Home) => ("FEmusic_home".to_owned(), Shape::Shelves),
            Place::History => ("FEmusic_history".to_owned(), Shape::Auto),
            Place::Library(section) => (section.browse_id().to_owned(), Shape::Shelves),
            Place::Entity { entity, .. } => match entity {
                EntityReference::Playlist(id) => {
                    (format!("VL{}", bare_playlist(id)), Shape::Tracks)
                }
                EntityReference::Album(id) => (id.clone(), Shape::Tracks),
                // Public, and the catalog already reads them in the shape the page draws.
                EntityReference::Artist(_) | EntityReference::Category(_) => return None,
            },
            _ => return None,
        };
        Some(Reader::Browse { browse_id, shape })
    }

    pub fn is_liked_music(&self) -> bool {
        matches!(self, Place::Entity { entity: EntityReference::Playlist(id), .. }
            if bare_playlist(id) == LIKED_MUSIC)
    }

    /// Only an account has it.
    pub fn needs_account(&self) -> bool {
        matches!(self, Place::History | Place::Library(_)) || self.is_liked_music()
    }
}

/// A library section arrives as one grid, however many shelves and parts it comes in.
pub(super) fn one_grid(mut page: PageView) -> PageView {
    let mut shelves = std::mem::take(&mut page.shelves).into_iter();
    if let Some(mut first) = shelves.next() {
        for shelf in shelves {
            first.cards.extend(shelf.cards);
        }
        first.cards = goosic_shell_support::catalog::Shelf::uniqued(first.cards);
        page.shelves = vec![first];
    }
    page
}

impl ShellState {
    /// ShellViewModel.Queue.cs:829 PlayEntityAsync. An album or a playlist played from its card:
    /// it opens, and plays once it has arrived.
    pub fn play_entity(&mut self, entity: EntityReference, title: String, shuffle: bool) {
        if !self.may_change_track() {
            return;
        }
        let key = Place::Entity { entity, title }.key();
        if self.route == key && self.page.is_some() {
            self.cancel_deferred_play();
            return self.play_page(shuffle);
        }
        let _ = self.browse_to_play(key, shuffle);
    }

    /// ShellViewModel.Queue.cs:621 IsQueueEntry
    pub fn is_queued(&self, track: &Track) -> bool {
        let song = queued(track);
        self.queue()
            .entries
            .iter()
            .filter_map(|entry| self.queue_track(*entry))
            .any(|one| one.video_id == song.video_id)
    }
}
