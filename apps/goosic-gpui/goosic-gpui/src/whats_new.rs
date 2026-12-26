//! Bundled release notes for the What's New dialog and the full Changelog viewer.

pub(crate) mod showcase;

use goosic_shell_support::updates::UpdateChannel;

include!(concat!(env!("OUT_DIR"), "/release_notes.rs"));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseChannel {
    Stable,
    Experimental,
}

impl ReleaseChannel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Experimental => "Experimental",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangelogFilter {
    All,
    Stable,
    Experimental,
}

impl ChangelogFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Stable, Self::Experimental];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Stable => "Stable",
            Self::Experimental => "Experimental",
        }
    }

    pub fn default_for(channel: UpdateChannel) -> Self {
        match channel {
            UpdateChannel::Experimental => Self::All,
            UpdateChannel::Stable => Self::Stable,
        }
    }

    pub fn matches(self, release_channel: ReleaseChannel) -> bool {
        match self {
            Self::All => true,
            Self::Stable => release_channel == ReleaseChannel::Stable,
            Self::Experimental => release_channel == ReleaseChannel::Experimental,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: String,
    pub channel: ReleaseChannel,
    pub headline: String,
    pub intro: Vec<String>,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
    /// The notes offer Goosic's Christmas greeting under this change.
    pub shows_greeting: bool,
}

/// On a line of its own under a change, this puts a button there that opens the greeting. It is
/// a comment, so the same notes read as they should on GitHub.
const SHOWS_GREETING: &str = "<!-- show: christmas -->";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    Bullet(String),
}

/// Release text is bundled with the app. Parse it once rather than redoing Markdown layout data
/// on every frame of the archive's arrival, or whenever the player underneath it updates.
pub fn all() -> &'static [ReleaseNotes] {
    static RELEASES: std::sync::LazyLock<Vec<ReleaseNotes>> = std::sync::LazyLock::new(|| {
        BUNDLED_RELEASES
            .iter()
            .map(|(version, experimental, markdown)| {
                let channel = if *experimental {
                    ReleaseChannel::Experimental
                } else {
                    ReleaseChannel::Stable
                };
                parse(version, channel, markdown)
            })
            .collect()
    });
    &RELEASES
}

pub fn filter(releases: &[ReleaseNotes], filter: ChangelogFilter) -> Vec<&ReleaseNotes> {
    releases
        .iter()
        .filter(|release| filter.matches(release.channel))
        .collect()
}

pub fn current_for(running_version: Option<&str>, channel: UpdateChannel) -> ReleaseNotes {
    let releases = all();
    if let Some(version) = running_version.filter(|v| !v.is_empty()) {
        if let Some(found) = releases.iter().find(|release| release.version == version) {
            return found.clone();
        }
    }
    let fallback = match channel {
        UpdateChannel::Experimental => releases.first(),
        UpdateChannel::Stable => releases
            .iter()
            .find(|release| release.channel == ReleaseChannel::Stable)
            .or_else(|| releases.first()),
    };
    fallback.cloned().unwrap_or_else(|| ReleaseNotes {
        version: running_version.unwrap_or_default().to_owned(),
        channel: if channel == UpdateChannel::Experimental {
            ReleaseChannel::Experimental
        } else {
            ReleaseChannel::Stable
        },
        headline: "What's New in Goosic".into(),
        intro: Vec::new(),
        sections: Vec::new(),
    })
}

/// Whether the What's New dialog should open automatically on launch for `running_version`.
/// Development builds (`None`) never auto-open it, though Settings can still open it manually.
pub fn should_auto_show(running_version: Option<&str>, last_seen: Option<&str>) -> bool {
    let Some(version) = running_version.filter(|v| !v.is_empty()) else {
        return false;
    };
    last_seen != Some(version)
}

