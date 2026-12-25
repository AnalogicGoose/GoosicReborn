# Music, closer.

The film is a silent editorial commercial for Goosic, composed from genuine
macOS release-archive interface stills and the original Goosic app icon. The
camera travel, perspective, title masks, moving light ribbons and transitions
are new motion graphics; they are not recordings of the app's behavior.
No Windows/Linux UI or unreleased stable functionality is fabricated.

## Authentic image sources

All stills come from files already present in the repository. Their original
Git blobs were verified against the tagged stable-release image sources. The
coordinates below are source pixels in the 1800 × 1110 JPEGs, measured from the
top-left corner. The HTML embeds only the flattened safe derivatives, not the
original full screenshots.

| Included detail | Repository source and Git blob | Crop (x, y, width, height) |
| --- | --- | --- |
| Artist page and floating bar | [v0.4.8 macOS artist screenshot](https://github.com/AnalogicGoose/GoosicReborn/blob/v0.4.8/assets/screenshots/macos-artist.jpg), `13e533f09df19941d89a63298f82b80d75ee0343` | (284, 406, 1452, 611), media thumbnails flattened to opaque neutral masks |
| Navigation excerpt | Same v0.4.8 screenshot | (64, 43, 220, 508); cropped before the personal playlists and account areas |
| Artist control detail | Same v0.4.8 screenshot | (714, 406, 590, 284), the verified archive crop used in the previous showcase |
| Full-player transport | [v0.4.7 macOS player screenshot](https://github.com/AnalogicGoose/GoosicReborn/blob/v0.4.7/assets/screenshots/macos-player.jpg), `4de17638f0e4c743ec1b66f91a30a5897990a4fe` | (251, 652, 571, 235), below the cover art and left of the lyrics |
| Floating playback bar | Same v0.4.8 artist screenshot, cropped from the flattened derivative | (588, 939, 846, 76); thumbnail redaction retained |
| Identity | [Goosic logo](../logo.png), `e3682f6fd15fb5f4a8c37651d2ef8cfafe00b741` | Same icon, resampled to 512 × 512 for display |

The wide crop excludes the private sidebar, upper portrait and account area.
All album thumbnails in the wide crop and floating bar have opaque flattened
masks at the original source rectangles (350, 700)–(405, 754),
(350, 761)–(405, 814), (350, 821)–(405, 875), (350, 882)–(405, 935),
(350, 941)–(405, 994), and (809, 948)–(856, 994). The source does not
contain the original thumbnail pixels at these locations. Song and artist
names remain genuine static UI metadata; there are no lyrics, recordings, or
external artwork requests. The image label identifies the archive and the
omitted media.

## Animation

The [self-contained HTML source](desktop-film.html) includes only the safe
image crops, original animation code, and local regular/bold Inter font
subsets under the SIL Open Font License 1.1 (license retained in the file).
It runs without network or audio, with a 1920 × 1080 design canvas, custom
easing, perspective sampling, masked text, match cuts and a reduced-motion
still. The video master is 1920 × 1080 at 60 fps, exactly 20.000 seconds;
the README uses a 960 × 540 WebP sampled at 20 fps with long frame durations for
settled scenes (196 decoded frames, exactly 20 seconds, 2.44 MB). Independent
keyframes protect the soft gradient and real UI detail from temporal artifacts.

The film labels current release availability separately: macOS and Windows
stable, Linux experimental. The archive labels describe the imagery used,
not an update to the stable or experimental release versions. The earlier
preview assets remain in the repository.
