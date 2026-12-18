//! The card print layout, sized for a 48 mm (384-dot) strip at 203 dpi — the Rust port of
//! `web/src/lib/printer/layout.ts`, number for number (the presets, the gaps, the rules, the
//! P/T box). Pure: a plan, a measurer and the art's aspect ratios in; a draw list and a height
//! out. The two step-down presets and the refusal past them are the SPA's: a card that does
//! not fit one strip at the compact size is refused, never truncated.

use super::{
    content::{PrintFace, PrintPlan},
    text::{
        FontSpec, Measurer, PlacedRun, RichRun, measure_runs, run_font, symbol_size, tokenize_cost,
        tokenize_rules, wrap_rich,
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

/// The SPA's `REGULAR_PRESET`.
pub const REGULAR_PRESET: LayoutPreset = LayoutPreset {
    name: PresetName::Regular,
    margin: 6.0,
    name_font: FontSpec::new(28.0, 800),
    cost_size: 24.0,
    type_font: FontSpec::new(21.0, 700),
    rules_font: FontSpec::new(21.0, 500),
    leading: 1.22,
    paragraph_gap: 7.0,
    pt_font: FontSpec::new(28.0, 800),
    footer_font: FontSpec::new(16.0, 600),
    max_art_height: 300.0,
};

/// The SPA's `COMPACT_PRESET`: the one step down when a card does not fit.
pub const COMPACT_PRESET: LayoutPreset = LayoutPreset {
    name: PresetName::Compact,
    margin: 4.0,
    name_font: FontSpec::new(24.0, 800),
    cost_size: 20.0,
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

    /// Draw wrapped runs; returns the line boxes' tops (for aligning things beside line 1).
    fn paragraph(&mut self, runs: &[RichRun], font: FontSpec, max_width: f32) -> Vec<f32> {
        let lines = wrap_rich(runs, max_width, font, self.measure);
        let lh = self.line_height(font);
        let mut tops = Vec::with_capacity(lines.len());
        for line in lines {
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
    let cost_font = FontSpec::new((c.preset.cost_size / 0.92).round(), name_font.weight);
    let cost_width = measure_runs(&cost_runs, cost_font, c.measure);
    let side_by_side = cost_width <= c.inner() * 0.5;
    let name_width = if side_by_side {
        c.inner() - cost_width - 8.0
    } else {
        c.inner()
    };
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
        let lh = c.line_height(cost_font);
        for line in wrap_rich(&cost_runs, c.inner(), cost_font, c.measure) {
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
