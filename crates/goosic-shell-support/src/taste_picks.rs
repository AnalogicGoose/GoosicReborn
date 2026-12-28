//! What of a listener's own music goes on their Taste Card.
//!
//! YouTube Music gives neither how often something was played nor when: only the newest likes in
//! order, and what was played lately by day. So nothing here speaks of a favourite or of a count.
//! The order is the artists who come up most across the two, then songs that are in both, then
//! the newest likes, and then what was only played. It is a pure function of the two lists.
use crate::catalog::Track;
use crate::taste_card::{reference, Pick};
use std::collections::{HashMap, HashSet};

/// How many artists come before the songs.
const ARTISTS: usize = 2;
/// How many picks are worth keeping, on the card and to swap in.
const KEPT: usize = 48;
/// An artist with one song in both lists has not come up often enough to be named.
const SONGS_OF_AN_ARTIST: usize = 2;
const LABEL: usize = 80;
const BY: usize = 60;

/// The picks, best first: artists and songs in the order they should be offered.
pub fn choose(liked: &[Track], recent: &[Track]) -> Vec<Pick> {
    let liked = Songs::of(liked);
    let recent = Songs::of(recent);
    let mut artists = artists(&liked, &recent);
    let rest = artists.split_off(artists.len().min(ARTISTS));
    let named: HashSet<&str> = artists.iter().map(|artist| artist.id).collect();

    let both = liked.0.iter().filter(|song| recent.has(song));
    let likes = liked.0.iter().filter(|song| !recent.has(song));
    let played = recent.0.iter().filter(|song| !liked.has(song));
    let songs: Vec<&Song> = both.chain(likes).chain(played).collect();
    // A first round gives each artist one song, and those already named none, so that a card
    // is not one album. A song outranks a music video, whose words are often its uploader's.
    let mut seen = HashSet::new();
    let (mut first, mut later) = (Vec::new(), Vec::new());
    for video in [false, true] {
        for song in songs.iter().filter(|song| song.track.is_video == video) {
            let artist = song.artist();
            let fresh = !named.contains(artist) && seen.insert(artist);
            if fresh { &mut first } else { &mut later }.push(song.pick());
        }
    }
    let mut picks: Vec<Pick> = artists.iter().map(Artist::pick).collect();
    picks.extend(first);
    picks.extend(later);
    picks.truncate(KEPT - rest.len().min(8));
    // Swapping an artist finds these wherever they are in the line.
    picks.extend(rest.iter().take(8).map(Artist::pick));
    picks
}

struct Song<'a> {
    track: &'a Track,
    link: String,
    label: String,
    /// The same song has one id as a single, another on its album and another as a video.
    key: (String, String),
}

impl<'a> Song<'a> {
    fn new(track: &'a Track) -> Option<Self> {
        let link = reference(&format!(
            "https://music.youtube.com/watch?v={}",
            track.video_id
        ))?;
        let label = line(&track.title, LABEL)?;
        let title = label.to_lowercase();
        let end = title.find(['(', '[']).filter(|at| *at > 0);
        let title = title[..end.unwrap_or(title.len())].trim().to_owned();
        Some(Self {
            key: (title, track.artist.trim().to_lowercase()),
            track,
            link,
            label,
        })
    }

    /// Who it is by, as far as telling two artists apart goes.
    fn artist(&self) -> &str {
        self.track.artist_id.as_deref().unwrap_or(&self.key.1)
    }

    fn pick(&self) -> Pick {
        Pick {
            link: self.link.clone(),
            label: self.label.clone(),
            by: line(name(&self.track.artist), BY),
            own: false,
            cover: self.track.thumbnail.clone(),
            artist: self.track.artist_id.clone(),
        }
    }
}

/// Each song once, in the order it first comes.
struct Songs<'a>(Vec<Song<'a>>, HashSet<(String, String)>);

