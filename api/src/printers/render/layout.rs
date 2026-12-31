//! The card print layout, sized for a 48 mm (384-dot) strip at 203 dpi. Pure: a plan, a
//! measurer and the art's aspect ratios in; a draw list and a height out. There is one
//! step-down preset; a card that does not fit one strip at that compact size is refused,
//! never truncated.
//!
//! Symbols are drawn larger than the text around them, so a line holding one gets a taller
//! line box ([`Cursor::line_box`]); a line of plain text keeps its font's pitch.

use super::{
    content::{PrintFace, PrintPlan},
    text::{
        FontSpec, Measurer, PlacedRun, RichRun, WrappedLine, font_size_for_symbol, measure_runs,
        run_font, symbol_size, tokenize_cost, tokenize_rules, wrap_rich,
    },
};
use crate::printers::raster::{MAX_HEIGHT_DOTS, WIDTH_DOTS};

const PRINT_WIDTH: f32 = WIDTH_DOTS as f32;

/// Horizontal anchor of a text op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

/// One thing to draw. Coordinates are printer dots (x from the left edge, y down).
#[derive(Debug, Clone, PartialEq)]
pub enum DrawOp {
    /// Text whose baseline is `y`; `align` anchors `x` (left edge or centre).
    Text {
        x: f32,
        y: f32,
        text: String,
        font: FontSpec,
        align: Align,
    },
    /// A `{body}` symbol whose box starts at `x`, centred vertically on `cy`.
    Symbol {
        x: f32,
        cy: f32,
        size: f32,
        body: String,
    },
    /// Art slot `slot` (an index into the plan's art list), dithered into the box.
    Art {
        slot: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    /// A rectangle outline `line` dots thick.
    Frame {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        line: f32,
    },
    /// A horizontal rule `thickness` dots tall; `dash` = (on, off) for a dashed rule.
    HLine {
        x1: f32,
        x2: f32,
        y: f32,
        thickness: f32,
        dash: Option<(f32, f32)>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetName {
    Regular,
    Compact,
}

impl PresetName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Compact => "compact",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutPreset {
    pub name: PresetName,
    pub margin: f32,
    pub name_font: FontSpec,
    /// The mana cost's symbol size; at most the name's line height, which it sits in.
    pub cost_size: f32,
    pub type_font: FontSpec,
    pub rules_font: FontSpec,
    /// Line height as a multiple of the font size.
    pub leading: f32,
    /// Extra space between rules paragraphs.
    pub paragraph_gap: f32,
    pub pt_font: FontSpec,
    pub footer_font: FontSpec,
    /// Art boxes are full width and at most this tall (taller art is centre-cropped).
    pub max_art_height: f32,
}

/// The size a card prints at when it fits.
pub const REGULAR_PRESET: LayoutPreset = LayoutPreset {
    name: PresetName::Regular,
    margin: 6.0,
    name_font: FontSpec::new(28.0, 800),
    cost_size: 32.0,
    type_font: FontSpec::new(21.0, 700),
    rules_font: FontSpec::new(21.0, 500),
    leading: 1.22,
    paragraph_gap: 7.0,
    pt_font: FontSpec::new(28.0, 800),
    footer_font: FontSpec::new(16.0, 600),
    max_art_height: 300.0,
};

/// The one step down when a card does not fit.
pub const COMPACT_PRESET: LayoutPreset = LayoutPreset {
    name: PresetName::Compact,
    margin: 4.0,
    name_font: FontSpec::new(24.0, 800),
    cost_size: 26.0,
    type_font: FontSpec::new(18.0, 700),
    rules_font: FontSpec::new(18.0, 500),
    leading: 1.18,
    paragraph_gap: 5.0,
    pt_font: FontSpec::new(24.0, 800),
    footer_font: FontSpec::new(15.0, 600),
    max_art_height: 190.0,
};

/// Presets tried in order by [`fit_card_layout`].
pub const PRESETS: [LayoutPreset; 2] = [REGULAR_PRESET, COMPACT_PRESET];

/// A finished layout: everything to draw, how many rows tall, and the preset it used.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub ops: Vec<DrawOp>,
    pub height: usize,
    pub preset: PresetName,
}

/// The card is too long for one strip even at the compact size (its height at that size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong(pub usize);

/// Accumulates ops top-down.
struct Cursor<'a> {
    ops: Vec<DrawOp>,
    y: f32,
    preset: LayoutPreset,
    measure: &'a dyn Measurer,
}

impl Cursor<'_> {
    fn left(&self) -> f32 {
        self.preset.margin
    }

