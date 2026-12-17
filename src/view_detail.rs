//! Right-hand panel: commit / stash details, and the working directory view with
//! staging, hunk and line staging, discarding, and the commit message box.

use crate::app::{Action, FileKey, MergeApp, Selection};
use crate::git::{self, DiffLine, FileDiff, FileStatus, LineKind};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

const LINE_H: f32 = 17.0;
#[cfg(test)]
pub const LINE_H_PUB: f32 = LINE_H;
const MAX_LINES_PER_FILE: usize = 3000;
const AUTO_SBS_MIN_CHARS: f32 = 80.0;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Commit,
    Unstaged,
    Staged,
    Untracked,
}

impl Section {
    fn key(&self) -> &'static str {
        match self {
            Section::Commit => "commit",
            Section::Unstaged => "unstaged",
            Section::Staged => "staged",
            Section::Untracked => "untracked",
        }
    }
}

enum Ev {
    Toggle(String),
    ExpandUntracked(String),
    StageFile(String),
    UnstageFile(String),
    DiscardFile(String),
    DeleteUntracked(String),
    Hunk { section: Section, file: usize, hunk: usize, discard: bool },
    Select(Selection),
    /// Revert File / Cherry Pick File from a commit.
    CommitFile { path: String, revert: bool },
    /// Revert Hunk / Cherry Pick Hunk from a commit.
    CommitHunk { file: usize, hunk: usize, revert: bool },
    CreatePatch(String),
    ToggleFull(String),
    FileHistory(String),
    ToggleWrap,
    /// The Source | Rendered switch of a Markdown file.
    SetRendered { path: String, on: bool },
    SelStart { key: String, side: u8, pos: crate::app::SelPos, extend: bool },
    SelMove { key: String, side: u8, pos: crate::app::SelPos },
    SelRange { key: String, side: u8, anchor: crate::app::SelPos, head: crate::app::SelPos },
    SelLine { key: String, side: u8, hunk: usize, line: usize, extend: bool },
    CopySelection,
    /// A confirmed hazard button: do it now (no dialog).
    Do(Action),
}