impl<'a> Songs<'a> {
    fn of(tracks: &'a [Track]) -> Self {
        let mut keys = HashSet::new();
        let mut links = HashSet::new();
        let songs = tracks
            .iter()
            .filter_map(Song::new)
            .filter(|song| links.insert(song.link.clone()) && keys.insert(song.key.clone()))
            .collect();
        Self(songs, keys)
    }

    fn has(&self, song: &Song) -> bool {
        self.1.contains(&song.key)
    }
}

struct Artist<'a> {
    id: &'a str,
    link: String,
    name: String,
    /// One for each list a song is in, so a song in both counts twice.
    times: usize,
}

impl Artist<'_> {
    fn pick(&self) -> Pick {
        Pick {
            link: self.link.clone(),
            label: self.name.clone(),
            by: None,
            own: false,
            cover: None,
            artist: None,
        }
    }
}

/// The artists with several songs in the lists, those who come up most first.
fn artists<'a>(liked: &Songs<'a>, recent: &Songs<'a>) -> Vec<Artist<'a>> {
    let mut order: Vec<&str> = Vec::new();
    let mut songs: HashMap<&str, Vec<&Song>> = HashMap::new();
    for song in liked.0.iter().chain(&recent.0) {
        let Some(id) = song.track.artist_id.as_deref() else {
            continue;
        };
        let theirs = songs.entry(id).or_insert_with(|| {
            order.push(id);
            Vec::new()
        });
        theirs.push(song);
    }
    let mut artists: Vec<Artist> = order
        .into_iter()
        .filter_map(|id| {
            let theirs = &songs[id];
            let different: HashSet<_> = theirs.iter().map(|song| &song.key).collect();
            if different.len() < SONGS_OF_AN_ARTIST {
                return None;
            }
            // The id is the first artist's and the words are everyone's on that song, so the
            // shortest is the artist alone. With one form only, as for a duo, that is the name.
            let words = theirs.iter().map(|song| name(&song.track.artist));
            let shortest = words.min_by_key(|words| words.chars().count())?;
            Some(Artist {
                id,
                link: reference(&format!("https://music.youtube.com/browse/{id}"))?,
                name: line(shortest, LABEL)?,
                times: theirs.len(),
            })
        })
        .collect();
    // Stable, so a tie goes to whoever was liked last.
    artists.sort_by_key(|artist| std::cmp::Reverse(artist.times));
    artists
}

/// YouTube names the channel of an artist's songs "Name - Topic".
fn name(artist: &str) -> &str {
    let artist = artist.trim();
    artist.strip_suffix(" - Topic").unwrap_or(artist)
}

