//! The Search page's own parts: the field and the category picker floating over the results, the
//! recent searches they offer, and the page shown before a search (NativeMacSearchView).

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::motion::{hover_fill, passed_by};
use goosic_gpui_kit::tokens::category;
use goosic_gpui_kit::{
    glass_surface, icon, system, Glass, Icon, IconButton, Opening, Radius, Segmented, Size, Space,
    TextField, TextFieldEvent, TextLink, TextRole, Theme,
};
use goosic_shell_support::navigation::{Route, SearchFilter};
use goosic_shell_support::recent_searches;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, App, Context, Entity,
    FontWeight, Pixels, SharedString, Subscription, Window,
};
use std::{collections::HashMap, rc::Rc};

use crate::page::Insets;
use crate::preferences::Preferences;

/// On the Mac the field is level with the window's own buttons, which it is clear of. Elsewhere the
/// window's buttons are on this side, so it sits below them.
fn top() -> Pixels {
    if system::mac() {
        px(18.)
    } else {
        Size::TITLE_BAR
    }
}
const FIELD: Pixels = px(44.);
const PICKER: Pixels = px(40.);

/// How far down the page the floating controls reach.
pub fn header() -> Pixels {
    top() + FIELD + Space::L + PICKER + Space::XL
}

fn name(filter: SearchFilter) -> &'static str {
    match filter {
        SearchFilter::All => "All",
        SearchFilter::Songs => "Songs",
        SearchFilter::Albums => "Albums",
        SearchFilter::Artists => "Artists",
        SearchFilter::Playlists => "Playlists",
        SearchFilter::Videos => "Videos",
    }
}

type OnOpen = Rc<dyn Fn(Route, &mut Window, &mut App)>;

pub struct Search {
    state: Entity<ShellState>,
    field: Entity<TextField>,
    /// Recent searches are offered under the field, from when it is used until something is chosen.
    offering: bool,
    /// Those offered last, which are still seen as they leave.
    offered: Vec<String>,
    /// How far across the window they were asked for, which their panel opens out of.
    asked_at: gpui::Pixels,
    /// The quieter words' colour it was last drawn with.
    #[cfg(test)]
    pub drawn_with: Option<gpui::Hsla>,
    _field: Subscription,
}

impl Search {
    pub fn new(state: Entity<ShellState>, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new(cx, "Search", "Search music").bare());
        let events = cx.subscribe(&field, |search, _, event, cx| match event {
            TextFieldEvent::Changed(_) => {
                search.offering = true;
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => search.submit(cx),
            TextFieldEvent::Cancelled => {
                search.offering = false;
                cx.notify();
            }
        });
        Self {
            state,
            field,
            offering: false,
            offered: Vec::new(),
            asked_at: px(0.),
            #[cfg(test)]
            drawn_with: None,
            _field: events,
        }
    }