impl MergeApp {
    pub fn details_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.sel_dragging && !ui.input(|i| i.pointer.primary_down()) {
            tab.sel_dragging = false;
        }
        if let Some(t) = self.copy_request.take() {
            ui.ctx().copy_text(t);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        // Tab bar: "Summary" and one tab per changed file.
        let all_files = tab.changed_files();
        let files = tab.visible_changed_files();
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::view_main::PANEL_TABS_H), Sense::hover());
        ui.painter().rect_filled(bar, 0, pal.header_bg);
        let sep = theme::with_alpha(if pal.dark { Color32::WHITE } else { Color32::BLACK }, 0.15);
        let mut pick: Option<Option<String>> = None;
        let names: Vec<(Option<String>, &str, String)> = std::iter::once((None, "", "Summary".to_string()))
            .chain(files.iter().map(|(k, letter, p)| (Some(k.clone()), *letter, p.rsplit('/').next().unwrap_or(p).to_string())))
            .collect();
        let widths: Vec<f32> = names
            .iter()
            .enumerate()
            .map(|(i, (_, _, name))| if i == 0 { 105.0 } else { (widgets::text_width(ui, name, theme::ui_font()) + 50.0).clamp(80.0, 220.0) })
            .collect();
        let total: f32 = widths.iter().sum();
        // When the tabs don't fit, the row scrolls sideways (wheel or trackpad over it) and a ▾
        // button at the end lists every tab.
        let overflow = total > bar.width();
        // Room on the right for the ‹ › ▾ buttons when the tabs overflow.
        let view = Rect::from_min_max(bar.min, pos2(bar.max.x - if overflow { 72.0 } else { 0.0 }, bar.max.y));
        let max_scroll = (total - view.width()).max(0.0);
        // Scroll with a sideways trackpad swipe or the mouse wheel while the pointer is over the
        // row. (Checked by position: the tabs themselves cover the row, so it never "hovers".)
        if overflow && ui.rect_contains_pointer(view) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            let amount = if d.x.abs() > 0.0 { d.x } else { d.y };
            if amount != 0.0 {
                tab.detail_tab_scroll -= amount;
                // Keep the same gesture from also scrolling the diff underneath.
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
                ui.ctx().request_repaint();
            }
        }
        if tab.detail_tab_seen != tab.detail_file {
            // Bring a newly chosen tab into view.
            if let Some(idx) = names.iter().position(|n| n.0 == tab.detail_file) {
                let start: f32 = widths[..idx].iter().sum();
                let end = start + widths[idx];
                if start < tab.detail_tab_scroll {
                    tab.detail_tab_scroll = start;
                } else if end > tab.detail_tab_scroll + view.width() {
                    tab.detail_tab_scroll = end - view.width();
                }
            }
            tab.detail_tab_seen = tab.detail_file.clone();
        }
        tab.detail_tab_scroll = tab.detail_tab_scroll.clamp(0.0, max_scroll);
        let painter = ui.painter_at(view);
        let mut x = view.min.x - tab.detail_tab_scroll;
        for (i, (key, letter, name)) in names.iter().enumerate() {
            let w = widths[i];
            let r = Rect::from_min_max(pos2(x, bar.min.y), pos2(x + w, bar.max.y));
            x += w;
            let vis = r.intersect(view);
            if vis.width() <= 1.0 {
                continue;
            }
            let selected = tab.detail_file == *key;
            let resp = ui.interact(vis, ui.scope_id().with(("detail_tab", i)), Sense::click());
            if selected {
                painter.rect_filled(r, 0, pal.detail_bg);
            } else if resp.hovered() {
                painter.rect_filled(r, 0, theme::with_alpha(pal.detail_bg, 0.3));
            }
            if !selected {
                painter.line_segment([pos2(r.max.x, r.min.y + 8.0), pos2(r.max.x, r.max.y - 8.0)], Stroke::new(1.0, sep));
            }
            let fg = if selected { pal.text_heading } else { theme::with_alpha(pal.text_heading, 0.8) };
            if letter.is_empty() {
                let g = widgets::elided(ui, name, theme::ui_font(), fg, r.width() - 12.0);
                painter.galley(pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0), g, fg);
            } else {
                // Status letter, then the file name: "M BusLink.swift", "S BusLink.swift".
                let g = widgets::elided(ui, name, theme::ui_font(), fg, r.width() - 40.0);
                let total_w = 22.0 + g.size().x;
                let x0 = r.center().x - total_w / 2.0;
                let br = Rect::from_center_size(pos2(x0 + 8.0, r.center().y), vec2(16.0, 16.0));
                painter.rect_filled(br, 3, theme::with_alpha(fg, 0.18));
                painter.text(br.center(), Align2::CENTER_CENTER, *letter, theme::bold_font(), fg);
                painter.galley(pos2(x0 + 22.0, r.center().y - g.size().y / 2.0), g, fg);
            }
            let tip = match key.as_deref().and_then(|k| k.split_once(':')) {
                Some(("staged", p)) => format!("{p}\nStaged changes (what the next commit will contain)"),
                Some(("unstaged", p)) => format!("{p}\nUnstaged changes (not yet in the next commit)"),
                Some(("untracked", p)) => format!("{p}\nNew file, not yet added"),
                Some((_, p)) => p.to_string(),
                None => "Summary".to_string(),
            };
            if resp.on_hover_text(tip).clicked() {
                pick = Some(key.clone());
            }
        }
        if overflow {
            // Faint edge shadows show there is more to either side.
            let shade_c = theme::with_alpha(Color32::BLACK, if pal.dark { 0.35 } else { 0.12 });
            if tab.detail_tab_scroll > 0.5 {
                painter.rect_filled(Rect::from_min_size(view.min, vec2(4.0, view.height())), 0, shade_c);
            }
            if tab.detail_tab_scroll < max_scroll - 0.5 {
                painter.rect_filled(Rect::from_min_size(pos2(view.max.x - 4.0, view.min.y), vec2(4.0, view.height())), 0, shade_c);
            }
            // ‹ and › move the row by about one tab.
            let step = 160.0;
            for (j, (icon, delta)) in [(widgets::Icon::Back, -step), (widgets::Icon::Forward, step)].into_iter().enumerate() {
                let ar = Rect::from_min_size(pos2(view.max.x + j as f32 * 22.0, bar.min.y), vec2(22.0, bar.height()));
                let enabled = if delta < 0.0 { tab.detail_tab_scroll > 0.5 } else { tab.detail_tab_scroll < max_scroll - 0.5 };
                let aresp = ui.interact(ar, ui.scope_id().with(("detail_tab_arrow", j)), Sense::click());
                ui.painter().rect_filled(ar, 0, if aresp.hovered() && enabled { widgets::shade(pal.header_bg, 0.08) } else { pal.header_bg });
                widgets::draw_icon(ui.painter(), icon, ar.center(), theme::with_alpha(pal.text_heading, if enabled { 0.8 } else { 0.25 }));
                if aresp.clicked() && enabled {
                    tab.detail_tab_scroll = (tab.detail_tab_scroll + delta).clamp(0.0, max_scroll);
                }
            }
            let lr = Rect::from_min_max(pos2(view.max.x + 44.0, bar.min.y), bar.max);
            let lresp = ui.interact(lr, ui.scope_id().with("detail_tab_list"), Sense::click()).on_hover_text("All tabs");
            ui.painter().rect_filled(lr, 0, if lresp.hovered() { widgets::shade(pal.header_bg, 0.08) } else { pal.header_bg });
            widgets::draw_icon(ui.painter(), widgets::Icon::Dropdown, lr.center(), theme::with_alpha(pal.text_heading, 0.8));
            egui::Popup::menu(&lresp).show(|ui| {
                for (key, letter, name) in &names {
                    let label = if letter.is_empty() { name.clone() } else { format!("{letter}  {name}") };
                    if ui.selectable_label(tab.detail_file == *key, label).clicked() {
                        pick = Some(key.clone());
                    }
                }
            });
        }
        if let Some(k) = pick {
            tab.detail_file = k;
            // A new file's tab shows the whole file: read just that file.
            if let Some(p) = tab.detail_file.as_deref().and_then(|k| k.strip_prefix("untracked:")).map(str::to_string) {
                tab.refresh_untracked(&p);
            }
        }
        // Staging or unstaging the file on show moves it to another section: follow it.
        tab.follow_detail_file(&all_files);
        match tab.selection {
            Selection::WorkingDir => self.working_dir_view(ui, pal),
            _ => self.commit_view(ui, pal),
        }
    }

    // ------------------------------------------------------------------
    // Commit and stash details (render_commit_details)
    // ------------------------------------------------------------------

    fn commit_view(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut evs: Vec<Ev> = vec![];
        let mut actions: Vec<Action> = vec![];
        let mut confirm: Option<(String, String, String, Action)> = None;
        let mut dialog: Option<crate::app::Dialog> = None;
        let mut copy = None;
        let mut collapse_all: Option<bool> = None;
        // (branch to compare with, this commit), from the ••• menu
        let mut compare_ref: Option<(String, String)> = None;
        let opts = self.diff_opts();
        {
            let tab = &self.tabs[self.active];
            let Some(d) = tab.details.as_ref() else {
                let msg = if tab.want_key.is_some() { "Loading…" } else { "Select a commit" };
                if tab.want_key.is_some() {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                }
                ui.centered_and_justified(|ui| ui.label(egui::RichText::new(msg).color(pal.help_text)));
                return;
            };
            // A load that takes a while: say so instead of showing the previous commit.
            if tab.slow_loading() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                ui.centered_and_justified(|ui| ui.label(egui::RichText::new("Loading…").color(pal.help_text)));
                return;
            }
            let stash = match tab.selection {
                Selection::Stash(i) => tab.stashes.get(i).cloned(),
                _ => None,
            };
            let only = tab.detail_file.clone();
            let detail_btn = pal.button_on(pal.detail_bg);
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("details", self.active, &d.hash, &only)).show(ui, |ui| {
                if only.is_none() {
                    egui::Frame::NONE.inner_margin(egui::Margin { left: 6, right: 12, top: 6, bottom: 4 }).show(ui, |ui| {
                        // Two commits compared: who's compared, and what the diff covers.
                        if let (Some(cmp), Selection::Range { from, to, direct }) = (tab.compare.as_ref(), &tab.selection) {
                            if &cmp.from.hash == from && &cmp.to.hash == to {
                                compare_header(ui, pal, tab, cmp, *direct, &mut evs);
                                ui.add_space(10.0);
                                let any_open = tab.detail_files.iter().any(|f| !tab.is_folded(&FileKey::of("commit", &f.path)));
                                let (cr, cresp) = ui.allocate_exact_size(vec2(120.0, 18.0), Sense::click());
                                widgets::disclosure(ui.painter(), pos2(cr.min.x + 8.0, cr.center().y), any_open, theme::with_alpha(pal.detail_fg, 0.45));
                                ui.painter().text(pos2(cr.min.x + 20.0, cr.center().y), Align2::LEFT_CENTER, if any_open { "Collapse all" } else { "Expand all" }, theme::ui_font(), pal.detail_fg);
                                if cresp.clicked() {
                                    collapse_all = Some(any_open);
                                }
                                ui.add_space(6.0);
                                return;
                            }
                        }
                        let top = ui.cursor().min;
                        // "..." commit actions button, top right (108 × 21 pt in the pictures).
                        let mr = Rect::from_min_size(pos2(ui.max_rect().max.x - 108.0, top.y + 2.0), vec2(108.0, 22.0));
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(mr));
                        let more = widgets::button(&mut child, "•••", detail_btn, pal.button_fg, vec2(108.0, 22.0));
                        egui::Popup::menu(&more).show(|ui| {
                            if let Some(s) = &stash {
                                if ui.button("Pop Stash").clicked() {
                                    actions.push(Action::PopStash(s.index));
                                }
                                if ui.button("Apply Stash").clicked() {
                                    actions.push(Action::ApplyStash(s.index));
                                }
                                if ui.button("Drop Stash").clicked() {
                                    confirm = Some((
                                        "Confirm Stash Drop".into(),
                                        "This will permanently erase the stash.\n\nAre you sure you want to continue?".into(),
                                        "Drop Stash".into(),
                                        Action::DropStash(s.index),
                                    ));
                                }
                            } else {
                                if ui.button("Checkout Commit").clicked() {
                                    actions.push(Action::CheckoutCommit(d.hash.clone()));
                                }
                                if ui.button(format!("Copy '{}…'", git::short(&d.hash))).clicked() {
                                    copy = Some(d.hash.clone());
                                }
                                if ui.button("Create Branch at Commit…").clicked() {
                                    dialog = Some(crate::app::Dialog::CreateBranch { name: String::new(), at: Some(d.hash.clone()) });
                                }
                                if ui.button("Create Tag at Commit…").clicked() {
                                    dialog = Some(crate::app::Dialog::CreateTag { name: String::new(), message: String::new(), at: d.hash.clone() });
                                }
                                if ui.button("Cherry Pick Commit").clicked() {
                                    actions.push(Action::CherryPick(d.hash.clone()));
                                }
                                if ui.button("Revert Commit").clicked() {
                                    actions.push(Action::Revert(d.hash.clone()));
                                }
                                ui.separator();
                                if let Some(b) = crate::view_main::compare_with_menu(ui, "Compare with Branch", tab, None) {
                                    compare_ref = Some((b, d.hash.clone()));
                                }
                            }
                        });

                        // Field table: italic grey names right-aligned at 81 pt, values from 89 pt.
                        let field = |ui: &mut Ui, name: &str, add: &mut dyn FnMut(&mut Ui)| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let (r, _) = ui.allocate_exact_size(vec2(81.0, 17.0), Sense::hover());
                                ui.painter().text(pos2(r.max.x, r.center().y), Align2::RIGHT_CENTER, name, theme::italic_font(), pal.field_name_fg);
                                ui.add_space(6.0);
                                add(ui);
                            });
                        };
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if let Some(s) = &stash {
                            field(ui, "Stash", &mut |ui| {
                                ui.label(egui::RichText::new(format!("stash@{{{}}}", s.index)).color(pal.stash_fg));
                            });
                        }
                        field(ui, "Commit Hash", &mut |ui| {
                            let r = ui.add(egui::Label::new(egui::RichText::new(&d.hash).color(pal.detail_fg)).sense(Sense::click()));
                            if r.on_hover_text("Click to copy").clicked() {
                                copy = Some(d.hash.clone());
                            }
                        });
                        field(ui, "Tree", &mut |ui| {
                            ui.label(egui::RichText::new(&d.tree).color(pal.detail_fg));
                        });
                        field(ui, "Author", &mut |ui| {
                            let r = ui.add(egui::Label::new(egui::RichText::new(format!("{} <{}>", d.author, d.author_email)).color(pal.detail_fg)).sense(Sense::click()));
                            // Commit author menu
                            r.context_menu(|ui| {
                                if ui.button("Copy Author").clicked() {
                                    ui.ctx().copy_text(format!("{} <{}>", d.author, d.author_email));
                                }
                                if ui.button("Copy Author Name").clicked() {
                                    ui.ctx().copy_text(d.author.clone());
                                }
                                if ui.button("Copy Author Email").clicked() {
                                    ui.ctx().copy_text(d.author_email.clone());
                                }
                            });
                        });
                        if d.committer != d.author || d.committer_email != d.author_email {
                            field(ui, "Committer", &mut |ui| {
                                ui.label(egui::RichText::new(format!("{} <{}>", d.committer, d.committer_email)).color(pal.detail_fg));
                            });
                        }
                        field(ui, "Date", &mut |ui| {
                            let r = ui.add(egui::Label::new(egui::RichText::new(&tab.details_dates.0).color(pal.detail_fg)).sense(Sense::click()));
                            // Commit date menu
                            r.context_menu(|ui| {
                                if ui.button("Copy Date").clicked() {
                                    ui.ctx().copy_text(tab.details_dates.0.clone());
                                }
                            });
                        });
                        if !d.parents.is_empty() && stash.is_none() {
                            field(ui, if d.parents.len() == 1 { "Parent" } else { "Parents" }, &mut |ui| {
                                for p in &d.parents {
                                    let r = ui.add(egui::Label::new(egui::RichText::new(p).color(pal.detail_fg)).sense(Sense::click()));
                                    if r.on_hover_text("Go to parent").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        evs.push(Ev::Select(Selection::Commit(p.clone())));
                                    }
                                }
                            });
                        }
                        if let Some(c) = tab.commits.iter().find(|c| c.hash == d.hash) {
                            let names: Vec<&str> = c.refs.iter().filter(|r| r.kind != git::RefKind::Tag).map(|r| r.name.as_str()).collect();
                            if !names.is_empty() {
                                field(ui, "Branches", &mut |ui| {
                                    ui.label(egui::RichText::new(names.join(", ")).color(pal.detail_fg));
                                });
                            }
                            let tags: Vec<&str> = c.refs.iter().filter(|r| r.kind == git::RefKind::Tag).map(|r| r.name.as_str()).collect();
                            if !tags.is_empty() {
                                field(ui, "Tags", &mut |ui| {
                                    ui.label(egui::RichText::new(tags.join(", ")).color(pal.detail_fg));
                                });
                            }
                        }
                        let (add, del) = tab.detail_files.iter().fold((0, 0), |a, f| (a.0 + f.added, a.1 + f.removed));
                        let n = tab.detail_files.len();
                        field(ui, "Stats", &mut |ui| {
                            ui.label(egui::RichText::new(format!("{n} {} changed:", if n == 1 { "file" } else { "files" })).color(pal.detail_fg));
                            count_pills(ui, pal, add, del);
                        });
                        ui.add_space(10.0);
                        // The message, in the commit-message (monospace) font.
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.add(egui::Label::new(egui::RichText::new(d.message.trim_end()).font(theme::mono_font()).color(pal.detail_fg)).wrap());
                        });
                        ui.add_space(12.0);
                        let any_open = tab.detail_files.iter().any(|f| !tab.is_folded(&FileKey::of("commit", &f.path)));
                        let (cr, cresp) = ui.allocate_exact_size(vec2(120.0, 18.0), Sense::click());
                        widgets::disclosure(ui.painter(), pos2(cr.min.x + 8.0, cr.center().y), any_open, theme::with_alpha(pal.detail_fg, 0.45));
                        ui.painter().text(pos2(cr.min.x + 20.0, cr.center().y), Align2::LEFT_CENTER, if any_open { "Collapse all" } else { "Expand all" }, theme::ui_font(), pal.detail_fg);
                        if cresp.clicked() {
                            collapse_all = Some(any_open);
                        }
                        ui.add_space(6.0);
                    });
                } else {
                    ui.add_space(6.0);
                }
                for (fi, f) in tab.detail_files.iter().enumerate() {
                    let key = FileKey::of("commit", &f.path);
                    if only.as_ref().is_some_and(|o| o != &key) || (only.is_none() && !tab.file_matches(&f.path)) {
                        continue;
                    }
                    let collapsed = only.is_none() && tab.is_folded(&key);
                    file_diff(ui, pal, f, fi, &key, Section::Commit, collapsed, &None, &opts, &mut evs);
                }
                ui.add_space(30.0);
            });
        }
        if let Some(all) = collapse_all {
            let tab = &mut self.tabs[self.active];
            let keys: Vec<String> = tab.detail_files.iter().map(|f| FileKey::of("commit", &f.path)).collect();
            for k in keys {
                tab.set_folded(&k, all);
            }
        }
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
            self.flash("Copied commit hash".into(), true);
        }
        self.pending.extend(actions);
        if dialog.is_some() {
            self.dialog = dialog;
        }
        if let Some((t, b, btn, a)) = confirm {
            self.confirm(&t, &b, &btn, a);
        }
        if let Some((base, target)) = compare_ref {
            self.tabs[self.active].compare_with_ref(&base, target);
        }
        self.handle_events(evs);
    }

    // ------------------------------------------------------------------
    // Working directory (render_commit_dialog)
    // ------------------------------------------------------------------

    fn working_dir_view(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut evs: Vec<Ev> = vec![];
        let mut actions: Vec<Action> = vec![];
        let confirm: Option<(String, String, String, Action)> = None;
        let mut commit_clicked = false;
        let focus_message = std::mem::take(&mut self.focus_message);
        let opts = self.diff_opts();
        let active = self.active;
        let tab = &mut self.tabs[active];
        // A new file's tab shows the whole file: read it if it hasn't been yet.
        if let Some(p) = tab.detail_file.as_deref().and_then(|k| k.strip_prefix("untracked:")).map(str::to_string) {
            let unread = tab.untracked.iter().any(|f| f.path == p && f.header.is_empty() && f.hunks.is_empty() && !f.binary);
            if unread {
                tab.refresh_untracked(&p);
            }
        }

        // Commit message area at the top: message, then the author on the left and a wide
        // "Commit N file(s)" button with an options arrow on the right.
        egui::Frame::NONE.fill(pal.detail_bg).inner_margin(egui::Margin { left: 6, right: 6, top: 6, bottom: 6 }).show(ui, |ui| {
            let staged_n = tab.status.staged.len();
            let te = egui::TextEdit::multiline(&mut tab.commit_message)
                .hint_text(if tab.amend { "Commit Message (leave empty to keep the previous message)" } else { "Commit Message" })
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .font(theme::mono_font())
                // The message field has no box around it.
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::same(2)));
            let r = ui.add(te);
            if focus_message {
                r.request_focus();
            }
            let first_len = tab.commit_message.lines().next().map(|l| l.chars().count()).unwrap_or(0);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&tab.identity).color(pal.help_text));
                if first_len > 0 {
                    let c = if first_len > 72 { pal.error_fg } else { pal.help_text };
                    ui.label(egui::RichText::new(format!("  {first_len}")).font(theme::small_font()).color(c)).on_hover_text("Length of the summary line");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let label = if tab.amend {
                        "Amend Previous Commit".to_string()
                    } else if staged_n == 0 {
                        "Commit".to_string()
                    } else {
                        format!("Commit {staged_n} {}", if staged_n == 1 { "file" } else { "files" })
                    };
                    let ready = (staged_n > 0 || tab.amend) && (!tab.commit_message.trim().is_empty() || tab.amend);
                    let bg = if ready { pal.commit_button_bg } else { pal.button_on(pal.detail_bg) };
                    let dd = widgets::button(ui, "▾", bg, pal.button_fg, vec2(22.0, 25.0)).on_hover_text("Commit options");
                    if widgets::button(ui, &label, bg, pal.button_fg, vec2(204.0, 25.0)).on_hover_text("Commit the staged changes (⌘↩)").clicked() {
                        commit_clicked = true;
                    }
                    egui::Popup::menu(&dd).show(|ui| {
                        // Advanced commit menu
                        crate::widgets::checkbox(ui, pal, &mut tab.amend, "Amend Previous Commit (--amend)");
                        crate::widgets::checkbox(ui, pal, &mut tab.no_verify, "Commit without Commit Hooks (--no-verify)");
                    });
                });
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));

        let line_sel = tab.line_sel.clone();
        let only = tab.detail_file.clone();
        // A file tab shows exactly one section's changes: "unstaged:path" or "staged:path".
        let keep = |section: &str, p: &str| match only.as_deref() {
            Some(o) => o == FileKey::of(section, p),
            None => tab.file_matches(p),
        };
        let headings = only.is_none();
        let unstaged_n = tab.unstaged.iter().filter(|f| keep("unstaged", &f.path)).count();
        let untracked_n = tab.untracked.iter().filter(|f| keep("untracked", &f.path)).count();
        let staged_n = tab.staged.iter().filter(|f| keep("staged", &f.path)).count();
        let unmerged: Vec<String> = tab.status.unmerged.iter().filter(|p| keep("unmerged", p)).cloned().collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("working", active)).show(ui, |ui| {
            let total = tab.status.total();
            if !headings {
                ui.add_space(4.0);
            }
            if total == 0 {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Nothing to commit, working directory clean").color(pal.help_text));
                });
            }

            // Merge conflicts
            if !unmerged.is_empty() {
                if headings { section_heading(ui, pal, "Merge Conflicts", unmerged.len(), &mut |ui| {
                    let _ = ui;
                }); }
                for p in &unmerged {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
                    ui.painter().rect_filled(rect, 0, pal.unmerged_header_bg);
                    badge(ui, pal, rect.min.x + 26.0, rect.center().y, "U", pal.unmerged_header_bg);
                    ui.painter().text(pos2(rect.min.x + 46.0, rect.center().y), Align2::LEFT_CENTER, p, theme::ui_font(), pal.text);
                    let br = Rect::from_min_size(pos2(rect.max.x - 128.0, rect.min.y + 3.0), vec2(120.0, 21.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
                    if widgets::button(&mut child, "Mark Resolved", pal.button_on(pal.unmerged_header_bg), pal.button_fg, vec2(120.0, 21.0)).on_hover_text("Stage the file as resolved (git add)").clicked() {
                        actions.push(Action::StageFile(p.clone()));
                    }
                }
                ui.add_space(8.0);
            }

            // Unstaged files
            if unstaged_n > 0 {
                if headings { section_heading(ui, pal, "Unstaged Files", unstaged_n, &mut |ui| {
                    if widgets::button(ui, "Stage All", pal.button_on(pal.detail_bg), pal.button_fg, vec2(90.0, 21.0)).on_hover_text("Stage all modified files (⌘⇧A)").clicked() {
                        actions.push(Action::StageAllModified);
                    }
                    if widgets::hazard_button(ui, pal, "Discard All", pal.button_on(pal.detail_bg), pal.button_fg, vec2(90.0, 21.0), egui::Id::unique(("discard_all", active))) {
                        actions.push(Action::DiscardAllModified);
                    }
                }); }
                for (fi, f) in tab.unstaged.iter().enumerate() {
                    if !keep("unstaged", &f.path) {
                        continue;
                    }
                    let key = FileKey::of("unstaged", &f.path);
                    file_diff(ui, pal, f, fi, &key, Section::Unstaged, tab.collapsed.contains(&key), &line_sel, &opts, &mut evs);
                }
                ui.add_space(8.0);
            }

            // Untracked files (collapsed by default: expand_untracked_files_by_default = false)
            if untracked_n > 0 {
                if headings { section_heading(ui, pal, "Untracked Files", if only.is_some() { untracked_n } else { tab.status.untracked.len() }, &mut |ui| {
                    if widgets::button(ui, "Stage All", pal.button_on(pal.detail_bg), pal.button_fg, vec2(90.0, 21.0)).on_hover_text("Stage every new file").clicked() {
                        actions.push(Action::StageAll);
                    }
                }); }
                for (fi, f) in tab.untracked.iter().enumerate() {
                    if !keep("untracked", &f.path) {
                        continue;
                    }
                    let key = FileKey::of("untracked", &f.path);
                    let collapsed = only.is_none() && if tab.expand_untracked { tab.collapsed.contains(&key) } else { !tab.expanded.contains(&key) };
                    file_diff(ui, pal, f, fi, &key, Section::Untracked, collapsed, &line_sel, &opts, &mut evs);
                }
                ui.add_space(8.0);
            }

            // Staged files
            if staged_n > 0 {
                if headings { section_heading(ui, pal, "Staged Files", staged_n, &mut |ui| {
                    if widgets::button(ui, "Unstage All", pal.button_on(pal.detail_bg), pal.button_fg, vec2(90.0, 21.0)).on_hover_text("Unstage everything (⌘⇧R)").clicked() {
                        actions.push(Action::UnstageAll);
                    }
                }); }
                for (fi, f) in tab.staged.iter().enumerate() {
                    if !keep("staged", &f.path) {
                        continue;
                    }
                    let key = FileKey::of("staged", &f.path);
                    file_diff(ui, pal, f, fi, &key, Section::Staged, tab.collapsed.contains(&key), &line_sel, &opts, &mut evs);
                }
            }
            ui.add_space(30.0);
        });

        if commit_clicked {
            self.commit_now();
        }
        self.pending.extend(actions);
        if let Some((t, b, btn, a)) = confirm {
            self.confirm(&t, &b, &btn, a);
        }
        self.handle_events(evs);
    }

    /// Whether the file with this key ("section:path") is on show as rendered Markdown.
    fn shows_rendered(&self, key: &str) -> bool {
        let path = key.split_once(':').map_or(key, |(_, p)| p);
        crate::markdown::is_markdown(path) && self.tabs.get(self.active).and_then(|t| t.md_override.get(path).copied()).unwrap_or(self.view.render_markdown)
    }

    fn handle_events(&mut self, evs: Vec<Ev>) {
        for ev in evs {
            let rendered = match &ev {
                Ev::SelStart { key, .. } | Ev::SelRange { key, .. } | Ev::SelLine { key, .. } => self.shows_rendered(key),
                _ => false,
            };
            let tab = &mut self.tabs[self.active];
            match ev {
                Ev::Toggle(k) => {
                    tab.toggle_folded(&k);
                }
                Ev::SelStart { key, side, pos, extend } => {
                    match &mut tab.text_sel {
                        Some(t) if extend && t.key == key && t.side == side => t.head = pos,
                        _ => tab.text_sel = Some(crate::app::TextSel { key, side, anchor: pos, head: pos, rendered }),
                    }
                    tab.sel_dragging = true;
                    tab.sync_line_sel_from_text();
                }
                Ev::SelMove { key, side, pos } => {
                    if let Some(t) = &mut tab.text_sel {
                        if t.key == key && t.side == side && t.head != pos {
                            t.head = pos;
                            tab.sync_line_sel_from_text();
                        }
                    }
                }
                Ev::SelRange { key, side, anchor, head } => {
                    tab.text_sel = Some(crate::app::TextSel { key, side, anchor, head, rendered });
                    tab.sel_dragging = false;
                    tab.sync_line_sel_from_text();
                }
                Ev::SelLine { key, side, hunk, line, extend } => {
                    let start = crate::app::SelPos { hunk, line, byte: 0 };
                    let end = crate::app::SelPos { hunk, line, byte: usize::MAX };
                    match &mut tab.text_sel {
                        Some(t) if extend && t.key == key && t.side == side => {
                            // Extend by whole lines towards the clicked one.
                            let (s, _) = t.ordered();
                            if start < s {
                                t.anchor = crate::app::SelPos { byte: usize::MAX, ..t.ordered().1 };
                                t.head = start;
                            } else {
                                t.anchor = crate::app::SelPos { byte: 0, ..s };
                                t.head = end;
                            }
                        }
                        _ => tab.text_sel = Some(crate::app::TextSel { key, side, anchor: start, head: end, rendered }),
                    }
                    tab.sel_dragging = true;
                    tab.sync_line_sel_from_text();
                }
                Ev::Do(a) => self.pending.push(a),
                Ev::CopySelection => {
                    if let Some(t) = tab.selected_text() {
                        self.copy_request = Some(t);
                    }
                }
                Ev::ExpandUntracked(k) => {
                    let set = if tab.expand_untracked { &mut tab.collapsed } else { &mut tab.expanded };
                    if !set.remove(&k) {
                        set.insert(k.clone());
                    }
                    if let Some(p) = k.strip_prefix("untracked:") {
                        tab.refresh_untracked(p);
                    }
                }
                Ev::StageFile(p) => self.pending.push(Action::StageFile(p)),
                Ev::UnstageFile(p) => self.pending.push(Action::UnstageFile(p)),
                Ev::DiscardFile(p) => self.confirm(
                    "Discard File",
                    &format!("Discard all unstaged changes to {p}?\n\nThis can't be undone."),
                    "Discard",
                    Action::DiscardFile(p.clone()),
                ),
                Ev::DeleteUntracked(p) => self.confirm(
                    "Delete File",
                    &format!("Delete the new file {p}?\n\nIt has never been committed, so it can't be brought back."),
                    "Delete",
                    Action::DeleteUntracked(p.clone()),
                ),
                Ev::Select(s) => tab.select(s),
                Ev::ToggleFull(k) => {
                    if !tab.full_context.remove(&k) {
                        tab.full_context.insert(k);
                    }
                    tab.reload_working();
                    tab.load_selection();
                }
                Ev::FileHistory(p) => self.file_history(&p),
                Ev::ToggleWrap => {
                    self.view.wrap = !self.view.wrap;
                    self.save_settings();
                }
                Ev::SetRendered { path, on } => {
                    // A selection counts in the old view's text: it no longer fits.
                    if tab.text_sel.as_ref().is_some_and(|t| t.key.ends_with(&format!(":{path}"))) {
                        tab.text_sel = None;
                        tab.line_sel = None;
                    }
                    tab.md_override.insert(path, on);
                }
                Ev::CommitFile { path, revert } => {
                    if tab.want_key.is_some() {
                        continue; // the details on screen are about to change
                    }
                    let Some(hash) = tab.details.as_ref().map(|d| d.hash.clone()) else { continue };
                    let patch = tab.repo.commit_file_patch(&hash, &path);
                    let what = if revert { "revert file" } else { "cherry pick file" };
                    self.pending.push(Action::ApplyPatch { patch, cached: false, reverse: revert, what });
                }
                Ev::CommitHunk { file, hunk, revert } => {
                    if tab.want_key.is_some() {
                        continue; // the details on screen are about to change
                    }
                    let Some(f) = tab.detail_files.get(file) else { continue };
                    let Some(h) = f.hunks.get(hunk) else { continue };
                    let patch = git::hunk_patch(f, h, None, revert);
                    let what = if revert { "revert hunk" } else { "cherry pick hunk" };
                    self.pending.push(Action::ApplyPatch { patch, cached: false, reverse: revert, what });
                }
                Ev::CreatePatch(path) => {
                    if tab.want_key.is_some() {
                        continue; // the details on screen are about to change
                    }
                    let Some(hash) = tab.details.as_ref().map(|d| d.hash.clone()) else { continue };
                    let patch = tab.repo.commit_file_patch(&hash, &path);
                    let name = format!("{}-{}.patch", git::short(&hash), path.rsplit('/').next().unwrap_or("file"));
                    if let Some(out) = rfd::FileDialog::new().set_title("Create Patch").set_file_name(name).save_file() {
                        match std::fs::write(&out, patch) {
                            Ok(()) => self.flash(format!("Saved patch to {}", out.display()), true),
                            Err(e) => self.flash(format!("Could not save the patch: {e}"), false),
                        }
                    }
                }
                Ev::Hunk { section, file, hunk, discard } => {
                    let files = match section {
                        Section::Unstaged => &tab.unstaged,
                        Section::Staged => &tab.staged,
                        _ => continue,
                    };
                    let Some(f) = files.get(file) else { continue };
                    let Some(h) = f.hunks.get(hunk) else { continue };
                    let key = FileKey::of(section.key(), &f.path);
                    let sel: Option<Vec<usize>> = match &tab.line_sel {
                        Some((k, hi, lines)) if *k == key && *hi == hunk => Some(lines.clone()),
                        _ => None,
                    };
                    let lines_only = sel.is_some();
                    let (cached, reverse, what) = match (section, discard) {
                        (Section::Unstaged, false) => (true, false, if lines_only { "stage lines" } else { "stage hunk" }),
                        (Section::Unstaged, true) => (false, true, if lines_only { "discard lines" } else { "discard hunk" }),
                        (Section::Staged, _) => (true, true, if lines_only { "unstage lines" } else { "unstage hunk" }),
                        _ => continue,
                    };
                    let patch = git::hunk_patch(f, h, sel.as_deref(), reverse);
                    let action = Action::ApplyPatch { patch, cached, reverse, what };
                    // Confirmed already by the hazard button's second click.
                    let _ = lines_only;
                    self.pending.push(action);
                }
            }
        }
    }
}

