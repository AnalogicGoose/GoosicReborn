//! The card as a picture: an opaque PNG of the names the listener saw, never a URL, cover or
//! account field.
//!
//! It is set like a sleeve and like the full player's lyrics: large white words, low on a soft
//! field of colour, with nothing between them. The colours come from the labels themselves, so
//! the same picks always make the same card.
use crate::fonts::PosterFonts;
use goosic_shell_support::taste_card::Line;
use gpui::{
    point, size, Bounds, DevicePixels, Pixels, RenderImage, SvgRenderer, SvgSize, SvgTextFont,
};
use image::{
    codecs::png::PngEncoder, ExtendedColorType, Frame, GrayImage, ImageEncoder, RgbaImage,
};
use std::{
    fmt::Write as _,
    io::Write as _,
    path::Path,
    sync::{Arc, LazyLock},
};
use unicode_segmentation::UnicodeSegmentation;

/// Four by five, the tallest picture that phones and social pages show whole.
pub(super) const WIDTH: u32 = 1080;
pub(super) const HEIGHT: u32 = 1350;
pub(super) const MARGIN: f32 = 88.;
const FAMILY: &str = "IBM Plex Sans, sans-serif";
/// The largest that fits is used, so one pick fills the card and eight long ones still fit whole.
const SIZES: [f32; 14] = [
    104., 92., 82., 74., 66., 59., 52., 46., 41., 36., 32., 28., 24., 21.,
];
/// From here down a word wider than the card is broken; above, the words get smaller instead.
const BREAKS_WORDS_FROM: f32 = 46.;
const LINE: f32 = 1.14;
/// Whose song it is, under its title: this part of the title's size, and never too small to read.
const BY: f32 = 0.52;
const BY_LEAST: f32 = 20.;
const BETWEEN: f32 = 0.42;
/// How large the words at the head and the foot are.
const ENDS: f32 = 34.;
/// The room for the picks: under the mark, and over the foot with a line for the card's name.
const PICKS_TOP: f32 = 190.;
const PICKS_BOTTOM: f32 = HEIGHT as f32 - 160.;

/// Sleeve colours in their order round the wheel, each deep enough that white is at least 4.5 to 1 on it, and so on any mix of
/// them. They are content, as artwork is, and not a colour of Goosic's own.
const COLOURS: [[u8; 3]; 10] = [
    [0xA6, 0x2B, 0x3A],
    [0xA3, 0x47, 0x1C],
    [0x86, 0x62, 0x14],
    [0x4F, 0x6E, 0x2C],
    [0x1F, 0x6E, 0x56],
    [0x15, 0x68, 0x7E],
    [0x2B, 0x5C, 0xA6],
    [0x5B, 0x4B, 0xA8],
    [0x86, 0x3A, 0x86],
    [0xA4, 0x31, 0x62],
];
/// Where each colour after the ground lies, and how far it reaches.
const PLACES: [(f32, f32, f32); 3] = [
    (1010., 160., 900.),
    (60., 1240., 860.),
    (1060., 1190., 760.),
];

/// GPUI's own renderer draws only a regular weight, and on each system from another family. The
/// card has its own faces, so that it is the same picture on macOS, Windows and Linux.
static RENDERER: LazyLock<SvgRenderer> = LazyLock::new(|| SvgRenderer::new(Arc::new(PosterFonts)));

/// How many pixels the moving colours are made of, across and down. They are so soft that the
/// screen fills in the rest.
const FIELD: (usize, usize) = (64, 80);
/// The steps that a colour fades out in, the same in the picture as on the moving card.
const FADES: usize = 8;

/// A colour as it is drawn, each part from 0 to 255.
pub(super) type Paint = [f32; 3];

/// The colours of a moving card: what they are, how far they have opened over the empty sheet
/// from 0 to 1, and how far each over the ground is from its place and its reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scene {
    pub(super) paints: [Paint; 4],
    pub(super) open: f32,
    pub(super) sway: [(f32, f32, f32); 3],
}

