//! Explicitly kept music links and the listener's own words. No catalog data is cached here.
use serde::{Deserialize, Serialize};
use url::Url;

pub const LIMIT: usize = 128;
pub const MAX_BYTES: u64 = 128 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub link: String,
    pub label: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inbox {
    version: u32,
    items: Vec<Bookmark>,
}

impl Default for Inbox {
    fn default() -> Self {
        Self {
            version: 1,
            items: Vec::new(),
        }
    }
}

fn id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 160
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Rebuild the URL from only the public music reference. Tracking, account, session and
/// continuation parameters are never kept. A URL from another host is never opened.
pub fn link(input: &str) -> Option<String> {
    let url = Url::parse(input.trim()).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("music.youtube.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    const SITE: &str = "https://music.youtube.com";
    let singleton = |key: &str| {
        let mut values = url.query_pairs().filter(|(k, _)| k == key);
        let value = values.next()?.1.into_owned();
        values.next().is_none().then_some(value)
    };
    match url.path() {
        "/watch" => {
            let video = singleton("v")?;
            (video.len() == 11 && id(&video)).then(|| format!("{SITE}/watch?v={video}"))
        }
        "/playlist" => {
            let list = singleton("list")?;
            (id(&list) && (list.starts_with("PL") || list.starts_with("OLAK5uy_")))
                .then(|| format!("{SITE}/playlist?list={list}"))
        }
        path => {
            let album = path.strip_prefix("/browse/")?;
            (album.starts_with("MPREb") && id(album)).then(|| format!("{SITE}/browse/{album}"))
        }
    }
}

fn words(input: &str, max: usize) -> bool {
    input.len() <= max && !input.chars().any(char::is_control)
}

impl Bookmark {
    pub fn new(raw: &str, label: &str, note: &str) -> Result<Self, &'static str> {
        let link = link(raw).ok_or("Paste a YouTube Music song, album or playlist link.")?;
        let label = label.trim();
        let note = note.trim();
        if label.is_empty() || !words(label, 120) || !words(note, 300) {
            return Err("Enter a label (120 bytes) and an optional note (300 bytes).");
        }
        Ok(Self {
            link,
            label: label.into(),
            note: note.into(),
        })
    }
}

impl Inbox {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let inbox: Self = serde_json::from_slice(bytes).ok()?;
        let mut links = std::collections::HashSet::new();
        if inbox.version != 1
            || inbox.items.len() > LIMIT
            || inbox.items.iter().any(|item| {
                Bookmark::new(&item.link, &item.label, &item.note)
                    .ok()
                    .as_ref()
                    != Some(item)
                    || !links.insert(item.link.clone())
            })
        {
            return None;
        }
        Some(inbox)
    }
    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("inbox contains strings")
    }
    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }
    /// Saving the same explicitly selected link updates the words, rather than duplicating it.
    pub fn save(&mut self, item: Bookmark) -> Result<(), &'static str> {
        let item = Bookmark::new(&item.link, &item.label, &item.note)?;
        if let Some(index) = self.items.iter().position(|old| old.link == item.link) {
            self.items[index] = item;
        } else {
            if self.items.len() >= LIMIT {
                return Err("Your inbox is full. Remove a link first.");
            }
            self.items.insert(0, item);
        }
        Ok(())
    }
    pub fn remove(&mut self, link: &str) {
        self.items.retain(|item| item.link != link);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SONG: &str = "https://music.youtube.com/watch?v=0123abcd_-X";
    #[test]
    fn strips_unneeded_parameters_and_rejects_untrusted_destinations() {
        assert_eq!(
            link(&format!("{SONG}&si=private&list=PLextra#ignored")).as_deref(),
            Some(SONG)
        );
        assert_eq!(
            link("https://music.youtube.com/browse/MPREbFake").as_deref(),
            Some("https://music.youtube.com/browse/MPREbFake")
        );
        assert_eq!(
            link("https://music.youtube.com/playlist?list=PLfake").as_deref(),
            Some("https://music.youtube.com/playlist?list=PLfake")
        );
        for bad in [
            "https://music.youtube.com.evil.test/watch?v=0123abcd_-X",
            "http://music.youtube.com/watch?v=0123abcd_-X",
            "https://user@music.youtube.com/watch?v=0123abcd_-X",
            "https://music.youtube.com/watch?v=0123abcd_-X&v=other",
            "https://music.youtube.com/playlist?list=LM",
            "https://music.youtube.com/browse/../watch?v=missing",
            "https://music.youtube.com/watch?v=0123abcd%2F-X",
        ] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }
    #[test]
    fn local_words_and_reference_round_trip_update_and_delete() {
        let mut inbox = Inbox::default();
        inbox
            .save(Bookmark::new(SONG, "My pick", "later").unwrap())
            .unwrap();
        inbox
            .save(Bookmark::new(SONG, "New label", "").unwrap())
            .unwrap();
        assert_eq!(inbox.items().len(), 1);
        assert_eq!(Inbox::decode(&inbox.encode()), Some(inbox.clone()));
        inbox.remove(SONG);
        assert!(inbox.items().is_empty());
        assert!(Bookmark::new(SONG, "", "").is_err());
        assert!(Inbox::decode(br#"{"version":2,"items":[]}"#).is_none());
        assert!(Inbox::decode(br#"{"version":1,"items":[],"token":"x"}"#).is_none());
    }
}
