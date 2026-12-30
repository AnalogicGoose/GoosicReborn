//! Quick Search: one box for songs, the library, pages and commands. It has no playback authority
//! and hears no keys outside its window: what is chosen goes through the main shell's handlers.
//! Songs come from the public catalog, once the listener stops typing.

mod chord;

use std::rc::Rc;
use std::time::Duration;

use crate::shell::Shell;
use goosic_gpui::state::{Kept, Section, ShellState};
use goosic_gpui_kit::keys::{FocusNext, FocusPrevious};
use goosic_gpui_kit::motion::{hover_fill, passed_by, Marker, MarkerStyle};
use goosic_gpui_kit::{
    icon, themed, Icon, Opening, Radius, Space, TextField, TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::{EntityReference, Route};
use goosic_shell_support::quick_search::{fit, sleep_minutes, Fit};
use gpui::{
    actions, deferred, div, prelude::*, px, App, Context, Entity, KeyBinding, Role, ScrollHandle,
    SharedString, Subscription, Task, Window,
};

use crate::page::{cover, track_cover};
use crate::player::Player;
use crate::shortcuts::{shortcut, Shortcut};
use crate::sidebar::{Destination, GROUPS};

const CONTEXT: &str = "GoosicQuickActions";
/// How long the typing rests before songs are looked for.
const REST: Duration = Duration::from_millis(250);
/// A picture beside a song, and as wide for an icon, so that names line up.
const PICTURE: gpui::Pixels = px(32.);

actions!(goosic_quick_actions, [MoveDown, MoveUp]);

pub fn init(cx: &mut App) {
    // The shared FocusNext/Previous actions for Tab are handled by the palette card below.
    cx.bind_keys([
        KeyBinding::new("down", MoveDown, Some(CONTEXT)),
        KeyBinding::new("up", MoveUp, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    Minutes(u64),
    End,
    Off,
}
impl Sleep {
    pub fn from_parts(minutes: Option<u64>, end: bool) -> Self {
        match (minutes, end) {
            (_, true) => Self::End,
            (Some(minutes), false) => Self::Minutes(minutes),
            (None, false) => Self::Off,
        }
    }
}

/// Both choices must change together, including when replacing an end-of-song timer with minutes.
pub fn set_sleep(sleep: Sleep, state: &Entity<ShellState>, player: &Entity<Player>, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.set_sleep_at_end_of_song(sleep == Sleep::End);
        cx.notify();
    });
    let minutes = match sleep {
        Sleep::Minutes(minutes) => Some(minutes),
        _ => None,
    };
    player.update(cx, |player, cx| player.set_sleep_timer(minutes, cx));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Key(Shortcut),
    Sleep(Sleep),
}

impl Action {
    pub fn available(self, state: &ShellState, player: &Player, cx: &App) -> bool {
        use Shortcut::*;
        match self {
            Self::Key(Toggle) => player.can_toggle(),
            Self::Key(Next | Previous) => {
                state.queue_controls().len != 0 && state.can_change_track()
            }
            Self::Key(FullPlayer) | Self::Sleep(Sleep::End) => player.song.is_some(),
            Self::Sleep(Sleep::Off) => player.sleep_timer(cx).1,
            _ => true,
        }
    }
}

/// The local search belongs to the view that actually had a Find field when the
/// palette opened. A changed account or page must not silently retarget it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum FindScope {
    Library(Section, uuid::Uuid),
    Playlist {
        route: String,
        id: String,
        account: Option<(u64, Option<String>, Option<String>)>,
    },
}

impl FindScope {
    pub(crate) fn current(state: &ShellState) -> Option<Self> {
        // While another page is loading there is no authoritative local field to target.
        if state.loading().is_some()
            || state.failed().is_some()
            || state.page.is_none()
            || state.changing_account()
        {
            return None;
        }
        if let Some((section, owner)) = Shell::library_scope(state) {
            return Some(Self::Library(section, owner));
        }
        Some(Self::Playlist {
            route: state.route.clone(),
            id: state.page_playlist()?.to_owned(),
            account: state.accounts.as_ref().map(|accounts| {
                (
                    accounts.epoch,
                    accounts.active_account_id.clone(),
                    state.account().map(|a| a.webkit_profile_id.clone()),
                )
            }),
        })
    }
}

struct Entry {
    action: Action,
    label: &'static str,
    aliases: &'static str,
    icon: Icon,
}

impl Entry {
    const fn key(key: Shortcut, label: &'static str, aliases: &'static str, icon: Icon) -> Self {
        Self {
            action: Action::Key(key),
            label,
            aliases,
            icon,
        }
    }
    const fn sleep(sleep: Sleep, label: &'static str, aliases: &'static str) -> Self {
        Self {
            action: Action::Sleep(sleep),
            label,
            aliases,
            icon: Icon::Timer,
        }
    }
    fn fit(&self, query: &str) -> Option<Fit> {
        fit(query, self.label, self.aliases)
    }
}

/// What was chosen, for the shell to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    Run(Action),
    Go(Destination),
    Open(EntityReference, String),
    Play(Box<Track>),
    /// Everything found for these words, on the Search page.
    Search(String),
}

