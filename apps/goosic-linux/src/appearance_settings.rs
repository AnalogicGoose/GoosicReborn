//! The Mac's Appearance and Liquid Glass settings, for the General tab.
//!
//! Appearance is three window thumbnails, Light, Dark and Auto, as macOS draws them; Auto is the
//! two halves of the light and dark thumbnails side by side and follows the desktop. Liquid Glass
//! is a live preview of Goosic's own glass over a drawn scene, with a slider from clear to tinted
//! under it. The preview uses real [`GlassFrame`]s, so it shows the glass exactly as this machine
//! draws it: SparkGlass's bending when it can, the frosted fallback when it cannot.

use std::f64::consts::PI;

use goosic_shell_support::navigation::Theme;
use gtk::prelude::*;
use gtk::{cairo, glib};

use crate::glass::{GlassFrame, GlassKind};

const THUMB_WIDTH: i32 = 112;
const THUMB_HEIGHT: i32 = 72;
const PREVIEW_HEIGHT: i32 = 196;

/// The Appearance row and, under a hairline, the Liquid Glass row, in the Mac's form layout: the
/// name on the left and the control on the right.
pub fn rows(current: Theme, set_theme: impl Fn(Theme) + 'static) -> gtk::Box {
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 0);
    rows.add_css_class("goosic-appearance-form");
    rows.append(&form_row("Appearance", &theme_choices(current, set_theme)));
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    line.add_css_class("goosic-form-hairline");
    rows.append(&line);
    rows.append(&form_row("Liquid Glass", &liquid_glass_control()));
    rows
}

fn form_row(name: &str, control: &impl IsA<gtk::Widget>) -> FormRow {
    let label = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .build();
    label.add_css_class("goosic-form-label");
    let row = FormRow::new(&label, control);
    row.add_css_class("goosic-form-row");
    row
}

/// Gap between a form row's name and its control, side by side or stacked.
const FORM_GAP: i32 = 16;

mod form_row {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::FORM_GAP;

    /// The name and the control side by side when they fit, as on the Mac; on a narrow window
    /// the control drops under its name instead of running off the edge.
    #[derive(Default)]
    pub struct FormRow;

