//! Service callbacks run off the UI thread. Only the current request may commit.
use super::library::{is_playlist, one_grid, Asked};
use super::place::bare_playlist;
use super::{snapshots::Reply, Place, ShellState, Unavailable};
use futures::{channel::mpsc, StreamExt};
use goosic_protocol::{CatalogPage, RequestPayload, ResponseEnvelope};
use goosic_shell_support::catalog::{PageView, Track};
use goosic_shell_support::client::ServiceClient;
use goosic_shell_support::navigation::{EntityReference, Route};
use std::num::NonZeroU64;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Push,
    Replace,
    Back,
    Continue,
    /// The page on screen, read again behind the listener.
    Refresh,
}

pub(super) struct Pending {
    ticket: u64,
    route: String,
    direction: Direction,
    epoch: Option<u64>,
    /// Only a request from the card's explicit Play/Shuffle action may launch its result.
    play: Option<bool>,
}

/// A retry can repeat exactly the action that failed, rather than inheriting an unrelated
/// navigation's playback intent.
pub(super) struct Failed {
    route: String,
    direction: Direction,
    play: Option<bool>,
}

pub(super) struct Connection {
    pub(super) client: Arc<ServiceClient>,
    pub(super) replies: mpsc::UnboundedSender<Reply>,
}

/// What answered a page: its rows' playlist entries, and whether the account's reader did.
#[derive(Default)]
pub(super) struct Origin {
    pub(super) entries: Vec<Option<String>>,
    pub(super) personal: bool,
}

/// A copy of a page the account answered, for the next visit. It keeps the way on, because the copy
/// stands when it cannot be read again and must not pass for the whole list.
pub(super) struct Copy {
    page: PageView,
    entries: Vec<Option<String>>,
    cursor: Option<String>,
}

/// The page in an answer. The catalog reports one it found nothing for as a refusal; that is an
/// empty page, not one to try again.
pub(super) fn answered(answer: ResponseEnvelope) -> Option<CatalogPage> {
    if answer
        .error
        .is_some_and(|error| error.code == "catalogEmpty")
    {
        return Some(CatalogPage::default());
    }
    answer.payload.filter(|_| answer.ok)?.catalog
}

