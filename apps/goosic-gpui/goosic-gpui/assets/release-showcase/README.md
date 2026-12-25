# Stable release showcase media

These are small, offline crops of Goosic itself, not reconstructed UI. The account
sidebar, playlist names, lyrics, album covers and source metadata are not part of
the crops. No network, Git checkout, image editor, or gallery service is needed
to build or run the application.

| Gallery versions | Media and exact source | Production derivative |
| --- | --- | --- |
| 0.1.0–0.4.6 (bundled final releases only) | The default Goosic icon, present at each listed tag as `apps/goosic-swift/Sources/GoosicSwift/Resources/AppIcons/Icon-iOS-Default-1024@1x.png` (Git blob `e3682f6fd15fb5f4a8c37651d2ef8cfafe00b741`, identical to the later `assets/logo.png`). The archive has no product screenshots for these releases. This is identity artwork, not a screenshot or a promise that every shell shipped this icon. | `archive-icon.png`, scaled from 1024² to 256², with transparency. |
| 0.4.7 | [Tagged Mac full-player screenshot](https://github.com/AnalogicGoose/GoosicReborn/blob/v0.4.7/assets/screenshots/macos-player.jpg), blob `4de17638f0e4c743ec1b66f91a30a5897990a4fe`. Its release notes document the cover-coloured background and clear controls. | `macos-transport.png`, crop 571×235 at (251,652). |
| 0.4.8 | [Tagged Mac artist-page screenshot](https://github.com/AnalogicGoose/GoosicReborn/blob/v0.4.8/assets/screenshots/macos-artist.jpg), blob `13e533f09df19941d89a63298f82b80d75ee0343`. This is the same capture in the 0.4.7 and 0.4.8 guides. It shows the existing artist view, not the new mini player or a new GPUI capture. | `macos-artist-controls.png`, crop 590×284 at (714,406). |

Coordinates are in pixels from the top left of the 1800×1110 JPEGs. Both screenshot crops are
unaltered in scale and composition. They are stored as metadata-stripped, non-animated PNGs.
The original project copyright notice is preserved in [THIRD_PARTY_NOTICES.md](../../../../../THIRD_PARTY_NOTICES.md).

## Adding the next stable release

1. Publish the normal `docs/RELEASE_<version>.md` through the established process. Without
   extra metadata the next final will display its own notes without an image; it never borrows
   another release's screenshot. Experimental/RC/alpha/beta entries never become showcases.
2. Prefer a clean, native screenshot from the exact release. Use an approved, offline product
   demo with no personal account data, third-party cover artwork or lyrics. Label the actual
   platform and what the image shows. If no image can be verified, leave it unset.
3. Add the small static file here and a version entry to `src/whats_new/showcase/catalog.rs`;
   keep the privacy/provenance record and dimension/size tests current. Reuse a lazy source
   only when the underlying picture is genuinely identical. Do not add runtime URLs, image
   Markdown expansion, or dependencies to fetch pictures at launch.

To reproduce the existing crops with ImageMagick, run from this directory against the original
blobs (not arbitrary future replacements):

```sh
git cat-file blob 4de17638f0e4c743ec1b66f91a30a5897990a4fe | magick jpg:- -crop 571x235+251+652 +repage -strip -define png:exclude-chunks=all PNG24:macos-transport.png
git cat-file blob 13e533f09df19941d89a63298f82b80d75ee0343 | magick jpg:- -crop 590x284+714+406 +repage -strip -define png:exclude-chunks=all PNG24:macos-artist-controls.png
git cat-file blob e3682f6fd15fb5f4a8c37651d2ef8cfafe00b741 | magick png:- -resize 256x256 -depth 8 -strip -define png:exclude-chunks=all PNG32:archive-icon.png
```
