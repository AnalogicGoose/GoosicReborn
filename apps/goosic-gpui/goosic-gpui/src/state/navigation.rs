//! Service callbacks run off the UI thread. Only the current request may commit.
use super::{ShellState, Unavailable};
use futures::{channel::mpsc, StreamExt};
use goosic_protocol::{CatalogPage, RequestPayload};
use goosic_shell_support::{client::ServiceClient, navigation::Route};
use std::sync::Arc;

pub(super) enum Direction {
    Push,
    Replace,
    Back,
}

pub(super) struct Pending {
    ticket: u64,
    route: String,
    direction: Direction,
    epoch: Option<u64>,
}

pub(super) struct Connection {
    client: Arc<ServiceClient>,
    replies: mpsc::UnboundedSender<(u64, Option<CatalogPage>)>,
}

impl ShellState {
    /// ShellViewModel.StartAsync wiring. Reuse the shell's single private service.
    pub fn connected(client: Arc<ServiceClient>, cx: &mut gpui::Context<Self>) -> Self {
        let (replies, mut receiver) = mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some((ticket, page)) = receiver.next().await {
                if this
                    .update(cx, |state, cx| {
                        if state.pending.as_ref().is_some_and(|p| p.ticket == ticket) {
                            state.finish_page(ticket, page);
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
        let ticket = self.begin_page(route, direction);
        let request = RequestPayload {
            catalog_id: Some(id.into()),
            ..Default::default()
        };
        if client
            .send("catalog.browse", request, move |result| {
                let page = result
                    .ok()
                    .filter(|r| r.ok)
                    .and_then(|r| r.payload)
                    .and_then(|p| p.catalog);
                let _ = replies.unbounded_send((ticket, page));
            })
            .is_none()
        {
            self.finish_page(ticket, None);
            return Err(Unavailable("service"));
        }
        Ok(())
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
            epoch: self.accounts.as_ref().map(|a| a.epoch),
        });
        self.page_failed = false;
        self.revision
    }

    pub(super) fn finish_page(&mut self, ticket: u64, page: Option<CatalogPage>) -> bool {
        let Some(request) = self.pending.take_if(|p| p.ticket == ticket) else {
            return false;
        };
        if request.epoch != self.accounts.as_ref().map(|a| a.epoch) {
            return false;
        }
        let Some(page) = page else {
            self.page_failed = true;
            return false;
        };
        match request.direction {
            Direction::Back => {
                self.history.pop();
            }
            Direction::Push if !self.route.is_empty() && self.route != request.route => {
                self.history.push(std::mem::take(&mut self.route));
            }
            _ => {}
        }
        self.route = request.route;
        self.page = Some(page);
        true
    }
}
