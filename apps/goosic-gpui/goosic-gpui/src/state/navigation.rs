//! Service callbacks run off the UI thread. Only the current request may commit.
use super::{snapshots::Reply, ShellState, Unavailable};
use futures::{channel::mpsc, StreamExt};
use goosic_protocol::{CatalogPage, RequestPayload};
use goosic_shell_support::catalog::PageView;
use goosic_shell_support::{client::ServiceClient, navigation::Route};
use std::sync::Arc;

pub(super) enum Direction {
    Push,
    Replace,
    Back,
    Continue,
}

pub(super) struct Pending {
    ticket: u64,
    route: String,
    direction: Direction,
    epoch: Option<u64>,
}

pub(super) struct Connection {
    pub(super) client: Arc<ServiceClient>,
    pub(super) replies: mpsc::UnboundedSender<Reply>,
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
        let id = Route::from_raw(&route)
            .and_then(Route::catalog_route)
            .ok_or(Unavailable("catalog route"))?;
        let connection = self.connection.as_ref().ok_or(Unavailable("service"))?;
        let client = connection.client.clone();
        let replies = connection.replies.clone();
        let mut request = RequestPayload::default();
        let command = if matches!(direction, Direction::Continue) {
            if self.pending.is_some()
                || self.page.is_none()
                || self.page_epoch != self.account_scope()
            {
                return Err(Unavailable("continuation"));
            }
            request.continuation = Some(
                self.next_cursor
                    .clone()
                    .filter(|c| !c.is_empty())
                    .ok_or(Unavailable("cursor"))?,
            );
            "catalog.continue"
        } else {
            request.catalog_id = Some(id.into());
            "catalog.browse"
        };
        let ticket = self.begin_page(route, direction);
        if client
            .send(command, request, move |result| {
                let page = result
                    .ok()
                    .filter(|r| r.ok)
                    .and_then(|r| r.payload)
                    .and_then(|p| p.catalog);
                let _ = replies.unbounded_send(Reply::Page(ticket, page));
            })
            .is_none()
        {
            self.finish_page(ticket, None);
            return Err(Unavailable("service"));
        }
        Ok(())
    }

    pub(super) fn current_page_request(&self, ticket: u64) -> bool {
        self.pending.as_ref().is_some_and(|p| p.ticket == ticket)
    }

    pub(super) fn begin_page(&mut self, route: String, direction: Direction) -> u64 {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("page revision exhausted");
        self.pending = Some(Pending {
            ticket: self.revision,
            route,
            direction,
            epoch: self.account_scope(),
        });
        self.page_failed = false;
        self.revision
    }

    pub(super) fn finish_page(&mut self, ticket: u64, page: Option<CatalogPage>) -> bool {
        let Some(request) = self.pending.take_if(|p| p.ticket == ticket) else {
            return false;
        };
        if request.epoch != self.account_scope() {
            return false;
        }
        let Some(page) = page else {
            self.page_failed = true;
            return false;
        };
        let mut view = PageView::from_wire(&page);
        let mut cursor = page.next_cursor.filter(|c| !c.is_empty());
        match request.direction {
            Direction::Continue => {
                let Some(previous) = self.page.as_ref() else {
                    return false;
                };
                if cursor.is_some() && cursor == self.next_cursor {
                    // Do not create an infinite scroll loop or imply completeness.
                    cursor = None;
                    view.truncated = true;
                }
                view = previous.appending(&view);
            }
            Direction::Back => {
                self.history.pop();
            }
            Direction::Push if !self.route.is_empty() && self.route != request.route => {
                self.history.push(std::mem::take(&mut self.route));
            }
            _ => {}
        }
        self.route = request.route;
        self.page_epoch = request.epoch;
        self.page = Some(view);
        self.next_cursor = cursor;
        true
    }
}
