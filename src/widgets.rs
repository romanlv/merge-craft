//! Small drawing helpers: themed buttons, labels that cut off with "…", and the
//! toolbar icons (drawn as simple shapes).

use crate::theme::{self, Palette};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

pub fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(4.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x)
}

/// A button drawn like the theme's `button_control`: flat rounded fill, centred label.
pub fn button(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, min: Vec2) -> Response {
    let font = theme::ui_font();
    let w = text_width(ui, text, font.clone()) + 20.0;
    let size = vec2(w.max(min.x), min.y.max(21.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let mut fill = bg;
        if resp.is_pointer_button_down_on() {
            fill = shade(bg, -0.08);
        } else if resp.hovered() {
            fill = shade(bg, 0.06);
        }
        ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Lighten (amount > 0) or darken (amount < 0) a colour, keeping alpha.
pub fn shade(c: Color32, amount: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| {
        let v = v as f32;
        let out = if amount >= 0.0 { v + (255.0 - v) * amount } else { v * (1.0 + amount) };
        out.clamp(0.0, 255.0) as u8
    };
    let a2 = if a < 255 { (a as f32 * (1.0 + amount.abs() * 2.0)).min(255.0) as u8 } else { a };
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a2)
}

pub fn bold_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.label(egui::RichText::new(text).font(theme::bold_font()).color(color))
}

/// Disclosure triangle (theme `disclosure_button_control`).
pub fn disclosure(painter: &egui::Painter, center: Pos2, expanded: bool, color: Color32) {
    let s = 3.5;
    let pts = if expanded {
        vec![pos2(center.x - s, center.y - s * 0.6), pos2(center.x + s, center.y - s * 0.6), pos2(center.x, center.y + s * 0.8)]
    } else {
        vec![pos2(center.x - s * 0.6, center.y - s), pos2(center.x + s * 0.8, center.y), pos2(center.x - s * 0.6, center.y + s)]
    };
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    SideBar,
    Back,
    Forward,
    Stash,
    PopStash,
    Output,
    Search,
    More,
    Pull,
    Push,
    Dropdown,
    Close,
    Plus,
}

pub fn draw_icon(p: &egui::Painter, icon: Icon, c: Pos2, color: Color32) {
    let st = Stroke::new(1.6, color);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(c.x + x0, c.y + y0), pos2(c.x + x1, c.y + y1));
    match icon {
        Icon::SideBar => {
            p.rect_stroke(r(-8.0, -6.0, 8.0, 6.0), CornerRadius::same(2), st, StrokeKind::Inside);
            p.line_segment([pos2(c.x - 3.0, c.y - 6.0), pos2(c.x - 3.0, c.y + 6.0)], st);
        }
        Icon::Back | Icon::Forward => {
            let d = if icon == Icon::Back { 1.0 } else { -1.0 };
            p.line_segment([pos2(c.x + 3.0 * d, c.y - 6.0), pos2(c.x - 3.0 * d, c.y)], st);
            p.line_segment([pos2(c.x - 3.0 * d, c.y), pos2(c.x + 3.0 * d, c.y + 6.0)], st);
        }
        Icon::Stash => {
            // Lines dropping onto a shelf (the stash glyph).
            p.line_segment([pos2(c.x - 5.0, c.y - 6.0), pos2(c.x + 5.0, c.y - 6.0)], st);
            p.line_segment([pos2(c.x - 5.0, c.y - 2.5), pos2(c.x + 5.0, c.y - 2.5)], st);
            p.add(egui::Shape::convex_polygon(vec![pos2(c.x - 4.5, c.y + 0.5), pos2(c.x + 4.5, c.y + 0.5), pos2(c.x, c.y + 4.5)], color, Stroke::NONE));
            p.line_segment([pos2(c.x - 7.0, c.y + 7.0), pos2(c.x + 7.0, c.y + 7.0)], st);
        }
        Icon::PopStash => {
            // An eject-style triangle over a bar.
            p.add(egui::Shape::convex_polygon(vec![pos2(c.x - 6.5, c.y + 2.0), pos2(c.x + 6.5, c.y + 2.0), pos2(c.x, c.y - 6.0)], color, Stroke::NONE));
            p.line_segment([pos2(c.x - 7.0, c.y + 6.5), pos2(c.x + 7.0, c.y + 6.5)], st);
        }
        Icon::Output => {
            p.rect_stroke(r(-8.0, -6.5, 8.0, 6.5), CornerRadius::same(2), st, StrokeKind::Inside);
            p.line_segment([pos2(c.x - 5.0, c.y - 2.5), pos2(c.x - 2.0, c.y)], st);
            p.line_segment([pos2(c.x - 2.0, c.y), pos2(c.x - 5.0, c.y + 2.5)], st);
            p.line_segment([pos2(c.x, c.y + 3.0), pos2(c.x + 4.5, c.y + 3.0)], st);
        }
        Icon::Search => {
            p.circle_stroke(pos2(c.x - 1.5, c.y - 1.5), 5.0, st);
            p.line_segment([pos2(c.x + 2.0, c.y + 2.0), pos2(c.x + 6.5, c.y + 6.5)], st);
        }
        Icon::More => {
            for dx in [-5.5, 0.0, 5.5] {
                p.circle_filled(pos2(c.x + dx, c.y), 1.6, color);
            }
        }
        Icon::Pull | Icon::Push => {
            let d = if icon == Icon::Pull { 1.0 } else { -1.0 };
            p.line_segment([pos2(c.x, c.y - 7.0 * d), pos2(c.x, c.y + 6.0 * d)], st);
            p.line_segment([pos2(c.x - 4.5, c.y + 1.5 * d), pos2(c.x, c.y + 6.5 * d)], st);
            p.line_segment([pos2(c.x + 4.5, c.y + 1.5 * d), pos2(c.x, c.y + 6.5 * d)], st);
        }
        Icon::Dropdown => {
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - 3.5, c.y - 1.5), pos2(c.x + 3.5, c.y - 1.5), pos2(c.x, c.y + 2.5)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Close => {
            let st = Stroke::new(1.3, color);
            p.line_segment([pos2(c.x - 3.5, c.y - 3.5), pos2(c.x + 3.5, c.y + 3.5)], st);
            p.line_segment([pos2(c.x + 3.5, c.y - 3.5), pos2(c.x - 3.5, c.y + 3.5)], st);
        }
        Icon::Plus => {
            let st = Stroke::new(1.4, color);
            p.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], st);
            p.line_segment([pos2(c.x, c.y - 5.0), pos2(c.x, c.y + 5.0)], st);
        }
    }
}

