//! Writes the signed announcements file. `.github/workflows/announce.yml` runs `publish`.
//!
//! `keygen` prints a private key on stdout and its public key on stderr. `publish <file>` edits the
//! signed file in place (creating it when absent) as the environment says: `ACTION` is `announce`,
//! `remove`, `switch-off` or `switch-on`; `TITLE`, `MESSAGE`, `LINK_LABEL`, `LINK_URL`, `STARTS`,
//! `ENDS`, `ID`, `FEATURE` and `PLATFORMS` describe it, and `ANNOUNCEMENTS_PRIVATE_KEY` signs.

use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

use goosic_shell_support::announcements::{self as news, Announcement, Audience, Board};

fn set(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["keygen"] => keygen(),
        ["publish", file] => publish(file),
        _ => Err("usage: announcements keygen | publish <file>".into()),
    }
}

/// Read from the system's own generator. Only the owner runs this, on a Mac or Linux.
fn keygen() -> Result<(), String> {
    let mut seed = [0; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut seed))
        .map_err(|error| format!("no random source: {error}"))?;
    let private = news::hex(&seed);
    let public = news::public_key_of(&private).ok_or("no key")?;
    println!("{private}");
    eprintln!("{public}");
    Ok(())
}

fn publish(file: &str) -> Result<(), String> {
    let private = set("ANNOUNCEMENTS_PRIVATE_KEY").ok_or("ANNOUNCEMENTS_PRIVATE_KEY is not set")?;
    let public = news::public_key_of(&private).ok_or("the private key is not 64 hex digits")?;
    if public != news::PUBLIC_KEY.trim() {
        return Err("this private key does not match the key the apps are built with".into());
    }
    let mut board = match std::fs::read_to_string(file) {
        // A file that cannot be opened is not written over: it may hold switches still in force.
        Ok(held) => news::open(&held, &public).map_err(|error| error.to_string())?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Board::default(),
        Err(error) => return Err(error.to_string()),
    };
    let audience = Audience {
        platforms: match set("PLATFORMS").as_deref() {
            None | Some("all") => Vec::new(),
            Some(platform) => vec![platform.to_owned()],
        },
        ..Audience::default()
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    match set("ACTION").as_deref() {
        Some("announce") => {
            let entry = Announcement {
                id: set("ID").unwrap_or_else(|| format!("a{now}")),
                title: set("TITLE").ok_or("an announcement needs a title")?,
                // A form field is one line, so "\n" in it starts a new one.
                message: set("MESSAGE")
                    .ok_or("an announcement needs a message")?
                    .replace("\\n", "\n"),
                link: set("LINK_URL").map(|url| news::Link {
                    label: set("LINK_LABEL").unwrap_or_else(|| "Learn More".into()),
                    url,
                }),
                starts: set("STARTS"),
                ends: set("ENDS").ok_or("an announcement needs an end date")?,
                audience,
            };
            if !entry.is_sound() {
                return Err(
                    "the announcement breaks a limit: title 80 characters, message 600, \
                     button 30, dates YYYY-MM-DD, links only to Goosic's GitHub pages"
                        .into(),
                );
            }
            board.announcements.retain(|held| held.id != entry.id);
            board.announcements.insert(0, entry);
        }
        Some("remove") => {
            let id = set("ID").ok_or("say which id to remove")?;
            let before = board.announcements.len();
            board.announcements.retain(|held| held.id != id);
            if board.announcements.len() == before {
                return Err(format!("there is no announcement {id}"));
            }
        }
        Some(action @ ("switch-off" | "switch-on")) => {
            let feature = set("FEATURE")
                .and_then(|name| news::Feature::parse(&name))
                .ok_or("say which feature")?;
            board.switches.retain(|held| held.feature != feature);
            if action == "switch-off" {
                let switch = serde_json::json!({
                    "feature": feature, "ends": set("ENDS"), "audience": audience,
                });
                board
                    .switches
                    .push(serde_json::from_value(switch).map_err(|error| error.to_string())?);
            }
        }
        _ => return Err("ACTION is announce, remove, switch-off or switch-on".into()),
    }
    // Seconds since 1970 keep rising even if the published file is ever lost.
    board.sequence = now.max(board.sequence + 1);
    let sealed = news::seal(&board, &private).map_err(|error| error.to_string())?;
    let read_back = news::open(&sealed, &public).map_err(|error| error.to_string())?;
    if read_back != board {
        return Err("the apps would not read all of this; check the dates".into());
    }
    std::fs::write(file, sealed).map_err(|error| error.to_string())?;
    for entry in &board.announcements {
        println!(
            "announcement {}: {} (until {})",
            entry.id, entry.title, entry.ends
        );
    }
    for switch in &board.switches {
        println!("off: {:?}", switch.feature);
    }
    Ok(())
}