/// One pick's words, or the words at the head or the foot, on nothing. Its measures are the
/// card's own, whatever size it is shown at.
pub(super) struct Strip {
    pub(super) image: Arc<RenderImage>,
    /// Where the words begin, and the corner of the strip they are cut on.
    pub(super) top: f32,
    pub(super) cut: f32,
    pub(super) left: f32,
    pub(super) width: f32,
    pub(super) height: f32,
    /// How large the words are set, and how they break into lines.
    pub(super) font: f32,
    pub(super) lines: Vec<String>,
}

pub(super) struct Poster {
    /// The card taken apart for the screen, to be moved: the head, each pick and the foot.
    pub(super) strips: Vec<Strip>,
    /// The PNG's own pixels, made smaller for the screen.
    pub(super) preview: Arc<RenderImage>,
    pub(super) png: Arc<[u8]>,
    pub(super) alt: String,
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn by_size(size: f32) -> f32 {
    (size * BY).max(BY_LEAST)
}

/// The colour a label brings, the same every time and on every system.
fn colour(label: &str) -> usize {
    let hash = label.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % COLOURS.len() as u64) as usize
}

/// The ground, which is the first pick's, and the three colours over it. The next picks choose
/// those from the ground's neighbours on the wheel, so that a card is of one mood and never a
/// rainbow, and no colour comes twice.
fn palette(labels: &[Line]) -> [usize; 4] {
    let ground = labels.first().map_or(0, |line| colour(&line.label));
    let mut near = vec![1, COLOURS.len() - 1, 2, COLOURS.len() - 2, 3];
    let mut next = |place: usize| {
        let at = labels.get(place).map_or(0, |line| colour(&line.label));
        (ground + near.remove(at % near.len())) % COLOURS.len()
    };
    [ground, next(1), next(2), next(3)]
}

/// A label's words with their widths at a size of one.
struct Words {
    space: f32,
    words: Vec<(String, f32)>,
}

impl Words {
    fn new(label: &str, measure: &impl Fn(&str) -> Option<f32>) -> Option<Self> {
        let wide = |text: &str| measure(text).filter(|w| w.is_finite() && *w >= 0.);
        let words = label
            .split_whitespace()
            .map(|word| Some((word.to_owned(), wide(word)?)))
            .collect::<Option<Vec<_>>>()?;
        // A space at the end of a line has no width, so it is what two letters lose without it.
        let space = (wide("n n")? - wide("nn")?).max(0.);
        (!words.is_empty()).then_some(Self { space, words })
    }

    /// The same number of lines, of more even lengths, so that no last word is left alone.
    fn balanced(
        &self,
        size: f32,
        available: f32,
        measure: &impl Fn(&str) -> Option<f32>,
    ) -> Option<Vec<String>> {
        let mut best = self.lines(size, available, measure)?;
        let widest = self.words.iter().map(|word| word.1).fold(0., f32::max) * size;
        for part in 1..=20 {
            let narrower = available * (1. - part as f32 * 0.025);
            if best.len() == 1 || widest > narrower {
                break;
            }
            let lines = self.lines(size, narrower, measure)?;
            if lines.len() > best.len() {
                break;
            }
            best = lines;
        }
        Some(best)
    }

    /// The lines at a `size`, or nothing when a word is wider than the card and may not break.
    fn lines(
        &self,
        size: f32,
        available: f32,
        measure: &impl Fn(&str) -> Option<f32>,
    ) -> Option<Vec<String>> {
        let room = available / size;
        let mut lines: Vec<(String, f32)> = Vec::new();
        for (word, width) in &self.words {
            if let Some((line, used)) = lines.last_mut() {
                if *used + self.space + width <= room {
                    line.push(' ');
                    line.push_str(word);
                    *used += self.space + width;
                    continue;
                }
            }
            if *width <= room {
                lines.push((word.clone(), *width));
                continue;
            }
            if size > BREAKS_WORDS_FROM {
                return None;
            }
            // Between whole characters as people see them, never inside one.
            let mut part = String::new();
            let mut used = 0.;
            for piece in word.graphemes(true) {
                let whole = format!("{part}{piece}");
                let width = measure(&whole).filter(|w| w.is_finite())?;
                if width > room && !part.is_empty() {
                    lines.push((std::mem::take(&mut part), used));
                    part = piece.to_owned();
                    used = measure(piece).filter(|w| w.is_finite())?;
                } else {
                    part = whole;
                    used = width;
                }
            }
            lines.push((part, used));
        }
        Some(lines.into_iter().map(|(line, _)| line).collect())
    }
}