/// `annotation`, cut to at most `max_w` of text.
#[allow(clippy::too_many_arguments)]
pub fn annotation_w(
    painter: &egui::Painter,
    ui: &Ui,
    right_x: f32,
    cy: f32,
    text: &str,
    bg: Color32,
    fg: Color32,
    border_left: Option<Color32>,
    max_w: f32,
) -> f32 {
    let font = theme::ui_font();
    let g = elided(ui, text, font, fg, max_w.max(30.0));
    // commit_annotation bordered: content_margin [10, 0, 4, 0], border_width [4, 0, 0, 0], radius 3.
    let left_pad = if border_left.is_some() { 10.0 } else { 5.0 };
    let w = g.size().x + left_pad + 5.0;
    let h = 17.0;
    let rect = Rect::from_min_size(pos2(right_x - w, cy - h / 2.0), vec2(w, h));
    painter.rect_filled(rect, CornerRadius::same(3), bg);
    if let Some(bc) = border_left {
        let br = Rect::from_min_size(rect.min, vec2(4.0, h));
        painter.rect_filled(br, CornerRadius { nw: 3, sw: 3, ne: 0, se: 0 }, bc);
    }
    painter.galley(pos2(rect.min.x + left_pad, cy - g.size().y / 2.0), g, fg);
    w
}

/// The stash label (stash_annotation): text in stash_ann_fg inside a 1pt rounded outline of
/// stash_ann_bg, nothing filled.
pub fn outlined_annotation(painter: &egui::Painter, ui: &Ui, right_x: f32, cy: f32, text: &str, fg: Color32, border: Color32) -> f32 {
    let g = elided(ui, text, theme::ui_font(), fg, 400.0);
    let w = g.size().x + 10.0;
    let h = 17.0;
    let rect = Rect::from_min_size(pos2(right_x - w, cy - h / 2.0), vec2(w, h));
    painter.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, border), StrokeKind::Inside);
    painter.galley(pos2(rect.min.x + 5.0, cy - g.size().y / 2.0), g, fg);
    w
}