pub fn parse(version: &str, channel: ReleaseChannel, markdown: &str) -> ReleaseNotes {
    let mut headline = String::new();
    let mut intro_lines = Vec::new();
    let mut sections: Vec<Section> = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();
    let mut shows_greeting = false;

    let flush_section = |title: Option<String>,
                         lines: &mut Vec<String>,
                         shows_greeting: bool,
                         out: &mut Vec<Section>| {
        let Some(title) = title else {
            lines.clear();
            return;
        };
        let lower = title.to_ascii_lowercase();
        if lower.starts_with("try the")
            || lower.starts_with("download")
            || lower.starts_with("testing")
        {
            lines.clear();
            return;
        }
        let blocks = parse_blocks(lines);
        lines.clear();
        if !blocks.is_empty() {
            out.push(Section {
                title,
                blocks,
                shows_greeting,
            });
        }
    };

    for raw_line in markdown.lines() {
        let line = raw_line.trim();
        if line.starts_with("<!--") && line.ends_with("-->") {
            shows_greeting |= current_title.is_some() && line == SHOWS_GREETING;
            continue;
        }
        if headline.is_empty() && current_title.is_none() {
            if let Some(rest) = line.strip_prefix("# ") {
                headline = clean_inline(rest.trim());
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix("## ") {
            flush_section(
                current_title.take(),
                &mut current_lines,
                std::mem::take(&mut shows_greeting),
                &mut sections,
            );
            current_title = Some(clean_inline(rest.trim()));
            continue;
        }
        if current_title.is_some() {
            current_lines.push(line.to_owned());
        } else {
            intro_lines.push(line.to_owned());
        }
    }
    flush_section(
        current_title.take(),
        &mut current_lines,
        shows_greeting,
        &mut sections,
    );

    let intro = parse_blocks(&intro_lines)
        .into_iter()
        .map(|block| match block {
            Block::Paragraph(text) => text,
            Block::Bullet(text) => format!("• {text}"),
        })
        .collect();

    if headline.is_empty() {
        headline = format!("Goosic {version}");
    }
    ReleaseNotes {
        version: version.to_owned(),
        channel,
        headline,
        intro,
        sections,
    }
}

fn parse_blocks(lines: &[String]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut paragraph = Vec::new();

    let flush_para = |paragraph: &mut Vec<String>, blocks: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            blocks.push(Block::Paragraph(clean_inline(&paragraph.join(" "))));
            paragraph.clear();
        }
    };

    for line in lines {
        if line.is_empty() {
            flush_para(&mut paragraph, &mut blocks);
        } else if let Some(bullet) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush_para(&mut paragraph, &mut blocks);
            blocks.push(Block::Bullet(clean_inline(bullet.trim())));
        } else {
            paragraph.push(line.clone());
        }
    }
    flush_para(&mut paragraph, &mut blocks);
    blocks
}

fn clean_inline(text: &str) -> String {
    strip_markdown_links(text)
        .replace("**", "")
        .replace('`', "")
}