/// The head of a comparison: "Comparing", the older commit (red) and the newer (green), each
/// clickable to open it, then what the diff covers and the change counts.
fn compare_header(ui: &mut Ui, pal: &Palette, tab: &crate::app::RepoTab, cmp: &crate::app::Compare, direct: bool, evs: &mut Vec<Ev>) {
    let name_of = |hash: &str| -> String {
        if hash == git::WORKTREE {
            return "the working directory".to_string();
        }
        tab.commits
            .iter()
            .find(|c| c.stash.is_none() && c.hash == hash)
            .and_then(|c| c.refs.iter().find(|r| matches!(r.kind, git::RefKind::Branch | git::RefKind::Remote)).map(|r| r.name.clone()))
            .unwrap_or_else(|| git::short(hash).to_string())
    };
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Comparing").font(egui::FontId::new(theme::FONT_SIZE_LG, theme::bold_family())).color(pal.text_heading));
    });
    ui.add_space(4.0);
    let w = ui.available_width();
    for (d, bg, fg, tip) in [(&cmp.from, pal.diff_deleted, pal.diff_deleted_fg, "older"), (&cmp.to, pal.diff_inserted, pal.diff_inserted_fg, "newer")] {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 3, theme::with_alpha(pal.commit_row_selected, 0.45));
        }
        let cy = r.center().y;
        let worktree = d.hash == git::WORKTREE;
        let hash = if worktree { "Working Directory".to_string() } else { git::short(&d.hash).to_string() };
        let hw = widgets::text_width(ui, &hash, theme::mono_font()) + 10.0;
        let pill = Rect::from_min_size(pos2(r.min.x + 4.0, cy - 9.0), vec2(hw, 18.0));
        ui.painter().rect_filled(pill, 3, bg);
        ui.painter().text(pill.center(), Align2::CENTER_CENTER, &hash, theme::mono_font(), fg);
        // Right: author · date.
        let meta = format!("{} · {}", d.author, git::detail_date(d.author_time));
        let mg = widgets::elided(ui, &meta, theme::italic_font(), pal.summary_secondary, (w * 0.4).max(80.0));
        let mx = r.max.x - 4.0 - mg.size().x;
        ui.painter().galley(pos2(mx, cy - mg.size().y / 2.0), mg, pal.summary_secondary);
        // Middle: branch name (if any) and the summary.
        let mut x = pill.max.x + 8.0;
        let name = name_of(&d.hash);
        if name != hash && !worktree {
            let ng = widgets::elided(ui, &name, theme::bold_font(), pal.text_heading, 180.0);
            ui.painter().galley(pos2(x, cy - ng.size().y / 2.0), ng.clone(), pal.text_heading);
            x += ng.size().x + 8.0;
        }
        let summary = d.message.lines().next().unwrap_or("").to_string();
        let sg = widgets::elided(ui, &summary, theme::ui_font(), pal.detail_fg, (mx - x - 10.0).max(20.0));
        ui.painter().galley(pos2(x, cy - sg.size().y / 2.0), sg, pal.detail_fg);
        let tip = if worktree { "Your files as they are now (HEAD, staged and unstaged changes, new files) — click to show them".to_string() } else { format!("The {tip} commit — click to show it on its own") };
        if resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            evs.push(Ev::Select(if worktree { Selection::WorkingDir } else { Selection::Commit(d.hash.clone()) }));
        }
    }
    ui.add_space(6.0);
    let (from_n, to_n) = (name_of(&cmp.from.hash), name_of(&cmp.to.hash));
    let plural = |n: usize| if n == 1 { "commit" } else { "commits" };
    let to_worktree = cmp.to.hash == git::WORKTREE;
    let what = match &cmp.base {
        Some(base) if to_worktree && !direct => format!(
            "What your files now change since they split from {from_n} at {} ({} {} plus anything not committed, staged or not, and new files), like a merge request. {from_n} has {} more {} since.",
            git::short(base),
            cmp.ahead,
            plural(cmp.ahead),
            cmp.behind,
            plural(cmp.behind)
        ),
        None if to_worktree => format!("Everything from {from_n} to your files now: {} {} plus anything not committed (staged or not) and new files.", cmp.ahead, plural(cmp.ahead)),
        Some(base) if !direct => format!(
            "What {to_n} changed since it split from {from_n} at {} ({} {}), like a merge request. {from_n} has {} more {} since.",
            git::short(base),
            cmp.ahead,
            plural(cmp.ahead),
            cmp.behind,
            plural(cmp.behind)
        ),
        Some(base) => format!("Everything that differs between {from_n} and {to_n} (they split at {}).", git::short(base)),
        None => format!("The {} {} from {from_n} to {to_n}, together.", cmp.ahead, plural(cmp.ahead)),
    };
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(what).color(pal.detail_fg)).wrap());
    });
    if cmp.base.is_some() {
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(300.0, 22.0), Sense::hover());
        let sr = Rect::from_min_size(pos2(r.min.x + 4.0, r.min.y + 1.0), vec2(290.0, 20.0));
        if let Some(i) = widgets::segmented(ui, pal, sr, &["Since They Split", "Direct Difference"], usize::from(direct), ui.scope_id().with("compare_mode"), true) {
            evs.push(Ev::Select(Selection::Range { from: cmp.from.hash.clone(), to: cmp.to.hash.clone(), direct: i == 1 }));
        }
    }
    ui.add_space(6.0);
    let (add, del) = tab.detail_files.iter().fold((0, 0), |a, f| (a.0 + f.added, a.1 + f.removed));
    let n = tab.detail_files.len();
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(egui::RichText::new(format!("{n} {} changed:", if n == 1 { "file" } else { "files" })).color(pal.detail_fg));
        count_pills(ui, pal, add, del);
    });
}

