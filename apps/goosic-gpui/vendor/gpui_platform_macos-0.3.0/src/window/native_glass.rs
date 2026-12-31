//! GOOSIC-SPIKE: draws a scene's glass with AppKit's own `NSGlassEffectView`.
//!
//! AppKit's glass bends what lies beneath it in the window, and GPUI's content is one picture, so
//! the picture is cut in layers: what was painted before a glass stays in the GPUI view, the glass
//! is a view above it, and what was painted after it goes into a clear layer above that. None of
//! these views takes the mouse. GPUI's view receives every event, as it does without them.

use super::MacWindowState;
use gpui::{Bounds, PaintGlass, ScaledPixels, Scene};
use objc2::{
    MainThreadMarker, class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
    sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions,
    NSView, NSWindowOrderingMode,
};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CAMetalLayer, CATransaction};
use std::{cell::RefCell, rc::Rc, sync::OnceLock};

/// Whether this macOS has glass to draw with. `GOOSIC_NATIVE_GLASS=0` turns it off.
pub(crate) fn is_available() -> bool {
    AnyClass::get(c"NSGlassEffectView").is_some()
        && std::env::var_os("GOOSIC_NATIVE_GLASS").is_none_or(|value| value != "0")
}

#[derive(Default)]
pub(super) struct NativeGlass(Rc<RefCell<Views>>);

#[derive(Default)]
struct Views {
    /// Holds everything here, over the GPUI view.
    host: Option<Retained<NSView>>,
    layers: Vec<LayerViews>,
    /// Where the last scene had its glass.
    placed: Vec<Place>,
}

struct LayerViews {
    glasses: Vec<GlassView>,
    /// Shows what was painted after `glasses`.
    content: Retained<NSView>,
}

struct GlassView {
    view: Retained<NSView>,
    joined: Option<Joined>,
    shown: Option<Place>,
}

/// What makes one liquid of a glass and its drop. AppKit joins glasses only inside such a container,
/// which draws both at once; two that merely lie side by side cannot see each other.
struct Joined {
    container: Retained<NSView>,
    drop: Retained<NSView>,
}

/// One glass, in points from the window's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// `[x, y, width, height]`.
    frame: [f64; 4],
    radius: f64,
    dark: bool,
    clear: bool,
    /// Whether this is the sidebar's material rather than a control's.
    sidebar: bool,
    joins: bool,
    drop: Option<Drop>,
    opacity: f64,
}

/// The shape that joins a glass, in the same points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drop {
    frame: [f64; 4],
    radius: f64,
    /// How near the two are when AppKit joins them.
    spacing: f64,
}

/// The kind of glass AppKit gives the sidebar of an `NSSplitViewController` on macOS 27.3. It has
/// no lens or rim, and in the active window the colour of what stands beside it glows in.
const SIDEBAR_VARIANT: isize = 18;

impl Place {
    fn new(glass: &PaintGlass, scale: f64) -> Self {
        let points = |value: ScaledPixels| f64::from(value) / scale;
        let placed = |shape: Bounds<ScaledPixels>, radius: ScaledPixels| {
            let (width, height) = (points(shape.size.width), points(shape.size.height));
            (
                [points(shape.origin.x), points(shape.origin.y), width, height],
                points(radius).min(width / 2.).min(height / 2.),
            )
        };
        let params = glass.params;
        let (frame, radius) = placed(glass.shape, glass.corner_radius);
        Self {
            frame,
            radius,
            dark: params.dark_tint,
            clear: params.tint < 1.,
            sidebar: params.sidebar_page.is_some(),
            joins: params.joins,
            drop: glass.drop.filter(|_| params.joins).map(|drop| {
                let (frame, radius) = placed(drop.shape, drop.corner_radius);
                Drop {
                    frame,
                    radius,
                    // SparkGlass's neck holds for half the distance it melts over.
                    spacing: points(drop.melt) / 2.,
                }
            }),
            opacity: f64::from(params.opacity),
        }
    }

