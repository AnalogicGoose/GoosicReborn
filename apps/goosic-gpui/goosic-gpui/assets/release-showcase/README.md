# Pictures of stable releases

The Changelog opens each stable release with one of these. They are bundled, so nothing is fetched
to show them. Each is 1500 pixels wide, and the page carries its edges on and takes its colours.

| Releases | Picture | How it was made |
| --- | --- | --- |
| 0.1.0 to 0.4.6 | `app-icon.jpg` | The Goosic icon (`assets/logo.png`) over a gradient of its own blue. There are no screenshots of these releases, and the page says so. |
| 0.4.7 | `mac-full-player.jpg` | The Mac app built from the tag `v0.4.7`, with its full player open. |
| 0.4.8 | `mac-mini-player.jpg` | The Mac app built from the tag `v0.4.8`, with its mini player over a drawn wallpaper. |
| 0.4.9 | `mac-christmas.jpg` | The Mac download of 0.4.9 as published, with its Christmas greeting open, cut to the scene. |

All three screenshots are the real app. For the first two it was built from its tag with one change: its UI test fixture
(`GOOSIC_UI_FIXTURE`) held a song made up for the picture, "Slow Tide" by The Harbor Lights. The
cover and the wallpaper were drawn for it too. No account, listener, real song, cover or lyric is in
them, and none may be in a later one.

Colours and betas: a beta has no picture, and takes the icon's colours.

## Adding the next stable release

Without an entry here a release shows its own notes over the icon's colours, and never another
release's picture. To give it one, capture the app from that release's own tag showing the first
change its notes describe, at about 2.3 times as wide as it is tall. Keep the subject in the middle
and the foot calm, because the words begin there. Add the file here and an entry with its size and a
caption to `src/whats_new/showcase/catalog.rs`, whose tests check both.