fn section_heading(ui: &mut Ui, pal: &Palette, title: &str, count: usize, buttons: &mut dyn FnMut(&mut Ui)) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        widgets::bold_label(ui, title, pal.detail_fg);
        ui.label(egui::RichText::new(count.to_string()).font(theme::small_font()).color(pal.help_text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            buttons(ui);
        });
    });
    ui.add_space(4.0);
}

fn count_pills(ui: &mut Ui, pal: &Palette, add: u32, del: u32) {
    // deleted_annotation then inserted_annotation: "-104" "+92"
    for (t, bg) in [(format!("-{del}"), pal.deleted_ann_bg), (format!("+{add}"), pal.inserted_ann_bg)] {
        let w = widgets::text_width(ui, &t, theme::ui_font()) + 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(w, 17.0), Sense::hover());
        ui.painter().rect_filled(r, 3, bg);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, t, theme::ui_font(), if pal.dark { pal.text_heading } else { pal.text });
    }
}

fn paint_pills(ui: &Ui, pal: &Palette, mut x: f32, cy: f32, add: u32, del: u32) -> f32 {
    for (t, bg) in [(format!("-{del}"), pal.deleted_ann_bg), (format!("+{add}"), pal.inserted_ann_bg)] {
        let w = widgets::text_width(ui, &t, theme::ui_font()) + 8.0;
        let r = Rect::from_min_size(pos2(x, cy - 8.5), vec2(w, 17.0));
        ui.painter().rect_filled(r, 3, bg);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, t, theme::ui_font(), if pal.dark { pal.text_heading } else { pal.text });
        x += w + 4.0;
    }
    x
}

/// file_badge_staged_bg / _fg from the theme: #749ec2 on #0b385e (light).
fn staged_badge(pal: &Palette) -> (Color32, Color32) {
    if pal.dark { (pal.file_header_bg, theme::hsl(210.0, 10.0, 75.0)) } else { (Color32::from_rgb(0x74, 0x9e, 0xc2), Color32::from_rgb(0x0b, 0x38, 0x5e)) }
}

fn badge(ui: &Ui, pal: &Palette, x: f32, cy: f32, letter: &str, bg: Color32) {
    let r = Rect::from_center_size(pos2(x, cy), vec2(16.0, 16.0));
    let (fill, fg) = match letter {
        "S" => staged_badge(pal),
        "U" => (bg, if pal.dark { Color32::from_rgb(0xe0, 0xb0, 0x70) } else { Color32::from_rgb(0x94, 0x57, 0x00) }),
        "?" => (widgets::shade(bg, -0.12), if pal.dark { theme::hsl(210.0, 10.0, 60.0) } else { Color32::WHITE }),
        _ => (widgets::shade(bg, if pal.dark { 0.1 } else { -0.06 }), if pal.dark { theme::hsl(210.0, 10.0, 75.0) } else { Color32::from_rgb(0x63, 0x86, 0xba) }),
    };
    ui.painter().rect_filled(r, 3, fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, letter, theme::bold_font(), fg);
}

