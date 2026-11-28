//! Light and dark palettes, and the colour schemes used for diffs.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

/// hsl(h, s%, l%) -> colour, exactly as CSS defines it.
pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    hsla(h, s, l, 1.0)
}

pub fn hsla(h: f32, s: f32, l: f32, a: f32) -> Color32 {
    let s = s / 100.0;
    let l = l / 100.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(to(r1), to(g1), to(b1), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn gray(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v)
}

pub fn with_alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// Blend `top` (with its alpha) over an opaque `bottom`.
pub fn over(bottom: Color32, top: Color32) -> Color32 {
    let [tr, tg, tb, ta] = top.to_srgba_unmultiplied();
    let [br, bg, bb, _] = bottom.to_srgba_unmultiplied();
    let a = ta as f32 / 255.0;
    let mix = |t: u8, b: u8| (t as f32 * a + b as f32 * (1.0 - a)).round() as u8;
    Color32::from_rgb(mix(tr, br), mix(tg, bg), mix(tb, bb))
}

#[derive(Clone)]
pub struct Palette {
    pub dark: bool,
    pub text: Color32,
    pub text_heading: Color32,
    pub help_text: Color32,

    pub repo_tab_bar_bg: Color32,
    pub repo_tab_selected_bg: Color32,
    pub header_bg: Color32,
    pub header_fg: Color32,

    pub side_bar_bg: Color32,
    pub location_fg: Color32,
    pub location_row_hover: Color32,

    pub commit_list_bg: Color32,
    pub commit_row_selected: Color32,
    pub summary_primary: Color32,
    pub summary_secondary: Color32,
    pub edges: [Color32; 6],
    pub annotation_bg: Color32,
    pub annotation_fg: Color32,
    pub annotation_fg_inverted: Color32,
    pub tag_bg: Color32,
    pub tag_fg: Color32,
    pub stash_fg: Color32,
    pub stash_border: Color32,

    pub detail_bg: Color32,
    pub detail_fg: Color32,
    pub field_name_fg: Color32,
    pub file_header_bg: Color32,
    pub hunk_header_bg: Color32,
    pub untracked_header_bg: Color32,
    pub unmerged_header_bg: Color32,
    pub inserted_ann_bg: Color32,
    pub deleted_ann_bg: Color32,

    pub button_bg: Color32,
    pub button_fg: Color32,
    pub commit_button_bg: Color32,
    pub hazard_bg: Color32,
    pub dialog_bg: Color32,
    pub quick_panel_bg: Color32,
    pub quick_panel_row_bg: Color32,
    pub hint_bg: Color32,
    pub error_fg: Color32,
    pub success_fg: Color32,
    pub link: Color32,

    // diff text (colour scheme)
    pub diff_bg: Color32,
    pub diff_fg: Color32,
    pub diff_gutter_fg: Color32,
    pub diff_deleted: Color32,
    pub diff_deleted_char: Color32,
    pub diff_deleted_fg: Color32,
    pub diff_inserted: Color32,
    pub diff_inserted_char: Color32,
    pub diff_inserted_fg: Color32,
    pub line_selection: Color32,
    pub line_selection_border: Color32,
    pub input_bg: Color32,
    pub border: Color32,
    /// Toolbar button fill (sampled from the reference pictures).
    pub toolbar_btn: Color32,
    /// Grey file-count badge in commit rows.
    pub count_badge_bg: Color32,
    pub title_fg: Color32,
    /// Branch info area in the toolbar.
    pub info_bg: Color32,
    /// Buttons on file headers (Stage / Discard / Unstage) and the "•••" buttons.
    pub header_btn: Color32,
    /// Selected row in the Files list.
    pub file_row_selected: Color32,
    /// Text selection in diffs, its edge, and the caret (diff colour scheme globals).
    pub text_sel: Color32,
    pub caret: Color32,
}

impl Palette {
    /// The light palette.
    pub fn light() -> Self {
        let text = gray(0x40);
        let light_gray = hsl(210.0, 10.0, 93.0);
        let light_gray_medium = hsl(210.0, 5.0, 87.0);
        let light_gray_dark = hsl(210.0, 10.0, 80.0);
        let medium_gray_light = hsl(210.0, 10.0, 70.0);
        let dark_gray_light = hsl(210.0, 10.0, 30.0);
        let light_blue = hsl(210.0, 60.0, 83.0);
        let blue = hsl(210.0, 100.0, 40.0);
        let yellow = hsl(44.0, 100.0, 60.0);
        let diff_bg = hsl(180.0, 9.0, 99.0);
        let diff_fg = hsl(0.0, 0.0, 20.0);
        Self {
            dark: false,
            text,
            text_heading: gray(0x37),
            help_text: with_alpha(text, 0.6),
            repo_tab_bar_bg: medium_gray_light,
            repo_tab_selected_bg: light_gray_dark,
            header_bg: light_gray_dark,
            header_fg: gray(0x37),
            side_bar_bg: light_gray_medium,
            location_fg: dark_gray_light,
            location_row_hover: light_gray_dark,
            commit_list_bg: light_gray,
            // color(var(light_blue) s(- 10%) l(+ 5%))
            commit_row_selected: hsl(210.0, 50.0, 88.0),
            summary_primary: gray(0x04),
            summary_secondary: gray(0x70),
            edges: [
                hsl(210.0, 100.0, 60.0), // blue l(60%)
                hsl(260.0, 80.0, 65.0),  // purple s(80%) l(65%)
                hsl(330.0, 80.0, 60.0),  // magenta
                hsl(32.0, 100.0, 50.0),  // orange s(100%)
                hsl(114.0, 50.0, 50.0),  // green l(50%)
                hsl(180.0, 100.0, 35.0), // teal l(35%)
            ],
            // color(var(blue) a(0.15) s(30%)) over the commit list
            annotation_bg: over(light_gray, hsla(210.0, 30.0, 40.0, 0.15)),
            annotation_fg: text,
            annotation_fg_inverted: Color32::WHITE,
            tag_bg: yellow,
            tag_fg: hsl(44.0, 100.0, 20.0),
            stash_fg: blue,
            stash_border: with_alpha(blue, 0.4),
            detail_bg: diff_bg,
            detail_fg: diff_fg,
            field_name_fg: gray(0x80),
            file_header_bg: light_blue,
            hunk_header_bg: hsl(210.0, 50.0, 93.0),
            untracked_header_bg: hsl(210.0, 10.0, 83.0),
            unmerged_header_bg: hsl(32.0, 60.0, 83.0),
            inserted_ann_bg: hsl(114.0, 40.0, 83.0),
            deleted_ann_bg: hsl(0.0, 40.0, 83.0),
            button_bg: medium_gray_light,
            button_fg: text,
            commit_button_bg: hsl(84.0, 95.0, 80.0),
            hazard_bg: hsl(0.0, 100.0, 50.0),
            dialog_bg: light_gray,
            quick_panel_bg: light_gray,
            quick_panel_row_bg: light_gray_dark,
            hint_bg: hsl(44.0, 100.0, 75.0),
            error_fg: hsl(32.0, 100.0, 40.0),
            success_fg: hsl(114.0, 50.0, 40.0),
            link: with_alpha(blue, 0.8),
            diff_bg,
            diff_fg,
            diff_gutter_fg: gray(0x98),
            diff_deleted: hsl(0.0, 60.0, 93.0),
            diff_deleted_char: hsl(0.0, 60.0, 85.0),
            diff_deleted_fg: hsl(0.0, 0.0, 0.0), // l(- 20%) of 20% grey
            diff_inserted: hsl(114.0, 60.0, 93.0),
            diff_inserted_char: hsl(114.0, 60.0, 85.0),
            diff_inserted_fg: hsl(0.0, 0.0, 0.0),
            line_selection: Color32::from_rgba_unmultiplied(64, 64, 177, 10),
            line_selection_border: Color32::from_rgba_unmultiplied(64, 64, 117, 50),
            input_bg: Color32::WHITE,
            border: light_gray_dark,
            toolbar_btn: Color32::from_rgb(0xdd, 0xe0, 0xe3),
            count_badge_bg: Color32::from_rgb(0xce, 0xcf, 0xd1),
            title_fg: gray(0x37),
            info_bg: Color32::from_rgb(0xdd, 0xe0, 0xe3),
            header_btn: Color32::from_rgb(0xcb, 0xd1, 0xd5),
            file_row_selected: hsl(210.0, 50.0, 88.0),
            // Selection hsla(204,10%,86%,0.7), with a matching border and a blue caret.
            text_sel: hsla(204.0, 10.0, 80.0, 0.7),
            caret: hsl(180.0, 36.0, 54.0),
        }
    }

    /// The dark palette.
    pub fn dark() -> Self {
        let text = gray(0xaa);
        let heading = gray(0xdd);
        let dark_gray = hsl(210.0, 10.0, 10.0);
        let dark_gray_medium = hsl(210.0, 10.0, 13.0);
        let dark_gray_light = hsl(210.0, 10.0, 16.0);
        let dark_gray_lightest = hsl(210.0, 10.0, 19.0);
        let yellow = hsl(44.0, 100.0, 60.0);
        let red = hsl(0.0, 100.0, 50.0);
        let teal = hsl(180.0, 60.0, 65.0);
        let bg = hsl(210.0, 15.0, 22.0);
        let fg = hsl(219.0, 28.0, 88.0);
        Self {
            dark: true,
            text,
            text_heading: heading,
            help_text: with_alpha(heading, 0.6),
            repo_tab_bar_bg: Color32::BLACK,
            repo_tab_selected_bg: dark_gray_medium,
            header_bg: dark_gray_medium,
            header_fg: heading,
            side_bar_bg: dark_gray_light,
            location_fg: text,
            location_row_hover: bg,
            commit_list_bg: dark_gray_lightest,
            commit_row_selected: hsl(210.0, 10.0, 22.0),
            summary_primary: heading,
            summary_secondary: text,
            edges: [
                hsl(210.0, 65.0, 70.0),
                hsl(260.0, 60.0, 75.0),
                hsl(330.0, 65.0, 65.0),
                hsl(0.0, 70.0, 70.0),
                hsl(44.0, 75.0, 60.0),
                teal,
            ],
            annotation_bg: dark_gray_medium,
            annotation_fg: text,
            annotation_fg_inverted: Color32::BLACK,
            tag_bg: with_alpha(yellow, 0.8),
            tag_fg: dark_gray,
            stash_fg: yellow,
            stash_border: with_alpha(yellow, 0.3),
            detail_bg: bg,
            detail_fg: fg,
            field_name_fg: text,
            file_header_bg: hsl(210.0, 15.0, 33.0),
            hunk_header_bg: hsl(210.0, 15.0, 27.0),
            untracked_header_bg: hsl(210.0, 5.0, 18.0),
            unmerged_header_bg: hsl(210.0, 25.0, 35.0),
            inserted_ann_bg: Color32::from_rgb(0x80, 0x91, 0x91),
            deleted_ann_bg: Color32::from_rgb(0x87, 0x74, 0x74),
            button_bg: with_alpha(Color32::WHITE, 0.3),
            button_fg: heading,
            commit_button_bg: hsl(83.0, 40.0, 44.0),
            hazard_bg: red,
            dialog_bg: dark_gray_light,
            quick_panel_bg: dark_gray_light,
            quick_panel_row_bg: dark_gray,
            hint_bg: hsl(44.0, 60.0, 35.0),
            error_fg: hsl(32.0, 80.0, 60.0),
            success_fg: hsl(120.0, 60.0, 60.0),
            link: hsl(210.0, 65.0, 70.0),
            diff_bg: bg,
            diff_fg: fg,
            diff_gutter_fg: Color32::from_rgb(0x84, 0x8b, 0x95),
            diff_deleted: over(bg, hsla(357.0, 45.0, 60.0, 0.15)),
            diff_deleted_char: over(bg, hsla(357.0, 60.0, 60.0, 0.30)),
            diff_deleted_fg: hsl(219.0, 28.0, 93.0), // l(+ 5%)
            diff_inserted: over(bg, hsla(180.0, 45.0, 60.0, 0.15)),
            diff_inserted_char: over(bg, hsla(180.0, 60.0, 60.0, 0.30)),
            diff_inserted_fg: hsl(219.0, 28.0, 93.0),
            line_selection: with_alpha(hsl(210.0, 65.0, 70.0), 0.05),
            line_selection_border: with_alpha(hsl(210.0, 65.0, 70.0), 0.5),
            input_bg: bg,
            border: Color32::from_rgb(0x3b, 0x42, 0x48),
            // Toolbar buttons.
            toolbar_btn: Color32::from_rgb(0x37, 0x3d, 0x43),
            count_badge_bg: hsl(210.0, 10.0, 30.0),
            title_fg: heading,
            info_bg: Color32::from_rgb(0x2f, 0x34, 0x39),
            header_btn: Color32::from_rgb(0x69, 0x73, 0x7e),
            file_row_selected: Color32::from_rgb(0x48, 0x50, 0x58),
            // Selection hsla(210,13%,40%,0.7), with a matching border and an orange caret.
            text_sel: hsla(210.0, 13.0, 40.0, 0.7),
            caret: hsl(32.0, 93.0, 66.0),
        }
    }

/// A button drawn on `bg`, as the theme does it: button_control's layer1 is button_bg at
    /// opacity 0.6 laid over whatever is behind (light: medium_gray-light; dark: white a(0.3)),
    /// so a button is always a step away from its container. Checked against the pictures:
    /// light on a new-file header gives #b8c0c7 (measured #b9c0c6), on white #cad0d5
    /// (measured #cbd1d5); dark on a file header #69737e (measured #69737e).
    pub fn button_on(&self, bg: Color32) -> Color32 {
        let layer = if self.dark { with_alpha(Color32::WHITE, 0.3 * 0.6) } else { with_alpha(hsl(210.0, 10.0, 70.0), 0.6) };
        over(bg, layer)
    }

    pub fn edge(&self, lane: usize) -> Color32 {
        self.edges[lane % 6]
    }

    /// egui widget styling so stock widgets (text boxes, menus, scroll bars) fit the theme.
    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.override_text_color = Some(self.text);
        v.panel_fill = self.detail_bg;
        v.window_fill = self.dialog_bg;
        v.window_stroke = egui::Stroke::new(1.0, self.border);
        v.extreme_bg_color = self.input_bg;
        v.faint_bg_color = self.commit_list_bg;
        v.selection.bg_fill = if self.dark { hsl(209.0, 13.0, 35.0) } else { hsl(204.0, 10.0, 85.0) };
        v.selection.stroke = egui::Stroke::new(1.0, self.text);
        v.hyperlink_color = self.link;
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.border);
        v.widgets.inactive.weak_bg_fill = self.button_bg;
        v.widgets.inactive.bg_fill = self.button_bg;
        v.widgets.hovered.weak_bg_fill = over(self.header_bg, with_alpha(self.button_bg, 0.85));
        v.widgets.active.weak_bg_fill = self.button_bg;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = egui::CornerRadius::same(3);
            // Icons and the scroll handle take the text colour (egui's default is black
            // on hover, which made the scroll handle a solid black bar).
            w.fg_stroke.color = self.text;
        }
        v.popup_shadow = egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: with_alpha(Color32::BLACK, 0.2) };
        v.window_shadow = egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: with_alpha(Color32::BLACK, 0.25) };
        // Both of egui's styles (its light and dark), so it doesn't matter which one egui
        // thinks is current: setting only the current one left the other with egui's default
        // scroll bars (hidden until hovered, then black on white).
        ctx.all_styles_mut(|s| {
            s.visuals = v.clone();
            // Spacing stays egui's own (item spacing 8x3): the layout was measured against the
            // reference pictures with it.
            s.text_styles.insert(egui::TextStyle::Body, FontId::new(FONT_SIZE, FontFamily::Proportional));
            s.text_styles.insert(egui::TextStyle::Button, FontId::new(FONT_SIZE, FontFamily::Proportional));
            s.text_styles.insert(egui::TextStyle::Small, FontId::new(FONT_SIZE_SM, FontFamily::Proportional));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional));
            s.text_styles.insert(egui::TextStyle::Monospace, FontId::new(MONO_SIZE, FontFamily::Monospace));
            // Scroll bars: a 7pt round-ended handle
            // floating over the content with no track filled behind it; the handle is the text
            // colour at 30% (light: the picture is #4d4d4d at 30%) or 15% (dark: white at 15%),
            // a little stronger under the pointer.
            s.spacing.scroll = egui::style::ScrollStyle {
                floating: true,
                bar_width: 7.0,
                floating_width: 7.0,
                floating_allocated_width: 0.0,
                handle_min_length: 24.0,
                bar_inner_margin: 2.0,
                bar_outer_margin: 2.0,
                foreground_color: true,
                dormant_background_opacity: 0.0,
                active_background_opacity: 0.0,
                interact_background_opacity: 0.0,
                dormant_handle_opacity: if self.dark { 0.15 } else { 0.3 },
                active_handle_opacity: if self.dark { 0.15 } else { 0.3 },
                interact_handle_opacity: if self.dark { 0.28 } else { 0.45 },
                ..egui::style::ScrollStyle::floating()
            };
        });
    }
}