fn strip_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(mid) = after_open.find("](") else {
            out.push('[');
            rest = after_open;
            continue;
        };
        let after_mid = &after_open[mid + 2..];
        let Some(close) = after_mid.find(')') else {
            out.push('[');
            rest = after_open;
            continue;
        };
        out.push_str(&after_open[..mid]);
        rest = &after_mid[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_notes_and_skips_install_and_testing_sections() {
        let sample = "\
<!-- channel: experimental -->
# Goosic 0.5.0 beta 2

An experimental release.

Read [the guide](https://example.com/guide).

## Keep playing in the background

Music keeps playing.

It **works** with `Settings`.

## What is not here yet

- **Everywhere:** no description edits.

## Testing

Tested locally.

## Try the beta

Download here.
";
        let notes = parse("0.5.0-beta.2", ReleaseChannel::Experimental, sample);
        assert_eq!(notes.version, "0.5.0-beta.2");
        assert_eq!(notes.channel, ReleaseChannel::Experimental);
        assert_eq!(notes.headline, "Goosic 0.5.0 beta 2");
        assert_eq!(
            notes.intro,
            vec!["An experimental release.", "Read the guide."]
        );
        assert_eq!(notes.sections.len(), 2);
        assert_eq!(notes.sections[0].title, "Keep playing in the background");
        assert_eq!(
            notes.sections[0].blocks,
            vec![
                Block::Paragraph("Music keeps playing.".into()),
                Block::Paragraph("It works with Settings.".into()),
            ]
        );
        assert_eq!(notes.sections[1].title, "What is not here yet");
        assert_eq!(
            notes.sections[1].blocks,
            vec![Block::Bullet("Everywhere: no description edits.".into())]
        );
    }

    #[test]
    fn only_the_change_that_is_marked_offers_the_greeting() {
        let notes = parse(
            "1.2.3",
            ReleaseChannel::Stable,
            "# Goosic 1.2.3\n\n## One\n\nBefore.\n\n## Two\n\nIt is said.\n\n\
             <!-- show: christmas -->\n\n## Three\n\n<!-- a remark -->\n\nAfter.",
        );
        let offers: Vec<_> = notes.sections.iter().map(|s| s.shows_greeting).collect();
        assert_eq!(offers, [false, true, false]);
        assert_eq!(
            notes.sections[1].blocks,
            [Block::Paragraph("It is said.".into())]
        );
        // The release that brought the greeting to this app offers it.
        let brought = all().iter().find(|r| r.version == "0.5.0-beta.4").unwrap();
        assert!(brought.sections[0].shows_greeting);
    }

    #[test]
    fn bundled_releases_are_sorted_newest_first_with_channels() {
        let releases = all();
        assert!(releases.len() >= 30);
        // Compared with each other, not with a version that every release would have to edit.
        let version = |release: &ReleaseNotes| {
            goosic_shell_support::updates::parse_release_version(&release.version)
        };
        let newest = releases.iter().filter_map(version).max();
        assert!(newest.is_some());
        assert_eq!(version(&releases[0]), newest);
        assert_eq!(releases.last().unwrap().version, "0.1.0");
        assert_eq!(releases.last().unwrap().channel, ReleaseChannel::Stable);

        let stable_idx = releases
            .iter()
            .position(|release| release.version == "0.4.8")
            .unwrap();
        let beta_idx = releases
            .iter()
            .position(|release| release.version == "0.4.8-beta.7")
            .unwrap();
        assert!(stable_idx < beta_idx);
        assert_eq!(releases[stable_idx].channel, ReleaseChannel::Stable);
        assert_eq!(releases[beta_idx].channel, ReleaseChannel::Experimental);

        for release in releases {
            assert!(!release.headline.is_empty(), "{}", release.version);
            assert!(
                !release.intro.is_empty() || !release.sections.is_empty(),
                "{}",
                release.version
            );
        }
    }

    #[test]
    fn current_for_and_filter_respect_update_channel() {
        assert_eq!(
            ChangelogFilter::default_for(UpdateChannel::Experimental),
            ChangelogFilter::All
        );
        assert_eq!(
            ChangelogFilter::default_for(UpdateChannel::Stable),
            ChangelogFilter::Stable
        );

        let releases = all();
        let stable = filter(releases, ChangelogFilter::Stable);
        let experimental = filter(releases, ChangelogFilter::Experimental);
        assert!(!stable.is_empty() && !experimental.is_empty());
        assert_eq!(stable.len() + experimental.len(), releases.len());
        assert!(stable.iter().all(|r| r.channel == ReleaseChannel::Stable));
        assert!(experimental
            .iter()
            .all(|r| r.channel == ReleaseChannel::Experimental));

        let exact = current_for(Some("0.4.8-beta.7"), UpdateChannel::Stable);
        assert_eq!(exact.version, "0.4.8-beta.7");
        assert_eq!(exact.channel, ReleaseChannel::Experimental);

        let latest_exp = current_for(None, UpdateChannel::Experimental);
        assert_eq!(latest_exp.version, releases[0].version);

        let latest_stable = current_for(None, UpdateChannel::Stable);
        assert_eq!(latest_stable.channel, ReleaseChannel::Stable);
    }

    #[test]
    fn auto_show_only_triggers_for_unseen_packaged_versions() {
        assert!(!should_auto_show(None, None));
        assert!(!should_auto_show(Some(""), None));
        assert!(should_auto_show(Some("0.5.0-beta.2"), None));
        assert!(should_auto_show(Some("0.5.0-beta.2"), Some("0.5.0-beta.1")));
        assert!(!should_auto_show(
            Some("0.5.0-beta.2"),
            Some("0.5.0-beta.2")
        ));
    }
}