/// One row: something to choose, and how it is shown.
#[derive(Clone)]
struct Hit {
    /// Its own among all rows, so that a row keeps its identity as others come and go around it.
    id: SharedString,
    name: SharedString,
    detail: SharedString,
    picture: Picture,
    /// What Return does with it, as in "Play Slow Harbour". Nothing for a command.
    verb: &'static str,
    heading: &'static str,
    chosen: Chosen,
}

#[derive(Clone)]
enum Picture {
    Icon(Icon),
    Song,
    Cover(Option<String>, bool),
}

impl Hit {
    fn command(entry: &Entry) -> Self {
        Self {
            id: entry.label.into(),
            name: entry.label.into(),
            detail: "".into(),
            picture: Picture::Icon(entry.icon),
            verb: "",
            heading: "Commands",
            chosen: Chosen::Run(entry.action),
        }
    }

    fn sleep(minutes: u64) -> Self {
        let name = match minutes {
            1 => "Sleep in 1 minute".into(),
            minutes => format!("Sleep in {minutes} minutes"),
        };
        Self {
            // A length that is also offered by itself is the same row.
            id: name.clone().into(),
            name: name.into(),
            detail: "".into(),
            picture: Picture::Icon(Icon::Timer),
            verb: "",
            heading: "Commands",
            chosen: Chosen::Run(Action::Sleep(Sleep::Minutes(minutes))),
        }
    }

    fn song(track: &Track, heading: &'static str) -> Self {
        Self {
            id: format!("song {}", track.video_id).into(),
            name: track.title.clone().into(),
            detail: track.artist.clone().into(),
            picture: Picture::Song,
            verb: "Play",
            heading,
            chosen: Chosen::Play(Box::new(track.clone())),
        }
    }

    fn kept(kept: Kept) -> Self {
        let round = matches!(kept.entity, EntityReference::Artist(_));
        Self {
            id: format!("library {:?}", kept.entity).into(),
            name: kept.title.clone().into(),
            detail: kept.subtitle.into(),
            picture: Picture::Cover(kept.thumbnail, round),
            verb: "Open",
            heading: "Your library",
            chosen: Chosen::Open(kept.entity, kept.title),
        }
    }

    fn page(page: &crate::sidebar::Entry) -> Self {
        Self {
            id: format!("page {}", page.label).into(),
            name: page.label.into(),
            detail: "".into(),
            picture: Picture::Icon(page.icon),
            verb: "Open",
            heading: "Pages",
            chosen: Chosen::Go(page.to.clone()),
        }
    }

