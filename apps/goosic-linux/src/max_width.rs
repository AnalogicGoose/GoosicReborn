//! A container that gives its one child the width it is offered up to a limit, centred, the way
//! the Mac's fixed 560-pixel Settings pane sits in its window. GTK 4 without libadwaita has no
//! `AdwClamp`, and margins worked out from the width feed back into the width asked for.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    pub struct MaxWidth {
        pub limit: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MaxWidth {
        const NAME: &'static str = "GoosicMaxWidth";
        type Type = super::MaxWidth;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MaxWidth {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for MaxWidth {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let limit = self.limit.get();
            if orientation == gtk::Orientation::Horizontal {
                let (minimum, natural, _, _) = child.measure(orientation, for_size);
                (minimum, natural.min(limit).max(minimum), -1, -1)
            } else {
                // The child is as tall as it is at the width it will really get.
                let width = if for_size < 0 {
                    for_size
                } else {
                    for_size.min(limit)
                };
                child.measure(orientation, width)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.obj().first_child() else {
                return;
            };
            let (minimum, _, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
            let inner = width.min(self.limit.get()).max(minimum.min(width));
            let x = (width - inner) / 2;
            child.size_allocate(&gtk::Allocation::new(x, 0, inner, height), baseline);
        }
    }
}

glib::wrapper! {
    pub struct MaxWidth(ObjectSubclass<imp::MaxWidth>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MaxWidth {
    pub fn new(child: &impl IsA<gtk::Widget>, limit: i32) -> MaxWidth {
        let clamp: MaxWidth = glib::Object::new();
        clamp.imp().limit.set(limit);
        clamp.set_hexpand(true);
        child.set_parent(&clamp);
        clamp
    }
}