/// How long an armed hazard button stays armed after the pointer leaves it
/// (1500 ms).
pub const HAZARD_DISARM_SECS: f64 = 1.5;

/// A hazard button: the first click arms it (red, "Delete!", with a
/// "Click again to confirm" tip under it), a second click does the action. If the pointer
/// leaves it, it turns back into a normal button after 1.5 s; coming back cancels that.
/// Returns true when the action is confirmed.
pub fn hazard_button(ui: &mut Ui, pal: &Palette, text: &str, bg: Color32, fg: Color32, min: Vec2, id: egui::Id) -> bool {
    let now = ui.input(|i| i.time);
    // --arm <label>: start with that button armed (to photograph the armed state).
    let arm = &crate::startup::StartOptions::current().photo.arm;
    if arm.as_deref() == Some(text) && !ui.data(|d| d.get_temp::<bool>(id.with("armed_once")).unwrap_or(false)) {
        ui.data_mut(|d| {
            d.insert_temp(id.with("armed_once"), true);
            d.insert_temp::<Option<f64>>(id, None);
        });
    }
    // Stored per button: Some(None) = armed, pointer on it; Some(Some(t)) = armed, left at t.
    let state: Option<Option<f64>> = ui.data(|d| d.get_temp(id));
    let armed = state.is_some();
    let (label, fill, text_c) = if armed { (format!("{text}!"), Color32::from_rgb(0xdc, 0x60, 0x63), Color32::WHITE) } else { (text.to_string(), bg, fg) };
    let resp = button(ui, &label, fill, text_c, min);
    let mut confirmed = false;
    if resp.clicked() {
        if armed {
            confirmed = true;
            ui.data_mut(|d| d.remove::<Option<f64>>(id));
        } else {
            ui.data_mut(|d| d.insert_temp::<Option<f64>>(id, None));
        }
    } else if armed {
        // (With --arm, the photographed button behaves as if the pointer were on it.)
        if resp.hovered() || arm.as_deref() == Some(text) {
            ui.data_mut(|d| d.insert_temp::<Option<f64>>(id, None));
        } else {
            let left = state.flatten().unwrap_or(now);
            if now - left > HAZARD_DISARM_SECS {
                ui.data_mut(|d| d.remove::<Option<f64>>(id));
            } else {
                ui.data_mut(|d| d.insert_temp::<Option<f64>>(id, Some(left)));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    let still_armed = ui.data(|d| d.get_temp::<Option<f64>>(id)).is_some();
    if still_armed {
        confirm_hint(ui.ctx(), pal, resp.rect, id);
    }
    confirmed
}

/// The yellow "Click again to confirm" tip (hint_bg) with a small pointer up to the button.
fn confirm_hint(ctx: &egui::Context, pal: &Palette, under: Rect, id: egui::Id) {
    let text = "Click again to confirm";
    let font = theme::ui_font();
    let w = ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::BLACK).size().x) + 20.0;
    let h = 24.0;
    let top = under.max.y + 6.0;
    let rect = Rect::from_min_size(pos2(under.center().x - w / 2.0, top), vec2(w, h));
    egui::Area::new(id.with("hint")).order(egui::Order::Tooltip).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
        let p = ui.painter();
        let fill = Color32::from_rgb(0xff, 0xdd, 0x80);
        p.add(egui::Shape::convex_polygon(
            vec![pos2(under.center().x - 6.0, top + 0.5), pos2(under.center().x, top - 6.0), pos2(under.center().x + 6.0, top + 0.5)],
            fill,
            Stroke::NONE,
        ));
        p.rect_filled(rect, CornerRadius::same(3), fill);
        p.text(rect.center(), Align2::CENTER_CENTER, text, font, if pal.dark { Color32::BLACK } else { Color32::BLACK });
        ui.allocate_rect(rect, Sense::hover());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        ctx: egui::Context,
        time: f64,
        confirmed: usize,
    }

    impl Harness {
        fn new() -> Self {
            Harness { ctx: egui::Context::default(), time: 0.0, confirmed: 0 }
        }
        /// One frame at `time`, with these events; draws the button at (100, 100).
        fn frame(&mut self, events: Vec<egui::Event>) -> bool {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let pal = Palette::light();
            let mut armed = false;
            let mut confirmed = 0;
            let mut out = self.ctx.run_ui(raw, |ui| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(100.0, 100.0), vec2(110.0, 26.0))));
                let id = egui::Id::unique("test_hazard");
                if hazard_button(&mut child, &pal, "Discard", pal.button_bg, pal.button_fg, vec2(110.0, 26.0), id) {
                    confirmed += 1;
                }
                armed = ui.data(|d| d.get_temp::<Option<f64>>(id)).is_some();
            });
            out.textures_delta.clear();
            self.confirmed += confirmed;
            armed
        }
        fn click(&mut self, at: egui::Pos2) -> bool {
            let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            self.frame(vec![egui::Event::PointerMoved(at), b(true)]);
            self.time += 0.05;
            self.frame(vec![b(false)])
        }
        fn hover(&mut self, at: egui::Pos2, secs: f64) -> bool {
            let mut armed = false;
            let steps = (secs / 0.1).ceil() as usize;
            for _ in 0..steps.max(1) {
                self.time += 0.1;
                armed = self.frame(vec![egui::Event::PointerMoved(at)]);
            }
            armed
        }
    }

    /// The checkbox toggles on click, and its border stands out from its fill in both themes.
    #[test]
    fn checkbox_toggles_and_is_visible() {
        let ctx = egui::Context::default();
        let mut value = false;
        let run = |events: Vec<egui::Event>, value: &mut bool| {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0))), events, ..Default::default() };
            let pal = Palette::light();
            let mut out = ctx.run_ui(raw, |ui| {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(20.0, 20.0), vec2(300.0, 20.0))));
                checkbox(&mut child, &pal, value, "Include untracked files in the stash");
            });
            out.textures_delta.clear();
        };
        run(vec![], &mut value);
        let at = pos2(26.0, 30.0);
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(vec![egui::Event::PointerMoved(at), b(true)], &mut value);
        run(vec![b(false)], &mut value);
        assert!(value, "a click ticks it");
        run(vec![egui::Event::PointerMoved(at), b(true)], &mut value);
        run(vec![b(false)], &mut value);
        assert!(!value, "a second click unticks it");
        // Contrast: unchecked border #a6a6a6 against a white (light) / panel (dark) fill.
        let luma = |c: Color32| { let [r, g, b, _] = c.to_srgba_unmultiplied(); 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32 };
        let border = Color32::from_rgb(0xa6, 0xa6, 0xa6);
        assert!((luma(Color32::WHITE) - luma(border)).abs() > 60.0);
        assert!((luma(Palette::dark().detail_bg) - luma(border)).abs() > 60.0);
    }

    #[test]
    fn hazard_button_needs_a_second_click_and_disarms() {
        let on = pos2(150.0, 113.0);
        let away = pos2(500.0, 400.0);
        let mut h = Harness::new();
        h.frame(vec![]);
        // First click: armed, nothing done.
        assert!(h.click(on), "the first click arms it");
        assert_eq!(h.confirmed, 0);
        // Second click: confirmed and back to normal.
        h.time += 0.3;
        assert!(!h.click(on), "the second click does it and disarms");
        assert_eq!(h.confirmed, 1);
        // Arm, leave for longer than 1.5 s: it turns back into a normal button.
        h.time += 0.3;
        assert!(h.click(on));
        assert!(h.hover(away, 1.0), "still armed 1 s after leaving");
        assert!(!h.hover(away, 0.8), "back to normal after 1.5 s away");
        // So the next click only arms it again.
        h.time += 0.3;
        assert!(h.click(on));
        assert_eq!(h.confirmed, 1);
        // Leaving briefly and coming back keeps it armed (the countdown is cancelled).
        assert!(h.hover(away, 1.0));
        assert!(h.hover(on, 2.0), "hovering it again cancels the countdown");
        h.time += 0.1;
        h.click(on);
        assert_eq!(h.confirmed, 2);
    }
}