    fn inner(&self) -> f32 {
        PRINT_WIDTH - 2.0 * self.preset.margin
    }

    fn line_height(&self, font: FontSpec) -> f32 {
        (font.size * self.preset.leading).round()
    }

    /// The height of one wrapped line's box: the font's pitch, or enough for the line's symbols
    /// (a clear dot above and below) when they are taller than that.
    fn line_box(&self, line: &WrappedLine, font: FontSpec) -> f32 {
        let lh = self.line_height(font);
        if line.has_symbol() {
            lh.max(symbol_size(font.size) + 2.0)
        } else {
            lh
        }
    }

    /// Draw wrapped runs; returns the line boxes' tops (for aligning things beside line 1).
    fn paragraph(&mut self, runs: &[RichRun], font: FontSpec, max_width: f32) -> Vec<f32> {
        let lines = wrap_rich(runs, max_width, font, self.measure);
        let mut tops = Vec::with_capacity(lines.len());
        for line in lines {
            let lh = self.line_box(&line, font);
            tops.push(self.y);
            let (left, y) = (self.left(), self.y);
            self.place_line(&line.runs, font, left, y, lh);
            self.y += lh;
        }
        tops
    }

    fn place_line(&mut self, runs: &[PlacedRun], font: FontSpec, origin_x: f32, top: f32, lh: f32) {
        let baseline = top + (lh / 2.0 + font.size * 0.36).round();
        let cy = baseline - (font.size * 0.36).round();
        for placed in runs {
            match &placed.run {
                RichRun::Symbol { body } => self.ops.push(DrawOp::Symbol {
                    x: origin_x + placed.x,
                    cy,
                    size: symbol_size(font.size),
                    body: body.clone(),
                }),
                RichRun::Text { text, .. } => self.ops.push(DrawOp::Text {
                    x: origin_x + placed.x,
                    y: baseline,
                    text: text.clone(),
                    font: run_font(&placed.run, font),
                    align: Align::Left,
                }),
            }
        }
    }

    fn rule(&mut self, thickness: f32, dash: Option<(f32, f32)>) {
        self.ops.push(DrawOp::HLine {
            x1: self.left(),
            x2: PRINT_WIDTH - self.left(),
            y: self.y,
            thickness,
            dash,
        });
        self.y += thickness;
    }

    fn gap(&mut self, rows: f32) {
        self.y += rows;
    }
}

/// Lay runs end to end on one line (no wrapping) — the mana cost.
fn place_runs(runs: &[RichRun], font: FontSpec, measure: &dyn Measurer) -> Vec<PlacedRun> {
    let mut x = 0.0;
    runs.iter()
        .map(|run| {
            let width = measure_runs(std::slice::from_ref(run), font, measure);
            let placed = PlacedRun {
                x,
                width,
                run: run.clone(),
            };
            x += width;
            placed
        })
        .collect()
}