impl ShellState {
    /// ShellViewModel.StartAsync wiring. Reuse the shell's single private service.
    pub fn connected(client: Arc<ServiceClient>, cx: &mut gpui::Context<Self>) -> Self {
        let (replies, mut receiver) = mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(reply) = receiver.next().await {
                if this
                    .update(cx, |state, cx| {
                        if state.apply_reply(reply) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            connection: Some(Connection { client, replies }),
            ..Self::default()
        }
    }

    pub(super) fn browse(
        &mut self,
        route: String,
        direction: Direction,
    ) -> Result<(), Unavailable> {
        // Ordinary Open never inherits a previous Play/Shuffle, even for the identical route.
        self.browse_with_play(route, direction, None)
    }

    pub(super) fn browse_to_play(
        &mut self,
        route: String,
        shuffle: bool,
    ) -> Result<(), Unavailable> {
        self.browse_with_play(route, Direction::Push, Some(shuffle))
    }

    fn browse_with_play(
        &mut self,
        route: String,
        direction: Direction,
        play: Option<bool>,
    ) -> Result<(), Unavailable> {
        let place = Place::parse(&route).ok_or(Unavailable("catalog route"))?;
        if matches!(place, Place::Route(Route::Search | Route::Settings))
            || place.needs_account() && !self.personal()
        {
            // Settings and the Search page before a search are the shell's own, and what only an
            // account has is asked for by signing in. There is nothing to read.
            let ticket = self.begin_page_with_play(route, direction, play);
            self.finish_page(ticket, Some(CatalogPage::default()));
            return Ok(());
        }
        if place == Place::ListenLater {
            // On this device, so there is nothing to wait for.
            let ticket = self.begin_page(route, direction);
            if self.finish_page(ticket, Some(CatalogPage::default())) {
                let page = self.later_page();
                self.put_page(page, Vec::new(), play, false);
            }
            return Ok(());
        }
        if direction == Direction::Continue {
            return self.read_more(route);
        }
        let reader = place.personal_reader().filter(|_| self.personal());
        if let Some(reader) = reader {
            let quick = direction != Direction::Refresh && self.show_copy(&route, direction, play);
            let ticket = self.begin_page_with_play(
                route,
                if quick { Direction::Refresh } else { direction },
                if quick { None } else { play },
            );
            let asked = Asked::Page {
                ticket,
                place: place.clone(),
            };
            if !self.read(reader, None, asked) && !self.read_catalog(ticket, &place) {
                self.finish_page(ticket, None);
                return Err(Unavailable("account"));
            }
            return Ok(());
        }
        let ticket = self.begin_page_with_play(route, direction, play);
        if !self.read_catalog(ticket, &place) {
            self.finish_page(ticket, None);
            return Err(Unavailable("service"));
        }
        Ok(())
    }

    /// Asks the public catalog for a page already begun. False when it cannot answer it.
    pub(super) fn read_catalog(&mut self, ticket: u64, place: &Place) -> bool {
        let Some((command, request)) = place.read() else {
            return false;
        };
        self.send_page(ticket, command, request)
    }

    fn send_page(&self, ticket: u64, command: &str, request: RequestPayload) -> bool {
        let Some(connection) = self.connection.as_ref() else {
            return false;
        };
        let replies = connection.replies.clone();
        connection
            .client
            .send(command, request, move |result| {
                let page = result.ok().and_then(answered);
                let _ = replies.unbounded_send(Reply::Page(ticket, page));
            })
            .is_some()
    }

    fn read_more(&mut self, route: String) -> Result<(), Unavailable> {
        if self.pending.is_some() || self.page.is_none() || self.page_epoch != self.account_scope()
        {
            return Err(Unavailable("continuation"));
        }
        let cursor = self.next_cursor.clone().filter(|c| !c.is_empty());
        let cursor = cursor.ok_or(Unavailable("cursor"))?;
        // A cursor means something only to the reader that issued it.
        let sent = if self.page_is_personal {
            let place = Place::parse(&route).ok_or(Unavailable("catalog route"))?;
            let reader = place.personal_reader().ok_or(Unavailable("reader"))?;
            let handle = cursor.parse().map_err(|_| Unavailable("cursor"))?;
            let ticket = self.begin_page(route, Direction::Continue);
            // The rest of the account's page is never the catalog's to give.
            let asked = Asked::More(ticket);
            (ticket, self.read(reader, Some(handle), asked))
        } else {
            let ticket = self.begin_page(route, Direction::Continue);
            let request = RequestPayload {
                continuation: Some(cursor),
                ..Default::default()
            };
            (ticket, self.send_page(ticket, "catalog.continue", request))
        };
        if !sent.1 {
            self.finish_page(sent.0, None);
            return Err(Unavailable("service"));
        }
        Ok(())
    }

    /// The host no longer knows the cursor of the account's page on screen, which is partial from
    /// now on. False when it had none.
    pub(super) fn lose_way_on(&mut self) -> bool {
        if !self.page_is_personal || self.next_cursor.take().is_none() {
            return false;
        }
        if let Some(page) = &mut self.page {
            page.truncated = true;
        }
        true
    }

    /// A playlist edit has been acknowledged. Reads begun before that acknowledgement may
    /// still return an older list: the host runs independent jobs concurrently. Preserve the
    /// acknowledged local edit, supersede only reads of that playlist and replace their old
    /// cursor with a fresh read from its beginning. A different pending destination stays intact.
    /// An add has no complete new row to show locally, so it also reloads a visible, whole list.
    pub(super) fn after_playlist_edit(&mut self, playlist_id: &str, reload_visible: bool) {
        let on_page = is_playlist(&self.route, playlist_id);
        let lost_cursor = on_page && self.next_cursor.take().is_some();
        if lost_cursor {
            if let Some(page) = &mut self.page {
                page.truncated = true;
            }
        }
        let outdated = self
            .pending
            .as_ref()
            .filter(|request| is_playlist(&request.route, playlist_id))
            .map(|request| (request.route.clone(), request.direction, request.play));
        if outdated.is_some() {
            // The earlier ticket can no longer commit, regardless of when it answers.
            self.pending = None;
        }
        if self.changing_account() || !self.personal() || !self.host_is_ready() {
            return;
        }
        if let Some((route, direction, play)) = outdated {
            let direction = if direction == Direction::Continue {
                Direction::Refresh
            } else {
                direction
            };
            // Preserve Push/Back/Replace intent, and never append a continuation for an older list.
            let _ = self.browse_with_play(route, direction, play);
        } else if on_page && (lost_cursor || reload_visible) && self.pending.is_none() {
            self.refresh_page();
        }
    }

    /// Reads the page on screen again without taking it away.
    pub(super) fn refresh_page(&mut self) {
        if self.pending.is_none() && !self.route.is_empty() {
            let _ = self.browse(self.route.clone(), Direction::Refresh);
        }
    }

    /// Opens a page as it was at the last visit, while it is read again.
    fn show_copy(&mut self, route: &str, direction: Direction, play: Option<bool>) -> bool {
        let Some(copy) = self.copies.get(route) else {
            return false;
        };
        let (page, entries) = (copy.page.clone(), copy.entries.clone());
        let cursor = copy.cursor.clone();
        self.pending = None;
        self.arrive(route.to_owned(), direction);
        self.page_failed = false;
        self.failed = None;
        self.page_epoch = self.account_scope();
        self.page_is_personal = true;
        self.next_cursor = cursor;
        self.put_page(page, entries, play, false);
        true
    }

    /// Moves to `route`, leaving the way back that `direction` asks for.
    fn arrive(&mut self, route: String, direction: Direction) {
        match direction {
            Direction::Back => {
                self.history.pop();
            }
            Direction::Push if !self.route.is_empty() && self.route != route => {
                self.history.push(std::mem::take(&mut self.route));
            }
            _ => {}
        }
        if self.route != route {
            self.track_order = Default::default();
            self.track_filter.clear();
        }
        self.shown_playlist = match Place::parse(&route) {
            Some(Place::Entity {
                entity: EntityReference::Playlist(id),
                ..
            }) => Some(bare_playlist(&id).to_owned()),
            _ => None,
        };
        self.route = route;
        self.remember_route();
    }

    fn put_page(
        &mut self,
        page: PageView,
        entries: Vec<Option<String>>,
        play: Option<bool>,
        preserves_rows: bool,
    ) {
        self.page = Some(page);
        self.page_cut_short = false;
        self.row_entries = entries;
        if !preserves_rows {
            self.rows_changed();
        }
        if let Some(shuffle) = play {
            self.play_page(shuffle);
        }
    }

    /// A different explicit playback choice or cancellation revokes any delayed playback, while
    /// retaining the page's own navigation/retry status when appropriate.
    pub(super) fn cancel_deferred_play(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.play = None;
        }
        if let Some(failed) = &mut self.failed {
            failed.play = None;
        }
    }

    /// A replacement query can supersede the ticket for a Search that has not arrived yet,
    /// but it must still take the original step into (or back to) Search.
    pub(super) fn pending_search_direction(&self) -> Option<Direction> {
        self.pending
            .as_ref()
            .filter(|request| {
                matches!(request.direction, Direction::Push | Direction::Back)
                    && matches!(
                        Place::parse(&request.route),
                        Some(Place::Search { .. } | Place::Route(Route::Search))
                    )
            })
            .map(|request| request.direction)
    }

    pub(super) fn current_page_request(&self, ticket: u64) -> bool {
        self.pending.as_ref().is_some_and(|p| p.ticket == ticket)
    }

    /// The page on its way, before it replaces the one on screen.
    pub fn loading(&self) -> Option<&str> {
        self.pending
            .as_ref()
            .filter(|p| !matches!(p.direction, Direction::Continue | Direction::Refresh))
            .map(|p| p.route.as_str())
            // Before the account and the settings are known, the first page is on its way.
            .or(self.starting.as_deref())
    }

    /// The page asked for last, when it did not load.
    pub fn failed(&self) -> Option<&str> {
        let failed = self.failed.as_ref()?;
        (failed.direction != Direction::Continue).then_some(failed.route.as_str())
    }

    /// The page on screen: the one on its way in, or that could not be read, takes the other's place.
    pub fn at(&self) -> &str {
        self.loading().or(self.failed()).unwrap_or(&self.route)
    }

    pub fn loading_more(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.direction == Direction::Continue)
    }

