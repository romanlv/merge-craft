//! Drawing one Markdown line rendered (see `markdown.rs` for how lines get their roles).
//!
//! Every diff line stays one row, so line numbers, the added/removed colours and Stage
//! Lines keep working; only what is drawn inside the row changes: bigger bold headings,
//! bullets and numbers, task boxes, quote bars, code boxes (with syntax colours), rules and
//! tables whose columns line up across rows.

use crate::git::DiffLine;
use crate::markdown::{self, Align, Block, Marker, MdLine, Span, Table};
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, FontFamily, FontId, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

/// Body text size for rendered prose. San Francisco is much narrower than the diff's Menlo
/// 12: at 13pt a sentence took 15% less room and read smaller than its source. At 14pt it
/// takes 91% of the source's width with letters as tall as Menlo's, so both read the same.
const BODY: f32 = 14.0;
/// Indent per list level.
const LIST_INDENT: f32 = 20.0;

enum Item {
    /// Text that can be selected and copied.
    Text(Vec2, Arc<egui::Galley>, Color32),
    /// Text that's only a mark: a list number, a code block's language.
    Label(Vec2, Arc<egui::Galley>, Color32),
    Fill(Rect, Color32, egui::CornerRadius),
    Line(Pos2, Pos2, Stroke),
    Dot(Pos2, f32, Color32),
    Ring(Pos2, f32, Stroke),
    Box(Rect, Stroke),
}

/// One laid-out rendered line: its height and what to paint, relative to the content's
/// top-left corner.
pub struct MdRow {
    pub height: f32,
    items: Vec<Item>,
}

impl MdRow {
    pub fn paint(&self, p: &egui::Painter, origin: Pos2) {
        let o = origin.to_vec2();
        for it in &self.items {
            match it {
                Item::Fill(r, c, rad) => {
                    p.rect_filled(r.translate(o), *rad, *c);
                }
                Item::Line(a, b, s) => {
                    p.line_segment([*a + o, *b + o], *s);
                }
                Item::Dot(c, r, col) => {
                    p.circle_filled(*c + o, *r, *col);
                }
                Item::Ring(c, r, s) => {
                    p.circle_stroke(*c + o, *r, *s);
                }
                Item::Box(r, s) => {
                    p.rect_stroke(r.translate(o), 2, *s, egui::StrokeKind::Inside);
                }
                Item::Text(at, g, c) | Item::Label(at, g, c) => {
                    p.galley(origin + *at, g.clone(), *c);
                }
            }
        }
    }

    /// The row's selectable texts in reading order (where, relative to the content's
    /// top-left corner, and the laid-out text). Their texts, joined by tabs, are `row_text`.
    pub fn texts(&self) -> impl Iterator<Item = (Vec2, &Arc<egui::Galley>)> {
        self.items.iter().filter_map(|it| match it {
            Item::Text(at, g, _) => Some((*at, g)),
            _ => None,
        })
    }

    fn shift(mut self, dx: f32) -> Self {
        let d = vec2(dx, 0.0);
        for it in &mut self.items {
            match it {
                Item::Text(at, _, _) | Item::Label(at, _, _) => *at += d,
                Item::Fill(r, _, _) | Item::Box(r, _) => *r = r.translate(d),
                Item::Line(a, b, _) => {
                    *a += d;
                    *b += d;
                }
                Item::Dot(c, _, _) | Item::Ring(c, _, _) => *c += d,
            }
        }
        self
    }
}

fn family(bold: bool, italic: bool) -> FontFamily {
    if bold {
        theme::bold_family()
    } else if italic {
        theme::italic_family()
    } else {
        FontFamily::Proportional
    }
}

fn code_bg(pal: &Palette) -> Color32 {
    if pal.dark { theme::with_alpha(Color32::WHITE, 0.07) } else { theme::with_alpha(Color32::BLACK, 0.055) }
}

/// The same colour, `k` times as opaque.
fn fade(c: Color32, k: f32) -> Color32 {
    let a = c.to_srgba_unmultiplied()[3] as f32 / 255.0;
    theme::with_alpha(c, a * k)
}

fn rule_color(fg: Color32) -> Color32 {
    theme::with_alpha(fg, 0.2)
}