fn layout_name(c: &mut Cursor<'_>, face: &PrintFace) {
    let name_font = c.preset.name_font;
    let name_runs = [RichRun::text(face.name.clone())];
    let cost_runs = face
        .mana_cost
        .as_deref()
        .map(tokenize_cost)
        .unwrap_or_default();
    if cost_runs.is_empty() {
        let inner = c.inner();
        c.paragraph(&name_runs, name_font, inner);
        return;
    }
    // The cost is drawn at its own size; measure it with a font of that size so symbol
    // advances match what `place_line` will draw.
    let cost_font = FontSpec::new(font_size_for_symbol(c.preset.cost_size), name_font.weight);
    let cost_width = measure_runs(&cost_runs, cost_font, c.measure);
    // Beside the name only when that leaves room for the name's longest word: a name is never
    // broken mid-word to make way for its cost.
    let beside_cost = c.inner() - cost_width - 8.0;
    let longest_word = face
        .name
        .split_whitespace()
        .map(|word| c.measure.text(word, name_font))
        .fold(0.0, f32::max);
    let side_by_side = cost_width <= c.inner() * 0.5 && longest_word <= beside_cost;
    let name_width = if side_by_side { beside_cost } else { c.inner() };
    let tops = c.paragraph(&name_runs, name_font, name_width);
    if side_by_side {
        let line_runs = place_runs(&cost_runs, cost_font, c.measure);
        let cost_x = c.left() + c.inner() - cost_width;
        let lh = c.line_height(name_font);
        c.place_line(
            &line_runs,
            cost_font,
            cost_x,
            tops.first().copied().unwrap_or(0.0),
            lh,
        );
    } else {
        // Below the name, each line right-aligned — and wrapped, so a cost wider than the
        // strip (an absurd `{X}{X}…`) takes more lines rather than running off the paper:
        // a card is refused when too long, never truncated.
        for line in wrap_rich(&cost_runs, c.inner(), cost_font, c.measure) {
            let lh = c.line_box(&line, cost_font);
            let (x, y) = (c.left() + c.inner() - line.width, c.y);
            c.place_line(&line.runs, cost_font, x, y, lh);
            c.y += lh;
        }
    }
}

fn layout_art(c: &mut Cursor<'_>, slot: usize, aspect: f32) {
    let h = c.preset.max_art_height.min((PRINT_WIDTH / aspect).round());
    c.gap(2.0);
    c.ops.push(DrawOp::Art {
        slot,
        x: 0.0,
        y: c.y,
        w: PRINT_WIDTH,
        h,
    });
    c.y += h;
    c.gap(4.0);
}

/// The P/T or loyalty label a face prints in its box, if any.
pub fn stats_label(face: &PrintFace) -> Option<String> {
    match (&face.power, &face.toughness, &face.loyalty) {
        (Some(p), Some(t), _) => Some(format!("{p}/{t}")),
        (_, _, Some(l)) => Some(format!("Loyalty {l}")),
        _ => None,
    }
}

fn layout_stats(c: &mut Cursor<'_>, face: &PrintFace) {
    let Some(label) = stats_label(face) else {
        return;
    };
    let font = c.preset.pt_font;
    let (pad_x, border) = (10.0, 3.0);
    let text_width = c.measure.text(&label, font);
    let w = text_width.ceil() + 2.0 * pad_x;
    let h = (font.size * 1.35).round();
    let x = c.left() + c.inner() - w;
    c.gap(4.0);
    c.ops.push(DrawOp::Frame {
        x,
        y: c.y,
        w,
        h,
        line: border,
    });
    c.ops.push(DrawOp::Text {
        x: x + w / 2.0,
        y: c.y + (h / 2.0 + font.size * 0.36).round(),
        text: label,
        font,
        align: Align::Center,
    });
    c.y += h;
}

fn layout_face(c: &mut Cursor<'_>, face: &PrintFace, art_aspects: &[Option<f32>]) {
    layout_name(c, face);
    match face
        .art
        .and_then(|slot| Some((slot, art_aspects.get(slot).copied().flatten()?)))
    {
        Some((slot, aspect)) if aspect > 0.0 => layout_art(c, slot, aspect),
        _ => c.gap(4.0),
    }
    if let Some(type_line) = &face.type_line {
        let (font, inner) = (c.preset.type_font, c.inner());
        c.paragraph(&[RichRun::text(type_line.clone())], font, inner);
    }
    if let Some(oracle) = &face.oracle_text {
        c.gap(2.0);
        c.rule(2.0, None);
        c.gap(5.0);
        let paragraphs = oracle.split('\n').filter(|p| !p.trim().is_empty());
        for (index, paragraph) in paragraphs.enumerate() {
            if index > 0 {
                c.gap(c.preset.paragraph_gap);
            }
            let (font, inner) = (c.preset.rules_font, c.inner());
            c.paragraph(&tokenize_rules(paragraph), font, inner);
        }
    }
    layout_stats(c, face);
}