/// A checkbox: a 13 pt square, 1 pt border, slightly
/// rounded. Unchecked: checkbox_back fill with the #a6a6a6 border. Checked: the border and a
/// tick in checkbox_selected blue (light hsl(210,100%,40%), dark hsl(210,65%,70%)).
pub fn checkbox(ui: &mut Ui, pal: &Palette, value: &mut bool, label: &str) -> Response {
    let font = theme::ui_font();
    let text_w = text_width(ui, label, font.clone());
    let size = vec2(13.0 + 7.0 + text_w, 20.0_f32.max(ui.spacing().interact_size.y));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bx = Rect::from_min_size(pos2(rect.min.x, rect.center().y - 6.5), vec2(13.0, 13.0));
        let (back, blue, border_off) = if pal.dark {
            (pal.detail_bg, theme::hsl(210.0, 65.0, 70.0), Color32::from_rgb(0xa6, 0xa6, 0xa6))
        } else {
            (Color32::WHITE, theme::hsl(210.0, 100.0, 40.0), Color32::from_rgb(0xa6, 0xa6, 0xa6))
        };
        p.rect_filled(bx, CornerRadius::same(2), back);
        let border = if *value { blue } else if resp.hovered() { widgets_shade_border(border_off, pal.dark) } else { border_off };
        p.rect_stroke(bx, CornerRadius::same(2), Stroke::new(1.0, border), StrokeKind::Inside);
        if *value {
            // The tick, as in checkbox_check.png (in the 13 pt box: 3.3,6.4 -> 6,8.8 -> 9.2,3.9).
            let pt = |x: f32, y: f32| pos2(bx.min.x + x, bx.min.y + y);
            let st = Stroke::new(1.6, blue);
            p.line_segment([pt(3.4, 6.6), pt(5.9, 9.0)], st);
            p.line_segment([pt(5.9, 9.0), pt(9.6, 3.9)], st);
        }
        p.text(pos2(bx.max.x + 7.0, rect.center().y), Align2::LEFT_CENTER, label, font, pal.text_heading);
    }
    resp
}