    /// How well a view last shown at `other` stands in for this one: the same glass a frame ago
    /// is the one that moved least.
    fn distance(&self, other: &Self) -> f64 {
        let moved: f64 = self
            .frame
            .iter()
            .zip(other.frame)
            .map(|(here, there)| (here - there).abs())
            .sum();
        let same = (self.clear, self.sidebar, self.joins)
            == (other.clear, other.sidebar, other.joins);
        moved + if same { 0. } else { 1e6 }
    }
}

/// Whether `scene` has its glass elsewhere than the scene before it, so that the picture and the
/// views have to change at the same moment. Left to themselves the views are a frame ahead, and
/// what a closing menu holds is seen outside its glass.
pub(super) fn moves(state: &MacWindowState, scene: &Scene) -> bool {
    let scale = f64::from(state.scale_factor());
    let places: Vec<_> = scene
        .glasses
        .iter()
        .filter(|glass| glass.native)
        .map(|glass| Place::new(glass, scale))
        .collect();
    let mut views = state.native_glass.0.borrow_mut();
    let moves = views.placed != places;
    views.placed = places;
    moves
}

/// What a scene asks of the window's glass views.
pub(super) struct Plan {
    views: Rc<RefCell<Views>>,
    gpui_view: *mut AnyObject,
    layers: Vec<(Retained<CAMetalLayer>, Vec<Place>)>,
}

/// Works out the glass `scene` shows. It has been drawn, so its layers exist.
pub(super) fn plan(state: &MacWindowState, scene: &Scene) -> Option<Plan> {
    let above = scene.glass_layers();
    let count = above.iter().copied().max().unwrap_or(0);
    let views = &state.native_glass.0;
    if count == 0 && views.borrow().host.is_none() {
        return None;
    }
    let scale = f64::from(state.scale_factor());
    let layers = state
        .renderer
        .glass_layers()
        .iter()
        .enumerate()
        .take(count)
        .map(|(index, layer)| {
            let places = scene
                .glasses
                .iter()
                .zip(above)
                .filter(|(_, layer)| **layer == index + 1)
                .map(|(glass, _)| Place::new(glass, scale))
                .collect();
            (layer.clone(), places)
        })
        .collect();
    Some(Plan {
        views: views.clone(),
        gpui_view: state.native_view.as_ptr(),
        layers,
    })
}

/// Shows a plan. The window state must be unlocked: AppKit calls back into it as views change.
pub(super) fn apply(plan: Plan) {
    let Some(_main_thread) = MainThreadMarker::new() else {
        return;
    };
    let mut views = plan.views.borrow_mut();
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    // SAFETY: this runs on the main thread, and the GPUI view is live and in the content view.
    unsafe { show(&mut views, plan.gpui_view, plan.layers) };
    CATransaction::commit();
}

unsafe fn show(
    views: &mut Views,
    gpui_view: *mut AnyObject,
    layers: Vec<(Retained<CAMetalLayer>, Vec<Place>)>,
) {
    let host = match &views.host {
        Some(host) => host.clone(),
        None => unsafe {
            let host = clear_view(msg_send![gpui_view, frame]);
            let content_view: *mut AnyObject = msg_send![gpui_view, superview];
            let _: () = msg_send![
                content_view,
                addSubview: &*host,
                positioned: NSWindowOrderingMode::Above,
                relativeTo: gpui_view
            ];
            views.host = Some(host.clone());
            host
        },
    };
    while views.layers.len() < layers.len() {
        let metal = &layers[views.layers.len()].0;
        unsafe {
            let content = clear_view(host.bounds());
            // Given its layer first, the view hosts it rather than managing one of its own.
            let _: () = msg_send![&*content, setLayer: &**metal];
            content.setWantsLayer(true);
            host.addSubview(&content);
            views.layers.push(LayerViews {
                glasses: Vec::new(),
                content,
            });
        }
    }
    let count = layers.len();
    for (index, layer) in views.layers.iter_mut().enumerate() {
        let hidden = index >= count;
        if layer.content.isHidden() != hidden {
            layer.content.setHidden(hidden);
        }
        let places = layers.get(index).map_or(&[][..], |(_, places)| places);
        let mut free: Vec<usize> = (0..layer.glasses.len()).collect();
        for (place, nearest) in places.iter().zip(nearest(places, &layer.glasses)) {
            let glass = match nearest {
                Some(glass) => {
                    free.retain(|other| *other != glass);
                    glass
                }
                None => {
                    // SAFETY: the class exists, or no glass would have been asked for.
                    let view: Retained<NSView> =
                        unsafe { msg_send![class!(NSGlassEffectView), new] };
                    let joined = place
                        .joins
                        .then(|| unsafe { Joined::around(&view, host.bounds()) })
                        .flatten();
                    let outer = joined.as_ref().map_or(&view, |joined| &joined.container);
                    unsafe {
                        let _: () = msg_send![
                            &*host,
                            addSubview: &**outer,
                            positioned: NSWindowOrderingMode::Below,
                            relativeTo: &*layer.content
                        ];
                    }
                    layer.glasses.push(GlassView {
                        view,
                        joined,
                        shown: None,
                    });
                    layer.glasses.len() - 1
                }
            };
            layer.glasses[glass].show(*place);
        }
        for glass in free {
            layer.glasses[glass].hide();
        }
    }
}