/// font_size / font_size_sm / font_size_lg in the theme; diffs use the editor font (Menlo 12 on macOS).
pub const FONT_SIZE: f32 = 12.0;
pub const FONT_SIZE_SM: f32 = 11.0;
pub const FONT_SIZE_LG: f32 = 13.0;
pub const MONO_SIZE: f32 = 12.0;

pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn italic_family() -> FontFamily {
    FontFamily::Name("italic".into())
}
pub fn italic_font() -> FontId {
    FontId::new(FONT_SIZE, italic_family())
}

pub fn ui_font() -> FontId {
    FontId::new(FONT_SIZE, FontFamily::Proportional)
}
pub fn bold_font() -> FontId {
    FontId::new(FONT_SIZE, bold_family())
}
pub fn small_font() -> FontId {
    FontId::new(FONT_SIZE_SM, FontFamily::Proportional)
}
pub fn mono_font() -> FontId {
    FontId::new(MONO_SIZE, FontFamily::Monospace)
}

/// San Francisco is one variable font file whose default instance is the large "Display"
/// design (optical size 28). At the theme's 12 pt, macOS draws the small "Text" design:
/// optical size 17, the smallest this file has, which is wider and more loosely spaced.
fn ui_coords(weight: f32) -> [(&'static str, f32); 2] {
    [("wght", weight), ("opsz", 17.0)]
}

/// Bold labels (section headings, the HEAD commit) — macOS "bold" system weight.
const BOLD_WEIGHT: f32 = 700.0;

/// The theme asks for the "system" face: San Francisco on macOS. Diffs use Menlo.
pub fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let read = |p: &str| std::fs::read(p).ok();

    let ui_candidates = [
        "/System/Library/Fonts/SFNS.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    let bold_candidates = [
        "/System/Library/Fonts/SFNS.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ];
    let mono_candidates = [
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/SFNSMono.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ];

    let mut bold_names = vec![];
    if let Some((path, bytes)) = ui_candidates.iter().find_map(|p| read(p).map(|b| (*p, b))) {
        let mut fd = FontData::from_owned(bytes);
        if path.ends_with("SFNS.ttf") {
            fd.tweak.coords = egui::epaint::text::VariationCoords::new(ui_coords(400.0));
        }
        defs.font_data.insert("ui".into(), Arc::new(fd));
        defs.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into());
    }
    if let Some((path, bytes)) = bold_candidates.iter().find_map(|p| read(p).map(|b| (*p, b))) {
        let mut fd = FontData::from_owned(bytes);
        if path.ends_with("SFNS.ttf") {
            fd.tweak.coords = egui::epaint::text::VariationCoords::new(ui_coords(BOLD_WEIGHT));
        }
        defs.font_data.insert("ui-bold".into(), Arc::new(fd));
        bold_names.push("ui-bold".to_string());
    }
    if let Some(bytes) = mono_candidates.iter().find_map(|p| read(p)) {
        defs.font_data.insert("mono".into(), Arc::new(FontData::from_owned(bytes)));
        defs.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "mono".into());
    }
    let italic_candidates = [
        "/System/Library/Fonts/SFNSItalic.ttf",
        "C:\\Windows\\Fonts\\segoeuii.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
    ];
    let mut italic_fam = vec![];
    if let Some((path, bytes)) = italic_candidates.iter().find_map(|p| read(p).map(|b| (*p, b))) {
        let mut fd = FontData::from_owned(bytes);
        if path.ends_with("SFNSItalic.ttf") {
            fd.tweak.coords = egui::epaint::text::VariationCoords::new(ui_coords(400.0));
        }
        defs.font_data.insert("ui-italic".into(), Arc::new(fd));
        italic_fam.push("ui-italic".to_string());
    }
    italic_fam.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families.insert(italic_family(), italic_fam);
    let mut bold_fam = bold_names;
    bold_fam.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families.insert(bold_family(), bold_fam);
    ctx.set_fonts(defs);
}