fn widgets_shade_border(c: Color32, dark: bool) -> Color32 {
    shade(c, if dark { 0.25 } else { -0.2 })
}

/// Joined toggle buttons (the theme's toggle_button left/right): the chosen one is filled with
/// toggle_button_bg, the others only outlined in it (1pt), hover fills 30%. Returns the index
/// clicked. `details` uses toggle_button_bg-details (dark #586067), for the details panel.
pub fn segmented(ui: &mut Ui, pal: &Palette, r: Rect, labels: &[&str], selected: usize, id: egui::Id, details: bool) -> Option<usize> {
    let (bg, fg, fg_on) = if pal.dark {
        (if details { Color32::from_rgb(0x58, 0x60, 0x67) } else { Color32::from_rgb(0x3b, 0x42, 0x48) }, pal.text, pal.text_heading)
    } else {
        // medium_gray a(0.5); medium_gray l(-10%); dark_gray-light
        (crate::theme::hsla(210.0, 10.0, 50.0, 0.5), crate::theme::hsl(210.0, 10.0, 40.0), crate::theme::hsl(210.0, 10.0, 30.0))
    };
    let n = labels.len().max(1);
    let bw = r.width() / n as f32;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let br = Rect::from_min_size(egui::pos2(r.min.x + bw * i as f32, r.min.y), egui::vec2(bw, r.height()));
        let corners = egui::CornerRadius {
            nw: if i == 0 { 2 } else { 0 },
            sw: if i == 0 { 2 } else { 0 },
            ne: if i + 1 == n { 2 } else { 0 },
            se: if i + 1 == n { 2 } else { 0 },
        };
        let resp = ui.interact(br, id.with(i), Sense::click());
        let on = i == selected;
        if on {
            ui.painter().rect_filled(br, corners, bg);
        } else {
            if resp.hovered() {
                ui.painter().rect_filled(br, corners, crate::theme::with_alpha(bg, 0.3 * bg.a() as f32 / 255.0));
            }
            ui.painter().rect_stroke(br, corners, Stroke::new(1.0, bg), egui::StrokeKind::Inside);
        }
        ui.painter().text(br.center(), egui::Align2::CENTER_CENTER, *label, crate::theme::ui_font(), if on { fg_on } else { fg });
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}
