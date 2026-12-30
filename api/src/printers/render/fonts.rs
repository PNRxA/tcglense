//! The fonts the server-side print is set in, embedded in the binary (no runtime file, no
//! system font): Inter — the SPA's own sans, at the weights the layout uses — and a subset of
//! the Mana symbol font for `{…}` costs. Static instances of the SPA's variable fonts, built
//! once with fontTools; the files and their SIL OFL 1.1 licences live in `api/assets/fonts/`.
//!
//! Text is measured from the fonts' own advances (no kerning: the instances carry no GPOS,
//! and the layout only needs widths for wrapping), and rasterised with `ab_glyph`'s exact
//! coverage — the same anti-aliased-then-thresholded path the SPA's canvas takes.

use std::sync::LazyLock;

use ab_glyph::{Font, FontRef, GlyphId, OutlineCurve, OutlinedGlyph, PxScale, point};

use super::text::{FontSpec, Measurer};

static INTER_500: &[u8] = include_bytes!("../../../assets/fonts/Inter-500.ttf");
static INTER_600: &[u8] = include_bytes!("../../../assets/fonts/Inter-600.ttf");
static INTER_700: &[u8] = include_bytes!("../../../assets/fonts/Inter-700.ttf");
static INTER_800: &[u8] = include_bytes!("../../../assets/fonts/Inter-800.ttf");
static INTER_ITALIC_500: &[u8] = include_bytes!("../../../assets/fonts/Inter-Italic-500.ttf");
static MANA: &[u8] = include_bytes!("../../../assets/fonts/mana-subset.ttf");

/// The parsed fonts. Parsing is a few header reads; done once.
pub struct Fonts {
    regular: [FontRef<'static>; 4],
    italic: FontRef<'static>,
    mana: FontRef<'static>,
}

/// The process-wide fonts. The files are compiled in, so a parse failure is a build defect
/// (a test parses them).
pub static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let parse = |bytes: &'static [u8]| FontRef::try_from_slice(bytes).expect("embedded font");
    Fonts {
        regular: [
            parse(INTER_500),
            parse(INTER_600),
            parse(INTER_700),
            parse(INTER_800),
        ],
        italic: parse(INTER_ITALIC_500),
        mana: parse(MANA),
    }
});

/// The Mana font's codepoint for a `{body}` symbol drawn as one glyph — the single-glyph
/// subset of the SPA's `symbolGlyph` (read there off mana-font's CSS). `None` for a symbol
/// printed as its text in a pill instead (a hybrid such as `W/U` — two glyphs on screen — a
/// number too wide for a disc such as `100`, or an unknown symbol).
pub fn symbol_glyph(body: &str) -> Option<char> {
    let code = body.to_lowercase().replace('/', "");
    let suffix = match code.as_str() {
        "t" => "tap",
        "q" => "untap",
        "a" => "acorn",
        "pw" => "planeswalker",
        "∞" => "infinity",
        other => other,
    };
    let codepoint: u32 = match suffix {
        "w" => 0xE600,
        "u" => 0xE601,
        "b" => 0xE602,
        "r" => 0xE603,
        "g" => 0xE604,
        "c" => 0xE904,
        "s" => 0xE619,
        "e" => 0xE907,
        "p" | "wp" | "up" | "bp" | "rp" | "gp" => 0xE618,
        "x" => 0xE615,
        "y" => 0xE616,
        "z" => 0xE617,
        "tap" => 0xE61A,
        "untap" => 0xE61B,
        "chaos" => 0xE61D,
        "acorn" => 0xE929,
        "tk" => 0xE9C4,
        "planeswalker" => 0xE623,
        "infinity" => 0xE903,
        number => match number.parse::<u32>() {
            Ok(n @ 0..=15) => 0xE605 + n,
            Ok(n @ 16..=20) => 0xE62A + (n - 16),
            _ => return None,
        },
    };
    char::from_u32(codepoint)
}

/// A symbol's text fallback label (`2/W`, `H`) font.
pub fn symbol_text_font(size: f32) -> FontSpec {
    FontSpec::new((size * 0.62).round(), 800)
}

/// Black kept between a glyph's outermost point and its disc's edge, in dots: enough that the
/// ring stays solid on paper.
const GLYPH_RING: f32 = 2.0;

/// How a Mana glyph sits in its disc: its em, and its origin relative to the disc's centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SymbolFit {
    pub em: f32,
    pub dx: f32,
    pub baseline: f32,
}

/// The scale at which a font's em is `size` dots (CSS `font-size`), not its ascent-to-descent.
fn em_scale(font: &FontRef<'static>, size: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(2048.0);
    PxScale::from(size * font.height_unscaled() / upem)
}

