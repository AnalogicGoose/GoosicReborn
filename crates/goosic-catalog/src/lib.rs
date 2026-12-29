//! Read-only YouTube Music catalog access for the Goosic authority.
//!
//! The crate has two layers on purpose: `parse` is pure and fully unit-tested, and `client` is
//! the only part that performs network I/O. Neither layer touches playback ownership; the
//! catalog answers "what exists" and never "who may play".

mod album;
mod client;
mod json;
mod parse;
#[cfg(test)]
mod test_server;

pub use client::{search_params, InnertubeClient};
pub use parse::{
    artist_page, browse_continuation_page, browse_page, browse_shelves, continuation_token,
    navigation_button_item, queue_item, radio_page, search_continuation_page, search_page,
    split_category_id, track_list_page,
};

use goosic_protocol::CatalogPage;
use thiserror::Error;

/// Browse ids for the surfaces the shell exposes as top-level routes.
pub const HOME_BROWSE_ID: &str = "FEmusic_home";
pub const EXPLORE_BROWSE_ID: &str = "FEmusic_explore";
pub const CHARTS_BROWSE_ID: &str = "FEmusic_charts";
pub const MOODS_BROWSE_ID: &str = "FEmusic_moods_and_genres";
pub const NEW_RELEASES_BROWSE_ID: &str = "FEmusic_new_releases";

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("{0}")]
    InvalidRequest(String),
    #[error("catalog request failed: {0}")]
    Network(String),
    #[error("catalog upstream returned HTTP {0}")]
    Upstream(u16),
    #[error("catalog response could not be decoded: {0}")]
    Decode(String),
    #[error("catalog response contained no usable rows")]
    Empty,
}

impl CatalogError {
    /// Stable wire codes so the shell can distinguish "ask again" from "fix the request".
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalidRequest",
            Self::Network(_) => "catalogUnavailable",
            Self::Upstream(_) => "catalogUpstreamError",
            Self::Decode(_) => "catalogDecodeError",
            Self::Empty => "catalogEmpty",
        }
    }
}

/// The catalog surfaces the service exposes, resolved from a route name.
pub fn browse_id_for_route(route: &str) -> Option<&'static str> {
    match route {
        "home" => Some(HOME_BROWSE_ID),
        "explore" => Some(EXPLORE_BROWSE_ID),
        "charts" => Some(CHARTS_BROWSE_ID),
        "moods" | "moodsAndGenres" => Some(MOODS_BROWSE_ID),
        "newReleases" => Some(NEW_RELEASES_BROWSE_ID),
        _ => None,
    }
}

/// The first title a page header carries, whichever header renderer it arrived in.
fn header_title(header: &serde_json::Value) -> Option<String> {
    json::collect(header, "title")
        .into_iter()
        .map(json::runs_text)
        .find(|title| !title.is_empty())
}

/// A playlist's browse id is its playlist id with the `VL` browse prefix.
pub fn playlist_browse_id(id: &str) -> String {
    if id.starts_with("VL") {
        id.to_owned()
    } else {
        format!("VL{id}")
    }
}

/// Whether a search tab continues past its first page.
///
/// Songs and Videos are one long list of rows on YouTube Music, read top to bottom and continued
/// as the listener reaches the end. The other tabs are a row of cards and the All tab is a summary
/// of each kind with its own tab to see more, so neither is continued: a page of cards that is
/// always short enough to show its end would otherwise fetch page after page on its own.
pub fn search_continues(filter: &str) -> bool {
    matches!(filter, "songs" | "videos")
}

