//! What Goosic did, for a report of something wrong. An installed app has nowhere to print to, so it
//! goes to a file (`paths::log_folder`): this run's, and the one before it. Nothing private is
//! ever logged, here or in what this shell hears from its two programs.

use std::fs::File;

use env_logger::{Builder, Target};

/// `RUST_LOG` sends the log to the terminal instead, for development.
pub fn start() {
    if std::env::var_os("RUST_LOG").is_some() {
        return env_logger::init();
    }
    let mut log = Builder::new();
    log.parse_filters("warn,goosic_gpui=info");
    if let Some(file) = open() {
        log.target(Target::Pipe(Box::new(file)));
    }
    log.init();
    // A program with no terminal dies without a word, and a tester has only this file to send.
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        log::error!("{panic}");
        default(panic);
    }));
    log::info!("Goosic {}", option_env!("GOOSIC_VERSION").unwrap_or("dev"));
}

fn open() -> Option<File> {
    let folder = crate::paths::log_folder()?;
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join("goosic-gpui.log");
    let _ = std::fs::rename(&path, folder.join("goosic-gpui-previous.log"));
    File::create(path).ok()
}
