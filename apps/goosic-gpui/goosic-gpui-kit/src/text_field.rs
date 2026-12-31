//! The kit's text field, with input-method support.
//!
//! Adapted from GPUI's examples/input.rs (Apache-2.0). It is an entity rather than a
//! `RenderOnce` component because it owns focus and must answer the platform's input method
//! (marked text, composition, candidate-window placement), which only an `EntityInputHandler`
//! can do. A screen creates it once with [`TextField::new`], keeps the `Entity<TextField>`, and
//! subscribes to [`TextFieldEvent`]. The application calls [`bind_keys`] once at start-up.

use std::cmp::Ordering;
use std::ops::Range;

use gpui::{
    div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, KeyBinding, KeyBindingContextPredicate, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

use crate::tokens::{Radius, Size, Space, TextRole, Theme};

/// The key context the field's bindings and handlers live in.
const KEY_CONTEXT: &str = "TextField";

/// Width of the caret.
const CARET_WIDTH: Pixels = px(1.5);

/// The editing a menu bar's Edit menu offers.
pub mod edit {
    pub use super::act::{Copy, Cut, Paste, SelectAll};
}

mod act {
    use gpui::actions;
    actions!(
        goosic_text_field,
        [
            Backspace,
            Delete,
            Left,
            Right,
            WordLeft,
            WordRight,
            DeleteWordLeft,
            DeleteWordRight,
            DeleteToStart,
            SelectLeft,
            SelectRight,
            SelectWordLeft,
            SelectWordRight,
            SelectHome,
            SelectEnd,
            SelectAll,
            Home,
            End,
            ShowCharacterPalette,
            Paste,
            Cut,
            Copy,
            Submit,
            Cancel,
        ]
    );
}
use act::*;

/// What a field tells its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    /// The text changed through typing, composition, paste, cut or delete. Not sent by
    /// [`TextField::set_text`], which is the owner's own write.
    Changed(SharedString),
    /// Enter was pressed.
    Submitted(SharedString),
    /// Escape was pressed.
    Cancelled,
}

#[cfg(target_os = "macos")]
const WORD_LEFT: &str = "alt-left";
#[cfg(target_os = "macos")]
const WORD_RIGHT: &str = "alt-right";
#[cfg(target_os = "macos")]
const WORD_BACKSPACE: &str = "alt-backspace";
#[cfg(target_os = "macos")]
const WORD_DELETE: &str = "alt-delete";
#[cfg(target_os = "macos")]
const SELECT_WORD_LEFT: &str = "alt-shift-left";
#[cfg(target_os = "macos")]
const SELECT_WORD_RIGHT: &str = "alt-shift-right";
#[cfg(not(target_os = "macos"))]
const WORD_LEFT: &str = "ctrl-left";
#[cfg(not(target_os = "macos"))]
const WORD_RIGHT: &str = "ctrl-right";
#[cfg(not(target_os = "macos"))]
const WORD_BACKSPACE: &str = "ctrl-backspace";
#[cfg(not(target_os = "macos"))]
const WORD_DELETE: &str = "ctrl-delete";
#[cfg(not(target_os = "macos"))]
const SELECT_WORD_LEFT: &str = "ctrl-shift-left";
#[cfg(not(target_os = "macos"))]
const SELECT_WORD_RIGHT: &str = "ctrl-shift-right";

