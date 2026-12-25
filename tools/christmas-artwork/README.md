# The Christmas greeting's picture

The bough and its three baubles on Goosic's Christmas greeting are drawn by `render.rs`, a small path
tracer that uses nothing but Rust's standard library. The scene is described in that file, down to the
last needle, so the picture is original: no photograph, model, texture or other person's artwork is in
it. The blue bauble carries the play mark of Goosic's own icon.

The app needs three files, in `apps/goosic-gpui/goosic-gpui/assets/christmas`: the colours, a mask for
what is transparent, and where the bulbs are, which the app makes glow. The colours and the mask are
apart because a JPEG has no transparency and a PNG of this many needles would be ten times the size.
From the repository's root, on a Mac, whose `sips` makes the JPEGs:

```sh
out=$(mktemp -d)
to=apps/goosic-gpui/goosic-gpui/assets/christmas
rustc -O --edition 2021 -C target-cpu=native -o "$out/render" tools/christmas-artwork/render.rs
"$out/render" 2400 900 "$out" > "$out/bulbs.txt"
sips -s format jpeg -s formatOptions 82 "$out/colour.png" --out "$to/colour.jpg"
sips -s format jpeg -s formatOptions 80 "$out/mask.png" --out "$to/mask.jpg"
{ echo "["; sed 's/^/    /' "$out/bulbs.txt"; echo "]"; } > "$to/bulbs.in"
```

The two numbers are the picture's width and how many rays make each pixel. `800 48` takes seconds and
is enough to judge a change to the scene; the numbers above take some minutes and leave no grain. The
app checks the picture's shape against `WIDE` in `src/christmas.rs`, so change both together.
