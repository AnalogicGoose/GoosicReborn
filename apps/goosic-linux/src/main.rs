use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use goosic_linux::autostart::BACKGROUND_ARGUMENT;
use goosic_linux::shell::Shell;
use goosic_linux::APP_ID;
use gtk::glib;
use gtk::prelude::*;

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.add_main_option(
        BACKGROUND_ARGUMENT,
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start without showing the window, as a launch at sign-in does",
        None,
    );
    // A launch at sign-in starts quietly: the shell is built, the music keys and the status icon
    // answer, and the window waits for the next launch. Only the launch that starts this instance
    // can be quiet; launching Goosic again always shows it.
    let quiet = Rc::new(Cell::new(false));
    {
        let quiet = quiet.clone();
        app.connect_handle_local_options(move |_, options| {
            quiet.set(options.contains(BACKGROUND_ARGUMENT));
            std::ops::ControlFlow::Continue(())
        });
    }
    // The shell outlives any one activation. Launching Goosic again while it runs activates this
    // instance, which presents the window it already has rather than building a second one.
    let shell = OnceCell::new();
    app.connect_activate(move |app| {
        let first = shell.get().is_none();
        let shell = shell.get_or_init(|| Shell::start(app));
        if !(first && quiet.replace(false)) {
            shell.window.present();
        }
    });
    app.run()
}