    #[glib::object_subclass]
    impl ObjectSubclass for FormRow {
        const NAME: &'static str = "GoosicFormRow";
        type Type = super::FormRow;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for FormRow {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl FormRow {
        fn parts(&self) -> Option<(gtk::Widget, gtk::Widget)> {
            let label = self.obj().first_child()?;
            let control = label.next_sibling()?;
            Some((label, control))
        }

        /// The label's width when side by side with the control in `width`, or `None` when they
        /// do not fit together.
        fn side_by_side(&self, width: i32) -> Option<i32> {
            let (label, control) = self.parts()?;
            let (_, label_natural, _, _) = label.measure(gtk::Orientation::Horizontal, -1);
            let (control_minimum, _, _, _) = control.measure(gtk::Orientation::Horizontal, -1);
            (label_natural + FORM_GAP + control_minimum <= width).then_some(label_natural)
        }
    }

    impl WidgetImpl for FormRow {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some((label, control)) = self.parts() else {
                return (0, 0, -1, -1);
            };
            if orientation == gtk::Orientation::Horizontal {
                let (label_min, label_nat, _, _) = label.measure(orientation, -1);
                let (control_min, control_nat, _, _) = control.measure(orientation, -1);
                return (
                    label_min.max(control_min),
                    label_nat + FORM_GAP + control_nat,
                    -1,
                    -1,
                );
            }
            let width = if for_size < 0 {
                self.measure(gtk::Orientation::Horizontal, -1).1
            } else {
                for_size
            };
            let (label_h, control_h) = match self.side_by_side(width) {
                Some(label_w) => (
                    label.measure(orientation, label_w).1,
                    control.measure(orientation, width - label_w - FORM_GAP).1,
                ),
                None => {
                    let label_h = label.measure(orientation, width).1;
                    let control_h = control.measure(orientation, width).1;
                    return (
                        label_h + FORM_GAP / 2 + control_h,
                        label_h + FORM_GAP / 2 + control_h,
                        -1,
                        -1,
                    );
                }
            };
            let height = label_h.max(control_h);
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some((label, control)) = self.parts() else {
                return;
            };
            match self.side_by_side(width) {
                Some(label_w) => {
                    let (_, control_nat, _, _) = control.measure(gtk::Orientation::Horizontal, -1);
                    let room = width - label_w - FORM_GAP;
                    let control_w = if control.hexpands() {
                        room
                    } else {
                        control_nat.min(room)
                    };
                    let label_h = label.measure(gtk::Orientation::Vertical, label_w).1;
                    label.size_allocate(&gtk::Allocation::new(0, 0, label_w, label_h), -1);
                    control.size_allocate(
                        &gtk::Allocation::new(width - control_w, 0, control_w, height),
                        -1,
                    );
                }
                None => {
                    let label_h = label.measure(gtk::Orientation::Vertical, width).1;
                    label.size_allocate(&gtk::Allocation::new(0, 0, width, label_h), -1);
                    let top = label_h + FORM_GAP / 2;
                    // Stacked, the control takes the whole width, as the preview should.
                    let control_w = width;
                    control.size_allocate(
                        &gtk::Allocation::new(0, top, control_w, (height - top).max(0)),
                        -1,
                    );
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct FormRow(ObjectSubclass<form_row::FormRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl FormRow {
    fn new(label: &impl IsA<gtk::Widget>, control: &impl IsA<gtk::Widget>) -> FormRow {
        let row: FormRow = glib::Object::new();
        label.set_parent(&row);
        control.set_parent(&row);
        row
    }
}

/// Which window the thumbnail draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Thumb {
    Light,
    Dark,
}

/// Light, Dark and Auto, in the Mac's order and with its names.
fn theme_choices(current: Theme, set_theme: impl Fn(Theme) + 'static) -> gtk::Box {
    let set_theme = std::rc::Rc::new(set_theme);
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let mut first: Option<gtk::ToggleButton> = None;
    for (theme, name) in [
        (Theme::Light, "Light"),
        (Theme::Dark, "Dark"),
        (Theme::System, "Auto"),
    ] {
        let thumb = gtk::DrawingArea::builder()
            .content_width(THUMB_WIDTH)
            .content_height(THUMB_HEIGHT)
            .build();
        thumb.set_draw_func(move |_, cr, width, height| {
            let (w, h) = (f64::from(width), f64::from(height));
            match theme {
                Theme::Light => draw_thumb(cr, w, h, Thumb::Light),
                Theme::Dark => draw_thumb(cr, w, h, Thumb::Dark),
                Theme::System => {
                    draw_thumb(cr, w, h, Thumb::Light);
                    cr.rectangle(w / 2.0, 0.0, w / 2.0, h);
                    cr.clip();
                    draw_thumb(cr, w, h, Thumb::Dark);
                    cr.reset_clip();
                }
            }
        });
        let frame = gtk::Frame::builder().child(&thumb).build();
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.add_css_class("goosic-appearance-thumb");

        let label = gtk::Label::new(Some(name));
        label.add_css_class("goosic-appearance-name");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&frame);
        content.append(&label);

        let choice = gtk::ToggleButton::builder()
            .child(&content)
            .tooltip_text(match theme {
                Theme::System => "Follow the desktop's light or dark setting",
                Theme::Light => "Always light",
                Theme::Dark => "Always dark",
            })
            .build();
        choice.add_css_class("goosic-appearance-choice");
        choice.update_property(&[gtk::accessible::Property::Label(name)]);
        match &first {
            Some(first) => choice.set_group(Some(first)),
            None => first = Some(choice.clone()),
        }
        choice.set_active(theme == current);
        let set_theme = set_theme.clone();
        choice.connect_toggled(move |choice| {
            if choice.is_active() {
                set_theme(theme);
            }
        });
        choices.append(&choice);
    }
    choices
}

/// A desktop in miniature: a blue wallpaper with a light sweep through it, a sidebar window at the
/// top left with a selected row, and a front window at the bottom right.
fn draw_thumb(cr: &cairo::Context, w: f64, h: f64, thumb: Thumb) {
    let dark = thumb == Thumb::Dark;
    let wallpaper = cairo::LinearGradient::new(0.0, 0.0, w, h);
    if dark {
        wallpaper.add_color_stop_rgb(0.0, 0.07, 0.07, 0.30);
        wallpaper.add_color_stop_rgb(1.0, 0.16, 0.22, 0.62);
    } else {
        wallpaper.add_color_stop_rgb(0.0, 0.47, 0.67, 0.92);
        wallpaper.add_color_stop_rgb(1.0, 0.13, 0.35, 0.82);
    }
    let _ = cr.set_source(&wallpaper);
    let _ = cr.paint();

    // The sweep: a soft band of light across the wallpaper.
    cr.move_to(w * 0.15, h);
    cr.curve_to(w * 0.35, h * 0.45, w * 0.7, h * 0.35, w, h * 0.05);
    cr.line_to(w, h * 0.35);
    cr.curve_to(w * 0.75, h * 0.6, w * 0.5, h * 0.75, w * 0.42, h);
    cr.close_path();
    cr.set_source_rgba(1.0, 1.0, 1.0, if dark { 0.16 } else { 0.38 });
    let _ = cr.fill();

    // Sidebar window, top left.
    rounded(cr, w * 0.04, h * 0.06, w * 0.6, h * 0.36, 4.0);
    if dark {
        cr.set_source_rgba(0.13, 0.13, 0.16, 0.86);
    } else {
        cr.set_source_rgba(0.96, 0.96, 0.97, 0.88);
    }
    let _ = cr.fill();
    rounded(cr, w * 0.08, h * 0.12, w * 0.4, h * 0.1, 2.0);
    cr.set_source_rgb(0.2, 0.47, 0.96);
    let _ = cr.fill();
    for (index, width) in [0.32, 0.24].into_iter().enumerate() {
        rounded(
            cr,
            w * 0.08,
            h * (0.26 + 0.07 * index as f64),
            w * width,
            h * 0.035,
            1.0,
        );
        cr.set_source_rgba(0.5, 0.5, 0.55, 0.5);
        let _ = cr.fill();
    }

    // Front window, bottom right, with its title-bar buttons in neutral greys.
    rounded(cr, w * 0.3, h * 0.47, w * 0.78, h * 0.62, 5.0);
    if dark {
        cr.set_source_rgb(0.11, 0.11, 0.12);
    } else {
        cr.set_source_rgb(0.98, 0.98, 0.99);
    }
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.0, 0.0, 0.0, if dark { 0.5 } else { 0.12 });
    cr.set_line_width(0.75);
    let _ = cr.stroke();
    for index in 0..3 {
        cr.arc(
            w * (0.4 + 0.07 * f64::from(index)),
            h * 0.6,
            h * 0.035,
            0.0,
            2.0 * PI,
        );
        if dark {
            cr.set_source_rgb(0.36, 0.36, 0.4);
        } else {
            cr.set_source_rgb(0.74, 0.74, 0.78);
        }
        let _ = cr.fill();
    }
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// The preview of Goosic's glass over a scene, and the clear-to-tinted slider under it.
fn liquid_glass_control() -> gtk::Box {
    let control = gtk::Box::new(gtk::Orientation::Vertical, 10);
    control.set_size_request(340, -1);
    // The preview takes the whole room right of its name, as on the Mac.
    control.set_hexpand(true);

    let scene = gtk::DrawingArea::builder()
        .content_height(PREVIEW_HEIGHT)
        .hexpand(true)
        .build();
    scene.set_draw_func(|_, cr, width, height| {
        draw_scene(cr, f64::from(width), f64::from(height));
    });
    let overlay = gtk::Overlay::builder().child(&scene).build();

    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.set_halign(gtk::Align::Fill);
    controls.set_valign(gtk::Align::Start);
    controls.set_margin_top(12);
    controls.set_margin_start(12);
    controls.set_margin_end(12);
    controls.set_can_target(false);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    actions.add_css_class("goosic-glass-preview-capsule");
    actions.append(&preview_icon("document-send-symbolic"));
    actions.append(&preview_icon("view-more-horizontal-symbolic"));
    controls.append(&glass(&actions, GlassKind::Capsule, &scene));

    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tabs.add_css_class("goosic-glass-preview-circle");
    tabs.append(&preview_icon("edit-copy-symbolic"));
    controls.append(&glass(&tabs, GlassKind::Circle, &scene));

    let search = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search.add_css_class("goosic-glass-preview-search");
    search.append(&preview_icon("system-search-symbolic"));
    let search_label = gtk::Label::new(Some("Search"));
    search_label.add_css_class("dim-label");
    search.append(&search_label);
    let search_glass = glass(&search, GlassKind::SearchPill, &scene);
    search_glass.set_hexpand(true);
    controls.append(&search_glass);
    overlay.add_overlay(&controls);

    let preview = gtk::Frame::builder().child(&overlay).build();
    preview.set_overflow(gtk::Overflow::Hidden);
    preview.add_css_class("goosic-glass-preview");
    preview.update_property(&[gtk::accessible::Property::Label(
        "Preview of Goosic's glass",
    )]);
    control.append(&preview);

    let slider_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let clear_icon = end_icon(false);
    clear_icon.set_tooltip_text(Some("Clear"));
    let tinted_icon = end_icon(true);
    tinted_icon.set_tooltip_text(Some("Tinted"));
    let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.05);
    slider.set_draw_value(false);
    slider.set_hexpand(true);
    slider.add_css_class("goosic-glass-tint-slider");
    for mark in [0.0, 0.5, 1.0] {
        slider.add_mark(mark, gtk::PositionType::Bottom, None);
    }
    slider.set_value(f64::from(crate::liquid_glass::glass_tint()));
    slider.update_property(&[
        gtk::accessible::Property::Label("Liquid Glass tint"),
        gtk::accessible::Property::Description("From clear on the left to tinted on the right"),
    ]);
    slider.connect_value_changed(|slider| {
        crate::liquid_glass::set_glass_tint(slider.value() as f32);
        crate::glass::redraw_all();
    });
    slider_row.append(&clear_icon);
    slider_row.append(&slider);
    slider_row.append(&tinted_icon);
    control.append(&slider_row);

    control
}

fn glass(child: &gtk::Box, kind: GlassKind, scene: &gtk::DrawingArea) -> GlassFrame {
    let frame = GlassFrame::new(kind);
    frame.set_child(child);
    frame.set_underlay(scene);
    // The preview's glass takes the window's light or dark look, as every other glass does.
    frame.follow_window_appearance();
    frame
}

fn preview_icon(name: &str) -> gtk::Image {
    let icon = gtk::Image::from_icon_name(name);
    icon.set_pixel_size(18);
    icon.set_size_request(36, 36);
    icon
}

/// The slider's end marks, as the Mac draws them: two overlapping outlined panes for clear, two
/// filled ones for tinted.
fn end_icon(tinted: bool) -> gtk::DrawingArea {
    let icon = gtk::DrawingArea::builder()
        .content_width(26)
        .content_height(20)
        .valign(gtk::Align::Center)
        .build();
    icon.add_css_class("goosic-glass-tint-end");
    icon.set_draw_func(move |area, cr, _, _| {
        let color = area.color();
        for (x, y) in [(2.0, 2.0), (7.0, 6.0)] {
            rounded(cr, x, y, 16.0, 11.0, 3.5);
            if tinted {
                cr.set_source_rgba(
                    f64::from(color.red()),
                    f64::from(color.green()),
                    f64::from(color.blue()),
                    if x < 3.0 { 0.45 } else { 0.85 },
                );
                let _ = cr.fill();
            } else {
                cr.set_source_rgba(
                    f64::from(color.red()),
                    f64::from(color.green()),
                    f64::from(color.blue()),
                    0.75,
                );
                cr.set_line_width(1.2);
                let _ = cr.stroke();
            }
        }
    });
    icon
}

/// A sky over hills with clouds, a sun and a road, then a pale band for a page title, so the
/// glass above has edges and colour to bend.
fn draw_scene(cr: &cairo::Context, w: f64, h: f64) {
    let horizon = h * 0.6;
    let sky = cairo::LinearGradient::new(0.0, 0.0, 0.0, horizon);
    sky.add_color_stop_rgb(0.0, 0.42, 0.62, 0.86);
    sky.add_color_stop_rgb(1.0, 0.82, 0.9, 0.97);
    let _ = cr.set_source(&sky);
    cr.rectangle(0.0, 0.0, w, horizon);
    let _ = cr.fill();

    cr.arc(w * 0.82, h * 0.18, h * 0.07, 0.0, 2.0 * PI);
    cr.set_source_rgba(1.0, 0.97, 0.86, 0.95);
    let _ = cr.fill();

    for (x, y, size) in [(0.12, 0.34, 1.0), (0.5, 0.28, 1.3), (0.72, 0.44, 0.8)] {
        let (cx, cy, r) = (w * x, h * y, h * 0.06 * size);
        for (dx, dy, k) in [
            (-1.3, 0.3, 0.8),
            (0.0, 0.0, 1.0),
            (1.2, 0.25, 0.85),
            (0.5, 0.45, 0.9),
        ] {
            cr.arc(cx + dx * r, cy + dy * r, r * k, 0.0, 2.0 * PI);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.85);
            let _ = cr.fill();
        }
    }

    // Two ranges of hills.
    for (top, color) in [(0.0, (0.36, 0.55, 0.3)), (0.08, (0.2, 0.42, 0.2))] {
        cr.move_to(0.0, horizon + h * top);
        cr.curve_to(
            w * 0.25,
            horizon - h * (0.14 - top),
            w * 0.55,
            horizon + h * (0.06 + top),
            w,
            horizon - h * (0.1 - top),
        );
        cr.line_to(w, h);
        cr.line_to(0.0, h);
        cr.close_path();
        cr.set_source_rgb(color.0, color.1, color.2);
        let _ = cr.fill();
    }

    // A road winding into the hills.
    cr.move_to(w * 0.38, h * 0.84);
    cr.curve_to(w * 0.48, h * 0.74, w * 0.6, h * 0.7, w * 0.66, h * 0.64);
    cr.line_to(w * 0.69, h * 0.65);
    cr.curve_to(w * 0.66, h * 0.74, w * 0.6, h * 0.8, w * 0.56, h * 0.84);
    cr.close_path();
    cr.set_source_rgb(0.24, 0.24, 0.26);
    let _ = cr.fill();

    // The page under the picture.
    cr.rectangle(0.0, h * 0.84, w, h * 0.16);
    cr.set_source_rgb(0.91, 0.9, 0.88);
    let _ = cr.fill();
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(h * 0.09);
    cr.move_to(w * 0.06, h * 0.97);
    cr.set_source_rgb(0.12, 0.12, 0.13);
    let _ = cr.show_text("Welcome to Goosic");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_draw_without_errors() {
        let surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, THUMB_WIDTH, THUMB_HEIGHT).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        for thumb in [Thumb::Light, Thumb::Dark] {
            draw_thumb(&cr, f64::from(THUMB_WIDTH), f64::from(THUMB_HEIGHT), thumb);
            assert_eq!(cr.status(), Ok(()));
        }
        draw_scene(&cr, 340.0, f64::from(PREVIEW_HEIGHT));
        assert_eq!(cr.status(), Ok(()));
    }
}