/// A pick set at one size: its lines, and those of whose it is.
type Set = (Vec<String>, Vec<String>);

/// The card's colours and its words, each as SVG, and where every pick is.
struct Design {
    defs: String,
    field: String,
    words: String,
    font: f32,
    /// The first and last of each pick's height, and its lines.
    places: Vec<(f32, f32, Vec<String>)>,
}

impl Design {
    fn svg(&self) -> String {
        format!(
            r##"{SHEET}<defs>{}</defs>{}{}</svg>"##,
            self.defs, self.field, self.words
        )
    }

    fn words_alone(&self) -> String {
        format!("{SHEET}{}</svg>", self.words)
    }
}

/// How much of a colour is left at `part` of its reach. Eased at both ends: a straight ramp shows
/// where it starts and where it stops.
fn fade(step: usize) -> f32 {
    let part = step as f32 / FADES as f32;
    1. - part * part * (3. - 2. * part)
}

/// The colours of the card for these picks, the ground first.
pub(super) fn paints(labels: &[Line]) -> [Paint; 4] {
    palette(labels).map(|at| COLOURS[at].map(f32::from))
}

const SHEET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1080" height="1350" viewBox="0 0 1080 1350">"##;

/// Names appear only as escaped text nodes. All geometry, paint and asset references
/// are fixed constants. A long label wraps, and every label is shown whole.
fn design(labels: &[Line], measure: impl Fn(&str) -> Option<f32>) -> Option<Design> {
    if !(1..=8).contains(&labels.len()) {
        return None;
    }
    let available = (WIDTH as f32 - 2. * MARGIN) * 0.98;
    let words = labels
        .iter()
        .map(|line| {
            let by = match &line.by {
                Some(by) => Some(Words::new(by, &measure)?),
                None => None,
            };
            Some((Words::new(&line.label, &measure)?, by))
        })
        .collect::<Option<Vec<_>>>()?;
    let height = |size: f32, picks: &[Set]| {
        let lines: usize = picks.iter().map(|pick| pick.0.len()).sum();
        let by: usize = picks.iter().map(|pick| pick.1.len()).sum();
        size * (LINE * lines as f32 + BETWEEN * (picks.len() - 1) as f32)
            + by_size(size) * LINE * by as f32
    };
    let (font, picks) = SIZES.into_iter().find_map(|size| {
        let picks = words
            .iter()
            .map(|(label, by)| {
                let label = label.balanced(size, available, &measure)?;
                let by = match by {
                    Some(by) => by.balanced(by_size(size), available, &measure)?,
                    None => Vec::new(),
                };
                Some((label, by))
            })
            .collect::<Option<Vec<Set>>>()?;
        (height(size, &picks) <= PICKS_BOTTOM - PICKS_TOP).then_some((size, picks))
    })?;

    let hex = |at: usize| {
        let [r, g, b] = COLOURS[at];
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let [ground, over @ ..] = palette(labels);
    let mut defs = String::new();
    for (index, (at, (x, y, reach))) in over.into_iter().zip(PLACES).enumerate() {
        let paint = hex(at);
        let _ = write!(
            defs,
            r##"<radialGradient id="c{index}" gradientUnits="userSpaceOnUse" cx="{x}" cy="{y}" r="{reach}">"##
        );
        for step in 0..=FADES {
            let (part, left) = (step as f32 / FADES as f32, fade(step));
            let _ = write!(
                defs,
                r##"<stop offset="{part}" stop-color="{paint}" stop-opacity="{left:.4}"/>"##
            );
        }
        defs.push_str("</radialGradient>");
    }
    let mut field = format!(
        r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="{}"/>"##,
        hex(ground)
    );
    for index in 0..over.len() {
        let _ = write!(
            field,
            r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#c{index})"/>"##
        );
    }
    // Goosic's play mark and name at the head, the card's own name at its foot.
    let foot = HEIGHT as f32 - MARGIN;
    let mut svg = format!(
        r##"<g fill="#fff" font-family="{FAMILY}"><path d="M92 92v32l28-16z" stroke="#fff" stroke-width="8" stroke-linejoin="round"/><text x="140" y="120" font-size="{ENDS}" font-weight="700">Goosic</text><text x="{MARGIN}" y="{foot}" font-size="{ENDS}" font-weight="500">My Taste Card</text>"##
    );
    let mut y = PICKS_BOTTOM - height(font, &picks);
    let mut places = Vec::new();
    for (label, by) in picks {
        let top = y;
        let mut words = Vec::new();
        for (lines, size, weight) in [(label, font, 700), (by, by_size(font), 500)] {
            for line in lines {
                // The line's own box, with the letters set in its middle.
                let _ = write!(
                    svg,
                    r##"<text x="{MARGIN}" y="{:.1}" font-size="{size}" font-weight="{weight}">{}</text>"##,
                    y + size * 0.92,
                    escape(&line)
                );
                y += size * LINE;
                words.push(line);
            }
        }
        places.push((top, y, words));
        y += font * BETWEEN;
    }
    svg.push_str("</g>");
    Some(Design {
        defs,
        field,
        words: svg,
        font,
        places,
    })
}

fn spoken(line: &Line) -> String {
    match &line.by {
        Some(by) => format!("{}, {by}", line.label),
        None => line.label.clone(),
    }
}

/// Draws the card, and its preview `across` device pixels wide. The words are drawn once more by
/// themselves when it `moves`.
pub(super) fn render(labels: &[Line], across: u32, moves: bool) -> Option<Poster> {
    const MEASURED_AT: f32 = 100.;
    let renderer = &*RENDERER;
    let font = SvgTextFont {
        family: FAMILY,
        size: MEASURED_AT,
        weight: "700",
        style: "normal",
    };
    let design = design(labels, |text| {
        let width = renderer.measure_text_width(text, &font).ok()?;
        Some(width / MEASURED_AT)
    })?;
    let whole = SvgSize::ExactSize(size(
        DevicePixels(WIDTH as i32),
        DevicePixels(HEIGHT as i32),
    ));
    let draw = |svg: String| {
        let tree = renderer.parse_svg(svg.as_bytes()).ok()?;
        renderer.render_parsed(&tree, whole).ok()
    };
    let frame = draw(design.svg())?;
    // The entire canvas is opaque. The PNG is these pixels as RGB, and the preview is the same
    // pixels again, made smaller; no embedded text, external graphics, EXIF, profile or
    // identifying fields.
    let bgra = frame.as_bytes(0)?;
    if bgra.len() != WIDTH as usize * HEIGHT as usize * 4 {
        return None;
    }
    let rgb = bgra
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect::<Vec<_>>();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, WIDTH, HEIGHT, ExtendedColorType::Rgb8)
        .ok()?;
    let strips = match moves.then(|| draw(design.words_alone())).flatten() {
        Some(words) => strips(words.as_bytes(0)?, &design, across)?,
        None => Vec::new(),
    };
    Some(Poster {
        strips,
        preview: preview(bgra, across)?,
        png: png.into(),
        alt: format!(
            "Taste Card image: {}",
            labels.iter().map(spoken).collect::<Vec<_>>().join("; ")
        ),
    })
}