/// The view each of `places` is shown in, or `None` for a new one. The closest pairs are made first:
/// a button that appears must not take the player's view, which would leave the player to blink as
/// a new one is made for it.
fn nearest(places: &[Place], glasses: &[GlassView]) -> Vec<Option<usize>> {
    let glasses: Vec<_> = glasses
        .iter()
        .map(|glass| (glass.joined.is_some(), glass.shown))
        .collect();
    pair(places, &glasses)
}

/// The same, given whether each view has a drop and where it is shown. Only a view made with a drop
/// can show one: a glass that joins and was given another's view lost its drop for good, and what
/// the drop held stood on nothing.
fn pair(places: &[Place], glasses: &[(bool, Option<Place>)]) -> Vec<Option<usize>> {
    let mut pairs: Vec<(f64, usize, usize)> = places
        .iter()
        .enumerate()
        .flat_map(|(at, place)| {
            glasses
                .iter()
                .enumerate()
                .filter(|(_, (joined, _))| *joined == place.joins)
                .map(move |(glass, (_, shown))| {
                    let distance = shown.map_or(1e7, |shown| place.distance(&shown));
                    (distance, at, glass)
                })
        })
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut found = vec![None; places.len()];
    for (_, at, glass) in pairs {
        if found[at].is_none() && !found.contains(&Some(glass)) {
            found[at] = Some(glass);
        }
    }
    found
}

impl Joined {
    /// Puts `glass` in a container of its own that fills `bounds`, with a drop still to be shown.
    unsafe fn around(glass: &NSView, bounds: NSRect) -> Option<Self> {
        let container = AnyClass::get(c"NSGlassEffectContainerView")?;
        // SAFETY: the classes exist, and take these messages.
        unsafe {
            let container: Retained<NSView> = msg_send![container, new];
            let drop: Retained<NSView> = msg_send![class!(NSGlassEffectView), new];
            let content = clear_view(NSRect::new(NSPoint::new(0., 0.), bounds.size));
            container.setFrame(bounds);
            container.setAutoresizingMask(content.autoresizingMask());
            drop.setHidden(true);
            content.addSubview(glass);
            content.addSubview(&drop);
            let _: () = msg_send![&*container, setContentView: &*content];
            Some(Self { container, drop })
        }
    }

    fn show(&self, drop: Option<Drop>, last: Option<Drop>) {
        if drop == last {
            return;
        }
        let Some(drop) = drop else {
            self.drop.setHidden(true);
            return;
        };
        let [x, y, width, height] = drop.frame;
        self.drop
            .setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
        // SAFETY: these are properties of an `NSGlassEffectView` and of its container.
        unsafe {
            let _: () = msg_send![&*self.drop, setCornerRadius: drop.radius];
            let _: () = msg_send![&*self.container, setSpacing: drop.spacing];
        }
        if last.is_none() {
            self.drop.setHidden(false);
        }
    }
}

impl GlassView {
    /// Its glass, and its drop's.
    fn views(&self) -> impl Iterator<Item = &NSView> {
        let drop = self.joined.as_ref().map(|joined| &*joined.drop);
        std::iter::once(&*self.view).chain(drop)
    }

