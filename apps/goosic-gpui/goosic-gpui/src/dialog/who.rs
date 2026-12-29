//! "Who's listening?": every saved account and the guest with a large picture each, to choose from.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{glass_surface, Face, Glass, Icon, Person, Radius, Space, TextLink, Theme};
use goosic_shell_support::navigation::Route;
use gpui::{div, prelude::*, px, Context, SharedString, Window};

use super::Dialog;
use crate::page::cover;

impl Dialog {
    /// Does what a choice asks for and closes. A refusal is said by the state itself.
    fn answer(
        &mut self,
        act: impl FnOnce(&mut ShellState),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| {
            act(state);
            cx.notify();
        });
        self.close(window, cx);
    }

    pub(super) fn render_who(
        &self,
        shown: f32,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let state = self.state.read(cx);
        let known = state.account_metadata_available();
        let busy = state.account_busy() || !known;
        let active = state.account().map(|account| account.id.clone());
        let in_settings = state.route == Route::Settings.raw_value();
        let scale = window.scale_factor();
        let mut people: Vec<Person> = Vec::new();
        for account in state.accounts.iter().flat_map(|all| &all.accounts) {
            let on = active.as_ref() == Some(&account.id);
            let ended = on && state.session_expired;
            let id = account.id.clone();
            let picture = cover(account.avatar_url.as_deref(), Person::PICTURE, scale);
            people.push(
                Person::new(
                    SharedString::from(format!("who-{id}")),
                    account.display_name.clone(),
                    Face::Picture(picture),
                )
                .detail(match (on, ended) {
                    (_, true) => "Session ended",
                    (true, _) => "In use",
                    _ => "",
                })
                .current(on)
                .disabled(busy)
                .on_click(cx.listener(move |dialog, _, window, cx| {
                    let id = id.clone();
                    dialog.answer(
                        move |state| {
                            let _ = if ended {
                                state.sign_in_again()
                            } else {
                                state.switch_account(Some(id))
                            };
                        },
                        window,
                        cx,
                    );
                })),
            );
        }
        let guest = known && active.is_none();
        people.push(
            Person::new("who-guest", "Guest", Face::Icon(Icon::Account.into()))
                .detail(if guest { "In use" } else { "" })
                .current(guest)
                .disabled(busy)
                .on_click(cx.listener(|dialog, _, window, cx| {
                    let guest = |state: &mut ShellState| {
                        let _ = state.switch_account(None);
                    };
                    dialog.answer(guest, window, cx);
                })),
        );
        people.push(
            Person::new("who-add", "Add Account…", Face::Icon(Icon::Plus.into()))
                .disabled(busy)
                .on_click(cx.listener(|dialog, _, window, cx| {
                    let add = |state: &mut ShellState| {
                        let _ = state.sign_in();
                    };
                    dialog.answer(add, window, cx);
                })),
        );
        let title = "Who's listening?";
        div()
            .id("dialog")
            .debug_selector(|| "who-is-listening".into())
            .role(gpui::Role::Dialog)
            .aria_label(title)
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(600.))
            .max_w_full()
            .max_h(window.viewport_size().height - Space::L * 2.)
            .p(Space::XL)
            .flex()
            .flex_col()
            .items_center()
            .gap(Space::L)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .text_size(px(22.))
                    .line_height(px(28.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .id("who-people")
                    .relative()
                    .w_full()
                    .min_h_0()
                    .overflow_y_scroll()
                    // What scrolls is cut off at its edge, so the rings need room inside it.
                    .p(Space::S)
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(Space::M)
                    .children(people),
            )
            .when(!in_settings, |card| {
                card.child(
                    div()
                        .relative()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(theme.colors.text_secondary)
                        .child(TextLink::new(
                            "who-manage",
                            "Manage Accounts in Settings",
                            cx.listener(|dialog, _, window, cx| {
                                let manage = |state: &mut ShellState| {
                                    let settings = Route::Settings.raw_value().to_owned();
                                    let _ = state.load_route(settings, true, None);
                                };
                                dialog.answer(manage, window, cx);
                            }),
                        )),
                )
            })
    }
}