impl Fonts {
    /// The face for a spec: the italic (one weight) or the nearest regular weight.
    pub fn face(&self, font: FontSpec) -> &FontRef<'static> {
        if font.italic {
            return &self.italic;
        }
        &self.regular[match font.weight {
            0..=550 => 0,
            551..=650 => 1,
            651..=750 => 2,
            _ => 3,
        }]
    }

    pub fn mana(&self) -> &FontRef<'static> {
        &self.mana
    }

    /// Centre `glyph`'s ink (not its advance box, which sits low) in a disc `size` dots across,
    /// as large as it goes with [`GLYPH_RING`] kept clear all round — so a compact glyph (the
    /// tap arrow) and a wide one (`10`) fill their discs alike.
    pub fn fit_symbol(&self, glyph: char, size: f32) -> SymbolFit {
        let upem = self.mana.units_per_em().unwrap_or(2048.0);
        let Some(outline) = self.mana.outline(self.mana.glyph_id(glyph)) else {
            return SymbolFit {
                em: size,
                dx: 0.0,
                baseline: 0.0,
            };
        };
        let points = || {
            outline.curves.iter().flat_map(|curve| match curve {
                OutlineCurve::Line(a, b) => vec![*a, *b],
                OutlineCurve::Quad(a, b, c) => vec![*a, *b, *c],
                OutlineCurve::Cubic(a, b, c, d) => vec![*a, *b, *c, *d],
            })
        };
        let (mut min, mut max) = (point(f32::MAX, f32::MAX), point(f32::MIN, f32::MIN));
        for p in points() {
            min = point(min.x.min(p.x), min.y.min(p.y));
            max = point(max.x.max(p.x), max.y.max(p.y));
        }
        let centre = point((min.x + max.x) / 2.0, (min.y + max.y) / 2.0);
        let radius = points()
            .map(|p| (p.x - centre.x).hypot(p.y - centre.y))
            .fold(1.0, f32::max);
        let em = (size / 2.0 - GLYPH_RING) * upem / radius;
        SymbolFit {
            em,
            dx: -centre.x * em / upem,
            baseline: centre.y * em / upem,
        }
    }

    /// Whether `c` prints as itself in **every** text face (each regular weight and the
    /// italic) — after [`glyph_for`]'s look-alike fallback — rather than as the `.notdef` box.
    /// Whitespace always prints (as space). The embedded Inter instances cover Latin (Latin-1
    /// and Extended-A) and common punctuation (`—`, `’`, `•`, `½`, `€`, `…`, …), not Greek,
    /// Cyrillic, CJK, Arabic, emoji or arrows; a user-typed slip is refused for anything else
    /// rather than printed as boxes. Catalog cards are never checked (their text is set as is).
    pub fn can_print(&self, c: char) -> bool {
        c.is_whitespace()
            || self
                .regular
                .iter()
                .chain([&self.italic])
                .all(|face| glyph_for(face, c).0 != 0)
    }

    /// Whether a `{body}` symbol prints: a Mana glyph the subset has, or a text label (the
    /// pill) whose every character [`Self::can_print`].
    pub fn can_print_symbol(&self, body: &str) -> bool {
        match symbol_glyph(body) {
            Some(glyph) => self.mana.glyph_id(glyph).0 != 0,
            None => body.chars().all(|c| self.can_print(c)),
        }
    }

    /// Advance width of `text` in `face` at an em of `size`.
    pub fn advance(face: &FontRef<'static>, text: &str, size: f32) -> f32 {
        let scale = em_scale(face, size);
        let scaled = ab_glyph::Font::as_scaled(face, scale);
        text.chars()
            .map(|c| ab_glyph::ScaleFont::h_advance(&scaled, glyph_for(face, c)))
            .sum()
    }

    /// The outlined glyphs of `text` set from (`x`, `baseline`) in `face` at an em of `size`.
    pub fn outline(
        face: &FontRef<'static>,
        text: &str,
        size: f32,
        x: f32,
        baseline: f32,
    ) -> Vec<OutlinedGlyph> {
        let scale = em_scale(face, size);
        let scaled = ab_glyph::Font::as_scaled(face, scale);
        let mut pen = x;
        let mut out = Vec::new();
        for c in text.chars() {
            let id = glyph_for(face, c);
            let glyph = id.with_scale_and_position(scale, point(pen, baseline));
            pen += ab_glyph::ScaleFont::h_advance(&scaled, id);
            if let Some(outlined) = face.outline_glyph(glyph) {
                out.push(outlined);
            }
        }
        out
    }

    /// How far below a `middle` y the alphabetic baseline sits (the canvas' `textBaseline =
    /// 'middle'`: the middle of the font's ascent-to-descent box).
    pub fn middle_offset(face: &FontRef<'static>, size: f32) -> f32 {
        let upem = face.units_per_em().unwrap_or(2048.0);
        (face.ascent_unscaled() + face.descent_unscaled()) / 2.0 * size / upem
    }
}