    fn search(query: &str) -> Self {
        Self {
            id: "search for".into(),
            name: format!("Search for “{query}”").into(),
            detail: "".into(),
            picture: Picture::Icon(Icon::Search),
            verb: "",
            heading: "Search",
            chosen: Chosen::Search(query.into()),
        }
    }

    fn is_find(&self) -> bool {
        self.chosen == Chosen::Run(Action::Key(Shortcut::Find))
    }
}

const ENTRIES: &[Entry] = &[
    Entry::key(
        Shortcut::Search,
        "Search music",
        "find browse",
        Icon::Search,
    ),
    Entry::key(
        Shortcut::Find,
        "Find on this page",
        "local filter current library playlist",
        Icon::Search,
    ),
    Entry::key(
        Shortcut::UpNext,
        "Toggle Up Next",
        "queue show hide",
        Icon::Queue,
    ),
    Entry::key(
        Shortcut::Lyrics,
        "Toggle Lyrics",
        "words show hide",
        Icon::Lyrics,
    ),
    Entry::key(
        Shortcut::MiniPlayer,
        "Open Mini Player",
        "mini compact floating",
        Icon::MiniPlayer,
    ),
    Entry::key(
        Shortcut::FullPlayer,
        "Toggle Full Player",
        "fullscreen now playing",
        Icon::FullPlayer,
    ),
    Entry::key(Shortcut::Toggle, "Play / Pause", "resume stop", Icon::Pause),
    Entry::key(Shortcut::Next, "Next song", "skip track", Icon::Next),
    Entry::key(
        Shortcut::Previous,
        "Previous song",
        "back track",
        Icon::Previous,
    ),
    Entry::key(
        Shortcut::Mute,
        "Mute / Unmute",
        "volume sound",
        Icon::VolumeOff,
    ),
    Entry::key(
        Shortcut::Settings,
        "Open Settings",
        "preferences configuration",
        Icon::Settings,
    ),
    Entry::sleep(Sleep::Minutes(15), "Sleep in 15 minutes", "timer 15m"),
    Entry::sleep(Sleep::Minutes(30), "Sleep in 30 minutes", "timer 30m"),
    Entry::sleep(Sleep::Minutes(45), "Sleep in 45 minutes", "timer 45m"),
    Entry::sleep(Sleep::Minutes(60), "Sleep in 60 minutes", "timer hour 60m"),
    Entry::sleep(Sleep::End, "Sleep at end of this song", "timer end track"),
    Entry::sleep(Sleep::Off, "Turn off sleep timer", "cancel disable timer"),
];

type Finish = Rc<dyn Fn(Option<Chosen>, &mut Window, &mut App)>;

pub struct QuickActions {
    state: Entity<ShellState>,
    player: Entity<Player>,
    field: Entity<TextField>,
    /// The chosen row's id, once the listener has moved to one.
    selected: Option<SharedString>,
    /// The last row drawn as chosen was Find, which nothing may take the place of.
    on_find: bool,
    /// Waits for the typing to rest.
    typing: Task<()>,
    scroll: ScrollHandle,
    finish: Finish,
    focused: bool,
    /// It has been closed, and is seen leaving.
    left: bool,
    local_find: Option<FindScope>,
    _subscriptions: Vec<Subscription>,
}