/// Styled runs as one text layout.
fn spans_galley(ui: &Ui, pal: &Palette, spans: &[Span], size: f32, bold: bool, fg: Color32, wrap: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap.max(20.0);
    for s in spans {
        let color = if s.link {
            pal.link
        } else if s.muted {
            theme::with_alpha(fg, 0.6)
        } else {
            fg
        };
        let font = if s.code { FontId::monospace(theme::MONO_SIZE.min(size)) } else { FontId::new(size, family(bold || s.bold, s.italic)) };
        job.append(
            &s.text,
            0.0,
            egui::TextFormat {
                font_id: font,
                color,
                background: if s.code { code_bg(pal) } else { Color32::TRANSPARENT },
                strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
                ..Default::default()
            },
        );
    }
    if spans.is_empty() {
        job.append("", 0.0, egui::TextFormat { font_id: FontId::new(size, family(bold, false)), color: fg, ..Default::default() });
    }
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

fn heading_size(level: u8) -> f32 {
    match level {
        1 => 22.0,
        2 => 18.5,
        3 => 16.0,
        4 => 14.5,
        _ => BODY,
    }
}

/// A row of text centred in at least `line_h`.
fn text_row(g: Arc<egui::Galley>, x: f32, color: Color32, line_h: f32, pad: f32) -> MdRow {
    let h = (g.size().y + pad).max(line_h);
    let y = ((h - g.size().y) / 2.0).round();
    MdRow { height: h, items: vec![Item::Text(vec2(x, y), g, color)] }
}

/// Column widths of a table within `w`: each column as wide as its widest cell, shrunk
/// evenly when the table doesn't fit.
fn col_widths(ui: &Ui, t: &Table, w: f32) -> Vec<f32> {
    let font = FontId::new(BODY, theme::bold_family());
    let mut ws: Vec<f32> = t
        .cols
        .iter()
        .map(|col| col.iter().map(|c| ui.ctx().fonts_mut(|f| f.layout_no_wrap(c.clone(), font.clone(), Color32::WHITE).size().x)).fold(24.0f32, f32::max) + 16.0)
        .collect();
    let total: f32 = ws.iter().sum();
    if total > w && total > 0.0 {
        for x in &mut ws {
            *x = (*x * w / total).max(28.0);
        }
    }
    ws
}

/// The role a diff line shows with on one side (0 old, 1 new, 2 inline), if it has one.
pub fn role(l: &DiffLine, side: u8) -> Option<&MdLine> {
    let p = l.md.as_ref()?;
    match (side, &l.kind) {
        (0, _) | (_, crate::git::LineKind::Removed) => p.old.as_ref().or(p.new.as_ref()),
        _ => p.new.as_ref().or(p.old.as_ref()),
    }
}

/// The text a rendered line shows, as it's selected and copied: what you read, without the
/// Markdown marks; table cells separated by tabs (so they paste as columns). It's the
/// selectable texts `layout` makes, joined by tabs, worked out without laying anything out.
pub fn row_text(m: &MdLine, l: &DiffLine) -> String {
    match &m.block {
        Block::Blank | Block::SetextRule | Block::Rule | Block::FenceOpen(_) | Block::FenceClose | Block::TableSep(_) => String::new(),
        Block::Code(_) | Block::IndentCode | Block::FrontMatter => l.text.clone(),
        Block::Html | Block::Comment => l.text.trim().to_string(),
        Block::Quote(_, inner) => row_text(&MdLine { block: (**inner).clone(), content: m.content.clone(), cells: vec![] }, l),
        Block::TableRow { table, .. } => (0..table.cols.len()).map(|c| markdown::plain(m.cells.get(c).map(String::as_str).unwrap_or(""))).collect::<Vec<_>>().join("\t"),
        Block::Heading(_) | Block::SetextText(_) | Block::Para | Block::Item(..) | Block::ItemCont(_) => markdown::plain(&m.content),
    }
}

/// Lay out one Markdown line in `w` points. `fg` is the line's text colour (it follows the
/// added/removed colours); `l` gives code lines their syntax colours.
pub fn layout(ui: &Ui, pal: &Palette, m: &MdLine, l: &DiffLine, fg: Color32, w: f32, line_h: f32) -> MdRow {
    let muted = theme::with_alpha(fg, 0.62);
    match &m.block {
        Block::Blank => MdRow { height: line_h, items: vec![] },
        Block::Heading(n) | Block::SetextText(n) => {
            let g = spans_galley(ui, pal, &markdown::inline(&m.content), heading_size(*n), true, if *n == 6 { muted } else { fg }, w);
            let pad = if *n <= 2 { 10.0 } else { 6.0 };
            let mut row = text_row(g, 0.0, fg, line_h, pad);
            if *n <= 2 && matches!(m.block, Block::Heading(_)) {
                let y = row.height - 1.5;
                row.items.push(Item::Line(pos2(0.0, y), pos2(w, y), Stroke::new(1.0, rule_color(fg))));
            }
            row
        }
        Block::SetextRule => MdRow { height: line_h, items: vec![Item::Line(pos2(0.0, 1.5), pos2(w, 1.5), Stroke::new(1.0, rule_color(fg)))] },
        Block::Para => text_row(spans_galley(ui, pal, &markdown::inline(&m.content), BODY, false, fg, w), 0.0, fg, line_h, 3.0),
        Block::ItemCont(level) => {
            let x = LIST_INDENT * (*level as f32 + 1.0);
            text_row(spans_galley(ui, pal, &markdown::inline(&m.content), BODY, false, fg, w - x), x, fg, line_h, 3.0)
        }
        Block::Item(level, marker) => {
            let x = LIST_INDENT * (*level as f32 + 1.0);
            let g = spans_galley(ui, pal, &markdown::inline(&m.content), BODY, false, fg, w - x);
            let first_h = g.rows.first().map(|r| r.height()).unwrap_or(BODY);
            let mut row = text_row(g, x, fg, line_h, 3.0);
            let y0 = match row.items.first() {
                Some(Item::Text(at, _, _)) => at.y,
                _ => 0.0,
            };
            let cy = y0 + first_h / 2.0;
            match marker {
                Marker::Bullet => match level % 3 {
                    0 => row.items.push(Item::Dot(pos2(x - 10.0, cy), 2.6, fg)),
                    1 => row.items.push(Item::Ring(pos2(x - 10.0, cy), 2.6, Stroke::new(1.1, fg))),
                    _ => row.items.push(Item::Fill(Rect::from_center_size(pos2(x - 10.0, cy), vec2(4.5, 4.5)), fg, egui::CornerRadius::ZERO)),
                },
                Marker::Ordered(n) => {
                    let ng = ui.ctx().fonts_mut(|f| f.layout_no_wrap(n.clone(), FontId::proportional(BODY), fg));
                    row.items.push(Item::Label(vec2(x - 5.0 - ng.size().x, y0), ng, fg));
                }
                Marker::Task(done) => {
                    // Drawn like the app's checkboxes.
                    let b = Rect::from_center_size(pos2(x - 10.0, cy), vec2(12.0, 12.0));
                    let blue = if pal.dark { theme::hsl(210.0, 65.0, 70.0) } else { theme::hsl(210.0, 100.0, 40.0) };
                    row.items.push(Item::Fill(b, if pal.dark { pal.detail_bg } else { Color32::WHITE }, egui::CornerRadius::same(2)));
                    row.items.push(Item::Box(b, Stroke::new(1.0, if *done { blue } else { Color32::from_rgb(0xa6, 0xa6, 0xa6) })));
                    if *done {
                        let p = |dx: f32, dy: f32| pos2(b.min.x + dx * 12.0 / 13.0, b.min.y + dy * 12.0 / 13.0);
                        let s = Stroke::new(1.6, blue);
                        row.items.push(Item::Line(p(3.4, 6.6), p(5.9, 9.0), s));
                        row.items.push(Item::Line(p(5.9, 9.0), p(9.6, 3.9), s));
                    }
                }
            }
            row
        }
        Block::Quote(depth, inner) => {
            let qi = 10.0 * *depth as f32 + 6.0;
            let inner_line = MdLine { block: (**inner).clone(), content: m.content.clone(), cells: vec![] };
            let mut row = layout(ui, pal, &inner_line, l, muted, w - qi, line_h).shift(qi);
            for k in 0..*depth {
                let x = 2.0 + 10.0 * k as f32;
                row.items.insert(0, Item::Fill(Rect::from_min_max(pos2(x, 0.0), pos2(x + 3.0, row.height)), theme::with_alpha(fg, 0.22), egui::CornerRadius::ZERO));
            }
            row
        }
        Block::FenceOpen(lang) => {
            let mut items = vec![Item::Fill(Rect::from_min_max(pos2(0.0, 4.0), pos2(w, line_h)), code_bg(pal), egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 })];
            if !lang.is_empty() {
                let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(lang.clone(), theme::small_font(), muted));
                items.push(Item::Label(vec2(w - 8.0 - g.size().x, (4.0 + line_h - g.size().y) / 2.0), g, muted));
            }
            MdRow { height: line_h, items }
        }
        Block::FenceClose => MdRow { height: line_h, items: vec![Item::Fill(Rect::from_min_max(pos2(0.0, 0.0), pos2(w, line_h - 4.0)), code_bg(pal), egui::CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 })] },
        Block::Code(_) | Block::IndentCode | Block::FrontMatter => {
            let g = crate::view_detail::line_galley(ui, pal, l, if m.block == Block::FrontMatter { muted } else { fg }, w - 16.0, None);
            let mut row = text_row(g, 8.0, fg, line_h, 0.0);
            let bg = if m.block == Block::FrontMatter { fade(code_bg(pal), 0.5) } else { code_bg(pal) };
            row.items.insert(0, Item::Fill(Rect::from_min_max(pos2(0.0, 0.0), pos2(w, row.height)), bg, egui::CornerRadius::ZERO));
            row
        }
        Block::Rule => MdRow { height: line_h, items: vec![Item::Line(pos2(0.0, line_h / 2.0), pos2(w, line_h / 2.0), Stroke::new(2.0, rule_color(fg)))] },
        Block::Html | Block::Comment => {
            let spans = vec![Span { text: l.text.trim().to_string(), italic: true, ..Default::default() }];
            text_row(spans_galley(ui, pal, &spans, BODY - 1.0, false, muted, w), 0.0, muted, line_h, 2.0)
        }
        Block::TableSep(t) => {
            let ws = col_widths(ui, t, w);
            let tw: f32 = ws.iter().sum();
            MdRow { height: line_h, items: vec![Item::Line(pos2(0.0, line_h / 2.0), pos2(tw, line_h / 2.0), Stroke::new(2.0, rule_color(fg)))] }
        }
        Block::TableRow { header, table } => {
            let ws = col_widths(ui, table, w);
            let mut cells = vec![];
            let mut h = line_h;
            for (c, cw) in ws.iter().enumerate() {
                let text = m.cells.get(c).cloned().unwrap_or_default();
                let g = spans_galley(ui, pal, &markdown::inline(&text), BODY, *header, fg, cw - 16.0);
                h = h.max(g.size().y + 8.0);
                cells.push(g);
            }
            let mut items = vec![];
            let tw: f32 = ws.iter().sum();
            let border = Stroke::new(1.0, rule_color(fg));
            if *header {
                items.push(Item::Fill(Rect::from_min_max(pos2(0.0, 0.0), pos2(tw, h)), fade(code_bg(pal), 0.8), egui::CornerRadius::ZERO));
                items.push(Item::Line(pos2(0.0, 0.5), pos2(tw, 0.5), border));
            }
            let mut x = 0.0;
            for (c, g) in cells.into_iter().enumerate() {
                let cw = ws[c];
                let gx = match table.aligns.get(c).copied().unwrap_or(Align::Left) {
                    Align::Left => x + 8.0,
                    Align::Center => x + (cw - g.size().x) / 2.0,
                    Align::Right => x + cw - 8.0 - g.size().x,
                };
                items.push(Item::Line(pos2(x + 0.5, 0.0), pos2(x + 0.5, h), border));
                items.push(Item::Text(vec2(gx.round(), ((h - g.size().y) / 2.0).round()), g, fg));
                x += cw;
            }
            items.push(Item::Line(pos2(tw - 0.5, 0.0), pos2(tw - 0.5, h), border));
            items.push(Item::Line(pos2(0.0, h - 0.5), pos2(tw, h - 0.5), border));
            MdRow { height: h, items }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> DiffLine {
        DiffLine { kind: crate::git::LineKind::Added, text: text.into(), old_no: None, new_no: Some(1), changed: vec![], strong: false, hl: None, md: None }
    }

    /// Every kind of line lays out at least one line tall, wraps inside the width it's given,
    /// and a heading is taller than body text.
    #[test]
    fn every_block_lays_out_inside_its_width() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let pal = Palette::light();
        let md = "# Big title\n\nA paragraph with **bold**, *italic*, `code` and a [link](https://x.y) that goes on long enough to need wrapping in a narrow column of text.\n\n- item\n  - nested [ ] item\n- [x] done\n1. one\n\n> a quote\n\n```rust\nfn main() {}\n```\n\n| A | B |\n|---|--:|\n| 1 | 22 |\n\n---\n<!-- c -->\n";
        let lines: Vec<&str> = md.lines().collect();
        let roles = crate::markdown::classify(&lines);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let w = 260.0;
            let mut heights = vec![];
            for (m, t) in roles.iter().zip(lines.iter()) {
                let row = layout(ui, &pal, m, &line(t), pal.diff_fg, w, 17.0);
                // What's selected and copied is exactly what's shown.
                let shown: Vec<String> = row.texts().map(|(_, g)| g.text().to_string()).collect();
                assert_eq!(shown.join("\t"), row_text(m, &line(t)), "{t:?}");
                assert!(row.height >= 17.0, "{t:?}");
                for it in &row.items {
                    if let Item::Text(at, g, _) = it {
                        assert!(at.x + g.size().x <= w + 1.0, "{t:?} overflows: {} + {}", at.x, g.size().x);
                    }
                }
                heights.push(row.height);
            }
            assert!(heights[0] > heights[4] + 8.0, "a heading is taller than a one-line item: {heights:?}");
            assert!(heights[2] > 17.0 * 2.0, "the long paragraph wraps: {heights:?}");
        });
        out.textures_delta.clear();
    }
}
