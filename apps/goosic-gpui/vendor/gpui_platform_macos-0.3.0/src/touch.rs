//! GOOSIC-SPIKE: fingers on a Mac's screen.
//!
//! macOS 27 gives direct touches to gesture recognizers only. A view's own `touches...` methods
//! are for the Touch Bar and for trackpads. This recognizer decides nothing: it hands every touch
//! to GPUI, whose recognizer turns them into taps, scrolling, drags and long presses. On a Mac
//! without a touchscreen, and before macOS 27, it is never called.

use std::cell::{Cell, RefCell};

use gpui::{TouchEvent, TouchId, TouchPhase, point, px};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Bool, NSObjectProtocol},
};
use objc2_app_kit::{
    NSEvent, NSGestureRecognizer, NSGestureRecognizerState, NSTouch, NSTouchPhase,
    NSTouchTypeMask, NSView,
};

#[derive(Default)]
pub(crate) struct Fingers {
    /// Each finger on the screen, by the identity AppKit gives it, and its own number.
    down: RefCell<Vec<(Retained<AnyObject>, u64)>>,
    last: Cell<u64>,
}

define_class!(
    // SAFETY: `NSGestureRecognizer` may be subclassed, the overridden methods call `super` as it
    // asks, and the class does not implement `Drop`.
    #[unsafe(super(NSGestureRecognizer))]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUITouchRecognizer"]
    #[ivars = Fingers]
    pub(crate) struct TouchRecognizer;

    unsafe impl NSObjectProtocol for TouchRecognizer {}

    impl TouchRecognizer {
        #[unsafe(method(touchesBeganWithEvent:))]
        fn touches_began(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), touchesBeganWithEvent: event] };
            let first = self.ivars().down.borrow().is_empty();
            self.deliver(event, NSTouchPhase::Began, TouchPhase::Started);
            self.set(if first {
                NSGestureRecognizerState::Began
            } else {
                NSGestureRecognizerState::Changed
            });
        }

        #[unsafe(method(touchesMovedWithEvent:))]
        fn touches_moved(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), touchesMovedWithEvent: event] };
            self.deliver(event, NSTouchPhase::Moved, TouchPhase::Moved);
            self.set(NSGestureRecognizerState::Changed);
        }

        #[unsafe(method(touchesEndedWithEvent:))]
        fn touches_ended(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), touchesEndedWithEvent: event] };
            self.deliver(event, NSTouchPhase::Ended, TouchPhase::Ended);
            self.lifted(NSGestureRecognizerState::Ended);
        }

        #[unsafe(method(touchesCancelledWithEvent:))]
        fn touches_cancelled(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), touchesCancelledWithEvent: event] };
            self.deliver(event, NSTouchPhase::Cancelled, TouchPhase::Cancelled);
            self.lifted(NSGestureRecognizerState::Cancelled);
        }

        /// AppKit sends nothing more for the fingers that are still down.
        #[unsafe(method(reset))]
        fn reset(&self) {
            let _: () = unsafe { msg_send![super(self), reset] };
            let left = std::mem::take(&mut *self.ivars().down.borrow_mut());
            if let Some(view) = self.view() {
                for (_, id) in left {
                    let event = TouchEvent {
                        id: TouchId(id),
                        phase: TouchPhase::Cancelled,
                        ..Default::default()
                    };
                    crate::window::deliver_touch(&view, event);
                }
            }
        }

        /// Magnifying and the system's own gestures go on beside it.
        #[unsafe(method(canPreventGestureRecognizer:))]
        fn can_prevent(&self, _: &NSGestureRecognizer) -> Bool {
            Bool::NO
        }

        #[unsafe(method(canBePreventedByGestureRecognizer:))]
        fn can_be_prevented(&self, _: &NSGestureRecognizer) -> Bool {
            Bool::NO
        }
    }
);

impl TouchRecognizer {
    fn new(marker: MainThreadMarker) -> Retained<Self> {
        let this: Allocated<Self> = Self::alloc(marker);
        let this = this.set_ivars(Fingers::default());
        // SAFETY: the designated initializer, with neither a target nor an action.
        unsafe {
            msg_send![
                super(this),
                initWithTarget: None::<&AnyObject>,
                action: None::<objc2::runtime::Sel>
            ]
        }
    }

    pub(crate) fn attach(view: &NSView, marker: MainThreadMarker) {
        let recognizer = Self::new(marker);
        recognizer.setAllowedTouchTypes(NSTouchTypeMask::Direct);
        view.addGestureRecognizer(&recognizer);
    }

    fn set(&self, state: NSGestureRecognizerState) {
        // SAFETY: only a subclass may set the state, and this is one.
        let _: () = unsafe { msg_send![self, setState: state] };
    }

    fn lifted(&self, last: NSGestureRecognizerState) {
        let none_left = self.ivars().down.borrow().is_empty();
        self.set(if none_left {
            last
        } else {
            NSGestureRecognizerState::Changed
        });
    }

    fn deliver(&self, event: &NSEvent, which: NSTouchPhase, phase: TouchPhase) {
        let Some(view) = self.view() else { return };
        let touches = event.touchesMatchingPhase_inView(which, Some(&view));
        let height = view.bounds().size.height;
        for touch in touches.iter() {
            let Some(id) = self.number(&touch, phase) else {
                continue;
            };
            let at = touch.locationInView(Some(&view));
            let y = if view.isFlipped() { at.y } else { height - at.y };
            log::debug!("touch {id} {phase:?} at {:.0},{y:.0}", at.x);
            let event = TouchEvent {
                id: TouchId(id),
                phase,
                position: point(px(at.x as f32), px(y as f32)),
                ..Default::default()
            };
            crate::window::deliver_touch(&view, event);
        }
    }

    /// The finger's number: new when it lands, and forgotten once it is lifted.
    fn number(&self, touch: &NSTouch, phase: TouchPhase) -> Option<u64> {
        let identity: Retained<AnyObject> = unsafe { msg_send![touch, identity] };
        let mut down = self.ivars().down.borrow_mut();
        let known = down.iter().position(|(other, _)| {
            let same: Bool = unsafe { msg_send![&**other, isEqual: &*identity] };
            same.as_bool()
        });
        match (known, phase) {
            (Some(at), TouchPhase::Ended | TouchPhase::Cancelled) => Some(down.remove(at).1),
            (Some(at), _) => Some(down[at].1),
            (None, TouchPhase::Started) => {
                let id = self.ivars().last.get() + 1;
                self.ivars().last.set(id);
                down.push((identity, id));
                Some(id)
            }
            (None, _) => None,
        }
    }
}