/// The glyph for `c`, falling back to a plain look-alike for the few typographic characters a
/// subset may lack, then to the font's `.notdef`.
fn glyph_for(face: &FontRef<'static>, c: char) -> GlyphId {
    let id = face.glyph_id(c);
    if id.0 != 0 || c.is_whitespace() {
        return id;
    }
    let fallback = match c {
        '−' | '–' | '—' => '-',
        '’' | '‘' => '\'',
        '“' | '”' => '"',
        _ => return id,
    };
    face.glyph_id(fallback)
}

impl Measurer for Fonts {
    fn text(&self, text: &str, font: FontSpec) -> f32 {
        Self::advance(self.face(font), text, font.size)
    }

    fn symbol(&self, body: &str, size: f32) -> f32 {
        if symbol_glyph(body).is_some() {
            return size + 2.0;
        }
        // Padding in proportion, so the label clears the pill's round ends.
        let label = self.text(body, symbol_text_font(size)).ceil() + (size * 0.45).round();
        label.max(size) + 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_font_parses_and_covers_what_cards_print() {
        let fonts = &*FONTS;
        for face in fonts.regular.iter().chain([&fonts.italic]) {
            for c in "Aa0—−•’éûÆ{}/+".chars() {
                assert_ne!(face.glyph_id(c).0, 0, "{c}");
            }
        }
        for body in [
            "W", "U", "B", "R", "G", "C", "T", "Q", "X", "0", "15", "16", "20", "S", "E",
        ] {
            let glyph = symbol_glyph(body).expect(body);
            assert_ne!(fonts.mana.glyph_id(glyph).0, 0, "{body}");
        }
        assert_eq!(symbol_glyph("W/U"), None);
        assert_eq!(symbol_glyph("2/W"), None);
        assert_eq!(symbol_glyph("H"), None);
        assert_eq!(symbol_glyph("100"), None);
        assert_eq!(symbol_glyph("G/P"), Some('\u{E618}'));
    }

    /// What a typed slip may carry, measured on the embedded fonts (not guessed).
    #[test]
    fn printable_characters_are_latin_and_common_punctuation() {
        let fonts = &*FONTS;
        for c in "Aa0 \t—–−’‘“”•½¼¾×€£¥©®™°±…·«»éñçÆßŁœ{}/+*".chars()
        {
            assert!(fonts.can_print(c), "{c}");
        }
        for c in "∞→№αΩЖя猫😀ا".chars() {
            assert!(!fonts.can_print(c), "{c}");
        }
        for body in ["T", "2/W", "W/U", "∞", "H", "15", "PW"] {
            assert!(fonts.can_print_symbol(body), "{body}");
        }
        assert!(!fonts.can_print_symbol("猫"));
    }

    /// Every glyph's ink stays inside its disc, centred, at each size a card prints.
    #[test]
    fn symbol_glyphs_never_touch_the_edge_of_their_disc() {
        let fonts = &*FONTS;
        let numbers: Vec<String> = (0..=20).map(|n| n.to_string()).collect();
        let letters = [
            "W", "U", "B", "R", "G", "C", "S", "E", "P", "X", "Y", "Z", "T", "Q", "CHAOS", "A",
            "TK", "PW", "∞",
        ];
        for size in [22.0f32, 26.0, 32.0] {
            for body in letters
                .into_iter()
                .chain(numbers.iter().map(String::as_str))
            {
                let glyph = symbol_glyph(body).expect(body);
                let fit = fonts.fit_symbol(glyph, size);
                // The disc's centre is the origin.
                let mut reach = 0.0f32;
                for outlined in Fonts::outline(
                    fonts.mana(),
                    &glyph.to_string(),
                    fit.em,
                    fit.dx,
                    fit.baseline,
                ) {
                    let min = outlined.px_bounds().min;
                    outlined.draw(|x, y, coverage| {
                        if coverage >= 0.5 {
                            let (x, y) = (min.x + x as f32 + 0.5, min.y + y as f32 + 0.5);
                            reach = reach.max(x.hypot(y));
                        }
                    });
                }
                assert!(reach > size * 0.25, "{body} at {size}: {reach}");
                assert!(reach <= size / 2.0 - 1.0, "{body} at {size}: {reach}");
            }
        }
    }

    #[test]
    fn heavier_text_is_wider_and_width_scales_with_size() {
        let fonts = &*FONTS;
        let regular = fonts.text("Grizzly Bears", FontSpec::new(20.0, 500));
        let bold = fonts.text("Grizzly Bears", FontSpec::new(20.0, 800));
        let big = fonts.text("Grizzly Bears", FontSpec::new(40.0, 500));
        assert!(bold > regular, "{bold} > {regular}");
        assert!((big - 2.0 * regular).abs() < 0.01, "{big} vs {regular}");
        // Inter at a 20-dot em: "Grizzly Bears" is about 6.5 em wide.
        assert!(regular > 110.0 && regular < 150.0, "{regular}");
        assert_eq!(fonts.symbol("G", 22.0), 24.0);
        assert!(fonts.symbol("W/U", 22.0) > 24.0);
    }
}