/// Lay out a card's print plan at one preset.
pub fn layout_card(
    plan: &PrintPlan,
    measure: &dyn Measurer,
    art_aspects: &[Option<f32>],
    preset: LayoutPreset,
) -> Layout {
    let mut c = Cursor {
        ops: Vec::new(),
        y: 0.0,
        preset,
        measure,
    };
    c.gap(4.0);
    for (index, face) in plan.faces.iter().enumerate() {
        if index > 0 {
            c.gap(10.0);
            c.rule(2.0, Some((8.0, 6.0)));
            c.gap(8.0);
        }
        layout_face(&mut c, face, art_aspects);
    }
    c.gap(8.0);
    c.rule(1.0, None);
    c.gap(2.0);
    let (font, inner) = (preset.footer_font, c.inner());
    c.paragraph(&[RichRun::text(plan.footer.clone())], font, inner);
    Layout {
        height: c.y.ceil().max(0.0) as usize,
        ops: c.ops,
        preset: preset.name,
    }
}

/// The first preset whose layout fits the strip: regular, then compact (smaller text, shorter
/// art), then [`TooLong`] — never a truncated print.
pub fn fit_card_layout(
    plan: &PrintPlan,
    measure: &dyn Measurer,
    art_aspects: &[Option<f32>],
) -> Result<Layout, TooLong> {
    let mut height = 0;
    for preset in PRESETS {
        let layout = layout_card(plan, measure, art_aspects, preset);
        if layout.height <= MAX_HEIGHT_DOTS as usize {
            return Ok(layout);
        }
        height = layout.height;
    }
    Err(TooLong(height))
}

#[cfg(test)]
mod tests {
    use super::super::content::card_print_plan;
    use super::super::content::tests::card_row;
    use super::super::text::tests::Mono;
    use super::*;

    fn bear() -> PrintPlan {
        let mut card = card_row("Grizzly Bears");
        card.mana_cost = Some("{1}{G}".into());
        card.type_line = Some("Creature — Bear".into());
        card.oracle_text = Some("Trample\n(It can deal excess damage.)".into());
        card.power = Some("2".into());
        card.toughness = Some("2".into());
        card_print_plan(&card)
    }