impl QuickActions {
    pub(crate) fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        finish: Finish,
        local_find: Option<FindScope>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field =
            cx.new(|cx| TextField::new(cx, "Quick Search", "Find a song, album, page or command"));
        state.update(cx, |state, _| state.prepare_quick_search());
        let subscriptions = vec![
            cx.subscribe_in(
                &field,
                window,
                |palette, _, event, window, cx| match event {
                    TextFieldEvent::Changed(_) => {
                        palette.selected = None;
                        palette.on_find = false;
                        palette.look(cx);
                        palette.scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    }
                    TextFieldEvent::Submitted(_) => palette.run_selected(window, cx),
                    TextFieldEvent::Cancelled => (palette.finish)(None, window, cx),
                },
            ),
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        Self {
            state,
            player,
            field,
            selected: None,
            on_find: false,
            typing: Task::ready(()),
            scroll: ScrollHandle::new(),
            finish,
            focused: false,
            left: false,
            local_find,
            _subscriptions: subscriptions,
        }
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.field.read(cx).focus_handle(), cx);
    }

    /// Looks for songs once the typing rests, so that a word is not asked for letter by letter.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.typing = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |palette, cx| {
                let query = palette.field.read(cx).text().to_owned();
                palette.state.update(cx, |state, cx| {
                    state.quick_search(&query);
                    cx.notify();
                });
            });
        });
    }

    /// The rows for what is typed. What the words name comes first and is known at once, so songs
    /// arriving later do not push it from under a Return. The Search page is always a way on, and
    /// what the words only touch on comes last.
    fn hits(&self, cx: &App) -> Vec<Hit> {
        let query = self.field.read(cx).text().trim();
        let state = self.state.read(cx);
        let (named, loose) = self.commands(query, cx);
        let commands = |entries: Vec<&'static Entry>| entries.into_iter().map(Hit::command);
        if query.is_empty() {
            let played = state.last_played();
            let played = played.iter().map(|track| Hit::song(track, "Last played"));
            return played.chain(commands(loose)).collect();
        }
        let pages = GROUPS.iter().flat_map(|(_, pages)| *pages);
        let pages = pages.filter(|page| {
            // Search is offered with the words themselves.
            page.to != Destination::Page(Route::Search)
                && fit(query, page.label, "") == Some(Fit::Name)
        });
        let timer = sleep_minutes(query).map(Hit::sleep);
        let songs = state.quick_songs(query).iter();
        let mut hits: Vec<Hit> = timer
            .into_iter()
            .chain(state.quick_library(query).into_iter().map(Hit::kept))
            .chain(pages.map(Hit::page))
            .chain(commands(named))
            .chain(songs.map(|track| Hit::song(track, "Songs")))
            .chain([Hit::search(query)])
            .chain(commands(loose))
            .collect();
        let mut seen = std::collections::HashSet::new();
        hits.retain(|hit| seen.insert(hit.id.clone()));
        hits
    }

    /// The commands that can run now: those the words name, then those they touch on.
    fn commands(&self, query: &str, cx: &App) -> (Vec<&'static Entry>, Vec<&'static Entry>) {
        let mac = cfg!(target_os = "macos");
        let typed_key = chord::parse_query(query, mac);
        let state = self.state.read(cx);
        let current_find = self
            .local_find
            .as_ref()
            .is_some_and(|expected| FindScope::current(state).as_ref() == Some(expected));
        let (mut named, mut loose) = (Vec::new(), Vec::new());
        for entry in ENTRIES {
            let can_run = entry.action.available(state, self.player.read(cx), cx)
                && (entry.action != Action::Key(Shortcut::Find) || current_find);
            let typed =
                typed_key.is_some() && chord::direct(entry.action, mac) == typed_key.as_ref();
            match entry.fit(query) {
                _ if !can_run => {}
                _ if typed => named.push(entry),
                Some(Fit::Name) => named.push(entry),
                Some(Fit::Loose) => loose.push(entry),
                None => {}
            }
        }
        (named, loose)
    }

    fn selected_index(&self, hits: &[Hit]) -> Option<usize> {
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| hits.iter().position(|hit| hit.id == *id));
        // Do not turn a formerly highlighted local Find into some other command upon
        // account/page change. Return may run only a newly chosen or queried action.
        if self.on_find {
            selected.or_else(|| hits.first().filter(|hit| hit.is_find()).map(|_| 0))
        } else {
            selected.or_else(|| (!hits.is_empty()).then_some(0))
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let hits = self.hits(cx);
        if !hits.is_empty() {
            let index = self
                .selected_index(&hits)
                .map(|index| (index as isize + delta).rem_euclid(hits.len() as isize) as usize)
                .unwrap_or_else(|| if delta < 0 { hits.len() - 1 } else { 0 });
            self.selected = Some(hits[index].id.clone());
            self.on_find = hits[index].is_find();
            // The marker is laid in the list before them.
            self.scroll.scroll_to_item(index + 1);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn tab_step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Context-less Tab bindings have the depth of the focused TextField, not
        // the outer palette context. Intercept the actual kit focus action on its
        // ancestor card, without changing Tab in any other window or control.
        if self.field.read(cx).focus_handle().is_focused(window) {
            self.step(delta, cx);
        } else {
            cx.propagate();
        }
    }

    fn run_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        let hits = self.hits(cx);
        if let Some(index) = self.selected_index(&hits) {
            (self.finish)(Some(hits[index].chosen.clone()), window, cx);
        }
    }

    /// Nothing in it answers any more, and it goes back up out of sight.
    pub fn sink(&mut self, cx: &mut Context<Self>) {
        self.left = true;
        cx.notify();
    }

    fn row(
        &self,
        hit: &Hit,
        active: bool,
        marker: &Marker,
        scale: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (body, detail) = (theme.text(TextRole::Body), theme.text(TextRole::Secondary));
        let mac = cfg!(target_os = "macos");
        let binding = match hit.chosen {
            Chosen::Run(action) => chord::direct(action, mac).map(|key| chord::hint(key, mac)),
            _ => None,
        };
        let spoken = match &binding {
            Some((_, words)) => format!("Keyboard shortcut: {words}"),
            None => hit.detail.to_string(),
        };
        let picture = match (&hit.picture, &hit.chosen) {
            (Picture::Song, Chosen::Play(track)) => {
                goosic_gpui_kit::artwork(track_cover(track, PICTURE, scale), PICTURE, false, theme)
            }
            (Picture::Cover(url, round), _) => {
                let art = cover(url.as_deref(), PICTURE, scale);
                goosic_gpui_kit::artwork(art, PICTURE, *round, theme)
            }
            (Picture::Icon(which), _) => div()
                .size(PICTURE)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(*which).text_color(theme.colors.text_secondary))
                .into_any_element(),
            (Picture::Song, _) => div().size(PICTURE).into_any_element(),
        };
        let id = hit.id.clone();
        div()
            // A row may take another row's old position. Its own id keeps its accessibility
            // action with what it stands for.
            .id(hit.id.clone())
            .role(Role::Button)
            .aria_label(hit.name.clone())
            .when(!spoken.is_empty(), |row| row.aria_description(spoken))
            .aria_selected(active)
            .relative()
            .flex_none()
            .h(px(44.))
            .flex()
            .items_center()
            .gap(Space::M)
            .px(Space::S)
            .rounded(Radius::ROW)
            .when(active, |row| {
                row.debug_selector(|| "quick-selected".into())
                    .child(marker.here())
            })
            .when(!active, |row| {
                let id = gpui::ElementId::from(hit.id.clone());
                row.child(hover_fill(&id, Radius::ROW, theme.colors.fill_hover))
            })
            .cursor_pointer()
            .child(div().flex_none().child(picture))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(body.size)
                            .line_height(px(18.))
                            .child(hit.name.clone()),
                    )
                    .when(!hit.detail.is_empty(), |text| {
                        text.child(
                            div()
                                .truncate()
                                .text_size(detail.size)
                                .line_height(px(15.))
                                .text_color(theme.colors.text_secondary)
                                .child(hit.detail.clone()),
                        )
                    }),
            )
            .when_some(binding, |row, (label, _)| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(detail.size)
                        .text_color(theme.colors.text_secondary)
                        .child(label),
                )
            })
            .on_click(cx.listener(move |palette, _, window, cx| {
                let hit = palette.hits(cx).into_iter().find(|hit| hit.id == id);
                if let Some(hit) = hit {
                    (palette.finish)(Some(hit.chosen), window, cx)
                }
            }))
    }
}