/// Drawn at the size it is shown. GPUI samples a picture once a pixel, so letters from one three
/// times too large would come out ragged. The channels stay in GPUI's order.
fn preview(bgra: &[u8], across: u32) -> Option<Arc<RenderImage>> {
    let across = across.clamp(1, WIDTH);
    let whole = RgbaImage::from_raw(WIDTH, HEIGHT, bgra.to_vec())?;
    let filter = image::imageops::FilterType::Triangle;
    let small = image::imageops::resize(&whole, across, across * HEIGHT / WIDTH, filter);
    Some(Arc::new(RenderImage::new([Frame::new(small)])))
}

/// The words alone, made as small as the preview is and cut between the picks. They are white all
/// over and only as opaque as the letters are, so that on the card's colours they come out as the
/// preview has them.
fn strips(bgra: &[u8], design: &Design, across: u32) -> Option<Vec<Strip>> {
    let across = across.clamp(1, WIDTH);
    let letters: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[3])
        .collect();
    let letters = GrayImage::from_raw(WIDTH, HEIGHT, letters)?;
    let filter = image::imageops::FilterType::Triangle;
    let down = across * HEIGHT / WIDTH;
    let small = image::imageops::resize(&letters, across, down, filter);

    // Half the space between two picks belongs to each.
    let margin = design.font * BETWEEN / 2.;
    let (first, last) = (design.places.first()?.0, design.places.last()?.1);
    let ends = |name: &str| (vec![name.to_owned()], ENDS);
    let mut cuts = vec![(0., 0., first - margin, ends("head"))];
    for (top, bottom, lines) in &design.places {
        let words = (lines.clone(), design.font);
        cuts.push((*top, top - margin, bottom + margin, words));
    }
    let foot = HEIGHT as f32;
    cuts.push((foot, last + margin, foot, ends("foot")));

    let unit = down as f32 / HEIGHT as f32;
    let row = |at: f32| ((at * unit).round() as u32).min(down);
    let strip = |(top, from, to, (lines, font)): (f32, f32, f32, (Vec<String>, f32))| {
        let (from, to) = (row(from), row(to));
        let used = |x: &u32| (from..to).any(|y| small.get_pixel(*x, y).0[0] > 0);
        let right = (0..across).rev().find(used).map_or(1, |x| x + 1);
        // Nothing lies round the letters: GPUI blends a picture's edge with whatever is beside it
        // in memory when it is drawn between two pixels.
        let picture = RgbaImage::from_fn(right + 2, to - from + 2, |x, y| {
            let inside = (1..=right).contains(&x) && (1..=to - from).contains(&y);
            let letter = inside.then(|| small.get_pixel(x - 1, y - 1 + from).0[0]);
            image::Rgba([255, 255, 255, letter.unwrap_or(0)])
        });
        Strip {
            top,
            cut: (from as f32 - 1.) / unit,
            left: -1. / unit,
            width: picture.width() as f32 / unit,
            height: picture.height() as f32 / unit,
            image: Arc::new(RenderImage::new([Frame::new(picture)])),
            font,
            lines,
        }
    };
    Some(cuts.into_iter().map(strip).collect())
}