/// Binds the field's keys. Call once at start-up. Copy, paste, cut and select-all use the
/// platform's secondary modifier: Ctrl on Windows and Linux, Cmd on macOS.
pub fn bind_keys(cx: &mut App) {
    let context = Rc::new(
        KeyBindingContextPredicate::parse(KEY_CONTEXT).expect("the key context is well-formed"),
    );
    let table: Vec<(&str, Box<dyn gpui::Action>)> = vec![
        // The ends of the line on a Mac, whose keyboards have no Home or End.
        #[cfg(target_os = "macos")]
        ("cmd-left", Box::new(Home)),
        #[cfg(target_os = "macos")]
        ("cmd-right", Box::new(End)),
        #[cfg(target_os = "macos")]
        ("cmd-shift-left", Box::new(SelectHome)),
        #[cfg(target_os = "macos")]
        ("cmd-shift-right", Box::new(SelectEnd)),
        #[cfg(target_os = "macos")]
        ("cmd-backspace", Box::new(DeleteToStart)),
        ("backspace", Box::new(Backspace)),
        ("delete", Box::new(Delete)),
        ("left", Box::new(Left)),
        ("right", Box::new(Right)),
        (WORD_LEFT, Box::new(WordLeft)),
        (WORD_RIGHT, Box::new(WordRight)),
        (WORD_BACKSPACE, Box::new(DeleteWordLeft)),
        (WORD_DELETE, Box::new(DeleteWordRight)),
        ("shift-left", Box::new(SelectLeft)),
        ("shift-right", Box::new(SelectRight)),
        (SELECT_WORD_LEFT, Box::new(SelectWordLeft)),
        (SELECT_WORD_RIGHT, Box::new(SelectWordRight)),
        ("shift-home", Box::new(SelectHome)),
        ("shift-end", Box::new(SelectEnd)),
        ("secondary-a", Box::new(SelectAll)),
        ("secondary-v", Box::new(Paste)),
        ("secondary-c", Box::new(Copy)),
        ("secondary-x", Box::new(Cut)),
        ("home", Box::new(Home)),
        ("end", Box::new(End)),
        ("ctrl-cmd-space", Box::new(ShowCharacterPalette)),
        ("enter", Box::new(Submit)),
        ("escape", Box::new(Cancel)),
    ];
    let bindings: Vec<KeyBinding> = table
        .into_iter()
        .filter_map(|(keys, action)| {
            KeyBinding::load(keys, action, Some(context.clone()), false, None, cx).ok()
        })
        .collect();
    cx.bind_keys(bindings);
}