    /// The page on screen is being read again, so it has no next part to ask for yet.
    pub fn refreshing(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.direction == Direction::Refresh)
    }

    /// The next part of the page on screen did not load.
    pub fn more_failed(&self) -> bool {
        self.failed
            .as_ref()
            .is_some_and(|failed| failed.direction == Direction::Continue)
    }

    /// Forgets a page that is on its way or did not load, when another is still on screen to
    /// return to. This is what Back means there: nothing has been left yet.
    pub fn stay_here(&mut self) -> bool {
        if self.route.is_empty() || (self.loading().is_none() && self.failed().is_none()) {
            return false;
        }
        self.pending = None;
        self.failed = None;
        self.page_failed = false;
        true
    }

    /// Asks again for what failed, the way it was asked for: a page that never arrived is still a
    /// step forward, and one Back was going to is still a step back.
    pub(super) fn retry(&mut self) -> Result<(), Unavailable> {
        let (route, direction, play) = self
            .failed
            .as_ref()
            .map(|failed| (failed.route.clone(), failed.direction, failed.play))
            .unwrap_or_else(|| (self.route.clone(), Direction::Replace, None));
        self.browse_with_play(route, direction, play)
    }

    /// The same account under a new epoch, as when its picture is saved: the page shown and the one
    /// asked for are still its own.
    pub(super) fn keep_scope(&mut self, before: Option<u64>) {
        let now = self.account_scope();
        if self.page_epoch == before {
            self.page_epoch = now;
        }
        if let Some(pending) = self.pending.as_mut().filter(|page| page.epoch == before) {
            pending.epoch = now;
        }
    }

    pub(super) fn begin_page(&mut self, route: String, direction: Direction) -> u64 {
        self.begin_page_with_play(route, direction, None)
    }

    fn begin_page_with_play(
        &mut self,
        route: String,
        direction: Direction,
        play: Option<bool>,
    ) -> u64 {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("page revision exhausted");
        if let Some(Place::Search { query, filter }) = Place::parse(&route) {
            (self.search_query, self.search_filter) = (query, Some(filter));
        }
        self.pending = Some(Pending {
            ticket: self.revision,
            route,
            direction,
            epoch: self.account_scope(),
            play,
        });
        self.page_failed = false;
        self.failed = None;
        self.revision
    }

    pub(super) fn finish_page(&mut self, ticket: u64, page: Option<CatalogPage>) -> bool {
        self.finish_page_from(ticket, page, Origin::default())
    }

    /// The account's reader answered. Its cursor stands for one only the host knows.
    pub(super) fn finish_personal(
        &mut self,
        ticket: u64,
        mut page: CatalogPage,
        entries: Vec<Option<String>>,
        cursor: Option<NonZeroU64>,
    ) -> bool {
        page.next_cursor = cursor.map(|handle| handle.to_string());
        let origin = Origin {
            entries,
            personal: true,
        };
        self.finish_page_from(ticket, Some(page), origin)
    }

    fn finish_page_from(&mut self, ticket: u64, page: Option<CatalogPage>, origin: Origin) -> bool {
        let Some(request) = self.pending.take_if(|p| p.ticket == ticket) else {
            return false;
        };
        if request.epoch != self.account_scope() {
            return false;
        }
        let refresh = request.direction == Direction::Refresh;
        let Some(page) = page else {
            // The copy on screen stands.
            if !refresh {
                self.page_failed = true;
                self.failed = Some(Failed {
                    route: request.route,
                    direction: request.direction,
                    play: request.play,
                });
            }
            return false;
        };
        if refresh && self.route != request.route {
            return false;
        }
        let mut entries: Vec<Option<String>> = Vec::new();
        if !origin.entries.is_empty() {
            // Beside the rows the page keeps, which are the ones that can be played.
            entries = page
                .tracks
                .iter()
                .zip(origin.entries)
                .filter(|(item, _)| Track::from_catalog(item).is_some())
                .map(|(_, entry)| entry)
                .collect();
        }
        let (mut view, mut entries) = self.shown_with(PageView::from_wire(&page), entries);
        let mut cursor = page.next_cursor.filter(|c| !c.is_empty());
        let mut continued_entry_len = None;
        if request.direction == Direction::Continue {
            let Some(previous) = self.page.as_ref() else {
                return false;
            };
            if cursor.is_some() && cursor == self.next_cursor {
                // Do not create an infinite scroll loop or imply completeness.
                cursor = None;
                view.truncated = true;
            }
            view = previous.appending(&view);
            let mut all = std::mem::take(&mut self.row_entries);
            continued_entry_len = Some(all.len());
            all.append(&mut entries);
            entries = all;
        }
        if matches!(Place::parse(&request.route), Some(Place::Library(_))) {
            view = one_grid(view);
        }
        // Continuation can reorder a projected artist list even though raw tracks
        // append. Retain source identity only when the full old projected prefix
        // (including absence/presence of authoritative entry IDs) is unchanged.
        let preserves_rows = continued_entry_len.is_some_and(|old_entry_len| {
            self.route == request.route
                && self.page.as_ref().is_some_and(|previous| {
                    let old = previous.listed_tracks();
                    let new = view.listed_tracks();
                    new.starts_with(&old)
                        && entries
                            .iter()
                            .skip(old_entry_len)
                            .take(old.len().saturating_sub(old_entry_len))
                            .all(Option::is_none)
                })
        });
        if origin.personal && request.direction != Direction::Continue {
            let copy = Copy {
                page: view.clone(),
                entries: entries.clone(),
                cursor: cursor.clone(),
            };
            self.copies.insert(request.route.clone(), copy);
        }
        self.arrive(request.route, request.direction);
        self.page_epoch = request.epoch;
        self.page_is_personal = origin.personal;
        self.next_cursor = cursor;
        self.put_page(view, entries, request.play, preserves_rows);
        true
    }
}