/// Where a small picture lies for it to fill these bounds. Its outermost pixels would be blended
/// with whatever is beside them in memory, so they are outside.
pub(super) fn past(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let (x, y) = (
        bounds.size.width / FIELD.0 as f32,
        bounds.size.height / FIELD.1 as f32,
    );
    Bounds {
        origin: point(bounds.origin.x - x, bounds.origin.y - y),
        size: size(bounds.size.width + x * 2., bounds.size.height + y * 2.),
    }
}

/// A picture as small as the field, from the colour and the opacity at each place on the card.
fn soft(at: impl Fn(f32, f32) -> (Paint, f32)) -> Arc<RenderImage> {
    let (across, down) = FIELD;
    let picture = RgbaImage::from_fn(across as u32 + 2, down as u32 + 2, |x, y| {
        let place = |at: u32, of: u32, count: usize| (at as f32 - 0.5) * of as f32 / count as f32;
        let ([r, g, b], alpha) = at(place(x, WIDTH, across), place(y, HEIGHT, down));
        // In GPUI's order.
        image::Rgba([b, g, r, alpha * 255.].map(|part| part.round() as u8))
    });
    Arc::new(RenderImage::new([Frame::new(picture)]))
}

/// The card's colours while they move. At rest and wholly open they are the picture's own.
pub(super) fn field(scene: &Scene) -> Arc<RenderImage> {
    let fades: [f32; FADES + 1] = std::array::from_fn(fade);
    let [ground, over @ ..] = scene.paints;
    soft(|x, y| {
        let mut paint = ground;
        for ((colour, place), sway) in over.iter().zip(PLACES).zip(scene.sway) {
            let (across, down) = (x - place.0 - sway.0, y - place.1 - sway.1);
            let part = across.hypot(down) / (place.2 + sway.2) * FADES as f32;
            let step = part as usize;
            if step >= FADES {
                continue;
            }
            let left = fades[step] + (fades[step + 1] - fades[step]) * (part - step as f32);
            for (under, over) in paint.iter_mut().zip(colour) {
                *under += (over - *under) * left;
            }
        }
        (paint, opened(x, y, scene.open))
    })
}

