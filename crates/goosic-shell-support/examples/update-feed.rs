//! Writes the update feed: GitHub's release list on stdin, the feed on stdout.
//!
//! An example rather than a program of its own, so nothing here ships in the app. It is run by
//! `.github/workflows/update-feed.yml`; see docs/RELEASING.md.

use std::io::Read;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut releases = String::new();
    std::io::stdin().read_to_string(&mut releases)?;
    print!(
        "{}",
        goosic_shell_support::update_feed::build_feed(&releases)?
    );
    Ok(())
}