/// GPUI has no Div builder for live regions. Its public subtree callback can
/// configure the *real* status node without injecting an extra accessibility
/// child or pretending that the highlighted button has text-field focus.
fn write_selection_status(node: &mut accesskit::Node, label: &str) {
    node.set_label(label);
    node.set_live(accesskit::Live::Polite);
    node.set_live_atomic();
}

impl Render for QuickActions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            self.take_focus(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let hits = self.hits(cx);
        let selected = self.selected_index(&hits);
        let stale_find = self.on_find && selected.is_none();
        // Remember a rendered local highlight even if it was the implicit first match.
        if let Some(index) = selected {
            self.on_find = hits[index].is_find();
        }
        // A stable status id and label reflect only the actual rendered selection or its
        // loss. In particular, a progress sample or redraw with unchanged selection must
        // not manufacture a new message.
        let (status, spoken_status) = match selected.map(|index| &hits[index]) {
            Some(hit) => (
                format!("↵  {} {}", hit.verb, hit.name).replace("   ", "  "),
                format!("Selected: {}", hit.name),
            ),
            None if stale_find => {
                let changed = "This view changed. Select an action again.".to_owned();
                (changed.clone(), changed)
            }
            None => Default::default(),
        };
        let looking = self.state.read(cx).quick_is_looking();
        let detail = theme.text(TextRole::Secondary);
        let quiet = move |line: gpui::Div| {
            line.text_size(detail.size)
                .line_height(detail.line_height)
                .text_color(detail.color)
        };
        let scale = window.scale_factor();
        let mut heading = "";
        let marker = Marker::default();
        let fill = MarkerStyle {
            color: theme.colors.selection,
            radius: Radius::ROW,
            shadow: Vec::new(),
        };
        let rows = hits
            .iter()
            .enumerate()
            .map(|(index, hit)| {
                let first = std::mem::replace(&mut heading, hit.heading) != hit.heading;
                // One child for each row, headings included, so that a row's index scrolls to it.
                div()
                    .flex_none()
                    .when(first, |group| {
                        group.child(
                            quiet(div())
                                .px(Space::S)
                                .pt(if index == 0 { px(0.) } else { Space::S })
                                .pb(Space::XS)
                                .child(hit.heading),
                        )
                    })
                    .child(self.row(hit, selected == Some(index), &marker, scale, &theme, cx))
            })
            .collect::<Vec<_>>();
        // The room left in the window bounds the whole card; the field and the footer are measured
        // before the list is given the rest.
        let left = self.left;
        // Hung from a fixed height, so the field stays put as the results come and go. It opens out of
        // the middle of that field.
        let whole = window.viewport_size();
        let hangs = (whole.height * 0.14).min(px(120.));
        let field = gpui::point(whole.width / 2., hangs + px(34.));
        let opens = Opening::new("quick-opens", !left, (Some(field), field), window, cx).trailing();
        let card = div()
            .id("quick-actions-card")
            .debug_selector(|| "quick-actions-card".into())
            .text_color(theme.colors.text_primary)
            .role(Role::Dialog)
            .aria_label("Quick Search")
            .aria_description(
                "Type a song, album, page, command or keyboard shortcut. Up and Down select, Return plays, opens or runs, Escape closes.",
            )
            .key_context(CONTEXT)
            .on_action(cx.listener(|palette, _: &MoveDown, _, cx| palette.step(1, cx)))
            .on_action(cx.listener(|palette, _: &MoveUp, _, cx| palette.step(-1, cx)))
            .on_action(cx.listener(|palette, _: &FocusNext, window, cx| palette.tab_step(1, window, cx)))
            .on_action(cx.listener(|palette, _: &FocusPrevious, window, cx| palette.tab_step(-1, window, cx)))
            .occlude()
            .relative()
            .map(|card| opens.held(card))
            .w_full()
            .max_w(px(560.))
            .max_h((whole.height - hangs - Space::L).max(px(0.)))
            .gap(Space::M)
            .p(Space::L)
            .rounded(Radius::POPOVER)
            .flex()
            .flex_col()
            .child(opens.surface(&theme))
            .child(div().relative().flex_none().child(self.field.clone()))
            .child(
                div()
                    .id("quick-action-results")
                    .debug_selector(|| "quick-action-results".into())
                    .role(Role::List)
                    .aria_label("Results")
                    .relative()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(marker.track("quick-marker", fill))
                    .children(rows),
            )
            .child(
                quiet(div())
                    .debug_selector(|| "quick-action-footer".into())
                    .relative()
                    .flex_none()
                    .flex()
                    .gap(Space::M)
                    .child(
                        div()
                            .id("quick-action-selection-status")
                            .role(Role::Status)
                            .a11y_synthetic_children(move |builder| {
                                write_selection_status(builder.parent_node(), &spoken_status);
                            })
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(status),
                    )
                    .when(looking, |line| line.child("Finding songs…")),
            );
        deferred(themed(
            theme.clone(),
            passed_by(
                left,
                div()
                    .id("quick-actions-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .flex()
                    .items_start()
                    .justify_center()
                    .px(Space::L)
                    .pt(hangs)
                    .bg(gpui::black().opacity(0.28 * opens.part()))
                    .on_key_down(
                        cx.listener(|palette, event: &gpui::KeyDownEvent, window, cx| {
                            let key = &event.keystroke;
                            if key.key == "escape" && !key.modifiers.modified()
                                || shortcut(key, cfg!(target_os = "macos"), true, false)
                                    == Some(Shortcut::QuickActions)
                            {
                                (palette.finish)(None, window, cx);
                                cx.stop_propagation();
                            }
                            // Unhandled characters must reach the platform input handler.
                            // Shell::key_pressed declines them while the palette is open.
                        }),
                    )
                    .children(opens.glass(false, &theme))
                    .child(opens.within(card)),
            ),
        ))
        .priority(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_status_is_a_polite_atomic_accesskit_node_without_focus_or_click() {
        let mut node = accesskit::Node::new(Role::Status);
        for label in [
            "Selected: Search music",
            "Selected: Toggle Up Next",
            "This view changed. Select an action again.",
        ] {
            write_selection_status(&mut node, label);
            assert_eq!(node.role(), Role::Status);
            assert_eq!(node.label(), Some(label));
            assert_eq!(node.live(), Some(accesskit::Live::Polite));
            assert!(node.is_live_atomic());
            assert!(!node.supports_action(accesskit::Action::Focus));
            assert!(!node.supports_action(accesskit::Action::Click));
        }
    }

    #[test]
    fn fixed_actions_filter_by_words_not_executable_commands() {
        let matches = |query| {
            ENTRIES
                .iter()
                .filter(|entry| entry.fit(query).is_some())
                .map(|entry| entry.action)
                .collect::<Vec<_>>()
        };
        assert_eq!(matches("SLEEP 30"), [Action::Sleep(Sleep::Minutes(30))]);
        assert_eq!(matches("SHOW UP NEXT"), [Action::Key(Shortcut::UpNext)]);
        assert_eq!(matches("mini"), [Action::Key(Shortcut::MiniPlayer)]);
        assert!(matches("sleep 99999999999999999").is_empty());
        assert!(matches("rm -rf").is_empty());
    }

    #[test]
    fn command_ids_are_unique_after_filtering_and_reordering() {
        let labels: std::collections::HashSet<_> =
            ENTRIES.iter().map(|entry| entry.label).collect();
        assert_eq!(labels.len(), ENTRIES.len());
    }

    #[test]
    fn timer_parts_are_mutually_exclusive() {
        assert_eq!(Sleep::from_parts(Some(30), false), Sleep::Minutes(30));
        assert_eq!(Sleep::from_parts(None, true), Sleep::End);
        assert_eq!(Sleep::from_parts(None, false), Sleep::Off);
    }
}