/// How diffs are shown (the Diffs preferences), plus per-file state.
pub struct DiffOpts {
    pub text_sel: Option<crate::app::TextSel>,
    pub dragging: bool,
    pub has_selection: bool,
    pub side_by_side: bool,
    pub auto_style: bool,
    pub wrap: bool,
    pub ignore_ws: bool,
    pub full: std::collections::HashSet<String>,
    pub root: std::path::PathBuf,
    /// Render Markdown by default, and the files switched by hand.
    pub render_md: bool,
    pub md_override: std::collections::HashMap<String, bool>,
    /// The selection compares two commits (no single-commit actions on its files).
    pub comparing: bool,
}

impl DiffOpts {
    /// Whether a Markdown file shows rendered.
    pub fn md_on(&self, path: &str) -> bool {
        self.md_override.get(path).copied().unwrap_or(self.render_md)
    }
}

/// The file menu: the "•••" button on committed files and right-click on any file header
/// (the File, Commit File, Modified File and Untracked File menus).
fn file_menu(ui: &mut Ui, f: &FileDiff, key: &str, section: Section, full: bool, opts: &DiffOpts, evs: &mut Vec<Ev>) {
    match section {
        Section::Unstaged => {
            if ui.button("Stage File").clicked() {
                evs.push(Ev::StageFile(f.path.clone()));
            }
            if ui.button("Discard File…").clicked() {
                evs.push(Ev::DiscardFile(f.path.clone()));
            }
            ui.separator();
        }
        Section::Staged => {
            if ui.button("Unstage File").clicked() {
                evs.push(Ev::UnstageFile(f.path.clone()));
            }
            ui.separator();
        }
        Section::Untracked => {
            if ui.button("Stage File").clicked() {
                evs.push(Ev::StageFile(f.path.clone()));
            }
            if ui.button("Delete File…").clicked() {
                evs.push(Ev::DeleteUntracked(f.path.clone()));
            }
            ui.separator();
        }
        // Comparing two commits: these act on one commit, so they aren't offered.
        Section::Commit if opts.comparing => {}
        Section::Commit => {
            if ui.button("Revert File").on_hover_text("Undo this commit's changes to the file in your working directory").clicked() {
                evs.push(Ev::CommitFile { path: f.path.clone(), revert: true });
            }
            if ui.button("Cherry Pick File").on_hover_text("Apply this commit's changes to the file in your working directory").clicked() {
                evs.push(Ev::CommitFile { path: f.path.clone(), revert: false });
            }
            if ui.button("Create Patch…").clicked() {
                evs.push(Ev::CreatePatch(f.path.clone()));
            }
            ui.separator();
        }
    }
    if section != Section::Untracked {
        if ui.button(if full { "Show Only Modified Hunks" } else { "Show Entire File" }).clicked() {
            evs.push(Ev::ToggleFull(key.to_string()));
        }
    }
    if ui.button("File History").clicked() {
        evs.push(Ev::FileHistory(f.path.clone()));
    }
    if crate::markdown::is_markdown(&f.path) && !f.binary {
        let on = opts.md_on(&f.path);
        if ui.button(if on { "Show Markdown Source" } else { "Show Rendered Markdown" }).clicked() {
            evs.push(Ev::SetRendered { path: f.path.clone(), on: !on });
        }
    }
    ui.separator();
    if ui.button("Open in Editor…").clicked() {
        let _ = std::process::Command::new("open").arg(opts.root.join(&f.path)).spawn();
    }
    if ui.button("Open Containing Folder…").clicked() {
        let p = opts.root.join(&f.path);
        let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
    }
    if ui.button("Copy File Path").clicked() {
        ui.ctx().copy_text(f.path.clone());
    }
}

/// The "show entire file" icon at the left of a hunk strip (icon_full_context).
fn full_context_button(ui: &mut Ui, pal: &Palette, at: egui::Pos2, full: bool, id: egui::Id) -> egui::Response {
    let r = Rect::from_center_size(at, vec2(18.0, 18.0));
    let resp = ui.interact(r, id, Sense::click());
    let c = theme::with_alpha(if pal.dark { Color32::WHITE } else { Color32::BLACK }, if resp.hovered() { 0.7 } else { 0.4 });
    let st = Stroke::new(1.2, c);
    let b = Rect::from_center_size(at, vec2(11.0, 12.0));
    ui.painter().rect_stroke(b, 1, st, StrokeKind::Inside);
    for dy in [-2.5, 0.0, 2.5] {
        ui.painter().line_segment([pos2(b.min.x + 2.5, at.y + dy), pos2(b.max.x - 2.5, at.y + dy)], st);
    }
    resp.on_hover_text(if full { "Show only modified hunks" } else { "Show entire file" })
}

fn line_colors(pal: &Palette, l: &DiffLine) -> (Color32, Color32) {
    match (&l.kind, l.strong) {
        (LineKind::Added, true) => (pal.diff_inserted_char, pal.diff_inserted_fg),
        (LineKind::Added, false) => (pal.diff_inserted, pal.diff_inserted_fg),
        (LineKind::Removed, true) => (pal.diff_deleted_char, pal.diff_deleted_fg),
        (LineKind::Removed, false) => (pal.diff_deleted, pal.diff_deleted_fg),
        (LineKind::Context, _) => (Color32::TRANSPARENT, pal.diff_fg),
        (LineKind::NoNewline, _) => (Color32::TRANSPARENT, pal.help_text),
    }
}

/// Lay out one diff line as plain text. The layout never depends on the selection or the
/// changed-character highlight (both are painted behind it from glyph positions), so a
/// line keeps exactly the same width, height and wrapping whether or not it is selected.
pub(crate) fn line_galley(ui: &Ui, pal: &Palette, l: &DiffLine, fg: Color32, wrap_w: f32, _sel: Option<(usize, usize)>) -> std::sync::Arc<egui::Galley> {
    let mono = theme::mono_font();
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_w;
    let fmt = |color: Color32, italics: bool| egui::TextFormat { font_id: mono.clone(), color, italics, ..Default::default() };
    // Syntax colours from the scheme; the layout stays the same as plain text (monospace,
    // same font for every run), so colours never move or resize anything.
    let spans = l.hl.as_ref().map(|h| if pal.dark { &h.dark } else { &h.light });
    match spans {
        Some(spans) if l.kind != LineKind::NoNewline && !spans.is_empty() => {
            let text = &l.text;
            let mut at = 0usize;
            for sp in spans.iter() {
                let (a, b) = (crate::app::clamp_boundary(text, sp.start as usize), crate::app::clamp_boundary(text, sp.end as usize));
                if a > at {
                    job.append(&text[at..a], 0.0, fmt(fg, false));
                }
                if b > a.max(at) {
                    let color = crate::highlight::adjust_for_line(sp.color, l, pal.dark);
                    job.append(&text[a.max(at)..b], 0.0, fmt(color, sp.italic));
                    at = b;
                }
            }
            if at < text.len() {
                job.append(&text[at..], 0.0, fmt(fg, false));
            }
        }
        _ => job.append(&l.text, 0.0, fmt(fg, false)),
    }
    ui.ctx().fonts_mut(|fo| fo.layout_job(job))
}

/// Rectangles (relative to the galley) covering characters `from..to` (char indexes),
/// one per wrapped row.
fn char_span_rects(g: &egui::Galley, from: usize, to: usize) -> Vec<Rect> {
    let mut out = vec![];
    let mut k = 0usize;
    for row in &g.rows {
        let n = row.row.glyphs.len();
        let (a, b) = (from.max(k), to.min(k + n));
        if a < b {
            let first = &row.row.glyphs[a - k];
            let last = &row.row.glyphs[b - 1 - k];
            let x0 = row.pos.x + first.pos.x;
            let x1 = row.pos.x + last.pos.x + last.advance_width;
            out.push(Rect::from_min_max(pos2(x0, row.pos.y), pos2(x1, row.pos.y + row.row.size.y)));
        }
        k += n + usize::from(row.ends_with_newline);
    }
    out
}

/// Centres (relative to the galley) of the spaces among characters `from..to`, for the
/// whitespace dots drawn inside a selection.
fn space_centres(g: &egui::Galley, from: usize, to: usize) -> Vec<egui::Pos2> {
    let mut out = vec![];
    let mut k = 0usize;
    for row in &g.rows {
        for (j, gl) in row.row.glyphs.iter().enumerate() {
            let idx = k + j;
            if idx >= from && idx < to && gl.chr == ' ' {
                out.push(pos2(row.pos.x + gl.pos.x + gl.advance_width / 2.0, row.pos.y + row.row.size.y / 2.0));
            }
        }
        k += row.row.glyphs.len() + usize::from(row.ends_with_newline);
    }
    out
}

fn chars_before(text: &str, byte: usize) -> usize {
    text[..crate::app::clamp_boundary(text, byte)].chars().count()
}

/// The byte in `text` under the pointer.
fn byte_at(g: &egui::Galley, origin: egui::Pos2, pointer: egui::Pos2, text: &str) -> usize {
    let c = g.cursor_from_pos(pointer - origin);
    text.char_indices().nth(c.index.0).map(|(b, _)| b).unwrap_or(text.len())
}

/// The word around byte `at`, for double-click.
fn word_at(text: &str, at: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let at = crate::app::clamp_boundary(text, at);
    let mut start = at;
    for (i, c) in text[..at].char_indices().rev() {
        if !is_word(c) {
            break;
        }
        start = i;
    }
    let mut end = at;
    for (i, c) in text[at..].char_indices() {
        if !is_word(c) {
            break;
        }
        end = at + i + c.len_utf8();
    }
    if start == end {
        // Not on a word: select the one character.
        end = text[at..].chars().next().map(|c| at + c.len_utf8()).unwrap_or(at);
    }
    (start, end)
}