    #[test]
    fn a_short_card_fits_at_the_regular_size_with_its_box_and_footer() {
        let layout = fit_card_layout(&bear(), &Mono, &[]).expect("fits");
        assert_eq!(layout.preset, PresetName::Regular);
        assert!(
            layout.height > 100 && layout.height < 400,
            "{}",
            layout.height
        );
        assert!(
            layout
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::Frame { line, .. } if *line == 3.0))
        );
        assert!(layout.ops.iter().any(
            |op| matches!(op, DrawOp::Text { text, align: Align::Center, .. } if text == "2/2")
        ));
        assert!(
            layout
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::Text { text, .. } if text == "TST · #1"))
        );
        // The cost sits beside the name, right-aligned to the inner edge.
        let symbols: Vec<&DrawOp> = layout
            .ops
            .iter()
            .filter(|op| matches!(op, DrawOp::Symbol { .. }))
            .collect();
        assert_eq!(symbols.len(), 2);
        // Text-only (no art aspect): no art op.
        assert!(!layout.ops.iter().any(|op| matches!(op, DrawOp::Art { .. })));
    }

    #[test]
    fn art_is_full_width_and_capped_per_preset() {
        let mut card = card_row("Bear");
        card.image_normal = Some("https://cards.scryfall.io/x.jpg".into());
        let plan = card_print_plan(&card);
        let layout = layout_card(&plan, &Mono, &[Some(1.0)], REGULAR_PRESET);
        assert!(layout.ops.contains(&DrawOp::Art {
            slot: 0,
            x: 0.0,
            y: 4.0 + 34.0 + 2.0,
            w: 384.0,
            h: 300.0
        }));
        let layout = layout_card(&plan, &Mono, &[Some(384.0 / 280.0)], COMPACT_PRESET);
        assert!(
            layout
                .ops
                .iter()
                .any(|op| matches!(op, DrawOp::Art { h, .. } if *h == 190.0))
        );
        // Art that failed to load prints text-only there.
        let layout = layout_card(&plan, &Mono, &[None], REGULAR_PRESET);
        assert!(!layout.ops.iter().any(|op| matches!(op, DrawOp::Art { .. })));
    }

    #[test]
    fn a_long_card_steps_down_once_then_is_refused() {
        let mut plan = bear();
        // Long enough for regular, short enough for compact.
        plan.faces[0].oracle_text = Some("word ".repeat(480));
        let layout = fit_card_layout(&plan, &Mono, &[]).expect("fits compact");
        assert_eq!(layout.preset, PresetName::Compact);
        assert!(layout.height <= 1600);
        plan.faces[0].oracle_text = Some("word ".repeat(2000));
        let TooLong(rows) = fit_card_layout(&plan, &Mono, &[]).expect_err("too long");
        assert!(rows > 1600, "{rows}");
    }

    /// Every op's horizontal extent stays on the paper.
    fn assert_on_paper(layout: &Layout) {
        for op in &layout.ops {
            match op {
                DrawOp::Symbol { x, size, .. } => {
                    assert!(*x >= 0.0 && x + size <= PRINT_WIDTH, "{op:?}")
                }
                DrawOp::Text {
                    x,
                    align: Align::Left,
                    ..
                } => assert!(*x >= 0.0 && *x < PRINT_WIDTH, "{op:?}"),
                _ => {}
            }
        }
    }

    #[test]
    fn a_cost_wider_than_the_strip_wraps_instead_of_running_off_the_paper() {
        let mut plan = bear();
        plan.faces[0].mana_cost = Some("{X}".repeat(60));
        let layout = fit_card_layout(&plan, &Mono, &[]).expect("fits");
        assert_on_paper(&layout);
        let symbols: Vec<f32> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Symbol { cy, .. } => Some(*cy),
                _ => None,
            })
            .collect();
        // Every symbol is drawn, over several lines.
        assert_eq!(symbols.len(), 60);
        assert!(symbols.iter().any(|cy| *cy != symbols[0]));

        // Text in a cost (a split card's ` // `, an unknown token) wraps the same way.
        plan.faces[0].mana_cost = Some(format!("{} // {}", "{W}".repeat(30), "Z".repeat(80)));
        let layout = fit_card_layout(&plan, &Mono, &[]).expect("fits");
        assert_on_paper(&layout);

        // So long it cannot fit one strip even at the compact size: refused, never clipped.
        plan.faces[0].mana_cost = Some("{X}".repeat(5000));
        fit_card_layout(&plan, &Mono, &[]).expect_err("too long");
    }

    /// The vertical extent of each line of symbols, top to bottom.
    fn symbol_boxes(layout: &Layout) -> Vec<(f32, f32)> {
        let mut boxes: Vec<(f32, f32)> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Symbol { cy, size, .. } => Some((cy - size / 2.0, cy + size / 2.0)),
                _ => None,
            })
            .collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        boxes.dedup();
        boxes
    }

    fn baselines(layout: &Layout, size: f32) -> Vec<f32> {
        let mut out: Vec<f32> = layout
            .ops
            .iter()
            .filter_map(|op| match op {
                DrawOp::Text { y, font, .. } if font.size == size => Some(*y),
                _ => None,
            })
            .collect();
        out.dedup();
        out
    }

    #[test]
    fn the_cost_is_drawn_at_its_presets_size_inside_the_name_line() {
        let mut plan = bear();
        plan.faces[0].oracle_text = None;
        for preset in PRESETS {
            assert_eq!(
                symbol_size(font_size_for_symbol(preset.cost_size)),
                preset.cost_size
            );
            let layout = layout_card(&plan, &Mono, &[], preset);
            let name_line = (preset.name_font.size * preset.leading).round();
            let boxes = symbol_boxes(&layout);
            assert_eq!(boxes.len(), 1, "one cost line: {boxes:?}");
            let (top, bottom) = boxes[0];
            assert_eq!(bottom - top, preset.cost_size);
            // The strip opens with a 4-dot gap, then the name line.
            assert!(top >= 4.0 && bottom <= 4.0 + name_line, "{boxes:?}");
        }
    }

    #[test]
    fn a_cost_drops_below_a_name_whose_longest_word_it_would_split() {
        let fonts = &*crate::printers::render::fonts::FONTS;
        let mut plan = bear();
        plan.faces[0].mana_cost = Some("{W}{U}{B}{R}{G}".into());
        for (name, beside) in [("Counterbalance", false), ("Bear", true)] {
            plan.faces[0].name = name.into();
            let layout = layout_card(&plan, fonts, &[], REGULAR_PRESET);
            let baseline = layout.ops.iter().find_map(|op| match op {
                DrawOp::Text { y, text, .. } if text == name => Some(*y),
                _ => None,
            });
            let baseline = baseline.unwrap_or_else(|| panic!("{name} was split"));
            assert_eq!(symbol_boxes(&layout)[0].0 < baseline, beside, "{name}");
        }
    }

    #[test]
    fn lines_with_symbols_grow_and_never_touch_their_neighbours() {
        let mut plan = bear();
        for preset in PRESETS {
            // Rules text and a cost too wide for the name line, both all symbols.
            plan.faces[0].mana_cost = Some("{W}".repeat(30));
            plan.faces[0].oracle_text = Some("{T}{G} ".repeat(40));
            let boxes = symbol_boxes(&layout_card(&plan, &Mono, &[], preset));
            assert!(boxes.len() > 5, "{boxes:?}");
            for pair in boxes.windows(2) {
                assert!(pair[1].0 >= pair[0].1 + 2.0, "{:?}: {pair:?}", preset.name);
            }

            // A symbol line between two of text: each disc keeps to its own line box.
            plan.faces[0].mana_cost = None;
            plan.faces[0].oracle_text = Some("above\n{T}: middle\nbelow".into());
            let layout = layout_card(&plan, &Mono, &[], preset);
            let size = preset.rules_font.size;
            let lines = baselines(&layout, size);
            // The type line shares the rules size.
            let [.., above, middle, below] = lines[..] else {
                panic!("{lines:?}")
            };
            let (top, bottom) = symbol_boxes(&layout)[0];
            assert!(top > above && bottom < below - size * 0.75, "{lines:?}");
            // The disc is centred on the text's capitals.
            assert!(((top + bottom) / 2.0 - (middle - size * 0.36)).abs() <= 0.5);
        }
    }

    #[test]
    fn text_without_symbols_keeps_its_pitch() {
        let mut plan = bear();
        plan.faces[0].oracle_text = Some("word ".repeat(60));
        for (preset, pitch) in [(REGULAR_PRESET, 26.0), (COMPACT_PRESET, 21.0)] {
            let layout = layout_card(&plan, &Mono, &[], preset);
            let lines = baselines(&layout, preset.rules_font.size);
            // Skip the type line, which shares the size but sits above the rule.
            assert!(lines.len() > 4);
            for pair in lines[1..].windows(2) {
                assert_eq!(pair[1] - pair[0], pitch);
            }
        }
    }

    #[test]
    fn faces_are_separated_by_a_dashed_rule() {
        let mut plan = bear();
        plan.faces.push(plan.faces[0].clone());
        let layout = fit_card_layout(&plan, &Mono, &[]).expect("fits");
        assert!(layout.ops.iter().any(
            |op| matches!(op, DrawOp::HLine { dash: Some((on, off)), .. } if *on == 8.0 && *off == 6.0)
        ));
    }
}