    /// Puts the caret in the field, with what is there selected by nothing: the query stays.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.read(cx).focus_handle();
        window.focus(&field, cx);
    }

    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        self.field.read(cx).focus_handle().is_focused(window)
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let query = self.field.read(cx).text().trim().to_owned();
        self.offering = false;
        if !query.is_empty() {
            Preferences::change(cx, |kept| {
                kept.recent_searches = recent_searches::remember(&kept.recent_searches, &query);
            });
        }
        self.state.update(cx, |state, cx| {
            // A refusal is the page's to show, with Try again.
            let _ = state.search(&query, state.search_filter());
            cx.notify();
        });
        cx.notify();
    }

    /// Searches for `query` as though it had been typed.
    pub fn again(&mut self, query: &str, cx: &mut Context<Self>) {
        let query = query.to_owned();
        self.field.update(cx, |field, cx| field.set_text(query, cx));
        self.submit(cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.set_text("", cx));
        self.submit(cx);
        self.focus(window, cx);
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        Preferences::change(cx, |kept| kept.recent_searches.clear());
        cx.notify();
    }

    fn suggestions(&self, cx: &App) -> Vec<String> {
        recent_searches::suggest(
            &Preferences::get(cx).recent_searches,
            self.field.read(cx).text(),
        )
    }

    fn field(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.field.read(cx).text();
        let (empty, blank) = (typed.is_empty(), typed.trim().is_empty());
        let control = theme.text(TextRole::Control);
        div()
            .id("search-field")
            .relative()
            .occlude()
            .w_full()
            .max_w(Size::SEARCH_MAX_WIDTH)
            .h(FIELD)
            .flex()
            .items_center()
            .gap(px(10.))
            .px(Space::L)
            .rounded_full()
            .child(glass_surface(Glass::Search, theme))
            .child(
                icon(Icon::Search)
                    .flex_none()
                    .text_color(theme.colors.text_secondary),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(self.field.clone()),
            )
            .when(!empty, |row| {
                row.child(
                    IconButton::new("clear-search", Icon::Close, "Clear search")
                        .size(px(28.))
                        .glyph_size(px(13.))
                        .on_click(cx.listener(|search, _, window, cx| search.clear(window, cx))),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .text_size(control.size)
                    .line_height(control.line_height)
                    .map(|end| {
                        if blank {
                            end.text_color(theme.colors.text_tertiary).child("Search")
                        } else {
                            end.child(TextLink::new(
                                "submit-search",
                                "Search",
                                cx.listener(|search, _, _, cx| search.submit(cx)),
                            ))
                        }
                    }),
            )
    }

    fn picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.state.read(cx).search_filter();
        let names = SearchFilter::ALL.iter().map(|one| name(*one).into());
        let selected = SearchFilter::ALL.iter().position(|one| *one == chosen);
        let search = cx.entity().downgrade();
        // Centred, and scrolling sideways when the window is narrower than the six.
        div()
            .id("search-categories")
            .max_w_full()
            // Room for the glass's own shadow, which a scrolling box would cut off.
            .p(Space::M)
            .m(-Space::M)
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .child(
                div().occlude().flex_none().child(
                    Segmented::new(
                        "search-category",
                        "Search category",
                        names.collect(),
                        selected.unwrap_or(0),
                    )
                    .on_select(move |index, _, cx| {
                        let _ = search.update(cx, |search, cx| {
                            search.offering = false;
                            search.state.update(cx, |state, cx| {
                                let _ = state.refilter_search(SearchFilter::ALL[index]);
                                cx.notify();
                            });
                            cx.notify();
                        });
                    }),
                ),
            )
    }

    /// Recent searches as cards that scroll sideways, under a title with Clear at its end.
    fn recent(
        &self,
        queries: Vec<String>,
        title: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (heading, body) = (theme.text(TextRole::ShelfTitle), theme.text(TextRole::Body));
        let hover = theme.colors.fill_strong;
        // Filtered and reordered histories must not reuse another query's accessibility
        // identity. Even a duplicate imported history gets distinct occurrences.
        let mut occurrences = HashMap::<String, u64>::new();
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(body.size)
                    .child(
                        div()
                            .text_size(heading.size)
                            .line_height(heading.line_height)
                            .font_weight(heading.weight)
                            .child(title),
                    )
                    .child(TextLink::new(
                        "clear-recent",
                        "Clear",
                        cx.listener(|search, _, _, cx| search.forget(cx)),
                    )),
            )
            .child(
                div()
                    .id("recent-searches")
                    .flex()
                    .gap(Space::L)
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .children(queries.into_iter().map(|query| {
                        let occurrence = occurrences.entry(query.clone()).or_default();
                        let id = gpui::ElementId::NamedInteger(
                            format!("recent-query:{query}").into(),
                            *occurrence,
                        );
                        *occurrence += 1;
                        div()
                            .id(id.clone())
                            .role(gpui::Role::Button)
                            .aria_label(SharedString::from(format!("Search for {query}")))
                            .tab_index(0)
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(Space::M)
                            .w(px(240.))
                            .h(px(80.))
                            .p(Space::L)
                            .rounded(Radius::POPOVER)
                            .bg(theme.colors.fill)
                            .cursor_pointer()
                            .relative()
                            .child(hover_fill(&id, Radius::POPOVER, hover))
                            .focus_visible(move |card| card.bg(hover))
                            .child(
                                div()
                                    .size(px(36.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        icon(Icon::History)
                                            .size(px(20.))
                                            .text_color(theme.colors.text_secondary),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(body.size)
                                    .line_height(body.line_height)
                                    .line_clamp(2)
                                    .child(query.clone()),
                            )
                            .on_click(cx.listener(move |search, _, _, cx| search.again(&query, cx)))
                    })),
            )
    }

    /// The page before a search: what was searched for lately, then the places to browse.
    pub fn landing(
        &self,
        insets: Insets,
        width: Pixels,
        theme: &Theme,
        on_open: OnOpen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let inside = |section: AnyElement| {
            div()
                .pl(insets.left)
                .pr(insets.right)
                .child(section)
                .into_any_element()
        };
        let mut sections = Vec::new();
        let offered = self.suggestions(cx);
        if !offered.is_empty() {
            let recent = self.recent(offered, "Recently searched", theme, cx);
            sections.push(inside(recent.into_any_element()));
        }
        let gap = px(20.);
        let room = width - insets.left - insets.right;
        let across = ((room + gap) / (px(200.) + gap)).floor().clamp(1., 4.);
        let each = (room + gap) / across - gap;
        let heading = theme.text(TextRole::ShelfTitle);
        let cards = [
            (Route::Explore, "Explore", Icon::Explore, category::EXPLORE),
            (Route::Charts, "Charts", Icon::Charts, category::CHARTS),
            (
                Route::MoodsAndGenres,
                "Moods & genres",
                Icon::Moods,
                category::MOODS,
            ),
            (
                Route::NewReleases,
                "New releases",
                Icon::NewReleases,
                category::NEW_RELEASES,
            ),
        ]
        .map(|(route, title, glyph, colors)| {
            let (from, to) = category::colors(colors);
            let open = on_open.clone();
            div()
                .id(title)
                .role(gpui::Role::Button)
                .aria_label(title)
                .tab_index(0)
                .relative()
                .flex()
                .flex_none()
                .items_end()
                .w(each)
                .h(px(150.))
                .p(px(18.))
                .rounded(Radius::POPOVER)
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(from, 0.),
                    linear_color_stop(to, 1.),
                ))
                .cursor_pointer()
                .child(hover_fill(
                    &title.into(),
                    Radius::POPOVER,
                    gpui::white().opacity(0.12),
                ))
                .focus_visible(|card| card.border_2().border_color(gpui::white()))
                .child(
                    icon(glyph)
                        .absolute()
                        .top(px(18.))
                        .right(px(18.))
                        .size(px(64.))
                        .text_color(gpui::white().opacity(0.3)),
                )
                .child(
                    div()
                        .text_size(heading.size)
                        .line_height(heading.line_height)
                        .font_weight(FontWeight::BOLD)
                        .text_color(gpui::white())
                        .child(title),
                )
                .on_click(move |_, window, cx| open(route, window, cx))
        });
        sections.push(inside(
            div()
                .flex()
                .flex_col()
                .gap(Space::L)
                .child(
                    div()
                        .text_size(heading.size)
                        .line_height(heading.line_height)
                        .font_weight(heading.weight)
                        .child("Browse categories"),
                )
                .child(div().flex().flex_wrap().gap(gap).children(cards))
                .into_any_element(),
        ));
        sections
    }
}