    fn show(&mut self, place: Place) {
        let last = self.shown.replace(place);
        if last == Some(place) {
            return;
        }
        let changed = |part: fn(&Place) -> f64| last.is_none_or(|last| part(&last) != part(&place));
        if last.is_none_or(|last| last.frame != place.frame) {
            let [x, y, width, height] = place.frame;
            self.view
                .setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
        }
        if let Some(joined) = &self.joined {
            joined.show(place.drop, last.and_then(|last| last.drop));
        }
        // SAFETY: these are `NSGlassEffectView`s, whose properties these are.
        unsafe {
            if changed(|place| place.radius) {
                let _: () = msg_send![&*self.view, setCornerRadius: place.radius];
            }
            if changed(|place| f64::from(place.clear)) {
                for view in self.views() {
                    let _: () = msg_send![view, setStyle: place.clear as isize];
                }
            }
            // No public name exists for the sidebar's glass outside a split view. Where AppKit no
            // longer answers to this one, the sidebar stays regular glass.
            let sel = sel!(set_variant:);
            if last.map_or(place.sidebar, |last| last.sidebar != place.sidebar)
                && self.view.respondsToSelector(sel)
            {
                let variant = if place.sidebar { SIDEBAR_VARIANT } else { 0 };
                let _: () = msg_send![&*self.view, set_variant: variant];
            }
            if changed(|place| f64::from(place.dark)) {
                let name = if place.dark {
                    NSAppearanceNameDarkAqua
                } else {
                    NSAppearanceNameAqua
                };
                let appearance = NSAppearance::appearanceNamed(name);
                for view in self.views() {
                    let _: () = msg_send![view, setAppearance: appearance.as_deref()];
                }
            }
        }
        if changed(|place| place.opacity) {
            for view in self.views() {
                view.setAlphaValue(place.opacity);
            }
        }
        if last.is_none() {
            self.view.setHidden(false);
        }
    }

    fn hide(&mut self) {
        if self.shown.take().is_some() {
            for view in self.views() {
                view.setHidden(true);
            }
        }
    }
}

/// A view that fills its parent, measures from the top left and lets every click through.
unsafe fn clear_view(frame: NSRect) -> Retained<NSView> {
    let view: Retained<NSView> = unsafe { msg_send![clear_view_class(), new] };
    view.setFrame(frame);
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    view
}

fn clear_view_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let name = c"GPUIGlassLayerView";
        let Some(mut decl) = ClassBuilder::new(name, class!(NSView)) else {
            return AnyClass::get(name).unwrap_or(class!(NSView));
        };
        // SAFETY: the functions have the signatures of the methods they stand in for.
        unsafe {
            decl.add_method(
                sel!(hitTest:),
                hit_test as extern "C" fn(_, Sel, NSPoint) -> *mut AnyObject,
            );
            decl.add_method(sel!(isFlipped), is_flipped as extern "C" fn(_, Sel) -> Bool);
        }
        decl.register()
    })
}

extern "C" fn hit_test(_: &AnyObject, _: Sel, _: NSPoint) -> *mut AnyObject {
    std::ptr::null_mut()
}

extern "C" fn is_flipped(_: &AnyObject, _: Sel) -> Bool {
    Bool::YES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: f64, joins: bool) -> Place {
        Place {
            frame: [x, 700., 600., 56.],
            radius: 28.,
            dark: true,
            clear: false,
            sidebar: false,
            joins,
            drop: None,
            opacity: 1.,
        }
    }

    #[test]
    fn a_glass_with_a_drop_never_takes_a_view_that_has_none() {
        // A menu's view is free, hidden or just closed, as the player comes into its layer.
        for shown in [None, Some(place(0., false))] {
            assert_eq!(pair(&[place(0., true)], &[(false, shown)]), [None]);
        }
        let views = [(false, Some(place(0., false))), (true, None)];
        assert_eq!(pair(&[place(0., true)], &views), [Some(1)]);
        assert_eq!(pair(&[place(0., false), place(0., true)], &views), [Some(0), Some(1)]);
    }

    #[test]
    fn each_glass_keeps_the_view_it_moved_least_from() {
        let views = [(false, Some(place(0., false))), (false, Some(place(300., false)))];
        assert_eq!(pair(&[place(304., false), place(2., false)], &views), [Some(1), Some(0)]);
    }
}
