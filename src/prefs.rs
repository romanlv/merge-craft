//! The Preferences dialog (⌘,): section names on the left
//! (General, Diffs), and for each preference a title, a line of help text and a choice.

use crate::app::{MergeApp, PrefSection, ThemeMode};
use crate::theme;
use crate::widgets;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, pos2, vec2};

impl MergeApp {
    pub fn prefs_ui(&mut self, ctx: &egui::Context) {
        if !self.prefs_open {
            return;
        }
        let pal = self.pal.clone();
        let screen = ctx.content_rect();
        // A dialog over the window (dimmed behind it), sized to its content; Esc, Close or a
        // click outside closes it.
        let id = egui::Id::unique("preferences");
        let modal = egui::Modal::new(id).area(egui::Modal::default_area(id).fade_in(false)).frame(
            egui::Frame::NONE.fill(pal.header_bg).corner_radius(8).inner_margin(egui::Margin::same(20)).stroke(Stroke::new(1.0, theme::with_alpha(pal.border, 0.8))),
        );
        let mut close = false;
        let shown = modal.show(ctx, |ui| {
            let size = vec2(780.0_f32.min(screen.width() - 80.0), 540.0_f32.min(screen.height() - 120.0));
            let (page, _) = ui.allocate_exact_size(size, Sense::hover());
            let left_w = 170.0;
            let left = Rect::from_min_size(page.min, vec2(left_w, page.height()));
            let right = Rect::from_min_max(pos2(left.max.x + 16.0, page.min.y), page.max);

            // Title and Close.
            ui.painter().text(pos2(left.min.x + 4.0, left.min.y + 2.0), Align2::LEFT_TOP, "Preferences", egui::FontId::new(17.0, theme::bold_family()), pal.text_heading);
            let cr = Rect::from_min_size(pos2(page.max.x - 80.0, page.min.y - 2.0), vec2(80.0, 24.0));
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(cr));
            if widgets::button(&mut cui, "Close", pal.header_btn, pal.button_fg, vec2(80.0, 24.0)).on_hover_text("Close Preferences (Esc)").clicked() {
                close = true;
            }

            // Section list (preferences_section_table).
            let table_bg = if pal.dark { theme::hsl(210.0, 10.0, 19.0) } else { theme::hsl(210.0, 10.0, 70.0) };
            let list = Rect::from_min_size(pos2(left.min.x, left.min.y + 36.0), vec2(left_w, 2.0 * 30.0 + 8.0));
            ui.painter().rect_filled(list, 5, theme::with_alpha(table_bg, if pal.dark { 1.0 } else { 0.35 }));
            for (i, (sec, name)) in [(PrefSection::General, "General"), (PrefSection::Diffs, "Diffs")].into_iter().enumerate() {
                let r = Rect::from_min_size(pos2(list.min.x + 4.0, list.min.y + 4.0 + i as f32 * 30.0), vec2(left_w - 8.0, 30.0));
                let resp = ui.interact(r, egui::Id::unique(("pref_section", i)), Sense::click());
                let selected = self.pref_section == sec;
                if selected {
                    ui.painter().rect_filled(r, 4, pal.detail_bg);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 4, theme::with_alpha(pal.detail_bg, 0.4));
                }
                ui.painter().text(pos2(r.min.x + 12.0, r.center().y), Align2::LEFT_CENTER, name, if selected { theme::bold_font() } else { theme::ui_font() }, pal.text_heading);
                if resp.clicked() {
                    self.pref_section = sec;
                }
            }

            // The section's preferences.
            let body = Rect::from_min_max(pos2(right.min.x, right.min.y + 36.0), right.max);
            ui.painter().rect_filled(body, 5, pal.detail_bg);
            ui.painter().rect_stroke(body, 5, Stroke::new(1.0, theme::with_alpha(pal.border, 0.6)), egui::StrokeKind::Inside);
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink(20.0)));
            bui.spacing_mut().item_spacing.y = 4.0;
            egui::ScrollArea::vertical().id_salt("prefs_scroll").show(&mut bui, |ui| {
                ui.set_width(body.width() - 40.0);
                match self.pref_section {
                    PrefSection::General => self.general_prefs(ui),
                    PrefSection::Diffs => self.diff_prefs(ui),
                }
            });
        });
        if close || shown.should_close() {
            self.prefs_open = false;
        }
    }

    fn general_prefs(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal.clone();
        pref_title(ui, &pal, "Theme", "Controls the look of the application");
        let ctx = ui.ctx().clone();
        let mut mode = self.theme_mode;
        // Theme options.
        choice(ui, "theme", &mut mode, &[
            (ThemeMode::Auto, "Auto — switches to match the OS appearance"),
            (ThemeMode::Light, "Light"),
            (ThemeMode::Dark, "Dark"),
        ]);
        if mode != self.theme_mode {
            self.set_theme(&ctx, mode);
        }
        if self.theme_mode == ThemeMode::Auto {
            let now = if self.dark { "dark" } else { "light" };
            ui.label(egui::RichText::new(format!("The system appearance is {now} right now.")).font(theme::small_font()).color(pal.help_text));
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Time Format", "Display time in either 12 hour or 24 hour format");
        let mut h24 = self.view.time_24h;
        choice(ui, "time", &mut h24, &[(false, "12 hour"), (true, "24 hour")]);
        if h24 != self.view.time_24h {
            self.view.time_24h = h24;
            crate::git::set_time_24h(h24);
            for t in &mut self.tabs {
                t.detail_cache.clear();
                t.load_selection();
            }
            self.save_settings();
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Commit Date Display", "Which date the commit list shows for each commit");
        let mut cd = self.view.commit_date;
        choice(ui, "commit_date", &mut cd, &[(false, "Author Date"), (true, "Commit Date")]);
        if cd != self.view.commit_date {
            self.view.commit_date = cd;
            self.save_settings();
        }
    }

    fn diff_prefs(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal.clone();
        pref_title(ui, &pal, "Text Diff Style", "Controls the diff style of text-based diffs");
        #[derive(Clone, Copy, PartialEq)]
        enum Style {
            Auto,
            Inline,
            Sbs,
        }
        let cur = if self.view.auto_style { Style::Auto } else if self.view.side_by_side { Style::Sbs } else { Style::Inline };
        let mut st = cur;
        choice(ui, "diff_style", &mut st, &[
            (Style::Auto, "Auto — select diff layout based on available width"),
            (Style::Inline, "Inline"),
            (Style::Sbs, "Side by Side"),
        ]);
        if st != cur {
            self.view.auto_style = st == Style::Auto;
            self.view.side_by_side = st == Style::Sbs;
            self.save_settings();
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Show Whitespace Changes", "Whether to show whitespace changes in diffs");
        let mut show = !self.view.ignore_ws;
        choice(ui, "ws", &mut show, &[(true, "Show"), (false, "Hide")]);
        if show == self.view.ignore_ws {
            self.view.ignore_ws = !show;
            self.apply_view();
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Word Wrap", "Controls when word-wrap is applied to diffs");
        let mut wrap = self.view.wrap;
        choice(ui, "wrap", &mut wrap, &[(true, "Enabled"), (false, "Disabled")]);
        if wrap != self.view.wrap {
            self.view.wrap = wrap;
            self.save_settings();
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Markdown Files", "Show Markdown files (and their diffs) as source text or rendered. Each file can also be switched from its header");
        let mut md = self.view.render_markdown;
        choice(ui, "markdown", &mut md, &[(false, "Show Source"), (true, "Show Rendered")]);
        if md != self.view.render_markdown {
            self.view.render_markdown = md;
            for t in &mut self.tabs {
                t.md_override.clear();
            }
            self.save_settings();
        }
        pref_gap(ui);

        pref_title(ui, &pal, "Untracked Files", "Whether untracked file diffs are expanded or collapsed by default");
        let mut ex = self.view.expand_untracked;
        choice(ui, "untracked", &mut ex, &[(true, "Expand by Default"), (false, "Collapse by Default")]);
        if ex != self.view.expand_untracked {
            self.view.expand_untracked = ex;
            self.save_settings();
        }
    }
}

fn pref_title(ui: &mut egui::Ui, pal: &theme::Palette, title: &str, help: &str) {
    ui.label(egui::RichText::new(title).font(theme::bold_font()).color(pal.text_heading));
    ui.label(egui::RichText::new(help).color(pal.help_text));
    ui.add_space(2.0);
}

fn pref_gap(ui: &mut egui::Ui) {
    ui.add_space(14.0);
}

/// A drop-down of options; writes the chosen value into `value`.
fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, value: &mut T, options: &[(T, &str)]) {
    let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| *l).unwrap_or("");
    egui::ComboBox::from_id_salt(("pref", id)).selected_text(current).width(380.0).show_ui(ui, |ui| {
        for (v, label) in options {
            if ui.selectable_label(value == v, *label).clicked() {
                *value = *v;
            }
        }
    });
    let _ = Color32::TRANSPARENT;
}