/// How much of the colour there is at a place while it opens from among the words, its edge as
/// soft as the colours themselves.
fn opened(x: f32, y: f32, open: f32) -> f32 {
    const FROM: (f32, f32) = (300., 1000.);
    const EDGE: f32 = 900.;
    let furthest = (WIDTH as f32 - FROM.0).hypot(FROM.1);
    let away = (x - FROM.0).hypot(y - FROM.1);
    let part = ((open * (furthest + EDGE) - away) / EDGE).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// A soft light on its way over the empty sheet, `along` from 0, before it, to 1, past it.
pub(super) fn light(along: f32, strength: f32) -> Arc<RenderImage> {
    const HALF: f32 = 700.;
    // It leans, as light through a window does.
    let lean = |x: f32, y: f32| x * 0.86 + y * 0.5;
    let furthest = lean(WIDTH as f32, HEIGHT as f32);
    let middle = along * (furthest + 2. * HALF) - HALF;
    soft(|x, y| {
        let near = (1. - (lean(x, y) - middle).abs() / HALF).max(0.);
        ([255.; 3], strength * near * near * (3. - 2. * near))
    })
}

/// Publish whole or not at all, and never replace an existing file (including a symlink).
/// A filesystem without no-clobber hard-link publication refuses the export.
pub(super) fn save_new(path: &Path, png: &[u8]) -> Result<(), &'static str> {
    const FAILED: &str = "Couldn't save the image. Choose a new PNG file in a local folder.";
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("Choose a filename ending in .png.");
    }
    let stage = path.with_file_name(format!(".goosic-taste-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&stage).map_err(|_| FAILED)?;
    let written = file.write_all(png).and_then(|_| crate::files::sync(&file));
    drop(file);
    let result = written.and_then(|_| std::fs::hard_link(&stage, path));
    let cleanup = std::fs::remove_file(&stage);
    if cleanup.is_err() {
        return Err("Couldn't clean up the temporary PNG. Check the chosen folder.");
    }
    result.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "That file already exists. Choose a different name."
        } else {
            FAILED
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole card as SVG.
    fn design(labels: &[Line], measure: impl Fn(&str) -> Option<f32>) -> Option<String> {
        super::design(labels, measure).map(|design| design.svg())
    }

    /// Every character two thirds as wide as the letters are high.
    fn plain(text: &str) -> Option<f32> {
        Some(text.chars().count() as f32 * 0.66)
    }

    fn cards(labels: &[&str]) -> Vec<Line> {
        let line = |label: &&str| Line {
            label: (*label).to_owned(),
            by: None,
        };
        labels.iter().map(line).collect()
    }

    /// The words of each line, and how large they are.
    fn lines(svg: &str) -> Vec<(String, f32)> {
        svg.split("<text ")
            .skip(3)
            .map(|line| {
                let size = line.split("font-size=\"").nth(1).unwrap();
                let size = size.split('"').next().unwrap().parse().unwrap();
                let text = line.split('>').nth(1).unwrap();
                (text.split('<').next().unwrap().to_owned(), size)
            })
            .collect()
    }

    #[test]
    fn labels_are_only_ever_escaped_words() {
        let labels = cards(&["<image href='private'/> & friends", "Another"]);
        let svg = design(&labels, plain).unwrap();
        assert!(svg.contains("&lt;image"));
        assert!(svg.contains("href='private'/&gt;"));
        assert!(svg.contains("&amp;"));
        assert!(!svg.contains("<image"));
        assert!(!svg.contains("<script"));
        assert!(design(&[], plain).is_none());
        assert!(design(&cards(&["X"; 9]), plain).is_none());
        assert!(design(&labels, |_| Some(f32::NAN)).is_none());
    }

    #[test]
    fn every_label_is_shown_whole_and_inside_the_card() {
        let sentence =
            "A label as long as one may be, and it has quite a few words in it, eighty of it";
        let unbroken = "W".repeat(80);
        for labels in [
            cards(&["Hi"]),
            cards(&[sentence]),
            cards(&[&unbroken]),
            cards(&[sentence; 8]),
            cards(&[unbroken.as_str(); 8]),
        ] {
            // As wide as the widest letters are.
            let wide = |text: &str| Some(text.chars().count() as f32 * 0.93);
            let svg = design(&labels, wide).unwrap();
            let lines = lines(&svg);
            let squeezed = |text: &str| text.replace(' ', "");
            let whole: String = labels.iter().map(|line| line.label.as_str()).collect();
            let shown: String = lines.iter().map(|(text, _)| squeezed(text)).collect();
            assert_eq!(shown, squeezed(&whole));
            for (text, size) in lines {
                let end = MARGIN + wide(&text).unwrap() * size;
                assert!(end <= WIDTH as f32 - MARGIN, "{text}");
            }
            for y in svg.split(" y=\"").skip(1) {
                let y: f32 = y.split('"').next().unwrap().parse().unwrap();
                assert!((MARGIN..=HEIGHT as f32 - MARGIN).contains(&y));
            }
        }
    }

    #[test]
    fn fewer_picks_are_set_larger() {
        let size = |count| {
            lines(&design(&cards(&["Morning air by the lake"; 8][..count]), plain).unwrap())[0].1
        };
        assert_eq!(size(1), SIZES[0]);
        assert!(size(4) <= size(1));
        assert!(size(8) < size(4));
    }

    #[test]
    fn whose_song_it_is_stands_smaller_under_its_title_and_fits_with_eight() {
        let with = |label: &str, by: &str| Line {
            label: label.into(),
            by: Some(by.into()),
        };
        let shown = lines(&design(&[with("Morning air", "The Lake")], plain).unwrap());
        assert_eq!([&shown[0].0, &shown[1].0], ["Morning air", "The Lake"]);
        assert!(shown[1].1 < shown[0].1 * 0.6);
        let long = with(&"W".repeat(80), &"W".repeat(60));
        let svg = design(&vec![long; 8], |text| {
            Some(text.chars().count() as f32 * 0.93)
        });
        assert!(svg.is_some(), "eight of the longest still fit");
    }

    #[test]
    fn no_last_word_is_left_alone() {
        let svg = design(&cards(&["Morning air by the lake"]), |text| {
            Some(text.chars().count() as f32 * 0.5)
        })
        .unwrap();
        let shown: Vec<_> = lines(&svg).into_iter().map(|(text, _)| text).collect();
        assert_eq!(shown, ["Morning air", "by the lake"]);
    }

    #[test]
    fn a_word_breaks_between_whole_characters() {
        let label = "👩‍👩‍👧".repeat(26);
        let svg = design(&cards(&[&label]), |text| {
            Some(text.graphemes(true).count() as f32 * 1.4)
        })
        .unwrap();
        for (text, _) in lines(&svg) {
            assert_eq!(text.replace("👩‍👩‍👧", ""), "");
        }
    }

    #[test]
    fn white_words_can_be_read_on_every_colour_and_no_card_repeats_one() {
        let linear = |channel: u8| {
            let part = f32::from(channel) / 255.;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        for [r, g, b] in COLOURS {
            let light = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 4.5, "{r:02x}{g:02x}{b:02x} {contrast}");
        }
        for labels in [
            cards(&["One"]),
            cards(&["Same"; 8]),
            cards(&["A", "B", "C"]),
        ] {
            let mut chosen = palette(&labels).to_vec();
            assert_eq!(chosen, palette(&labels));
            chosen.sort_unstable();
            chosen.dedup();
            assert_eq!(chosen.len(), 4);
        }
    }

    #[test]
    fn the_preview_is_the_saved_picture() {
        let labels = cards(&["Morning air", "Luz del lago", "Night drive"]);
        // At the card's own size nothing is made smaller, so the two can be held side by side.
        let whole = render(&labels, WIDTH, false).unwrap();
        let image = image::load_from_memory_with_format(&whole.png, image::ImageFormat::Png)
            .unwrap()
            .into_rgb8();
        assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
        let pixels = whole.preview.as_bytes(0).unwrap();
        assert_eq!(image.pixels().count(), pixels.len() / 4);
        for (rgb, bgra) in image.pixels().zip(pixels.chunks_exact(4)) {
            assert_eq!(rgb.0, [bgra[2], bgra[1], bgra[0]]);
            assert_eq!(bgra[3], 255);
        }
        let shown = render(&labels, 264, false).unwrap();
        assert_eq!(shown.png, whole.png);
        let size = shown.preview.size(0);
        assert_eq!((size.width.0, size.height.0), (264, 330));
    }

    #[test]
    fn the_moving_card_comes_to_rest_as_the_preview() {
        let with = |label: &str, by: &str| Line {
            label: label.into(),
            by: Some(by.into()),
        };
        let labels = [
            with("Morning air", "The Lake"),
            with("Night drive", "Gypsy"),
        ];
        let poster = render(&labels, 264, true).unwrap();
        assert_eq!(poster.strips.len(), 4);
        let scene = Scene {
            paints: paints(&labels),
            open: 1.,
            sway: [(0., 0., 0.); 3],
        };
        let field = field(&scene);
        let small = RgbaImage::from_raw(66, 82, field.as_bytes(0).unwrap().to_vec()).unwrap();
        // As the screen draws it: the field stretched, and each strip where it was cut.
        let mut card = RgbaImage::from_fn(264, 330, |x, y| {
            let place = |at: u32| (at as f32 + 0.5) * 64. / 264. + 0.5;
            let (x, y) = (place(x), place(y));
            let at = |dx: u32, dy: u32| small.get_pixel(x as u32 + dx, y as u32 + dy).0;
            let mix = |a: f32, b: f32, part: f32| a + (b - a) * part;
            image::Rgba(std::array::from_fn(|part| {
                let row = |dy| mix(at(0, dy)[part].into(), at(1, dy)[part].into(), x.fract());
                mix(row(0), row(1), y.fract()).round() as u8
            }))
        });
        for strip in &poster.strips {
            let size = strip.image.size(0);
            let from = (strip.cut * 330. / HEIGHT as f32).round() as i32;
            let pixels = strip.image.as_bytes(0).unwrap().as_chunks::<4>().0;
            for (at, pixel) in pixels.iter().enumerate().filter(|(_, pixel)| pixel[3] > 0) {
                let (x, y) = (
                    at as i32 % size.width.0 - 1,
                    at as i32 / size.width.0 + from,
                );
                let under = card.get_pixel_mut(x as u32, y as u32);
                for part in &mut under.0[..3] {
                    let white = f32::from(pixel[3]) / 255.;
                    *part = (f32::from(*part) * (1. - white) + 255. * white).round() as u8;
                }
            }
        }
        let preview = poster.preview.as_bytes(0).unwrap();
        for (at, (moved, rests)) in card.as_raw().iter().zip(preview).enumerate() {
            // Each layer of the picture is rounded by itself, and the moving colours only once.
            assert!(moved.abs_diff(*rests) <= 5, "{at}: {moved} {rests}");
        }
    }

    #[test]
    fn the_colours_open_from_nothing_to_the_whole_card() {
        let corners = [(0., 0.), (1080., 0.), (0., 1350.), (1080., 1350.)];
        for (x, y) in corners {
            assert_eq!(opened(x, y, 0.), 0.);
            assert_eq!(opened(x, y, 1.), 1.);
        }
        assert!(opened(300., 1000., 0.4) > opened(1080., 0., 0.4));
        // The light is wholly off the sheet before it comes and after it has passed.
        for along in [0., 1.] {
            let dark = light(along, 1.);
            assert!(dark
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0));
        }
    }

    #[test]
    fn the_cards_own_faces_draw_its_words() {
        let font = |weight| SvgTextFont {
            family: FAMILY,
            size: 100.,
            weight,
            style: "normal",
        };
        let width = |weight| {
            RENDERER
                .measure_text_width("Morning air", &font(weight))
                .unwrap()
        };
        assert!(width("700") > width("500"));
    }

    #[test]
    fn saved_bytes_are_exact_and_an_existing_name_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("goosic-taste-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let p = dir.join("chosen.PNG");
        save_new(&p, b"synthetic").unwrap();
        assert!(save_new(&p, b"other").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"synthetic");
        assert!(save_new(&dir.join("wrong.txt"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