/// Draw one diff cell (a whole inline line, or one side of a side-by-side row) and handle
/// selecting text in it. `num_x` lists (right edge, number) for the line-number columns.
#[allow(clippy::too_many_arguments)]
fn diff_cell(
    ui: &mut Ui,
    pal: &Palette,
    cell: Rect,
    text_x: f32,
    nums: &[(f32, Option<u32>)],
    l: &DiffLine,
    g: std::sync::Arc<egui::Galley>,
    fg: Color32,
    sel_range: Option<(usize, usize)>,
    caret: Option<usize>,
    staged_sel: (bool, bool, bool),
    id: egui::Id,
    ctx: (&str, usize, usize, u8),
    opts: &DiffOpts,
    f: &FileDiff,
    evs: &mut Vec<Ev>,
) {
    let (key, hi, li, side) = ctx;
    let p = ui.painter_at(cell);
    let (bg, _) = line_colors(pal, l);
    let text_left = cell.min.x + text_x;
    if bg != Color32::TRANSPARENT {
        p.rect_filled(Rect::from_min_max(pos2(text_left - 1.0, cell.min.y), cell.max), 0, bg);
    }
    let mono = theme::mono_font();
    for (right, n) in nums {
        if let Some(n) = n {
            p.text(pos2(cell.min.x + right, cell.min.y + LINE_H / 2.0), Align2::RIGHT_CENTER, n.to_string(), mono.clone(), pal.diff_gutter_fg);
        }
    }
    let origin = pos2(text_left, cell.min.y + (LINE_H - g.rows.first().map(|r| r.height()).unwrap_or(LINE_H)) / 2.0);
    let n_chars = l.text.chars().count();
    // Changed characters (diff.*.char), behind the text.
    if let Some(&(a, b)) = l.changed.first() {
        let char_bg = if l.kind == LineKind::Added { pal.diff_inserted_char } else { pal.diff_deleted_char };
        for r in char_span_rects(&g, chars_before(&l.text, a), chars_before(&l.text, b)) {
            p.rect_filled(r.translate(origin.to_vec2()), 0, char_bg);
        }
    }
    // The selection, behind the text; past the end of the line it takes the line break too.
    let sel_chars = sel_range.map(|(a, b)| (chars_before(&l.text, a), if b == usize::MAX { n_chars } else { chars_before(&l.text, b) }));
    if let Some((a, b)) = sel_chars {
        for r in char_span_rects(&g, a, b) {
            p.rect_filled(r.translate(origin.to_vec2()), 2, pal.text_sel);
        }
    }
    if let Some((_, to)) = sel_range {
        if to == usize::MAX {
            let end = g.pos_from_cursor(egui::text::CCursor::new(n_chars));
            let r = Rect::from_min_size(origin + end.min.to_vec2(), vec2(7.0, end.height().max(LINE_H - 2.0)));
            p.rect_filled(r, 2, pal.text_sel);
        }
    }
    p.galley(origin, g.clone(), fg);
    // Whitespace dots inside the selection (draw_white_space: "selection").
    if let Some((a, b)) = sel_chars {
        for c in space_centres(&g, a, b) {
            // Kept faint so they hint at the spaces without competing with the text.
            p.circle_filled(origin + c.to_vec2(), 0.9, theme::with_alpha(fg, 0.28));
        }
    }
    if let Some(at) = caret {
        let chars = l.text[..crate::app::clamp_boundary(&l.text, at)].chars().count();
        let r = g.pos_from_cursor(egui::text::CCursor::new(chars));
        let x = origin.x + r.min.x;
        p.line_segment([pos2(x, origin.y + r.min.y), pos2(x, origin.y + r.max.y)], Stroke::new(2.0, pal.caret));
    }
    // Lines chosen for Stage Lines: one outlined block (line_selection_border).
    paint_line_block(&p, pal, cell, staged_sel);

    // Mouse: press to place the caret and start a selection, drag to extend it (also across
    // lines), double-click a word, triple-click or click the line numbers for whole lines.
    let resp = ui.interact(cell, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Text);
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let shift = ui.input(|i| i.modifiers.shift);
    let pos_at = |pt: egui::Pos2| crate::app::SelPos { hunk: hi, line: li, byte: byte_at(&g, origin, pt, &l.text) };
    if let Some(pt) = pointer {
        let pressed_here = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        if resp.triple_clicked() || (pressed_here && pt.x < text_left) {
            evs.push(Ev::SelLine { key: key.to_string(), side, hunk: hi, line: li, extend: shift && !resp.triple_clicked() });
        } else if resp.double_clicked() {
            let (a, b) = word_at(&l.text, pos_at(pt).byte);
            evs.push(Ev::SelRange { key: key.to_string(), side, anchor: crate::app::SelPos { hunk: hi, line: li, byte: a }, head: crate::app::SelPos { hunk: hi, line: li, byte: b } });
        } else if pressed_here {
            evs.push(Ev::SelStart { key: key.to_string(), side, pos: pos_at(pt), extend: shift });
        } else if opts.dragging && ui.input(|i| i.pointer.primary_down()) && pt.y >= cell.min.y && pt.y < cell.max.y && pt.x >= cell.min.x && pt.x < cell.max.x {
            evs.push(Ev::SelMove { key: key.to_string(), side, pos: pos_at(pt) });
        }
    }
    resp.context_menu(|ui| {
        // Diff Context menu.
        if ui.add_enabled(opts.has_selection, egui::Button::new("Copy")).clicked() {
            evs.push(Ev::CopySelection);
        }
        if ui.button("Copy Line").clicked() {
            ui.ctx().copy_text(l.text.clone());
        }
        if ui.button("Open in Editor…").clicked() {
            let _ = std::process::Command::new("open").arg(opts.root.join(&f.path)).spawn();
        }
        ui.separator();
        if crate::widgets::checkbox(ui, pal, &mut opts.wrap.clone(), "Word Wrap").clicked() {
            evs.push(Ev::ToggleWrap);
        }
    });
}

/// Lines chosen for Stage Lines: one outlined block (line_selection_border).
fn paint_line_block(p: &egui::Painter, pal: &Palette, cell: Rect, staged_sel: (bool, bool, bool)) {
    let (selected, prev_sel, next_sel) = staged_sel;
    if selected {
        p.rect_filled(cell, 0, pal.line_selection);
        let st = Stroke::new(2.0, pal.line_selection_border);
        let r = cell.shrink2(vec2(1.0, 0.0));
        p.line_segment([r.left_top(), r.left_bottom()], st);
        p.line_segment([r.right_top(), r.right_bottom()], st);
        if !prev_sel {
            p.line_segment([r.left_top(), r.right_top()], st);
        }
        if !next_sel {
            p.line_segment([r.left_bottom(), r.right_bottom()], st);
        }
    }
}

/// A diff line shown as rendered Markdown: the same row, numbers and colours as the source
/// view, and the same text selection, over the text as shown (`md_view::row_text`): press and
/// drag (across lines too), double-click a word, triple-click or click the numbers for whole
/// lines. Its selectable texts are laid end to end in that text, a tab between table cells.
#[allow(clippy::too_many_arguments)]
fn md_cell(
    ui: &mut Ui,
    pal: &Palette,
    cell: Rect,
    text_x: f32,
    nums: &[(f32, Option<u32>)],
    l: &DiffLine,
    row: &crate::md_view::MdRow,
    sel_range: Option<(usize, usize)>,
    staged_sel: (bool, bool, bool),
    id: egui::Id,
    ctx: (&str, usize, usize, u8),
    opts: &DiffOpts,
    f: &FileDiff,
    evs: &mut Vec<Ev>,
) {
    let (key, hi, li, side) = ctx;
    let p = ui.painter_at(cell);
    let (bg, _) = line_colors(pal, l);
    let text_left = cell.min.x + text_x;
    if bg != Color32::TRANSPARENT {
        p.rect_filled(Rect::from_min_max(pos2(text_left - 1.0, cell.min.y), cell.max), 0, bg);
    }
    // Numbers sit beside the first line of a tall (wrapped) row, centred on a short one.
    let ny = if cell.height() < LINE_H * 2.0 { cell.center().y } else { cell.min.y + LINE_H / 2.0 + 3.0 };
    for (right, n) in nums {
        if let Some(n) = n {
            p.text(pos2(cell.min.x + right, ny), Align2::RIGHT_CENTER, n.to_string(), theme::mono_font(), pal.diff_gutter_fg);
        }
    }
    let origin = pos2(text_left + 2.0, cell.min.y);
    // The selectable texts with where each starts in the line's shown text.
    let mut segs: Vec<(egui::Pos2, &std::sync::Arc<egui::Galley>, usize)> = vec![];
    let mut at_byte = 0;
    for (at, g) in row.texts() {
        segs.push((origin + at, g, at_byte));
        at_byte += g.text().len() + 1; // and the tab after it
    }
    let shown_len = at_byte.saturating_sub(1);
    // The selection, behind the text; past the end of the line it takes the line break too.
    if let Some((a, b)) = sel_range {
        for (o, g, start) in &segs {
            let text = g.text();
            let (from, to) = (a.max(*start).min(start + text.len()), b.min(start + text.len()));
            if from < to {
                let (cf, ct) = (chars_before(text, from - start), chars_before(text, to - start));
                for r in char_span_rects(g, cf, ct) {
                    p.rect_filled(r.translate(o.to_vec2()), 2, pal.text_sel);
                }
            }
        }
        if b == usize::MAX && a <= shown_len {
            let end = segs.last().map(|(o, g, _)| {
                let r = g.pos_from_cursor(egui::text::CCursor::new(g.text().chars().count()));
                Rect::from_min_size(*o + r.min.to_vec2(), vec2(7.0, r.height().max(LINE_H - 2.0)))
            });
            p.rect_filled(end.unwrap_or_else(|| Rect::from_min_size(origin + vec2(0.0, 2.0), vec2(7.0, LINE_H - 2.0))), 2, pal.text_sel);
        }
    }
    row.paint(&p, origin);
    paint_line_block(&p, pal, cell, staged_sel);

    let resp = ui.interact(cell, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Text);
    // Where in the shown text the pointer is: in the text it's over, else the nearest one.
    let byte_under = |pt: egui::Pos2| -> usize {
        let dist = |(o, g, _): &(egui::Pos2, &std::sync::Arc<egui::Galley>, usize)| Rect::from_min_size(*o, g.size()).distance_sq_to_pos(pt);
        match segs.iter().min_by(|x, y| dist(x).total_cmp(&dist(y))) {
            Some((o, g, start)) => start + byte_at(g, *o, pt, g.text()),
            None => 0,
        }
    };
    let pos_at = |pt: egui::Pos2| crate::app::SelPos { hunk: hi, line: li, byte: byte_under(pt) };
    if let Some(pt) = ui.input(|i| i.pointer.interact_pos()) {
        let shift = ui.input(|i| i.modifiers.shift);
        let pressed_here = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        if resp.triple_clicked() || (pressed_here && pt.x < text_left) {
            evs.push(Ev::SelLine { key: key.to_string(), side, hunk: hi, line: li, extend: shift && !resp.triple_clicked() });
        } else if resp.double_clicked() {
            let shown = segs.iter().map(|(_, g, _)| g.text()).collect::<Vec<_>>().join("\t");
            let (a, b) = word_at(&shown, byte_under(pt));
            evs.push(Ev::SelRange { key: key.to_string(), side, anchor: crate::app::SelPos { hunk: hi, line: li, byte: a }, head: crate::app::SelPos { hunk: hi, line: li, byte: b } });
        } else if pressed_here {
            evs.push(Ev::SelStart { key: key.to_string(), side, pos: pos_at(pt), extend: shift });
        } else if opts.dragging && ui.input(|i| i.pointer.primary_down()) && cell.contains(pt) {
            evs.push(Ev::SelMove { key: key.to_string(), side, pos: pos_at(pt) });
        }
    }
    resp.context_menu(|ui| {
        if ui.add_enabled(opts.has_selection, egui::Button::new("Copy")).clicked() {
            evs.push(Ev::CopySelection);
        }
        if ui.button("Copy Line").clicked() {
            ui.ctx().copy_text(segs.iter().map(|(_, g, _)| g.text()).collect::<Vec<_>>().join("\t"));
        }
        if ui.button("Copy Line as Markdown").on_hover_text("The line's Markdown source").clicked() {
            ui.ctx().copy_text(l.text.clone());
        }
        if ui.button("Show Markdown Source").clicked() {
            evs.push(Ev::SetRendered { path: f.path.clone(), on: false });
        }
        if ui.button("Open in Editor…").clicked() {
            let _ = std::process::Command::new("open").arg(opts.root.join(&f.path)).spawn();
        }
    });
}

/// What a diff line shows as: its source text, or rendered Markdown.
enum Laid {
    Text(std::sync::Arc<egui::Galley>),
    Md(crate::md_view::MdRow),
}