/// Live catalog reads. Held by the service for its process lifetime.
pub struct Catalog {
    client: InnertubeClient,
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    pub fn new() -> Self {
        Self {
            client: InnertubeClient::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_client(client: InnertubeClient) -> Self {
        Self { client }
    }

    pub fn search(&self, query: &str, filter: &str) -> Result<CatalogPage, CatalogError> {
        let response = self.client.search(query, filter)?;
        let mut page = parse::search_page(query, &response);
        if page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        if !search_continues(filter) {
            page.next_cursor = None;
        }
        Ok(page)
    }

    /// The rows after a filtered search page, filed under the shelf they extend.
    pub fn search_continuation(
        &self,
        cursor: &str,
        shelf_id: &str,
        title: &str,
    ) -> Result<CatalogPage, CatalogError> {
        let response = self.client.search_continuation(cursor)?;
        let page = parse::search_continuation_page(shelf_id, title, &response);
        if page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    pub fn browse_route(&self, route: &str, title: &str) -> Result<CatalogPage, CatalogError> {
        let browse_id = browse_id_for_route(route).ok_or_else(|| {
            CatalogError::InvalidRequest(format!("`{route}` is not a catalog route"))
        })?;
        let response = self.client.browse(browse_id)?;
        let page = parse::browse_page(browse_id, title, &response);
        if page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    /// Opens a mood or genre from Moods & genres by the opaque id its button carried.
    pub fn category(&self, id: &str) -> Result<CatalogPage, CatalogError> {
        let (browse_id, params) = split_category_id(id)
            .ok_or_else(|| CatalogError::InvalidRequest(format!("`{id}` is not a category id")))?;
        let response = self.client.browse_with_params(browse_id, params)?;
        let title = response
            .get("header")
            .and_then(header_title)
            .unwrap_or_default();
        let mut page = parse::browse_page(id, &title, &response);
        if page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        page.id = id.to_owned();
        Ok(page)
    }

    pub fn browse_continuation(&self, cursor: &str) -> Result<CatalogPage, CatalogError> {
        let response = self.client.browse_continuation(cursor)?;
        let page = parse::browse_continuation_page(&response);
        if page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    pub fn album(&self, browse_id: &str) -> Result<CatalogPage, CatalogError> {
        let response = self.client.browse(browse_id)?;
        let page = parse::track_list_page(browse_id, &response);
        if page.tracks.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    pub fn playlist(&self, id: &str) -> Result<CatalogPage, CatalogError> {
        let browse_id = playlist_browse_id(id);
        let response = self.client.browse(&browse_id)?;
        let mut page = parse::track_list_page(&browse_id, &response);
        if page.tracks.is_empty() {
            return Err(CatalogError::Empty);
        }
        page.id = browse_id;
        Ok(page)
    }

    /// The queue that follows a track, for continuing playback when a list runs out.
    pub fn radio(&self, video_id: &str) -> Result<CatalogPage, CatalogError> {
        let response = self.client.radio(video_id)?;
        let page = parse::radio_page(video_id, &response);
        if page.tracks.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    /// Continues the same radio station rather than treating its last recommendation as a new
    /// seed. The caller keeps the original seed for queue ownership; the service only needs the
    /// opaque station cursor.
    pub fn radio_continuation(
        &self,
        seed_video_id: &str,
        continuation: &str,
    ) -> Result<CatalogPage, CatalogError> {
        let response = self.client.radio_continuation(continuation)?;
        let page = parse::radio_page(seed_video_id, &response);
        if page.tracks.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }

    /// The song `video_id` with the album it is on, as the page's only track, or no track when it
    /// is on none. See [`album`](crate::album) for what is matched.
    pub fn track_album(&self, video_id: &str) -> Result<CatalogPage, CatalogError> {
        let response = self.client.radio(video_id)?;
        let watched = album::watched(video_id, &response);
        let mut page = CatalogPage {
            id: format!("track-album:{video_id}"),
            title: String::new(),
            subtitle: String::new(),
            shelves: Vec::new(),
            tracks: Vec::new(),
            thumbnail: None,
            next_cursor: None,
            truncated: false,
            all_tracks_id: None,
            artist: None,
        };
        let Some(album::Watched {
            mut item,
            official_video,
        }) = watched
        else {
            return Ok(page);
        };
        if item.album_id.is_none() && official_video {
            if let Some(query) = album::query(&item) {
                let found = parse::search_page(&query, &self.client.search(&query, "songs")?);
                let songs = found.shelves.iter().flat_map(|shelf| &shelf.items);
                if let Some(song) = album::audio_version(&item, songs) {
                    item.album.clone_from(&song.album);
                    item.album_id.clone_from(&song.album_id);
                }
            }
        }
        if item.album_id.is_some() {
            page.tracks.push(item);
        }
        Ok(page)
    }

    pub fn artist(&self, browse_id: &str) -> Result<CatalogPage, CatalogError> {
        // Library Artists links to the account's saved tracks (MPLA + channel ID).
        // The anonymous endpoint and inherited track links need the public channel.
        let browse_id = browse_id
            .strip_prefix("MPLA")
            .filter(|id| id.starts_with("UC") && id.len() > 2)
            .unwrap_or(browse_id);
        let response = self.client.browse(browse_id)?;
        let page = parse::artist_page(browse_id, &response);
        if page.tracks.is_empty() && page.shelves.is_empty() {
            return Err(CatalogError::Empty);
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_resolve_to_the_documented_browse_ids() {
        assert_eq!(browse_id_for_route("home"), Some(HOME_BROWSE_ID));
        assert_eq!(browse_id_for_route("charts"), Some(CHARTS_BROWSE_ID));
        assert_eq!(browse_id_for_route("moodsAndGenres"), Some(MOODS_BROWSE_ID));
        assert_eq!(browse_id_for_route("search"), None);
    }

    #[test]
    fn only_the_tabs_that_are_lists_of_rows_continue() {
        assert!(search_continues("songs"));
        assert!(search_continues("videos"));
        for filter in ["all", "", "albums", "artists", "playlists"] {
            assert!(!search_continues(filter), "{filter} should not continue");
        }
        assert_eq!(browse_id_for_route("library"), None);
    }

    #[test]
    fn playlist_browse_prefix_is_applied_once() {
        assert_eq!(playlist_browse_id("PL123"), "VLPL123");
        assert_eq!(playlist_browse_id("VLPL123"), "VLPL123");
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(CatalogError::Empty.code(), "catalogEmpty");
        assert_eq!(CatalogError::Upstream(503).code(), "catalogUpstreamError");
        assert_eq!(
            CatalogError::Network("boom".into()).code(),
            "catalogUnavailable"
        );
    }

    // The facade, end to end over a loopback server: what it asks for, and what it refuses to
    // call a page.

    use crate::test_server::{Reply, TestServer};
    use serde_json::{json, Value};

    fn catalog(server: &TestServer) -> Catalog {
        Catalog::with_client(InnertubeClient::with_origin(&server.origin))
    }

    /// A client pointed at a port nothing listens on: any request it makes fails as a network
    /// error, so an `InvalidRequest` proves the request was refused before any I/O.
    ///
    /// Port 1 is outside the range the system hands out. A free port asked for and released again
    /// could be given to another test's server, which then answered this client's request.
    fn offline_catalog() -> Catalog {
        Catalog::with_client(InnertubeClient::with_origin("http://127.0.0.1:1"))
    }

    fn flex(text: Value) -> Value {
        json!({"musicResponsiveListItemFlexColumnRenderer": {"text": text}})
    }

    fn row(title: &str, video_id: &str) -> Value {
        json!({"musicResponsiveListItemRenderer": {"flexColumns": [
            flex(json!({"runs": [{
                "text": title,
                "navigationEndpoint": {"watchEndpoint": {"videoId": video_id}}
            }]})),
            flex(json!({"runs": [{"text": "Song"}, {"text": " • "}, {"text": "Signal Fires"}]}))
        ]}})
    }

    fn queue_row(video_id: &str, title: &str) -> Value {
        json!({"playlistPanelVideoRenderer": {
            "videoId": video_id,
            "title": {"runs": [{"text": title}]},
            "longBylineText": {"runs": [{"text": "Signal Fires"}]},
            "lengthText": {"runs": [{"text": "3:42"}]}
        }})
    }

    #[test]
    fn a_videos_album_is_its_audio_versions() {
        let linked = |text: &str, id: &str, page_type: &str| {
            json!({"text": text, "navigationEndpoint": {"browseEndpoint": {
                "browseId": id,
                "browseEndpointContextSupportedConfigs": {
                    "browseEndpointContextMusicConfig": {"pageType": page_type}
                }
            }}})
        };
        let artist = || linked("Night Windows", "UCnight", "MUSIC_PAGE_TYPE_ARTIST");
        let watch = json!({"playlistPanelVideoRenderer": {
            "videoId": "videoid",
            "title": {"runs": [{"text": "Signal Fires (Official Video)"}]},
            "longBylineText": {"runs": [artist()]},
            "navigationEndpoint": {"watchEndpoint": {"watchEndpointMusicSupportedConfigs": {
                "watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_OMV"}
            }}}
        }});
        let songs = json!({"musicShelfRenderer": {
            "title": {"runs": [{"text": "Songs"}]},
            "contents": [{"musicResponsiveListItemRenderer": {"flexColumns": [
                flex(json!({"runs": [{
                    "text": "Signal Fires",
                    "navigationEndpoint": {"watchEndpoint": {"videoId": "audioid"}}
                }]})),
                flex(json!({"runs": [
                    artist(),
                    {"text": " • "},
                    linked("First Light", "MPREb_first", "MUSIC_PAGE_TYPE_ALBUM")
                ]}))
            ]}}]
        }});
        let server = TestServer::start(vec![Reply::ok(watch), Reply::ok(songs)]);
        let page = catalog(&server).track_album("videoid").unwrap();

        assert_eq!(page.tracks[0].id, "videoid");
        assert_eq!(page.tracks[0].album.as_deref(), Some("First Light"));
        assert_eq!(page.tracks[0].album_id.as_deref(), Some("MPREb_first"));
        assert_eq!(server.finish().len(), 2);
    }

    #[test]
    fn a_fan_upload_is_on_no_album_and_none_is_searched_for() {
        let server = TestServer::start(vec![Reply::ok(queue_row("videoid", "Lobby music"))]);
        let page = catalog(&server).track_album("videoid").unwrap();

        assert!(page.tracks.is_empty());
        assert_eq!(server.finish().len(), 1);
    }

    #[test]
    fn an_unknown_route_is_refused_before_any_request() {
        let error = offline_catalog()
            .browse_route("library", "Library")
            .unwrap_err();
        assert!(
            matches!(error, CatalogError::InvalidRequest(_)),
            "{error:?}"
        );
    }

    #[test]
    fn a_malformed_category_id_is_refused_before_any_request() {
        let error = offline_catalog().category("no-separator").unwrap_err();
        assert!(
            matches!(error, CatalogError::InvalidRequest(_)),
            "{error:?}"
        );
    }

    #[test]
    fn an_unreachable_upstream_is_a_network_error_the_shell_can_retry() {
        let error = offline_catalog().album("MPREalbum").unwrap_err();
        assert!(matches!(error, CatalogError::Network(_)), "{error:?}");
        assert_eq!(error.code(), "catalogUnavailable");
    }

    #[test]
    fn an_album_is_browsed_by_its_id_and_keeps_only_playable_rows() {
        let server = TestServer::start(vec![Reply::ok(json!({
            "header": {"musicResponsiveHeaderRenderer": {"title": {"runs": [{"text": "Night Windows"}]}}},
            "contents": [row("Afterglow", "abcdefghijk")]
        }))]);
        let page = catalog(&server).album("MPREalbum").unwrap();
        assert_eq!(page.title, "Night Windows");
        assert_eq!(page.tracks.len(), 1);
        let sent = server.finish();
        assert_eq!(sent.len(), 1);
        assert!(sent[0]
            .request_line
            .starts_with("POST /youtubei/v1/browse?prettyPrint=false"));
        assert_eq!(sent[0].json()["browseId"], "MPREalbum");
    }

    #[test]
    fn an_album_with_no_playable_rows_is_empty_not_a_blank_page() {
        let server = TestServer::start(vec![Reply::ok(json!({"contents": []}))]);
        let error = catalog(&server).album("MPREalbum").unwrap_err();
        assert!(matches!(error, CatalogError::Empty), "{error:?}");
        server.finish();
    }

    #[test]
    fn a_playlist_is_browsed_with_the_vl_prefix_and_keeps_it_as_its_id() {
        let server = TestServer::start(vec![Reply::ok(json!({
            "contents": [row("Afterglow", "abcdefghijk")]
        }))]);
        let page = catalog(&server).playlist("PLmix").unwrap();
        assert_eq!(page.id, "VLPLmix");
        assert_eq!(server.finish()[0].json()["browseId"], "VLPLmix");
    }

    #[test]
    fn a_radio_asks_for_the_seeds_station_and_leaves_the_seed_out() {
        let server = TestServer::start(vec![Reply::ok(json!({"contents": [
            queue_row("seedvideoid", "The seed"),
            queue_row("nextvideoid", "The next one")
        ]}))]);
        let page = catalog(&server).radio("seedvideoid").unwrap();
        assert_eq!(
            page.tracks
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["nextvideoid"]
        );
        let body = server.finish()[0].json();
        assert_eq!(body["videoId"], "seedvideoid");
        assert_eq!(body["playlistId"], "RDAMVMseedvideoid");
        assert_eq!(body["isAudioOnly"], true);
    }

    #[test]
    fn a_radio_of_only_its_seed_is_empty() {
        let server = TestServer::start(vec![Reply::ok(
            json!({"contents": [queue_row("seedvideoid", "Seed")]}),
        )]);
        let error = catalog(&server).radio("seedvideoid").unwrap_err();
        assert!(matches!(error, CatalogError::Empty), "{error:?}");
        server.finish();
    }

    #[test]
    fn a_card_tab_drops_its_continuation_and_a_row_tab_keeps_it() {
        let response = json!({
            "contents": [row("Afterglow", "abcdefghijk")],
            "continuations": [{"nextContinuationData": {"continuation": "more"}}]
        });
        let server = TestServer::start(vec![Reply::ok(response.clone()), Reply::ok(response)]);
        let catalog = catalog(&server);
        let albums = catalog.search("signal", "albums").unwrap();
        assert_eq!(
            albums.next_cursor, None,
            "a tab of cards is never continued"
        );
        let songs = catalog.search("signal", "songs").unwrap();
        assert!(
            songs.next_cursor.is_some(),
            "the songs tab is a list that continues"
        );
        let sent = server.finish();
        assert_eq!(sent[0].json()["query"], "signal");
        assert!(
            sent[0].json()["params"].is_string(),
            "a filtered search sends its params"
        );
    }

    #[test]
    fn a_search_with_nothing_usable_is_empty() {
        let server = TestServer::start(vec![Reply::ok(json!({"contents": []}))]);
        let error = catalog(&server).search("zzzz", "all").unwrap_err();
        assert!(matches!(error, CatalogError::Empty), "{error:?}");
        assert!(
            server.finish()[0].json().get("params").is_none(),
            "All sends no filter"
        );
    }

    #[test]
    fn a_category_is_browsed_with_its_params_and_titled_from_its_header() {
        let id = format!(
            "FEmusic_moods_and_genres_category{}ggMPOg1uX1",
            parse::CATEGORY_SEPARATOR
        );
        let server = TestServer::start(vec![Reply::ok(json!({
            "header": {"musicHeaderRenderer": {"title": {"runs": [{"text": "Chill"}]}}},
            "contents": [{"musicShelfRenderer": {
                "title": {"runs": [{"text": "Songs"}]},
                "contents": [row("Afterglow", "abcdefghijk")]
            }}]
        }))]);
        let page = catalog(&server).category(&id).unwrap();
        assert_eq!(page.id, id, "the page keeps the id it was asked for");
        assert_eq!(page.title, "Chill");
        let body = server.finish()[0].json();
        assert_eq!(body["browseId"], "FEmusic_moods_and_genres_category");
        assert_eq!(body["params"], "ggMPOg1uX1");
    }

    #[test]
    fn a_route_is_browsed_by_its_browse_id() {
        let server = TestServer::start(vec![Reply::ok(
            json!({"contents": [{"musicShelfRenderer": {
                "title": {"runs": [{"text": "Quick picks"}]},
                "contents": [row("Afterglow", "abcdefghijk")]
            }}]}),
        )]);
        let page = catalog(&server).browse_route("charts", "Charts").unwrap();
        assert!(!page.shelves.is_empty());
        assert_eq!(server.finish()[0].json()["browseId"], CHARTS_BROWSE_ID);
    }

    #[test]
    fn library_artists_open_the_public_channel_without_rewriting_other_ids() {
        for (input, expected) in [
            ("MPLAUCartist", "UCartist"),
            ("UCartist", "UCartist"),
            ("MPLAother", "MPLAother"),
        ] {
            let server = TestServer::start(vec![Reply::ok(json!({
                "contents": [row("Afterglow", "abcdefghijk")]
            }))]);
            let page = catalog(&server).artist(input).unwrap();
            assert_eq!(server.finish()[0].json()["browseId"], expected);
            assert_eq!(page.id, expected);
        }
    }

    #[test]
    fn continuations_and_artists_with_nothing_usable_are_empty() {
        let server = TestServer::start(vec![
            Reply::ok(json!({})),
            Reply::ok(json!({})),
            Reply::ok(json!({})),
            Reply::ok(json!({})),
            Reply::ok(json!({})),
        ]);
        let catalog = catalog(&server);
        for result in [
            catalog.search_continuation("token", "songs", "Songs"),
            catalog.browse_continuation("token"),
            catalog.radio_continuation("seedvideoid", "token"),
            catalog.artist("UCartist"),
            catalog.browse_route("home", "Home"),
        ] {
            assert!(matches!(result, Err(CatalogError::Empty)), "{result:?}");
        }
        assert_eq!(server.finish().len(), 5);
    }

    #[test]
    fn a_radio_continuation_keeps_its_seed_out_and_its_cursor() {
        let server = TestServer::start(vec![Reply::ok(json!({"playlistPanelRenderer": {
            "contents": [queue_row("seedvideoid", "Seed"), queue_row("nextvideoid", "Next")],
            "continuations": [{"nextRadioContinuationData": {"continuation": "more"}}]
        }}))]);
        let page = catalog(&server)
            .radio_continuation("seedvideoid", "token")
            .unwrap();
        assert_eq!(page.tracks.len(), 1);
        assert_eq!(page.next_cursor.as_deref(), Some("more"));
        assert_eq!(server.finish()[0].json()["continuation"], "token");
    }
}