impl Render for Search {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        #[cfg(test)]
        {
            self.drawn_with = Some(theme.colors.text_secondary);
        }
        // Before a search the page itself lists them.
        let searched = !self.state.read(cx).search_query().is_empty();
        let mut offered = if self.offering && searched {
            self.suggestions(cx)
        } else {
            Vec::new()
        };
        let here = !offered.is_empty();
        if here && self.offered.is_empty() {
            self.asked_at = window.mouse_position().x;
        }
        // Out of the foot of the field, which is as wide as the window lets it be.
        let foot = gpui::point(self.asked_at, header() - Space::S);
        let opens = Opening::new("recent-opens", here, (None, foot), window, cx);
        // What it held is still in it as it leaves.
        if here {
            self.offered.clone_from(&offered);
        } else if !opens.is_over() {
            offered.clone_from(&self.offered);
        } else {
            self.offered.clear();
        }
        let panel = (here || !opens.is_over()).then(|| {
            let panel = div()
                .absolute()
                .top(header() - Space::S)
                .left(Space::GUTTER)
                .right(Space::GUTTER)
                .occlude()
                .rounded(Radius::POPOVER)
                .p(Space::L)
                .child(opens.under(&theme))
                .child(
                    opens.within(
                        div()
                            .relative()
                            .opacity(opens.part().powi(3))
                            .child(self.recent(offered, "Recent searches", &theme, cx)),
                    ),
                );
            passed_by(!here, panel)
        });
        div()
            .id("search-controls")
            .relative()
            .w_full()
            .on_mouse_down_out(cx.listener(|search, _, _, cx| {
                if std::mem::take(&mut search.offering) {
                    cx.notify();
                }
            }))
            .flex()
            .flex_col()
            .items_center()
            .gap(Space::L)
            .px(Space::GUTTER)
            .pt(top())
            .child(self.field(&theme, cx))
            .child(self.picker(cx))
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Render, TestAppContext, VisualTestContext};

    struct RecentCards(Entity<Search>);

    impl Render for RecentCards {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.global::<Theme>().clone();
            let queries = Preferences::get(cx).recent_searches.clone();
            self.0.update(cx, |search, cx| {
                search
                    .recent(queries, "Recent searches", &theme, cx)
                    .into_any_element()
            })
        }
    }

    fn nodes(cx: &mut VisualTestContext, wanted: &str) -> Vec<accesskit::NodeId> {
        let mut ids = cx.update(|window, _| {
            let json = window.debug_a11y_tree_json().unwrap();
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter(|node| node["aria"]["label"].as_str() == Some(wanted))
                .filter_map(|node| node["accesskit_id"].as_str()?.parse().ok())
                .collect::<Vec<u64>>()
        });
        ids.sort_unstable();
        ids.into_iter().map(accesskit::NodeId).collect()
    }

    fn activate(cx: &mut VisualTestContext, id: accesskit::NodeId) {
        cx.simulate_accessibility_action(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: id,
            data: None,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn recent_search_ids_follow_the_query_and_never_activate_its_replacement(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            Preferences::hold(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        let search = cx.new(|cx| Search::new(state, cx));
        let (_, cx) = cx.add_window_view(|_, _| RecentCards(search.clone()));
        cx.simulate_resize(gpui::size(px(960.), px(320.)));
        let history = |queries: &[&str], cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                Preferences::change(cx, |kept| {
                    kept.recent_searches = queries.iter().map(|q| (*q).to_owned()).collect()
                });
                window.refresh();
            });
            cx.run_until_parked();
        };
        history(&["Beta", "Beta", "Alpha"], cx);
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let beta = nodes(cx, "Search for Beta");
        let alpha = nodes(cx, "Search for Alpha");
        assert_eq!(beta.len(), 2);
        assert_ne!(beta[0], beta[1]);
        assert_eq!(alpha.len(), 1);

        history(&["Alpha", "Beta", "Beta"], cx);
        assert_eq!(nodes(cx, "Search for Beta"), beta);
        assert_eq!(nodes(cx, "Search for Alpha"), alpha);

        history(&["Alpha"], cx);
        assert!(nodes(cx, "Search for Beta").is_empty());
        for stale in beta {
            activate(cx, stale);
            assert!(search.read_with(cx, |search, cx| search.field.read(cx).text().is_empty()));
        }
        activate(cx, alpha[0]);
        assert!(search.read_with(cx, |search, cx| search.field.read(cx).text() == "Alpha"));
    }
}