/// Upstream words as one safe line of at most `most` characters, cut between words when it can be.
fn line(words: &str, most: usize) -> Option<String> {
    let hidden =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let clean: String = words
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !hidden(*c))
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return None;
    }
    let bytes = most * 4;
    if clean.chars().count() <= most && clean.len() <= bytes {
        return Some(clean);
    }
    let cut: String = clean.chars().take(most - 1).collect();
    let whole = cut.rfind(' ').filter(|at| *at * 2 > cut.len());
    Some(format!("{}…", cut[..whole.unwrap_or(cut.len())].trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, title: &str, artist: u32) -> Track {
        Track {
            id: format!("{id:011}"),
            title: title.into(),
            subtitle: String::new(),
            artist: format!("Artist {artist}"),
            artist_id: Some(format!("UC{artist:022}")),
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: format!("{id:011}"),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn names(picks: &[Pick]) -> Vec<&str> {
        picks.iter().map(|pick| pick.label.as_str()).collect()
    }

    #[test]
    fn artists_who_come_up_most_then_songs_in_both_then_likes_then_plays() {
        let liked = [
            track(1, "New like", 1),
            track(2, "Both", 2),
            track(3, "Three", 3),
            track(4, "Four", 3),
            track(5, "Five", 4),
            track(6, "Six", 4),
        ];
        let recent = [
            track(7, "Played", 5),
            track(2, "Both", 2),
            track(3, "Three", 3),
            track(8, "Eight", 4),
            track(9, "Nine", 4),
        ];
        let picks = choose(&liked, &recent);
        assert_eq!(
            names(&picks)[..5],
            ["Artist 4", "Artist 3", "Both", "New like", "Played"]
        );
        assert!(picks[0].is_artist() && picks[0].by.is_none());
        assert_eq!(picks[2].by.as_deref(), Some("Artist 2"));
        // The artists' own songs are there to swap in, and nothing comes twice.
        assert_eq!(picks.len(), 2 + 9);
        let links: HashSet<_> = picks.iter().map(|pick| &pick.link).collect();
        assert_eq!(links.len(), picks.len());
    }

    #[test]
    fn one_song_under_several_ids_is_one_pick() {
        let mut video = track(3, "Lights (Official Video)", 1);
        video.is_video = true;
        let liked = [track(1, "Lights", 1), track(2, "LIGHTS", 1)];
        let picks = choose(&liked, &[video]);
        assert_eq!(names(&picks), ["Lights"], "nor is its artist named for it");
        // Of two artists it is two songs, and a title that opens with a bracket keeps it.
        let picks = choose(
            &[
                track(1, "Lights", 1),
                track(2, "Lights", 2),
                track(3, "(I) Go", 3),
            ],
            &[],
        );
        assert_eq!(names(&picks), ["Lights", "Lights", "(I) Go"]);
    }

    #[test]
    fn a_video_comes_after_every_song() {
        let mut video = track(1, "Clip", 1);
        video.is_video = true;
        let picks = choose(&[video, track(2, "Song", 2)], &[]);
        assert_eq!(names(&picks), ["Song", "Clip"]);
    }

    #[test]
    fn an_artist_is_named_alone_and_only_with_a_link() {
        let mut duet = track(1, "Duet", 1);
        duet.artist = "Artist 1 & Artist 2".into();
        let picks = choose(&[duet, track(2, "Alone", 1)], &[]);
        assert_eq!(names(&picks)[0], "Artist 1");
        let mut topic = track(3, "A", 3);
        topic.artist = "Name - Topic".into();
        let mut other = topic.clone();
        (other.title, other.video_id) = ("B".into(), format!("{:011}", 4));
        assert_eq!(
            choose(&[topic.clone(), other.clone()], &[])[0].label,
            "Name"
        );
        for id in [None, Some("MPREbAlbum".to_owned())] {
            (topic.artist_id, other.artist_id) = (id.clone(), id);
            let picks = choose(&[topic.clone(), other.clone()], &[]);
            assert_eq!(names(&picks), ["A", "B"]);
        }
    }

    #[test]
    fn a_little_music_makes_a_small_card_and_none_makes_no_card() {
        assert!(choose(&[], &[]).is_empty());
        let picks = choose(&[], &[track(1, "Only one", 1)]);
        assert_eq!(names(&picks), ["Only one"]);
        let mut unknown = track(2, "  ", 1);
        assert!(choose(&[unknown.clone()], &[]).is_empty());
        (unknown.title, unknown.video_id) = ("Upload".into(), "own-file".into());
        assert!(choose(&[unknown], &[]).is_empty());
    }

    #[test]
    fn long_or_unsafe_names_become_one_line_the_card_takes() {
        let long = "word ".repeat(40);
        let picks = choose(&[track(1, &long, 1), track(2, "a\u{202e}b\nc", 2)], &[]);
        assert!(picks[0].label.ends_with("word…"));
        assert!(picks[0].label.chars().count() <= LABEL);
        assert_eq!(picks[1].label, "ab c");
        assert_eq!(line(&"W".repeat(200), 80).unwrap().chars().count(), 80);
        let mut card = crate::taste_card::Card::default();
        for pick in &picks {
            card.keep(&pick.link, &pick.label).unwrap();
        }
    }

    #[test]
    fn a_large_library_stays_a_short_list() {
        let liked: Vec<Track> = (0..200)
            .map(|id| track(id, &format!("Song {id}"), id % 40))
            .collect();
        assert!(choose(&liked, &liked).len() <= KEPT);
    }
}
