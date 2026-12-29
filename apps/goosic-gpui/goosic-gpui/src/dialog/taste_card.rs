//! A session-only taste card, filled from the listener's Liked Music and History as it opens.
//! They swap, remove or add picks, and nothing they do not save or copy leaves the device: the
//! artists' photographs are fetched as anonymously as on any public page, and the card is drawn
//! here. The in-app draft is discarded on close or scope change;
//! an explicit copy is controlled by the system clipboard, not Goosic.
//!
//! The card itself is on one side, drawn again as the picks change, and what it is made from on
//! the other. It is always the exact picture that would be shared.
#[path = "taste_motion.rs"]
mod motion;
#[path = "taste_photo.rs"]
mod photo;
#[path = "taste_portrait_work.rs"]
mod portrait_work;
#[path = "taste_poster.rs"]
mod poster;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use futures::AsyncReadExt as _;
use goosic_gpui::state::{Heard, Portrait, PortraitScope, ShellState};
use goosic_gpui_kit::{
    components::picture,
    icon,
    motion::{arrive, follow},
    Button, ButtonStyle, Heading, Icon, IconButton, Motion, Radius, Size, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::{
    taste_card::{reference, Draft, Pick, FILLED_TO, MAX_ITEMS},
    taste_picks,
};
use gpui::{
    canvas, div, img, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context, Corners,
    Div, Entity, FocusHandle, Image, ImageFormat, ObjectFit, Pixels, RenderImage, Role,
    SharedString, Subscription, Task, Window,
};
use http_client::HttpClient;
use motion::{Colours, Cut, Part, Parts, Photos, Pose, Words};
use photo::Photo;
use portrait_work::PortraitWork;
use uuid::Uuid;

/// How wide the card is beside what it is made from, and over it in a narrow window.
const CARD: Pixels = px(264.);
const CARD_NARROW: Pixels = px(176.);
/// How long the first of the two lists to arrive waits for the other. The later one still adds to
/// what can be swapped in, but it never rearranges a card that is already on screen.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long after a picture could not be had it is asked for once more.
const AGAIN: Duration = Duration::from_secs(2);

/// The words at the foot of the card, among the links of its picks.
const FOOT: &str = "foot";
/// How long a button says that it is done.
const SAYS_DONE: Duration = Duration::from_millis(1800);

/// Require known account metadata and a stable active WebView profile. No identity is ever written
/// to the preview. A re-login that replaces the profile does not inherit the earlier draft.
pub(crate) fn scope(state: &ShellState) -> Option<Uuid> {
    state.portrait_scope().map(|scope| scope.profile)
}

/// What was just done with the card.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Done {
    ImageCopied,
    Saved,
    TextCopied,
}

/// Whether this system takes a picture from the app onto its clipboard. GPUI's Linux clipboards,
/// X11's and Wayland's, offer nothing but text to other apps.
const COPIES_PICTURES: bool = !cfg!(target_os = "linux");

/// How far filling the card by itself has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filling {
    Reading,
    /// Filled, with what it was made from.
    Filled(&'static str),
    /// Both lists were read, and hold nothing that can go on a card.
    Nothing,
    Failed,
    Guest,
}

/// What two lists come to. `patient` while one of them may still wait for the other.
fn filling(heard: &[Heard; 2], found: usize, patient: bool) -> Filling {
    let reading = |list: &Heard| matches!(list, Heard::Reading);
    let songs = |list: &Heard| matches!(list, Heard::Known(songs) if !songs.is_empty());
    let [liked, recent] = heard;
    if (reading(liked) || reading(recent)) && (patient || found == 0) {
        return Filling::Reading;
    }
    match (songs(liked), songs(recent)) {
        _ if found == 0 && heard.contains(&Heard::Failed) => Filling::Failed,
        _ if found == 0 => Filling::Nothing,
        (true, true) => Filling::Filled("Made from your latest likes and recent listening."),
        (true, false) => Filling::Filled("Made from your latest likes."),
        _ => Filling::Filled("Made from your recent listening."),
    }
}

fn found(heard: &[Heard; 2]) -> Vec<Pick> {
    let songs = |list: &Heard| match list {
        Heard::Known(songs) => songs.clone(),
        _ => Vec::new(),
    };
    taste_picks::choose(&songs(&heard[0]), &songs(&heard[1]))
}

/// A request is scoped both to this card read and the verified live identity.
type PortraitContext = (Uuid, PortraitScope);

/// A public picture, as anonymously as every other the app shows.
async fn fetch(client: Arc<dyn HttpClient>, url: String) -> Option<Photo> {
    let mut answer = client.get(&url, Default::default(), true).await.ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    answer.body_mut().read_to_end(&mut bytes).await.ok()?;
    Photo::read(&bytes)
}

/// What a pick's row says.
#[derive(Clone)]
struct Row {
    /// An artist's picture is round, and a song's cover is not.
    artist: bool,
    picture: Option<String>,
    name: SharedString,
    kind: SharedString,
}

impl Row {
    fn new(pick: &Pick, picture: Option<String>) -> Self {
        let kind = if pick.is_artist() { "Artist" } else { "Song" };
        Self {
            artist: pick.is_artist(),
            picture,
            name: pick.label.clone().into(),
            kind: match &pick.by {
                Some(by) => format!("{kind} · {by}").into(),
                None => kind.into(),
            },
        }
    }
}

impl Words for Row {
    /// A picture that arrives late does not bring the words again.
    fn like(&self, old: &Self) -> bool {
        (&self.name, &self.kind) == (&old.name, &old.kind)
    }
}

/// A row and the space under it. Every row is as high as the next, so that they can slide.
fn pitch() -> Pixels {
    Size::ROW_HEIGHT + Space::XS
}