#[cfg(test)]
mod tests {
    use super::*;

    fn luma(c: Color32) -> f32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32
    }

    fn close(a: Color32, b: Color32) -> bool {
        let (x, y) = (a.to_srgba_unmultiplied(), b.to_srgba_unmultiplied());
        (0..3).all(|i| (x[i] as i32 - y[i] as i32).abs() <= 3)
    }

    /// Buttons must stand out from every container they sit on, in both themes.
    #[test]
    fn buttons_stand_out_from_their_container() {
        for pal in [Palette::light(), Palette::dark()] {
            for (name, bg) in [
                ("file header", pal.file_header_bg),
                ("new-file header", pal.untracked_header_bg),
                ("conflict header", pal.unmerged_header_bg),
                ("hunk strip", pal.hunk_header_bg),
                ("details", pal.detail_bg),
            ] {
                let d = (luma(pal.button_on(bg)) - luma(bg)).abs();
                assert!(d >= 10.0, "{} theme, {name}: button only {d:.1} away from its container", if pal.dark { "dark" } else { "light" });
            }
        }
        // And it gives the button colours the design calls for.
        let (l, d) = (Palette::light(), Palette::dark());
        assert!(close(l.button_on(l.untracked_header_bg), Color32::from_rgb(0xb9, 0xc0, 0xc6)));
        assert!(close(l.button_on(l.detail_bg), Color32::from_rgb(0xcb, 0xd1, 0xd5)));
        assert!(close(d.button_on(d.file_header_bg), Color32::from_rgb(0x69, 0x73, 0x7e)));
    }
}