impl Laid {
    fn height(&self) -> f32 {
        match self {
            Laid::Text(g) => g.size().y.max(LINE_H),
            Laid::Md(r) => r.height,
        }
    }
}


/// Whether a diff line fits on one row at `wrap_w` (code font: every character `cw` wide, a tab
/// up to four), so its height is known without laying it out.
fn fits_one_row(text: &str, cw: f32, wrap_w: f32) -> bool {
    if !wrap_w.is_finite() {
        return true;
    }
    let cols: usize = text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
    (cols as f32) * cw <= wrap_w - cw
}

/// Pair a hunk's lines into side-by-side rows: context on both sides, each run of removed
/// lines beside the run of added lines that follows it, padded with empty filler cells.
fn side_by_side_rows(h: &crate::git::Hunk) -> Vec<(Option<usize>, Option<usize>)> {
    let mut rows = vec![];
    let mut i = 0;
    while i < h.lines.len() {
        match h.lines[i].kind {
            LineKind::Context => {
                rows.push((Some(i), Some(i)));
                i += 1;
            }
            LineKind::NoNewline => i += 1,
            _ => {
                let mut rem = vec![];
                while i < h.lines.len() && h.lines[i].kind == LineKind::Removed {
                    rem.push(i);
                    i += 1;
                }
                let mut add = vec![];
                while i < h.lines.len() && h.lines[i].kind == LineKind::Added {
                    add.push(i);
                    i += 1;
                }
                for k in 0..rem.len().max(add.len()) {
                    rows.push((rem.get(k).copied(), add.get(k).copied()));
                }
            }
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn file_diff(
    ui: &mut Ui,
    pal: &Palette,
    f: &FileDiff,
    fi: usize,
    key: &str,
    section: Section,
    collapsed: bool,
    line_sel: &Option<(String, usize, Vec<usize>)>,
    opts: &DiffOpts,
    evs: &mut Vec<Ev>,
) {
    let w = ui.available_width();
    let full = opts.full.contains(key);
    // file_diff_header: 33 pt tall in the reference pictures.
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 33.0), Sense::click());
    let base = match section {
        Section::Untracked => pal.untracked_header_bg,
        _ => pal.file_header_bg,
    };
    let fill = if resp.hovered() { widgets::shade(base, if pal.dark { 0.05 } else { 0.25 }) } else { base };
    ui.painter().rect_filled(rect, 0, fill);
    let mut tx = rect.min.x + 24.0;
    if section == Section::Commit {
        widgets::disclosure(ui.painter(), pos2(rect.min.x + 12.0, rect.center().y), !collapsed, theme::with_alpha(if pal.dark { Color32::WHITE } else { Color32::BLACK }, 0.4));
    } else {
        // A plain letter before the path — "S" for the staged copy of a
        // file, "M"/"A"/"D" for its unstaged changes, "?" for a new file.
        let letter = if section == Section::Staged { "S" } else { f.status.badge() };
        ui.painter().text(pos2(rect.min.x + 32.0, rect.center().y), Align2::CENTER_CENTER, letter, theme::ui_font(), theme::with_alpha(pal.text, 0.75));
        tx = rect.min.x + 46.0;
    }

    // Buttons on the right.
    let mut right = rect.max.x - 8.0;
    let add_btn = |ui: &mut Ui, text: &str, w: f32, bg: Color32, right: &mut f32| -> egui::Response {
        let bw = (widgets::text_width(ui, text, theme::ui_font()) + 20.0).max(w);
        let br = Rect::from_min_size(pos2(*right - bw, rect.center().y - 13.0), vec2(bw, 26.0));
        *right -= bw + 6.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
        widgets::button(&mut child, text, bg, pal.button_fg, vec2(bw, 26.0))
    };
    let hazard_btn = |ui: &mut Ui, text: &str, w: f32, bg: Color32, right: &mut f32, id: egui::Id| -> bool {
        let bw = (widgets::text_width(ui, &format!("{text}!"), theme::ui_font()) + 20.0).max(w);
        let br = Rect::from_min_size(pos2(*right - bw, rect.center().y - 13.0), vec2(bw, 26.0));
        *right -= bw + 6.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
        widgets::hazard_button(&mut child, pal, text, bg, pal.button_fg, vec2(bw, 26.0), id)
    };
    // Buttons are a layer over the header they sit on (so they never blend into a grey one).
    let btn = pal.button_on(base);
    match section {
        Section::Unstaged => {
            if add_btn(ui, "Stage", 110.0, btn, &mut right).clicked() {
                evs.push(Ev::StageFile(f.path.clone()));
            }
            if hazard_btn(ui, "Discard", 110.0, btn, &mut right, ui.scope_id().with(("discard", key))) {
                evs.push(Ev::Do(Action::DiscardFile(f.path.clone())));
            }
        }
        Section::Staged => {
            if add_btn(ui, "Unstage", 110.0, btn, &mut right).clicked() {
                evs.push(Ev::UnstageFile(f.path.clone()));
            }
        }
        Section::Untracked => {
            if add_btn(ui, "Stage", 110.0, btn, &mut right).clicked() {
                evs.push(Ev::StageFile(f.path.clone()));
            }
            if hazard_btn(ui, "Delete", 110.0, btn, &mut right, ui.scope_id().with(("delete", key))) {
                evs.push(Ev::Do(Action::DeleteUntracked(f.path.clone())));
            }
        }
        Section::Commit => {
            let more = add_btn(ui, "•••", 108.0, btn, &mut right);
            egui::Popup::menu(&more).show(|ui| file_menu(ui, f, key, section, full, opts, evs));
        }
    }
    // Markdown files: a Source | Rendered switch in the header.
    let is_md = crate::markdown::is_markdown(&f.path) && !f.binary;
    let rendered = is_md && opts.md_on(&f.path);
    if is_md && right - tx > 330.0 {
        let sw = 152.0;
        let r = Rect::from_min_size(pos2(right - sw, rect.center().y - 10.0), vec2(sw, 20.0));
        right -= sw + 12.0;
        if let Some(i) = widgets::segmented(ui, pal, r, &["Source", "Rendered"], usize::from(rendered), ui.scope_id().with(("md_mode", key)), true) {
            evs.push(Ev::SetRendered { path: f.path.clone(), on: i == 1 });
        }
    }
    let path_text = match &f.old_path {
        Some(o) if o != &f.path => format!("{o} → {}", f.path),
        _ => f.path.clone(),
    };
    let pills_w = 90.0;
    let path_fg = if pal.dark { pal.text_heading } else { pal.text };
    let g = widgets::elided(ui, &path_text, theme::ui_font(), path_fg, right - tx - pills_w);
    let gw = g.size().x;
    ui.painter().galley(pos2(tx, rect.center().y - g.size().y / 2.0), g, path_fg);
    // Change counts only on committed files; working-file headers have none.
    if section == Section::Commit && (f.added > 0 || f.removed > 0) {
        paint_pills(ui, pal, tx + gw + 7.0, rect.center().y, f.added, f.removed);
    }
    if resp.clicked() {
        if section == Section::Untracked {
            evs.push(Ev::ExpandUntracked(key.to_string()));
        } else {
            evs.push(Ev::Toggle(key.to_string()));
        }
    }
    resp.context_menu(|ui| file_menu(ui, f, key, section, full, opts, evs));
    if collapsed {
        ui.add_space(1.0);
        return;
    }
    if f.binary || f.hunks.is_empty() {
        let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
        ui.painter().rect_filled(r, 0, pal.diff_bg);
        let msg = if f.binary {
            "Binary file"
        } else if f.status == FileStatus::Untracked {
            "Empty file"
        } else if opts.ignore_ws {
            "<hidden whitespace changes>"
        } else {
            "No content changes (mode or rename only)"
        };
        ui.painter().text(pos2(r.min.x + 24.0, r.center().y), Align2::LEFT_CENTER, msg, theme::ui_font(), pal.help_text);
        ui.add_space(6.0);
        return;
    }

    let mono = theme::mono_font();
    let max_no = f.hunks.iter().flat_map(|h| h.lines.iter()).filter_map(|l| l.new_no.max(l.old_no)).max().unwrap_or(1);
    let digits = max_no.to_string().len().max(2) as f32;
    let cw = widgets::text_width(ui, "0", mono.clone());
    // Number columns measured from the pictures: old ends at 22 pt, new at 53 pt, text at 63 pt (2 digits).
    let old_right = 4.0 + digits * cw + 3.0;
    let new_right = old_right + digits * cw + 17.0;
    let text_x = new_right + 10.0;
    // Side by side: each half has its own number column.
    let half = (w / 2.0).floor();
    // Auto diff layout: side by side once each half fits at least 80 characters
    // ("Auto Diff Layout Minimum Characters"; the value 80 is estimated).
    let side_by_side = opts.side_by_side || (opts.auto_style && (half - (4.0 + digits * cw + 13.0)) / cw >= AUTO_SBS_MIN_CHARS);
    let sbs_num_right = 4.0 + digits * cw + 3.0;
    let sbs_text_x = sbs_num_right + 10.0;
    let _selectable = matches!(section, Section::Unstaged | Section::Staged);
    let mut shown = 0usize;
    for (hi, h) in f.hunks.iter().enumerate() {
        // file_diff_hunk_header strip, with the "show entire file" icon at its left.
        let (hr, _) = ui.allocate_exact_size(vec2(w, 27.0), Sense::hover());
        ui.painter().rect_filled(hr, 0, pal.hunk_header_bg);
        if hi == 0 && section != Section::Untracked && full_context_button(ui, pal, pos2(hr.min.x + 16.0, hr.center().y), full, ui.scope_id().with(("full", key))).clicked() {
            evs.push(Ev::ToggleFull(key.to_string()));
        }
        let selected_here: Option<&Vec<usize>> = match line_sel {
            Some((k, hidx, lines)) if k == key && *hidx == hi => Some(lines),
            _ => None,
        };
        ui.add_space(4.0);

        let wrap_w = if opts.wrap { (if side_by_side { half - sbs_text_x - 6.0 } else { w - text_x - 8.0 }).max(40.0) } else { f32::INFINITY };
        // Lines sit flush against each other so added/removed runs form one solid band.
        let old_spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        // This file's part of the text selection, if any.
        let tsel = opts.text_sel.as_ref().filter(|t| t.key == key);
        let range_for = |li: usize, side: u8| -> Option<(usize, usize)> {
            let t = tsel?;
            if t.side != side {
                return None;
            }
            let (s, e) = t.ordered();
            if s == e {
                return None;
            }
            crate::app::sel_range_on(s, e, hi, li).filter(|(a, b)| a != b)
        };
        let caret_for = |li: usize, side: u8| -> Option<usize> {
            let t = tsel?;
            (t.side == side && t.anchor == t.head && t.head.hunk == hi && t.head.line == li).then_some(t.head.byte)
        };
        // The selected lines get one outlined block, plain lines included
        // (line_selection_border).
        let in_sel = |li: usize, side: u8| -> bool {
            let Some(t) = tsel else { return false };
            if t.side != side || t.anchor == t.head {
                return false;
            }
            let (s, e) = t.ordered();
            (hi, li) >= (s.hunk, s.line) && (hi, li) <= (e.hunk, e.line)
        };
        let staged = |li: usize, side: u8| -> (bool, bool, bool) { (in_sel(li, side), li > 0 && in_sel(li - 1, side), in_sel(li + 1, side)) };
        let _ = selected_here;
        if side_by_side {
            for (lo, ro) in side_by_side_rows(h) {
                if shown >= MAX_LINES_PER_FILE {
                    break;
                }
                shown += 1;
                // Off screen and too short to wrap on either side: one row, not laid out.
                let one_row = |i: Option<usize>, side: u8| i.is_none_or(|i| fits_one_row(&h.lines[i].text, cw, wrap_w) && crate::md_view::role(&h.lines[i], side).filter(|_| rendered).is_none());
                if one_row(lo, 0) && one_row(ro, 1) && !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(w, LINE_H))) {
                    ui.allocate_exact_size(vec2(w, LINE_H), Sense::hover());
                    continue;
                }
                let lay = |side: u8, i: usize| -> Laid {
                    let l = &h.lines[i];
                    let fg = line_colors(pal, l).1;
                    match crate::md_view::role(l, side).filter(|_| rendered) {
                        Some(m) => Laid::Md(crate::md_view::layout(ui, pal, m, l, fg, half - sbs_text_x - 12.0, LINE_H)),
                        None => Laid::Text(line_galley(ui, pal, l, fg, wrap_w, range_for(i, side))),
                    }
                };
                let gl = lo.map(|i| lay(0, i));
                let gr = ro.map(|i| lay(1, i));
                let h_px = [gl.as_ref().map(Laid::height), gr.as_ref().map(Laid::height)].into_iter().flatten().fold(LINE_H, f32::max);
                let (lr, _) = ui.allocate_exact_size(vec2(w, h_px), Sense::hover());
                if !ui.is_rect_visible(lr) {
                    continue;
                }
                let fill_c = theme::over(pal.diff_bg, theme::with_alpha(Color32::BLACK, 0.04));
                for (side, cell, gal) in [(0u8, lo, gl), (1u8, ro, gr)] {
                    let cr = Rect::from_min_max(pos2(lr.min.x + half * side as f32, lr.min.y), pos2(if side == 0 { lr.min.x + half } else { lr.max.x }, lr.max.y));
                    let (Some(li), Some(g)) = (cell, gal) else {
                        // diff.fill.side-by-side: the empty side of an added or removed line.
                        ui.painter_at(cr).rect_filled(Rect::from_min_max(pos2(cr.min.x + sbs_text_x - 1.0, cr.min.y), cr.max), 0, fill_c);
                        continue;
                    };
                    let l = &h.lines[li];
                    let n = if side == 0 { l.old_no } else { l.new_no };
                    let fg = line_colors(pal, l).1;
                    match g {
                        Laid::Text(g) => diff_cell(ui, pal, cr, sbs_text_x, &[(sbs_num_right, n)], l, g, fg, range_for(li, side), caret_for(li, side), staged(li, side), ui.scope_id().with(("sbs", key, hi, li, side)), (key, hi, li, side), opts, f, evs),
                        Laid::Md(row) => md_cell(ui, pal, cr, sbs_text_x, &[(sbs_num_right, n)], l, &row, range_for(li, side), staged(li, side), ui.scope_id().with(("sbs", key, hi, li, side)), (key, hi, li, side), opts, f, evs),
                    }
                }
                // Divider between the two sides.
                ui.painter().line_segment([pos2(lr.min.x + half, lr.min.y), pos2(lr.min.x + half, lr.max.y)], Stroke::new(1.0, theme::with_alpha(pal.diff_gutter_fg, 0.3)));
            }
        } else {
            for (li, l) in h.lines.iter().enumerate() {
                if shown >= MAX_LINES_PER_FILE {
                    break;
                }
                shown += 1;
                let fg = line_colors(pal, l).1;
                if let Some(m) = crate::md_view::role(l, 2).filter(|_| rendered) {
                    let row = crate::md_view::layout(ui, pal, m, l, fg, w - text_x - 12.0, LINE_H);
                    let (lr, _) = ui.allocate_exact_size(vec2(w, row.height), Sense::hover());
                    if ui.is_rect_visible(lr) {
                        md_cell(ui, pal, lr, text_x, &[(old_right, l.old_no), (new_right, l.new_no)], l, &row, range_for(li, 2), staged(li, 2), ui.scope_id().with(("line", key, hi, li)), (key, hi, li, 2), opts, f, evs);
                    }
                    continue;
                }
                // Off screen and too short to wrap: one row, no need to lay it out.
                if fits_one_row(&l.text, cw, wrap_w) && !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(w, LINE_H))) {
                    ui.allocate_exact_size(vec2(w, LINE_H), Sense::hover());
                    continue;
                }
                let g = line_galley(ui, pal, l, fg, wrap_w, range_for(li, 2));
                let h_px = g.size().y.max(LINE_H);
                let (lr, _) = ui.allocate_exact_size(vec2(w, h_px), Sense::hover());
                if !ui.is_rect_visible(lr) {
                    continue;
                }
                diff_cell(ui, pal, lr, text_x, &[(old_right, l.old_no), (new_right, l.new_no)], l, g, fg, range_for(li, 2), caret_for(li, 2), staged(li, 2), ui.scope_id().with(("line", key, hi, li)), (key, hi, li, 2), opts, f, evs);
            }
        }
        ui.spacing_mut().item_spacing.y = old_spacing;
        // hunk_button labels are invisible until the pointer is over the hunk (theme:
        // file_diff_hunk_container !hover -> label alpha 0), or lines in it are selected.
        let hunk_rect = Rect::from_min_max(hr.min, pos2(hr.max.x, ui.cursor().min.y));
        // An armed Discard Hunk stays on screen until it turns back (or is confirmed).
        let discard_armed = ui.data(|d| d.get_temp::<Option<f64>>(ui.scope_id().with(("discard_hunk", key, hi)))).is_some();
        if selected_here.is_some() || discard_armed || ui.rect_contains_pointer(hunk_rect) {
            let noun = if selected_here.is_some() { "Lines" } else { "Hunk" };
            let mut right = hr.max.x - 8.0;
            let hunk_btn = |ui: &mut Ui, text: String, right: &mut f32| -> egui::Response {
                // hunk_button: min_size [110, 21]
                let br = Rect::from_min_size(pos2(*right - 110.0, hr.center().y - 10.5), vec2(110.0, 21.0));
                *right -= 115.0;
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
                widgets::button(&mut child, &text, pal.button_on(pal.hunk_header_bg), pal.button_fg, vec2(110.0, 21.0))
            };
            // Hidden whitespace makes hunks that git can't apply, so staging a part waits
            // until whitespace changes are shown again.
            let partial_ok = !opts.ignore_ws;
            match section {
                Section::Unstaged if partial_ok => {
                    if hunk_btn(ui, format!("Stage {noun}"), &mut right).clicked() {
                        evs.push(Ev::Hunk { section, file: fi, hunk: hi, discard: false });
                    }
                    {
                        let br = Rect::from_min_size(pos2(right - 110.0, hr.center().y - 10.5), vec2(110.0, 21.0));
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br));
                        if widgets::hazard_button(&mut child, pal, &format!("Discard {noun}"), pal.button_on(pal.hunk_header_bg), pal.button_fg, vec2(110.0, 21.0), ui.scope_id().with(("discard_hunk", key, hi))) {
                            evs.push(Ev::Hunk { section, file: fi, hunk: hi, discard: true });
                        }
                    }
                }
                Section::Staged if partial_ok => {
                    if hunk_btn(ui, format!("Unstage {noun}"), &mut right).clicked() {
                        evs.push(Ev::Hunk { section, file: fi, hunk: hi, discard: false });
                    }
                }
                Section::Commit if !opts.comparing => {
                    // Hunk menu: Revert Hunk, Cherry Pick Hunk.
                    let more = hunk_btn(ui, "•••".to_string(), &mut right);
                    egui::Popup::menu(&more).show(|ui| {
                        if ui.button("Revert Hunk").on_hover_text("Undo this hunk in your working directory").clicked() {
                            evs.push(Ev::CommitHunk { file: fi, hunk: hi, revert: true });
                        }
                        if ui.button("Cherry Pick Hunk").on_hover_text("Apply this hunk to your working directory").clicked() {
                            evs.push(Ev::CommitHunk { file: fi, hunk: hi, revert: false });
                        }
                    });
                }
                _ => {}
            }
        }
        ui.add_space(4.0);
    }
    if shown >= MAX_LINES_PER_FILE {
        ui.label(egui::RichText::new(format!("  Diff cut after {MAX_LINES_PER_FILE} lines")).color(pal.help_text));
    }
    ui.add_space(6.0);
}