pub(super) struct Pane {
    state: Entity<ShellState>,
    draft: Draft,
    filling: Filling,
    /// The first list to arrive still waits for the other.
    patient: bool,
    waiting: bool,
    /// One list is still being read after the card was filled from the other.
    unfinished: bool,
    /// The fields for adding a pick by its link are open.
    by_link: bool,
    /// Holds the keyboard when the control that had it is gone.
    rest: FocusHandle,
    link: Entity<TextField>,
    label: Entity<TextField>,
    /// What was wrong with a pick, said beside the fields.
    problem: &'static str,
    /// What came of the draft, or of saving or copying it.
    status: &'static str,
    /// The current card, and the only one that can be saved.
    poster: Option<poster::Poster>,
    /// The picture on screen while nothing moves. After an edit it is the last card, and is not
    /// shown again: the parts below take its place until the new one is drawn and they have come
    /// to rest as it is. Without motion it stays until then.
    shown: Option<Arc<RenderImage>>,
    /// The card as it moves: its colours and its words, and the last picture made of the colours,
    /// or of the light that passes while there are none.
    colours: Option<Colours>,
    strips: Parts<Cut>,
    photos: Photos,
    /// Portrait results and pending work belong to the card and its verified account.
    portrait_session: Uuid,
    opened_for: Option<PortraitScope>,
    portrait_work: PortraitWork<PortraitContext, Arc<Photo>>,
    /// Dropping obsolete requests cancels their waits on the executor. The rendered animation
    /// shots are separate and are not affected.
    face_tasks: HashMap<String, (u64, Task<()>)>,
    retry_tasks: HashMap<String, (u64, Task<()>)>,
    /// The leading photograph arrived after the card was drawn.
    late: bool,
    soft: Option<(poster::Scene, Arc<RenderImage>)>,
    light: Option<Arc<RenderImage>>,
    /// The picks as the list shows them.
    rows: Parts<Row>,
    opened: Instant,
    /// When the card was filled, which its picks count their turns from.
    filled: Option<Instant>,
    /// The next frame of what is too slow to need every one.
    tick: Option<Task<()>>,
    /// What was just done, until its button says so no longer.
    done: Option<Done>,
    forgets_done: Option<Task<()>>,
    revision: u64,
    drawing: bool,
    saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl Pane {
    pub(super) fn new(
        owner: Uuid,
        state: Entity<ShellState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened_for = state.read(cx).portrait_scope();
        let invalidated = opened_for.as_ref().map(|scope| scope.profile) != Some(owner);
        let link = cx.new(|cx| {
            TextField::new(
                cx,
                "Public YouTube Music link",
                "Link to a song or artist on YouTube Music",
            )
            .tab_stop()
        });
        let label = cx
            .new(|cx| TextField::new(cx, "Your label", "What it is, in your own words").tab_stop());
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, _, window, cx| {
                if this.current_scope(cx).is_some() {
                    this.listen(window, cx);
                    this.look(cx);
                }
            }),
            // Return goes on to the words, and from them adds the pick.
            cx.subscribe_in(&link, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submitted(_) if this.label.read(cx).text().trim().is_empty() => {
                    window.focus(&this.label.read(cx).focus_handle(), cx);
                }
                TextFieldEvent::Submitted(_) => this.add(window, cx),
                // The button says whether this link is already on the card.
                _ => cx.notify(),
            }),
            cx.subscribe_in(&label, window, |this, _, event, window, cx| {
                if matches!(event, TextFieldEvent::Submitted(_)) {
                    this.add(window, cx);
                }
            }),
            // The light waits while another window is in front.
            cx.observe_window_activation(window, |_, _, cx| cx.notify()),
            cx.on_release(|this, cx| {
                for picture in this.pictures() {
                    cx.drop_image(picture, None);
                }
                this.state
                    .update(cx, |state, _| state.forget_taste_for(this.portrait_session));
            }),
        ];
        let draft = Draft::new(owner, scope(state.read(cx)));
        let mut pane = Self {
            state,
            draft,
            filling: Filling::Guest,
            patient: true,
            waiting: false,
            unfinished: false,
            by_link: false,
            rest: cx.focus_handle(),
            link,
            label,
            problem: "",
            status: if invalidated {
                "Account changed. Reopen to start a new draft."
            } else {
                ""
            },
            poster: None,
            shown: None,
            colours: None,
            strips: Parts::new(motion::CARD_RISE),
            photos: Photos::default(),
            portrait_session: Uuid::new_v4(),
            opened_for,
            portrait_work: PortraitWork::default(),
            face_tasks: HashMap::new(),
            retry_tasks: HashMap::new(),
            late: false,
            soft: None,
            light: None,
            rows: Parts::new(motion::LIST_RISE),
            opened: Instant::now(),
            filled: None,
            tick: None,
            done: None,
            forgets_done: None,
            revision: 0,
            drawing: false,
            saving: false,
            _subscriptions: subscriptions,
        };
        if !invalidated {
            pane.read(cx);
        }
        pane
    }
    #[cfg(test)]
    pub(super) fn links(&self, cx: &App) -> Vec<String> {
        let picks = self.draft.picks(scope(self.state.read(cx)));
        picks.iter().map(|pick| pick.link.clone()).collect()
    }

    pub(super) fn focus(&self) -> FocusHandle {
        self.rest.clone()
    }

    /// Asks for the listener's own music. The answer arrives through the state.
    fn read(&mut self, cx: &mut Context<Self>) {
        self.portrait_session = Uuid::new_v4();
        let session = self.portrait_session;
        let asked = self.state.update(cx, |state, cx| {
            let asked = state.read_taste_for(session);
            cx.notify();
            asked
        });
        self.patient = true;
        self.waiting = false;
        self.unfinished = false;
        self.filling = if asked {
            Filling::Reading
        } else {
            Filling::Guest
        };
        cx.notify();
    }

    /// Fills the card once there is enough to fill it from.
    fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let heard = self.state.read(cx).taste();
        let reading = heard.contains(&Heard::Reading);
        if self.filling != Filling::Reading {
            if self.unfinished && !reading {
                self.unfinished = false;
                let picks = found(heard);
                let current = scope(self.state.read(cx));
                self.draft.offer(current, picks, false);
                cx.notify();
            }
            return;
        }
        let picks = found(heard);
        self.filling = filling(heard, picks.len(), self.patient);
        if self.filling == Filling::Reading {
            // Something is here to fill it from, so the other list gets only so long.
            if !picks.is_empty() && !std::mem::replace(&mut self.waiting, true) {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(PATIENCE).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.waiting && this.current_scope(cx).is_some() {
                            this.patient = false;
                            this.listen(window, cx);
                        }
                    });
                })
                .detach();
            }
            return;
        }
        self.waiting = false;
        self.unfinished = reading;
        self.filled = Some(Instant::now());
        if let Some(owner) = self.current_scope(cx) {
            if !picks.is_empty() {
                self.draft.offer(Some(owner), picks, true);
                self.draw(owner, window, cx);
            }
        }
        cx.notify();
    }

    /// Puts the next of the listener's music where this pick is.
    fn swap(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.draft.swap(Some(owner), link) {
            self.problem = "";
            self.draw(owner, window, cx);
            cx.notify();
        }
    }

    fn add_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.draft.add_next(Some(owner)) {
            self.problem = "";
            self.draw(owner, window, cx);
        }
        if !self.draft.has_more(Some(owner)) || self.draft.picks(Some(owner)).len() == MAX_ITEMS {
            window.focus(&self.rest, cx);
        }
        cx.notify();
    }

    fn open_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.by_link = true;
        window.focus(&self.link.read(cx).focus_handle(), cx);
        cx.notify();
    }

    /// Whether the fields show: they were asked for, or are the only way to a card.
    fn shows_fields(&self) -> bool {
        self.by_link || !matches!(self.filling, Filling::Reading | Filling::Filled(_))
    }
    fn verified_scope(&self, cx: &App) -> Option<PortraitScope> {
        let live = self.state.read(cx);
        if !live.owns_taste_session(self.portrait_session) {
            return None;
        }
        live.portrait_scope().filter(|live| {
            self.opened_for
                .as_ref()
                .is_some_and(|opened| opened.same_account(live))
        })
    }
    fn active(&self, cx: &App) -> bool {
        self.draft
            .active(self.verified_scope(cx).map(|scope| scope.profile))
    }
    fn current_scope(&mut self, cx: &mut Context<Self>) -> Option<Uuid> {
        let current = self.verified_scope(cx).map(|scope| scope.profile);
        if self.draft.restrict(current) {
            self.forget_image();
            self.clear(cx);
            self.portrait_work
                .reconcile(None, None, HashSet::new(), HashSet::new(), |_, _| false);
            self.face_tasks.clear();
            self.retry_tasks.clear();
            self.state
                .update(cx, |state, _| state.forget_taste_for(self.portrait_session));
            for field in [&self.link, &self.label] {
                field.update(cx, |field, cx| field.set_text("", cx));
            }
            self.problem = "";
            self.status = "Draft discarded because the account changed or became unavailable. Earlier copies and saved images stay outside Goosic. Reopen to start a new draft.";
            cx.notify();
        }
        current.filter(|_| self.draft.active(current))
    }
    /// Whether the link in the field is on the card already, so that adding it changes its words.
    fn updates(&self, cx: &App) -> bool {
        let current = scope(self.state.read(cx));
        reference(self.link.read(cx).text())
            .is_some_and(|link| self.draft.picks(current).iter().any(|p| p.link == link))
    }
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        let current = Some(owner);
        match self.draft.keep(
            current,
            self.link.read(cx).text(),
            self.label.read(cx).text(),
        ) {
            Ok(()) => {
                self.problem = "";
                for field in [&self.link, &self.label] {
                    field.update(cx, |field, cx| field.set_text("", cx));
                }
                window.focus(&self.link.read(cx).focus_handle(), cx);
                self.draw(owner, window, cx);
            }
            Err(message) => self.problem = message,
        }
        cx.notify();
    }
    /// Puts a pick back in the fields, where its words can be changed.
    fn edit(&mut self, pick: &Pick, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_scope(cx).is_none() {
            return;
        }
        self.problem = "";
        self.by_link = true;
        for (field, text) in [(&self.link, &pick.link), (&self.label, &pick.label)] {
            field.update(cx, |field, cx| field.set_text(text.clone(), cx));
        }
        window.focus(&self.label.read(cx).focus_handle(), cx);
        cx.notify();
    }
    fn remove(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        self.draft.remove(Some(owner), link);
        self.problem = "";
        // The button that had the keyboard is gone with its row.
        window.focus(&self.rest, cx);
        self.draw(owner, window, cx);
        cx.notify();
    }
    /// Nothing drawn or chosen before this can be saved any more.
    fn forget_image(&mut self) {
        self.poster = None;
        self.drawing = false;
        self.saving = false;
        self.done = None;
        self.revision = self.revision.wrapping_add(1);
    }
    /// Every picture this holds, for them to be let go.
    fn pictures(&mut self) -> Vec<Arc<RenderImage>> {
        self.colours = None;
        let strips = std::mem::replace(&mut self.strips, Parts::new(motion::CARD_RISE));
        let mut pictures = strip_pictures(strips.into_all());
        pictures.extend(std::mem::take(&mut self.photos).into_all());
        pictures.extend(self.shown.take());
        pictures.extend(self.soft.take().map(|soft| soft.1));
        pictures.extend(self.light.take());
        pictures
    }
    fn clear(&mut self, cx: &mut Context<Self>) {
        for picture in self.pictures() {
            cx.drop_image(picture, None);
        }
    }
    fn show(&mut self, picture: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.shown, picture) {
            cx.drop_image(old, None);
        }
    }

    /// The artist whose photograph is on the card, whether they are a pick or it is their song.
    fn lead(&self, current: Option<Uuid>) -> Option<&str> {
        self.draft.picks(current).first()?.portrait()
    }

    /// Reconcile on edits, notifications and before accepting any delayed task. Unselected
    /// recommendations may keep already obtained data, but cannot trigger new requests.
    fn refresh_portraits(&mut self, cx: &mut Context<Self>) -> Option<PortraitContext> {
        let owner = self.current_scope(cx)?;
        let context = (self.portrait_session, self.verified_scope(cx)?);
        let lead = self.lead(Some(owner)).map(str::to_owned);
        let wanted = self
            .draft
            .picks(Some(owner))
            .iter()
            .filter(|pick| pick.is_artist())
            .filter_map(|pick| pick.portrait().map(str::to_owned))
            .chain(lead.clone())
            .collect();
        let retained = self
            .draft
            .retained_picks(Some(owner))
            .filter_map(|pick| pick.portrait().map(str::to_owned))
            .collect();
        self.portrait_work.reconcile(
            Some(context.clone()),
            lead,
            wanted,
            retained,
            |old, next| old.1.same_account(&next.1),
        );
        self.portrait_work
            .retain_tasks(&mut self.face_tasks, &mut self.retry_tasks);
        self.state.update(cx, |state, _| {
            state.retain_portraits(
                context.0,
                &context.1,
                self.portrait_work.retained(),
                self.portrait_work.wanted(),
            );
        });
        Some(context)
    }

    /// Asks for the pictures that the picks have by now: an artist's own, and the photograph of
    /// whoever leads the card. The card never waits for them.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(context) = self.refresh_portraits(cx) else {
            return;
        };
        let lead = self.lead(Some(context.1.profile)).map(str::to_owned);
        // Keep the existing request order; the set above is only an ownership check.
        let wanted: Vec<_> = self
            .draft
            .picks(Some(context.1.profile))
            .iter()
            .filter(|pick| pick.is_artist())
            .filter_map(|pick| pick.portrait().map(str::to_owned))
            .chain(lead.clone())
            .collect();
        for id in wanted {
            let known = self.state.read(cx).portrait(&id).cloned();
            match known {
                None => self.state.update(cx, |state, cx| {
                    if state.read_portrait(context.0, &context.1, &id) {
                        cx.notify();
                    }
                }),
                Some(Portrait::Failed) => self.look_again(id, context.clone(), cx),
                Some(Portrait::Known(header)) if lead.as_ref() == Some(&id) => {
                    if !self.portrait_work.has_face(&id) {
                        self.fetch_face(id, crate::hero::portrait(&header), context.clone(), cx);
                    }
                }
                _ => {}
            }
        }
    }

    fn look_again(&mut self, id: String, context: PortraitContext, cx: &mut Context<Self>) {
        let Some(ticket) = self.portrait_work.schedule_retry(&id) else {
            return;
        };
        let pending_id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AGAIN).await;
            let _ = this.update(cx, |this, cx| {
                if this.refresh_portraits(cx).as_ref() != Some(&context)
                    || !this.portrait_work.take_retry(&context, &id, ticket)
                {
                    return;
                }
                this.retry_tasks.remove(&id);
                this.state.update(cx, |state, cx| {
                    if state.read_portrait(context.0, &context.1, &id) {
                        cx.notify();
                    }
                });
                this.look(cx);
            });
        });
        self.retry_tasks.insert(pending_id, (ticket, task));
    }

    fn fetch_face(
        &mut self,
        id: String,
        url: Option<String>,
        context: PortraitContext,
        cx: &mut Context<Self>,
    ) {
        let Some(ticket) = self.portrait_work.begins_face(&id) else {
            return;
        };
        let Some(url) = url else {
            self.portrait_work.finish_face(&context, &id, ticket, None);
            return;
        };
        let client = cx.http_client();
        let job = cx.background_executor().spawn(fetch(client, url));
        let pending_id = id.clone();
        let task = cx.spawn(async move |this, cx| {
            let photo = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.refresh_portraits(cx).as_ref() != Some(&context) {
                    return;
                }
                let ready = photo.is_some();
                if !this
                    .portrait_work
                    .finish_face(&context, &id, ticket, photo.map(Arc::new))
                {
                    return;
                }
                this.face_tasks.remove(&id);
                this.late |= ready;
                if !ready {
                    this.look_again(id, context, cx);
                }
                cx.notify();
            });
        });
        self.face_tasks.insert(pending_id, (ticket, task));
    }

    /// Previews the draft as it now is: its text at once, and its picture as soon as it is drawn.
    /// Its colours are known before that, and turn at once.
    fn draw(&mut self, owner: Uuid, window: &Window, cx: &mut Context<Self>) {
        // Even clearing the last pick must release obsolete portrait work.
        if self.refresh_portraits(cx).is_none() {
            return;
        }
        self.forget_image();
        self.late = false;
        self.status = "";
        self.draft.show_preview(Some(owner));
        let theme = cx.global::<Theme>();
        let (moves, stirs) = (!theme.reduce_motion, !theme.performance);
        let now = Instant::now();
        let picks = self.draft.picks(Some(owner)).iter();
        let links: Vec<_> = picks.map(|pick| pick.link.clone()).collect();
        let foot = |key: &str| !links.is_empty() && key == FOOT;
        self.strips
            .keep(|key| links.iter().any(|link| link == key) || foot(key), now);
        let Some(labels) = self.draft.preview_lines(Some(owner)) else {
            self.show(None, cx);
            if let Some(colours) = &mut self.colours {
                colours.close(now);
            }
            return;
        };
        let lead = self.lead(Some(owner)).unwrap_or_default().to_owned();
        let photo = self.portrait_work.ready(&lead).cloned();
        let paints = match &photo {
            Some(photo) => photo.paints(),
            None => poster::paints(&labels),
        };
        // Under a photograph nobody sees them stir.
        let stirs = stirs && !photo.as_ref().is_some_and(|photo| photo.sharp);
        self.colours
            .get_or_insert_with(|| Colours::new(paints, now))
            .turn(paints, stirs, now);
        self.drawing = true;
        let revision = self.revision;
        let across = (f32::from(CARD) * window.scale_factor()).round() as u32;
        let job = cx
            .background_executor()
            .spawn(async move { poster::render(&labels, photo.as_deref(), across, moves) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.current_scope(cx) != Some(owner) || this.revision != revision {
                    return;
                }
                this.drawing = false;
                let mut result = result;
                match &mut result {
                    Some(poster) => {
                        this.show(Some(poster.preview.clone()), cx);
                        this.place(links, std::mem::take(&mut poster.strips), cx);
                        let now = Instant::now();
                        match poster.behind.take() {
                            Some((top, picture)) => {
                                for old in this.photos.show(&lead, top, picture, now) {
                                    cx.drop_image(old, None);
                                }
                            }
                            None => this.photos.leave(now),
                        }
                    }
                    None => {
                        this.clear(cx);
                        this.status = "Couldn't draw this image. You can still copy the text.";
                    }
                }
                this.poster = result;
                cx.notify();
            });
        })
        .detach();
        self.look(cx);
    }

    /// The new card's words, each going where it now belongs: the picks and the foot.
    fn place(&mut self, links: Vec<String>, strips: Vec<poster::Strip>, cx: &mut Context<Self>) {
        let now = Instant::now();
        let last = links.len().saturating_sub(1);
        let keys = links.into_iter().chain([FOOT.into()]);
        let next = keys
            .zip(strips)
            .map(|(key, strip)| (key, strip.top, Cut::new(strip)))
            .map(|(key, top, cut)| (key, cut, top))
            .collect();
        let filled = self.filled;
        // The foot comes with the last pick.
        let wait = |at: usize| motion::wait(filled, at.min(last), now);
        self.strips.rise = motion::rise(motion::CARD_RISE, filled, now);
        for picture in strip_pictures(self.strips.arrange(next, wait, now)) {
            cx.drop_image(picture, None);
        }
    }

    /// Says on the button itself that what it does was done, for a moment.
    fn finish(&mut self, done: Done, cx: &mut Context<Self>) {
        self.done = Some(done);
        self.forgets_done = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAYS_DONE).await;
            let _ = this.update(cx, |this, cx| {
                this.done = None;
                cx.notify();
            });
        }));
    }

    fn save_image(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if self.saving || self.poster.is_none() || self.draft.preview_text(Some(owner)).is_none() {
            return;
        }
        let revision = self.revision;
        let folder = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| ".".into());
        self.saving = true;
        self.status = "";
        let choice = cx.prompt_for_new_path(&folder, Some("Goosic Taste Card.png"));
        cx.spawn(async move |this, cx| {
            let destination = choice.await;
            let committed = this
                .update(cx, |this, cx| {
                    // A chooser may outlive the preview, account, or the dialog. Nothing may
                    // reach disk until the user names a file and the same preview is still present.
                    if this.current_scope(cx) != Some(owner)
                        || this.revision != revision
                        || !this.saving
                    {
                        return None;
                    }
                    match destination {
                        Ok(Ok(Some(path))) => this.poster.as_ref().map(|p| (path, p.png.clone())),
                        other => {
                            this.saving = false;
                            this.status = if matches!(other, Ok(Ok(None))) {
                                ""
                            } else {
                                "The save dialog couldn't open."
                            };
                            cx.notify();
                            None
                        }
                    }
                })
                .ok()
                .flatten();
            let Some((path, bytes)) = committed else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { poster::save_new(&path, &bytes) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.current_scope(cx) != Some(owner) || this.revision != revision {
                    return;
                }
                this.saving = false;
                if result.is_ok() {
                    this.finish(Done::Saved, cx);
                }
                this.status = result
                    .err()
                    .unwrap_or("Image saved. It holds only what you see on it.");
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn copy_image(&mut self, cx: &mut Context<Self>) {
        if self.current_scope(cx).is_none() {
            return;
        }
        if let Some(poster) = &self.poster {
            let png = Image::from_bytes(ImageFormat::Png, poster.png.to_vec());
            cx.write_to_clipboard(ClipboardItem::new_image(&png));
            self.finish(Done::ImageCopied, cx);
            self.status = "Copied. Paste it wherever you want to share it.";
            cx.notify();
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(owner) = self.current_scope(cx) else {
            return;
        };
        if let Some(preview) = self.draft.preview_text(Some(owner)) {
            cx.write_to_clipboard(ClipboardItem::new_string(preview.into()));
            self.finish(Done::TextCopied, cx);
            self.status = "Copied the names and their links. Your system may keep or sync them.";
            cx.notify();
        }
    }
}

/// Words under or beside a control, a line for each thought.
fn quiet(theme: &Theme, words: impl Into<SharedString>) -> Div {
    let style = theme.text(TextRole::Secondary);
    div()
        .text_size(style.size)
        .line_height(px(16.))
        .text_color(style.color)
        .child(words.into())
}

fn strip_pictures(cuts: Vec<Cut>) -> Vec<Arc<RenderImage>> {
    cuts.into_iter().map(|cut| cut.strip.image).collect()
}

/// A picture as small as the colours are, over all of the sheet.
fn soft(picture: Arc<RenderImage>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let corners = Corners::all(Radius::COVER);
            let _ = window.paint_image(bounds, poster::past(bounds), corners, picture, 0, false);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The photograph over all of the sheet, a little nearer than it will rest.
fn settling(picture: Arc<RenderImage>, near: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (width, height) = (bounds.size.width, bounds.size.height);
            // About where a face is.
            let more = near - 1.;
            let origin = point(
                bounds.origin.x - width * (more * 0.5),
                bounds.origin.y - height * (more * 0.3),
            );
            let whole = Bounds::new(origin, size(width * near, height * near));
            let corners = Corners::all(Radius::COVER);
            let _ = window.paint_image(bounds, whole, corners, picture, 0, false);
        },
    )
    .size_full()
}

/// How the card is drawn in this frame.
struct Frame {
    now: Instant,
    /// Nothing moves, or nothing may: the picture itself is shown.
    rests: bool,
    /// How far the colours have opened over the empty sheet.
    open: f32,
    /// How much there is of the light on the empty sheet, and how far along it is.
    lit: f32,
    along: Option<f32>,
}

impl Pane {
    /// Moves everything on to now, makes what this frame needs, and asks for the next only while
    /// something still moves.
    fn advance(&mut self, picks: &[Pick], window: &mut Window, cx: &mut Context<Self>) -> Frame {
        let theme = cx.global::<Theme>();
        let (still, plain) = (theme.reduce_motion, theme.performance);
        let now = Instant::now();
        let filled = self.filled;
        let next = picks.iter().enumerate();
        let picture = |pick: &Pick| {
            if !pick.is_artist() {
                return pick.cover.clone();
            }
            match self.state.read(cx).portrait(pick.portrait()?) {
                Some(Portrait::Known(header)) => crate::hero::portrait(header),
                _ => None,
            }
        };
        let next = next.map(|(at, pick)| {
            let row = Row::new(pick, picture(pick));
            (pick.link.clone(), row, at as f32)
        });
        let wait = |at| motion::wait(filled, at, now);
        self.rows.rise = motion::rise(motion::LIST_RISE, filled, now);
        self.rows.arrange(next.collect(), wait, now);
        if still {
            self.rows.settle();
        }

        let mut unseen = Vec::new();
        if still {
            unseen.extend(self.strips.settle());
            for part in self.strips.here_mut() {
                part.settle();
            }
            self.photos.settle();
            if let Some(colours) = &mut self.colours {
                colours.settle();
            }
        }
        unseen.extend(self.strips.sweep(now));
        let covered = self.photos.covers(now);
        if self.colours.as_ref().is_some_and(|it| it.is_shut(now)) {
            self.clear(cx);
        }
        let colours = self.colours.as_ref();
        let strips = self.strips.moves(now) || self.strips.here().iter().any(|p| p.what.moves(now));
        let moves = strips
            || self.photos.moves(now)
            || !covered && colours.is_some_and(|colours| colours.moves(now));
        let stirs = !covered && colours.is_some_and(|colours| colours.stirs(now));
        let rests = self.shown.is_some() && (still || !moves && !stirs && self.poster.is_some());
        // Without motion nothing takes the sheet's place before the picture itself.
        let colours = colours.filter(|_| !still || self.shown.is_some());
        let open = colours.map_or(0., |colours| colours.open(now));

        let scene = colours
            .filter(|_| !rests && !(covered && open == 1.))
            .map(|colours| colours.scene(now));
        let mut dropped = strip_pictures(unseen);
        dropped.extend(self.photos.sweep(now));
        if self.soft.as_ref().map(|soft| soft.0) != scene {
            dropped.extend(self.soft.take().map(|soft| soft.1));
            self.soft = scene.map(|scene| (scene, poster::field(&scene)));
        }

        let empty = self.filling == Filling::Reading && colours.is_none();
        let shines = empty && !still && !plain && window.is_window_active();
        let lit = if shines { 1. } else { 0. };
        let lit = follow("taste-light", lit, Motion::Backdrop, window, cx);
        let since = now.saturating_duration_since(self.opened);
        let along = motion::passing(since).filter(|_| lit > 0.);
        dropped.extend(self.light.take());
        self.light = along.map(|along| {
            let strength = if cx.global::<Theme>().dark { 0.1 } else { 0.6 };
            poster::light(along, strength * lit)
        });
        for picture in dropped {
            cx.drop_image(picture, Some(window));
        }

        self.tick = None;
        if moves || self.rows.moves(now) {
            window.request_animation_frame();
        } else if stirs || shines {
            let pause = match motion::passing(since) {
                None if !stirs => motion::next_pass(since),
                _ if stirs => motion::STIR_FRAME,
                _ => motion::LIGHT_FRAME,
            };
            self.tick = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(pause).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }));
        }
        Frame {
            now,
            rests,
            open,
            lit,
            along,
        }
    }

    /// The card's words where they are now, those that leave under those that come.
    fn moving_words(&self, width: Pixels, now: Instant) -> impl Iterator<Item = Div> + '_ {
        let unit = width / poster::WIDTH as f32;
        let parts = self.strips.gone().iter().chain(self.strips.here());
        parts.map(move |part| {
            let (pose, strip, scale) = (part.pose(now), &part.what.strip, part.what.scale(now));
            // They grow from the margin and from their first line's head.
            let left = poster::MARGIN + (strip.left - poster::MARGIN) * scale;
            let top = pose.at + (strip.cut - strip.top) * scale + pose.lift;
            div()
                .absolute()
                .left(unit * left)
                .top(unit * top)
                .w(unit * (strip.width * scale))
                .h(unit * (strip.height * scale))
                .opacity(pose.shown.clamp(0., 1.))
                .child(
                    img(strip.image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                )
        })
    }

    /// Exactly what would be shared, in the card's own shape.
    fn card(
        &self,
        width: Pixels,
        text: Option<String>,
        frame: &Frame,
        theme: &Theme,
    ) -> gpui::AnyElement {
        let sheet = div()
            .relative()
            .flex_none()
            .w(width)
            .h(width * (poster::HEIGHT as f32 / poster::WIDTH as f32))
            .rounded(Radius::COVER);
        let whole = || div().absolute().top_0().left_0().size_full();
        let round = || whole().rounded(Radius::COVER);
        let words = if self.drawing || self.filling == Filling::Reading {
            "Making your card…"
        } else if text.is_none() {
            "Your card appears here with your first pick."
        } else {
            ""
        };
        let open = if frame.rests { 1. } else { frame.open };
        let sheet = sheet
            .when(open < 1., |sheet| {
                sheet
                    .child(round().bg(theme.colors.fill))
                    .children(self.light.clone().map(soft))
                    .child(
                        whole().p(Space::L).flex().items_end().child(
                            quiet(theme, words)
                                .w_full()
                                // Gone before the colour is under them.
                                .opacity((1. - open * 4.).max(0.)),
                        ),
                    )
            })
            .when(open > 0., |sheet| {
                sheet.child(round().shadow_lg().opacity(open))
            });
        let sheet = match self.shown.clone().filter(|_| frame.rests) {
            Some(picture) => sheet.child(img(picture).size_full().rounded(Radius::COVER)),
            None => sheet
                .children(self.soft.as_ref().map(|(_, picture)| soft(picture.clone())))
                .children(self.photos.seen(frame.now).map(|(picture, shown, near)| {
                    whole().opacity(shown * open).child(settling(picture, near))
                }))
                .children(self.moving_words(width, frame.now)),
        };
        if text.is_none() || self.colours.is_none() {
            return sheet.into_any_element();
        }
        sheet
            .id("taste-image")
            .role(Role::Image)
            .aria_label(self.poster.as_ref().map_or_else(
                || "Drawing your Taste Card".into(),
                |poster| SharedString::from(poster.alt.clone()),
            ))
            .into_any_element()
    }

    /// The ways to share the card, the likeliest first, and what each takes with it.
    fn share(&self, empty: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let copies = COPIES_PICTURES.then(|| {
            Button::new("taste-image-copy", "Copy Image")
                .answer("Copied", self.done == Some(Done::ImageCopied))
                .style(ButtonStyle::Primary)
                .disabled(self.poster.is_none())
                .on_click(cx.listener(|pane, _, _, cx| pane.copy_image(cx)))
        });
        let save = Button::new("taste-image-save", "Save Image…")
            .answer("Saved", self.done == Some(Done::Saved))
            .when(!COPIES_PICTURES, |save| save.style(ButtonStyle::Primary))
            .disabled(self.poster.is_none() || self.saving)
            .on_click(cx.listener(|pane, _, _, cx| pane.save_image(cx)));
        let text = Button::new("taste-card-copy", "Copy Text")
            .answer("Copied", self.done == Some(Done::TextCopied))
            .disabled(empty)
            .on_click(cx.listener(|pane, _, _, cx| pane.copy(cx)));
        let note = if self.status.is_empty() {
            let note =
                "Goosic posts nothing. The image holds what you see, and the text adds links.";
            quiet(theme, note).into_any_element()
        } else {
            quiet(theme, self.status)
                .id("taste-status")
                .role(Role::Status)
                .aria_label(self.status)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(Space::S)
            .children(copies)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(Space::S)
                    .child(save)
                    .child(text),
            )
            .child(note)
    }

    /// The two fields and what they add.
    fn fields(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let add = if self.updates(cx) { "Update" } else { "Add" };
        div()
            .flex()
            .flex_col()
            .gap(Space::S)
            .child(self.link.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .child(div().flex_1().min_w_0().child(self.label.clone()))
                    .child(
                        div().flex_none().child(
                            Button::new("taste-card-add", add)
                                .on_click(cx.listener(|pane, _, window, cx| pane.add(window, cx))),
                        ),
                    ),
            )
            .when(!self.problem.is_empty(), |fields| {
                fields.child(
                    quiet(theme, self.problem)
                        .id("taste-problem")
                        .role(Role::Alert)
                        .text_color(theme.colors.text_primary),
                )
            })
    }

    /// What there is to say, and to do, when the card did not fill itself.
    fn filled(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let words = match self.filling {
            Filling::Failed => "Goosic couldn't read your music. Try again, or add picks by link.",
            Filling::Guest => "Sign in to YouTube Music and Goosic makes this card from your own music. Until then, add picks by link.",
            Filling::Nothing => "There isn't enough in your Liked Music and History yet. Add songs or artists by link.",
            // Said beside the heading, so that no row moves for it.
            Filling::Reading | Filling::Filled(_) => return div(),
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(Space::M)
            .child(
                quiet(theme, words)
                    .id("taste-filling")
                    .role(Role::Status)
                    .aria_label(words),
            )
            .when(self.filling == Filling::Failed, |part| {
                part.child(
                    Button::new("taste-again", "Try Again").on_click(cx.listener(
                        |pane, _, window, cx| {
                            if pane.current_scope(cx).is_some() {
                                window.focus(&pane.rest, cx);
                                pane.read(cx);
                            }
                        },
                    )),
                )
            })
    }

    /// The two ways to put more on the card, under what is on it.
    fn more(&self, current: Option<Uuid>, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let full = self.draft.picks(current).len() == MAX_ITEMS;
        let next = !full && self.draft.has_more(current);
        div()
            .flex()
            .flex_col()
            .gap(Space::M)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(Space::S)
                    .when(next, |row| {
                        row.child(
                            Button::new("taste-next", "Add Another")
                                .icon(Icon::Plus)
                                .on_click(
                                    cx.listener(|pane, _, window, cx| pane.add_next(window, cx)),
                                ),
                        )
                    })
                    .when(!full && !self.shows_fields(), |row| {
                        row.child(
                            Button::new("taste-by-link", "Add by Link")
                                .icon(Icon::Link)
                                .on_click(
                                    cx.listener(|pane, _, window, cx| pane.open_fields(window, cx)),
                                ),
                        )
                    }),
            )
            .when(self.shows_fields(), |part| {
                part.child(arrive(
                    "taste-fields",
                    px(motion::LIST_RISE),
                    self.fields(theme, cx),
                ))
            })
    }

    /// Where the picks will be, while the listener's music is read. The light that passes over the
    /// card lights these in turn.
    fn places(&self, shown: f32, count: usize, frame: &Frame, theme: &Theme) -> Vec<Div> {
        let bar = |width, height, light: f32| {
            div()
                .w(px(width))
                .max_w_full()
                .h(px(height))
                .rounded_full()
                .bg(theme.colors.fill_strong.opacity(0.55 + 0.45 * light))
        };
        let widths = [116., 148., 104., 172., 132., 96.];
        let place = |at: usize| {
            let far = frame.along.map_or(1., |along| {
                (along * 1.6 - 0.3 - at as f32 / FILLED_TO as f32).abs() / 0.35
            });
            let light = (1. - far).max(0.) * frame.lit;
            let width = widths[at % widths.len()];
            // Fainter down the list, for how many there will be is not known.
            let faint = 1. - at as f32 / (FILLED_TO + 1) as f32;
            div()
                .absolute()
                .top(pitch() * at as f32)
                .left_0()
                .right_0()
                .h(Size::ROW_HEIGHT)
                .flex()
                .items_center()
                .gap(Space::M)
                .opacity(shown * faint)
                .child(
                    bar(40., 40., light)
                        .flex_none()
                        // Artists come before songs.
                        .when(at > 1, |tile| tile.rounded(Radius::ROW_ARTWORK)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::S)
                        .child(bar(width, 9., light))
                        .child(bar(width * 0.55, 7., light)),
                )
        };
        (count..FILLED_TO).map(place).collect()
    }

    fn picks(
        &self,
        picks: Vec<Pick>,
        more: bool,
        frame: &Frame,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = picks.len();
        let reading = self.filling == Filling::Reading;
        // As high as the rows it is about to hold, so that the dialog doesn't grow when they come.
        let rows = if reading { count.max(FILLED_TO) } else { count };
        let rows = follow("taste-rows", rows as f32, Motion::Settle, window, cx);
        let waits = if reading { 1. } else { 0. };
        let waits = follow("taste-waits", waits, Motion::Backdrop, window, cx);
        let label = theme.text(TextRole::Body);
        let names = |row: &Row| {
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(label.size)
                        .line_height(label.line_height)
                        .child(row.name.clone()),
                )
                .child(quiet(theme, row.kind.clone()).truncate())
        };
        let scale = window.scale_factor();
        let art = |row: &Row| {
            let edge = Size::ROW_ARTWORK;
            let radius = match row.artist {
                true => edge / 2.,
                false => Radius::ROW_ARTWORK,
            };
            // What a pick is still shows where there is no picture of it.
            let Some(url) = row.picture.as_deref() else {
                let glyph = match row.artist {
                    true => Icon::Artists,
                    false => Icon::Playlist,
                };
                return div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(edge)
                    .rounded(radius)
                    .bg(theme.colors.fill)
                    .child(icon(glyph).text_color(theme.colors.text_secondary))
                    .into_any_element();
            };
            let art = crate::page::cover(Some(url), edge, scale);
            picture(art, (edge, edge), radius, theme)
        };
        let words = |row: &Row, pose: Pose| {
            div()
                .relative()
                .flex()
                .items_center()
                .gap(Space::M)
                .child(art(row))
                .child(names(row))
                .top(px(pose.lift))
                .opacity(pose.shown.clamp(0., 1.))
        };
        let gone = self.rows.gone().iter().map(|part: &Part<Row>| {
            let pose = part.pose(frame.now);
            div()
                .absolute()
                .top(pitch() * pose.at)
                .left_0()
                // Clear of the buttons that stay.
                .right(Size::CONTROL_HEIGHT * 2. - Space::S)
                .h(Size::ROW_HEIGHT)
                .flex()
                .items_center()
                .child(div().flex_1().min_w_0().child(words(&part.what, pose)))
        });
        let gone: Vec<_> = gone.collect();
        let here = self.rows.here().iter().zip(picks).enumerate();
        let here = here.map(|(index, (part, pick))| {
            let (link, other) = (pick.link.clone(), pick.link.clone());
            let (pose, Row { name, kind, .. }) = (part.pose(frame.now), &part.what);
            div()
                .id(("taste-pick", index))
                .role(Role::ListItem)
                .aria_label(format!("{name}, {kind}"))
                .aria_position_in_set(index + 1)
                .aria_size_of_set(count)
                .absolute()
                .top(pitch() * pose.at)
                .left_0()
                // The last glyph, not its button, ends where the fields do.
                .right(-Space::S)
                .flex()
                .items_center()
                .h(Size::ROW_HEIGHT)
                .child(div().flex_1().min_w_0().child(words(&part.what, pose)))
                .when(more && !pick.own, |row| {
                    let radius = match part.what.artist {
                        true => Size::ROW_ARTWORK / 2.,
                        false => Radius::ROW_ARTWORK,
                    };
                    row.child(
                        div()
                            .id(("taste-swap", index))
                            .debug_selector(move || format!("taste-swap-{index}"))
                            .role(Role::Button)
                            .aria_label(format!("Swap {name} for another"))
                            .tab_index(0)
                            .absolute()
                            .left_0()
                            .top((Size::ROW_HEIGHT - Size::ROW_ARTWORK) / 2.)
                            .size(Size::ROW_ARTWORK)
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(radius)
                            .bg(gpui::black().opacity(0.55))
                            .cursor_pointer()
                            .opacity(0.)
                            .hover(|style| style.opacity(pose.beside))
                            .focus_visible(|style| style.opacity(1.))
                            .child(icon(Icon::Swap).text_color(gpui::white()))
                            .on_click(cx.listener(move |pane, _, window, cx| {
                                pane.swap(&other, window, cx)
                            })),
                    )
                })
                .when(pick.own, |row| {
                    row.child(
                        IconButton::new(("taste-edit", index), Icon::Edit, format!("Edit {name}"))
                            .fades(pose.beside)
                            .on_click(
                                cx.listener(move |pane, _, window, cx| {
                                    pane.edit(&pick, window, cx)
                                }),
                            ),
                    )
                })
                .child(
                    IconButton::new(
                        ("taste-remove", index),
                        Icon::Trash,
                        format!("Remove {name}"),
                    )
                    .fades(pose.beside)
                    .on_click(
                        cx.listener(move |pane, _, window, cx| pane.remove(&link, window, cx)),
                    ),
                )
        });
        let here: Vec<_> = here.collect();
        let beside = match self.filling {
            Filling::Reading => Some("Looking through your likes and recent listening…"),
            Filling::Filled(_) if count == 0 => Some("Add up to eight songs or artists."),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(Space::XS)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap(Space::M)
                    .child(div().flex_none().child(Heading::new(
                        "taste-picks-title",
                        "Your picks",
                        2,
                    )))
                    .children(beside.map(|words| {
                        quiet(theme, words)
                            .truncate()
                            .id("taste-filling")
                            .role(Role::Status)
                            .aria_label(words)
                    }))
                    .when(!reading && count > 0, |head| {
                        let count = format!("{count} of {MAX_ITEMS}");
                        head.child(quiet(
                            theme,
                            if more {
                                format!("Press a picture to swap it · {count}")
                            } else {
                                count
                            },
                        ))
                    }),
            )
            .child(self.filled(theme, cx))
            .child(
                div()
                    .relative()
                    .h((pitch() * rows - Space::XS).max(px(0.)))
                    .when(waits > 0., |list| {
                        let from = if reading { count } else { 0 };
                        list.children(self.places(waits, from, frame, theme))
                    })
                    .children(gone)
                    .children(here),
            )
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        if self.late && !self.saving {
            // One that is being saved stays as it was chosen until that is done.
            if let Some(owner) = self.current_scope(cx) {
                self.draw(owner, window, cx);
            }
        }
        let current = scope(self.state.read(cx));
        let narrow = window.viewport_size().width < Size::NARROW_BELOW;
        let head = div().flex().flex_col().gap(Space::XS).child(Heading::new(
            "taste-card-title",
            "Taste Card",
            1,
        ));
        if !self.active(cx) {
            return head.child(quiet(&theme, self.status));
        }
        let from = match self.filling {
            Filling::Filled(from) => from,
            _ => "The music you'd like to be known for.",
        };
        let head = head.child(quiet(
            &theme,
            format!("{from} Goosic doesn't save or upload it, and closing this discards it."),
        ));
        let picks = self.draft.picks(current).to_vec();
        let text = self.draft.preview_text(current).map(str::to_owned);
        let empty = text.is_none();
        let frame = self.advance(&picks, window, cx);
        let width = if narrow { CARD_NARROW } else { CARD };
        let card = self.card(width, text, &frame, &theme);
        let share = self.share(empty, &theme, cx);
        let more = self.draft.has_more(current);
        let picks = self
            .picks(picks, more, &frame, &theme, window, cx)
            .track_focus(&self.rest);
        let more = self.more(current, &theme, cx);
        if narrow {
            // The card keeps its actions beside it, and what it is made from goes under both.
            return div()
                .flex()
                .flex_col()
                .gap(Space::XL)
                .child(head)
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(Space::XL)
                        .child(card)
                        .child(share.flex_1().min_w_0()),
                )
                .child(picks)
                .child(more);
        }
        div()
            .flex()
            .items_start()
            .gap(px(32.))
            .child(
                div()
                    .flex_none()
                    .w(CARD)
                    .flex()
                    .flex_col()
                    .gap(Space::L)
                    .child(card)
                    .child(share),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(Space::XL)
                    .child(head)
                    .child(picks)
                    .child(more),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_shell_support::catalog::Track;

    fn songs(count: usize) -> Heard {
        let song = |at: usize| Track {
            id: format!("{at:011}"),
            title: format!("Song {at}"),
            subtitle: String::new(),
            artist: format!("Artist {at}"),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: format!("{at:011}"),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        };
        Heard::Known((0..count).map(song).collect())
    }

    fn after(liked: Heard, recent: Heard, patient: bool) -> Filling {
        let heard = [liked, recent];
        filling(&heard, found(&heard).len(), patient)
    }

    #[test]
    fn a_card_says_only_what_it_was_made_from() {
        let from = |filling| match filling {
            Filling::Filled(from) => from,
            other => panic!("{other:?}"),
        };
        let both = from(after(songs(2), songs(3), true));
        assert_eq!(both, "Made from your latest likes and recent listening.");
        for recent in [Heard::Failed, songs(0)] {
            let likes = from(after(songs(2), recent, true));
            assert_eq!(likes, "Made from your latest likes.");
        }
        let played = from(after(Heard::Failed, songs(2), true));
        assert_eq!(played, "Made from your recent listening.");
    }

    #[test]
    fn the_first_list_waits_only_so_long_for_the_other() {
        assert_eq!(
            after(Heard::Reading, Heard::Reading, false),
            Filling::Reading
        );
        assert_eq!(after(songs(2), Heard::Reading, true), Filling::Reading);
        assert_eq!(
            after(songs(2), Heard::Reading, false),
            Filling::Filled("Made from your latest likes.")
        );
        // With nothing yet to show, there is still something to wait for.
        assert_eq!(after(songs(0), Heard::Reading, false), Filling::Reading);
        assert_eq!(
            after(Heard::Failed, Heard::Reading, false),
            Filling::Reading
        );
    }

    #[test]
    fn no_music_is_not_the_same_as_music_that_could_not_be_read() {
        assert_eq!(after(songs(0), songs(0), true), Filling::Nothing);
        assert_eq!(after(Heard::Failed, Heard::Failed, true), Filling::Failed);
        assert_eq!(after(songs(0), Heard::Failed, true), Filling::Failed);
    }
}