/// A single-line text field.
pub struct TextField {
    focus_handle: FocusHandle,
    label: SharedString,
    placeholder: SharedString,
    leading_icon: Option<SharedString>,
    bare: bool,
    content: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    /// How far the text is scrolled left so the caret stays visible.
    scroll_x: Pixels,
    is_selecting: bool,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl TextField {
    /// `label` is the accessible name (what a screen reader says); `placeholder` is the hint shown
    /// while the field is empty.
    pub fn new(
        cx: &mut Context<Self>,
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            label: label.into(),
            placeholder: placeholder.into(),
            leading_icon: None,
            bare: false,
            content: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.),
            is_selecting: false,
        }
    }

    /// A glyph drawn before the text, such as "⌕".
    pub fn leading_icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.leading_icon = Some(icon.into());
        self
    }

    /// Only the text, for a field whose own surface is drawn around it, such as the Search
    /// page's capsule. That surface shows the focus, so the caret is the field's only mark.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Reached with Tab, for a form with more than one field.
    pub fn tab_stop(mut self) -> Self {
        self.focus_handle = self.focus_handle.tab_index(0).tab_stop(true);
        self
    }

    /// The current text.
    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text and puts the caret at the end. Does not emit
    /// [`TextFieldEvent::Changed`]: the owner wrote it and already knows.
    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.content = text.into();
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.scroll_x = px(0.);
        cx.notify();
    }

    /// The handle to focus the field with `window.focus(&field.focus_handle(cx))`.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    // ── Actions ──

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(
                previous_boundary(&self.content, self.cursor_offset()),
                window,
                cx,
            );
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(
                next_boundary(&self.content, self.selected_range.end),
                window,
                cx,
            );
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let target = previous_word_boundary(&self.content, self.selected_range.start);
        self.move_to(target, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let target = next_word_boundary(&self.content, self.selected_range.end);
        self.move_to(target, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let prev = previous_word_boundary(&self.content, self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let next = next_word_boundary(&self.content, self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete_to_start(&mut self, _: &DeleteToStart, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            if self.cursor_offset() == 0 {
                window.play_system_bell();
                return;
            }
            self.select_to(0, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = previous_word_boundary(&self.content, self.cursor_offset());
        self.select_to(target, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = next_word_boundary(&self.content, self.cursor_offset());
        self.select_to(target, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(
            previous_boundary(&self.content, self.cursor_offset()),
            window,
            cx,
        );
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(
            next_boundary(&self.content, self.cursor_offset()),
            window,
            cx,
        );
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = previous_boundary(&self.content, self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = next_boundary(&self.content, self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Submitted(self.content.clone()));
    }

    fn cancel(&mut self, _: &Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Cancelled);
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &single_line(&text), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    // ── Mouse ──

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.request_virtual_keyboard();
        let Some(index) = self.index_at(event.position.x) else {
            self.is_selecting = false;
            return;
        };
        self.is_selecting = true;
        // A double click takes the word under the pointer and a triple click the whole line, as
        // in a native field. Dragging on from either moves the caret again.
        if event.click_count >= 2 && !event.modifiers.shift {
            self.is_selecting = false;
            let range = if event.click_count == 2 {
                word_around(&self.content, index)
            } else {
                0..self.content.len()
            };
            self.move_to(range.start, window, cx);
            return self.select_to(range.end, window, cx);
        }
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else {
            self.move_to(index, window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            if let Some(index) = self.index_dragged_to(event.position) {
                self.select_to(index, window, cx);
            }
        }
    }

    // ── Selection ──

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// The place in the words nearest to `x`. The field is taller than its line, and a press
    /// anywhere in it is meant for the letter above or below the pointer.
    fn index_at(&self, x: Pixels) -> Option<usize> {
        if self.content.is_empty() {
            return Some(0);
        }
        let bounds = self.last_bounds.as_ref()?;
        let line = self.last_layout.as_ref()?;
        hit_test_current_text(&self.content, &line.text, || {
            line.closest_index_for_x(x - bounds.left() + self.scroll_x)
        })
    }

    /// Where a drag selects to: well above the line its start, and well below it its end.
    fn index_dragged_to(&self, position: Point<Pixels>) -> Option<usize> {
        if let Some(bounds) = &self.last_bounds {
            match past_line(position.y, bounds.top(), bounds.bottom()) {
                Some(Ordering::Less) => return Some(0),
                Some(Ordering::Greater) => return Some(self.content.len()),
                _ => {}
            }
        }
        self.index_at(position.x)
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf8_to_utf16(&self.content, range.start)..utf8_to_utf16(&self.content, range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_to_utf8(&self.content, range.start)..utf16_to_utf8(&self.content, range.end)
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Changed(self.content.clone()));
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        self.changed(cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let insertion_start_utf16 = utf8_to_utf16(&self.content, range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        self.changed(cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + last_layout.x_for_index(range.start) - self.scroll_x,
                bounds.top(),
            ),
            point(
                bounds.left() + last_layout.x_for_index(range.end) - self.scroll_x,
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x + self.scroll_x);
        Some(utf8_to_utf16(&self.content, utf8_index))
    }
}

// ── The element that shapes and paints the line ─────────────────────────────────────────────

struct TextElement {
    input: Entity<TextField>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = cx.global::<Theme>().clone();
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let marked_range = input.marked_range.clone();
        let mut scroll_x = input.scroll_x;
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), theme.colors.text_secondary)
        } else {
            (content, theme.colors.text_primary)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = marked_range.as_ref() {
            vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        // Keep the caret inside the visible width.
        let cursor_x = line.x_for_index(cursor);
        let visible = bounds.size.width - CARET_WIDTH;
        if cursor_x - scroll_x > visible {
            scroll_x = cursor_x - visible;
        }
        if cursor_x < scroll_x {
            scroll_x = cursor_x;
        }
        if scroll_x < px(0.) || line.x_for_index(line.len()) <= visible {
            scroll_x = px(0.);
        }

        let left = bounds.left() - scroll_x;
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(left + cursor_x, bounds.top()),
                        size(CARET_WIDTH, bounds.bottom() - bounds.top()),
                    ),
                    theme.colors.text_primary,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    theme.colors.selection,
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().expect("prepaint shapes the line");
        let origin = point(bounds.origin.x - prepaint.scroll_x, bounds.origin.y);
        // A failed paint (a glyph the atlas could not take) leaves the line blank this frame; the
        // next frame tries again, so there is nothing to recover.
        let _ = line.paint(
            origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        let scroll_x = prepaint.scroll_x;
        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
        });
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let body = theme.text(TextRole::Body);
        let focused = self.focus_handle.is_focused(window);
        let ring = if focused {
            let mut c = theme.colors.text_primary;
            c.a *= 0.6;
            c
        } else {
            gpui::transparent_black()
        };

        let mut row = div()
            .id(ElementId::NamedInteger(
                "text-field".into(),
                cx.entity_id().as_u64(),
            ))
            .role(Role::TextInput)
            .aria_label(self.label.clone())
            .aria_value(self.content.clone())
            .aria_placeholder(self.placeholder.clone())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(Self::cancel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .flex()
            .flex_row()
            .items_center()
            .gap(Space::S)
            .w_full()
            .h(Size::SEARCH_HEIGHT)
            .when(!self.bare, |field| {
                field
                    .px(Space::M)
                    .rounded(Radius::SEARCH)
                    .bg(theme.colors.fill)
                    .border_2()
                    .border_color(ring)
            })
            .text_size(body.size)
            .line_height(body.line_height)
            .font_weight(body.weight)
            .text_color(body.color);

        if let Some(icon) = self.leading_icon.clone() {
            row = row.child(
                div()
                    .flex_none()
                    .text_color(theme.colors.text_secondary)
                    .child(icon),
            );
        }
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(TextElement { input: cx.entity() }),
        )
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

// ── Pure helpers ────────────────────────────────────────────────────────────────────────────

/// Edits can arrive between paint and a pointer event. The old line's byte offsets need not
/// be boundaries in today's text, even when both strings have the same byte length.
fn hit_test_current_text(
    content: &str,
    painted: &str,
    hit: impl FnOnce() -> usize,
) -> Option<usize> {
    (content == painted).then(hit)
}

/// Whether a drag has left its line, and which way. Within a line's height of it a hand has only
/// drifted, and still means the letters beside the pointer.
fn past_line(y: Pixels, top: Pixels, bottom: Pixels) -> Option<Ordering> {
    let near = bottom - top;
    if y < top - near {
        Some(Ordering::Less)
    } else if y > bottom + near {
        Some(Ordering::Greater)
    } else {
        None
    }
}

/// A pasted newline becomes a space: this is a single-line field.
fn single_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

/// Converts a UTF-8 byte offset to the UTF-16 code-unit offset input methods speak. An offset
/// past the end clamps to the end.
fn utf8_to_utf16(s: &str, offset: usize) -> usize {
    let mut utf16 = 0;
    let mut utf8 = 0;
    for ch in s.chars() {
        if utf8 >= offset {
            break;
        }
        utf8 += ch.len_utf8();
        utf16 += ch.len_utf16();
    }
    utf16
}

/// The inverse of [`utf8_to_utf16`]. An offset in the middle of a surrogate pair rounds up to the
/// end of that character, so the result is always a char boundary.
fn utf16_to_utf8(s: &str, offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for ch in s.chars() {
        if utf16 >= offset {
            break;
        }
        utf16 += ch.len_utf16();
        utf8 += ch.len_utf8();
    }
    utf8
}

/// The start of the character before `offset`, or 0. A character is an extended grapheme
/// cluster, which is what Backspace and the arrow keys must step over.
fn previous_boundary(s: &str, offset: usize) -> usize {
    s.grapheme_indices(true)
        .map(|(i, _)| i)
        .take_while(|&i| i < offset)
        .last()
        .unwrap_or(0)
}

/// The start of the character after `offset`, or the end of the text.
fn next_boundary(s: &str, offset: usize) -> usize {
    s.grapheme_indices(true)
        .map(|(i, _)| i)
        .find(|&i| i > offset)
        .unwrap_or(s.len())
}

/// The start of the word before `offset`, skipping whitespace and punctuation-only runs of
/// spaces, or 0.
fn previous_word_boundary(s: &str, offset: usize) -> usize {
    s.split_word_bound_indices()
        .filter(|(i, w)| *i < offset && !w.trim().is_empty())
        .map(|(i, _)| i)
        .last()
        .unwrap_or(0)
}

/// The word, run of spaces or mark that `offset` is in, which a double click selects. At the end
/// of the text it is the last one.
fn word_around(s: &str, offset: usize) -> Range<usize> {
    let mut last = 0..0;
    for (i, piece) in s.split_word_bound_indices() {
        last = i..i + piece.len();
        if offset < last.end {
            break;
        }
    }
    last
}

/// The end of the word after `offset`, skipping whitespace, or the end of the text.
fn next_word_boundary(s: &str, offset: usize) -> usize {
    s.split_word_bound_indices()
        .filter(|(i, w)| i + w.len() > offset && !w.trim().is_empty())
        .map(|(i, w)| i + w.len())
        .next()
        .unwrap_or(s.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAPANESE: &str = "日本語の入力";

    #[test]
    fn pointer_hits_never_use_byte_offsets_from_a_previous_paint() {
        // The old line's offset 1 splits é; the old placeholder's end exceeds the new text.
        for (current, old) in [("é", "ab"), ("a", "Search songs")] {
            assert_eq!(
                hit_test_current_text(current, old, || panic!("stale hit")),
                None
            );
        }
        assert_eq!(hit_test_current_text("é", "é", || 2), Some(2));
    }

    #[gpui::test]
    fn a_press_beside_the_words_lands_at_the_pointer(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_global(Theme::new(false));
        });
        let (field, cx) = cx.add_window_view(|_, cx| {
            let mut field = TextField::new(cx, "Search", "Search");
            field.set_text("somebody somewhere", cx);
            field
        });
        cx.run_until_parked();
        let line = field.read_with(cx, |field, _| field.last_bounds.expect("painted"));
        let x = field.read_with(cx, |field, _| {
            line.left() + field.last_layout.as_ref().unwrap().x_for_index(5)
        });
        let none = gpui::Modifiers::none();
        for y in [line.top() - px(3.), line.center().y, line.bottom() + px(3.)] {
            cx.simulate_click(gpui::point(x, y), none);
            let caret = field.read_with(cx, |field, _| field.selected_range.clone());
            assert_eq!(caret, 5..5, "pressed at {y}, the line is {line:?}");
        }
    }

    #[test]
    fn only_a_drag_well_past_the_line_selects_to_an_end() {
        let at = |y: f32| past_line(px(y), px(40.), px(58.));
        for drifted in [23., 39., 40., 50., 58., 59., 75.] {
            assert_eq!(at(drifted), None, "{drifted}");
        }
        assert_eq!(at(20.), Some(Ordering::Less));
        assert_eq!(at(78.), Some(Ordering::Greater));
    }

    #[test]
    fn japanese_is_three_bytes_and_one_unit_per_character() {
        assert_eq!(JAPANESE.len(), 18);
        assert_eq!(JAPANESE.encode_utf16().count(), 6);
        assert_eq!(utf8_to_utf16(JAPANESE, 9), 3);
        assert_eq!(utf16_to_utf8(JAPANESE, 3), 9);
        assert_eq!(utf8_to_utf16(JAPANESE, JAPANESE.len()), 6);
        assert_eq!(utf16_to_utf8(JAPANESE, 6), 18);
    }

    #[test]
    fn emoji_is_four_bytes_and_two_units() {
        let s = "a😀b";
        assert_eq!(s.len(), 6);
        assert_eq!(utf8_to_utf16(s, 1), 1);
        assert_eq!(utf8_to_utf16(s, 5), 3);
        assert_eq!(utf16_to_utf8(s, 1), 1);
        assert_eq!(utf16_to_utf8(s, 3), 5);
        // The middle of the surrogate pair rounds to the end of the emoji.
        assert_eq!(utf16_to_utf8(s, 2), 5);
    }

    #[test]
    fn mixed_text_round_trips_on_every_character_boundary() {
        let s = "日本語a😀の入力";
        for (i, _) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
            assert_eq!(utf16_to_utf8(s, utf8_to_utf16(s, i)), i, "offset {i}");
        }
    }

    #[test]
    fn offsets_past_the_end_clamp() {
        assert_eq!(utf8_to_utf16("日本", 99), 2);
        assert_eq!(utf16_to_utf8("日本", 99), 6);
        assert_eq!(utf8_to_utf16("", 3), 0);
    }

    #[test]
    fn boundaries_step_over_whole_characters() {
        assert_eq!(next_boundary(JAPANESE, 0), 3);
        assert_eq!(previous_boundary(JAPANESE, 6), 3);
        assert_eq!(previous_boundary(JAPANESE, 0), 0);
        assert_eq!(next_boundary(JAPANESE, 18), 18);
    }

    #[test]
    fn boundaries_treat_emoji_sequences_as_one_character() {
        // Thumbs up with a skin tone, a family joined by ZWJ, and a flag: one step each.
        let tone = "👍🏽";
        assert_eq!(next_boundary(tone, 0), tone.len());
        let family = "👨\u{200D}👩\u{200D}👧";
        assert_eq!(next_boundary(family, 0), family.len());
        assert_eq!(previous_boundary(family, family.len()), 0);
        let flag = "🇯🇵🇺🇸";
        assert_eq!(next_boundary(flag, 0), 8);
        assert_eq!(previous_boundary(flag, flag.len()), 8);
        let accent = "e\u{0301}x";
        assert_eq!(next_boundary(accent, 0), 3);
    }

    #[test]
    fn word_boundaries_in_latin_text() {
        let s = "hello world";
        assert_eq!(next_word_boundary(s, 0), 5);
        assert_eq!(next_word_boundary(s, 5), 11);
        assert_eq!(next_word_boundary(s, 11), 11);
        assert_eq!(previous_word_boundary(s, 11), 6);
        assert_eq!(previous_word_boundary(s, 6), 0);
        assert_eq!(previous_word_boundary(s, 5), 0);
        assert_eq!(previous_word_boundary(s, 0), 0);
    }

    #[test]
    fn word_boundaries_in_japanese_stay_on_character_edges() {
        let s = "日本語の入力 テスト";
        let mut at = 0;
        let mut steps = 0;
        while at < s.len() {
            let next = next_word_boundary(s, at);
            assert!(next > at && s.is_char_boundary(next));
            at = next;
            steps += 1;
        }
        assert!(steps >= 2, "the space and the katakana split the text");
        // The last word is the katakana run, and Backspace-by-word removes all of it.
        assert_eq!(previous_word_boundary(s, s.len()), s.len() - "テスト".len());
        // The space is skipped, not stopped on.
        assert_eq!(next_word_boundary(s, "日本語の入力".len()), s.len());
    }

    #[test]
    fn word_boundaries_keep_emoji_sequences_whole() {
        let family = "👨\u{200D}👩\u{200D}👧";
        let s = format!("hi {family} ok");
        let start = 3;
        let end = start + family.len();
        assert_eq!(next_word_boundary(&s, 2), end);
        assert_eq!(previous_word_boundary(&s, end), start);
        assert_eq!(previous_word_boundary(&s, end + 1), start);
    }

    #[test]
    fn a_double_click_takes_the_word_under_the_pointer() {
        let text = "Café del Mar, 日本 🎵";
        let word = |offset| &text[word_around(text, offset)];
        assert_eq!(word(0), "Café");
        assert_eq!(word(3), "Café");
        assert_eq!(word("Café ".len()), "del");
        assert_eq!(word("Café".len()), " ");
        assert_eq!(word("Café del Mar".len()), ",");
        assert_eq!(word(text.len()), "🎵");
        assert_eq!(word_around("", 0), 0..0);
    }

    #[test]
    fn pasted_newlines_become_spaces() {
        assert_eq!(single_line("a\r\nb\nc\rd"), "a b c d");
    }
}