impl MergeApp {
    pub(crate) fn diff_opts(&self) -> DiffOpts {
        let t = self.tabs.get(self.active);
        DiffOpts {
            text_sel: t.and_then(|t| t.text_sel.clone()),
            dragging: t.is_some_and(|t| t.sel_dragging),
            has_selection: t.and_then(|t| t.text_sel.as_ref()).is_some_and(|s| s.anchor != s.head),
            side_by_side: self.view.side_by_side,
            auto_style: self.view.auto_style,
            wrap: self.view.wrap,
            ignore_ws: self.view.ignore_ws,
            full: t.map(|t| t.full_context.clone()).unwrap_or_default(),
            root: t.map(|t| t.repo.root.clone()).unwrap_or_default(),
            render_md: self.view.render_markdown,
            md_override: t.map(|t| t.md_override.clone()).unwrap_or_default(),
            comparing: t.is_some_and(|t| matches!(t.selection, Selection::Range { .. })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// In a commit with many files (they start folded), clicking a file's header must unfold
    /// it, clicking again folds it, and Collapse all / Expand all do what they say.
    #[test]
    fn files_in_big_commits_unfold() {
        let dir = std::env::temp_dir().join(format!("merge-craft-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=T", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        for i in 0..30 {
            std::fs::write(dir.join(format!("f{i}.txt")), format!("file {i}\n")).unwrap();
        }
        g(&["add", "-A"]);
        g(&["commit", "-qm", "thirty files"]);
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        let head = app.tabs[0].head_hash.clone().unwrap();
        app.tabs[0].select(Selection::Commit(head.clone()));
        let start = std::time::Instant::now();
        while app.tabs[0].details.as_ref().map(|d| d.hash != head).unwrap_or(true) {
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.tabs[0].poll_loads();
        }
        assert_eq!(app.tabs[0].detail_files.len(), 30);
        let key = FileKey::of("commit", "f0.txt");
        assert!(app.tabs[0].is_folded(&key), "big commits start folded");
        app.handle_events(vec![Ev::Toggle(key.clone())]);
        assert!(!app.tabs[0].is_folded(&key), "clicking the header unfolds the file");
        app.handle_events(vec![Ev::Toggle(key.clone())]);
        assert!(app.tabs[0].is_folded(&key), "clicking again folds it");
        // Expand all, then Collapse all.
        let keys: Vec<String> = app.tabs[0].detail_files.iter().map(|f| FileKey::of("commit", &f.path)).collect();
        for k in &keys {
            app.tabs[0].set_folded(k, false);
        }
        assert!(keys.iter().all(|k| !app.tabs[0].is_folded(k)));
        for k in &keys {
            app.tabs[0].set_folded(k, true);
        }
        assert!(keys.iter().all(|k| app.tabs[0].is_folded(k)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn side_by_side_pairs_removed_with_added() {
        let d = git::parse_diff("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,4 +1,4 @@\n a\n-b\n-c\n+B\n d\n+e\n");
        let rows = side_by_side_rows(&d[0].hunks[0]);
        // a | a ; b | B ; c | (fill) ; d | d ; (fill) | e
        assert_eq!(rows, vec![(Some(0), Some(0)), (Some(1), Some(3)), (Some(2), None), (Some(4), Some(4)), (None, Some(5))]);
    }
}
