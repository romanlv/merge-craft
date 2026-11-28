//! Window layout: title bar, repository tabs, header toolbar, location side bar and commit list.
//! Sizes are in points.

use crate::app::{Action, Dialog, HideOp, MergeApp, PaletteMode, Selection};
use crate::git::{self, RefKind};
use crate::theme::{self, Palette};
use crate::widgets::{self, Icon};
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};

/// Two-line commit rows: 51 pt apart in the reference pictures.
pub const ROW_H: f32 = 51.0;
pub const LANE_W: f32 = 12.0;
/// Commit dots are small rounded squares, about 7 pt across.
pub const DOT: f32 = 7.0;
pub const TITLE_H: f32 = 30.0;
pub const REPO_TABS_H: f32 = 32.0;
pub const TOOLBAR_H: f32 = 39.0;
pub const PANEL_TABS_H: f32 = 31.0;

impl MergeApp {
    pub fn draw(&mut self, ui: &mut Ui) {
        let pal = self.pal.clone();

        self.title_bar(ui, &pal);
        self.repo_tab_bar(ui, &pal);
        self.tool_bar(ui, &pal);

        if self.show_output {
            egui::Panel::bottom("git_output")
                .resizable(true)
                .default_size(180.0)
                .frame(egui::Frame::NONE.fill(pal.dialog_bg).inner_margin(egui::Margin::same(8)))
                .show(ui, |ui| self.output_panel(ui, &pal));
        }
        self.status_bar(ui, &pal);

        if self.tabs.is_empty() {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.commit_list_bg)).show(ui, |ui| {
                ui.centered_and_justified(|ui| {
                    if ui.button("Open Repository…").clicked() {
                        self.open_repo_dialog();
                    }
                });
            });
            return;
        }

        if self.sidebar_open {
            egui::Panel::left("side_bar")
                .resizable(true)
                .default_size(250.0)
                .size_range(150.0..=420.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.fill(pal.side_bar_bg))
                .show(ui, |ui| self.side_bar(ui, &pal));
        }
        let avail = ui.available_width();
        egui::Panel::left("commit_list")
            .resizable(true)
            .default_size(364.0_f32.min(avail * 0.45))
            .size_range(240.0..=(avail - 300.0).max(300.0))
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(pal.commit_list_bg))
            .show(ui, |ui| self.commit_column(ui, &pal));
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.detail_bg)).show(ui, |ui| self.details_panel(ui, &pal));
    }

    /// The themed title bar ("themed_title_bar": true): folder icon and the repository path.
    fn title_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        egui::Panel::top("title_bar").exact_size(TITLE_H).show_separator_line(false).frame(egui::Frame::NONE.fill(pal.repo_tab_bar_bg)).show(ui, |ui| {
            let r = ui.max_rect();
            let resp = ui.interact(r, ui.scope_id().with("drag"), Sense::click_and_drag());
            if resp.drag_started() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if resp.double_clicked() {
                let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
            let path = self.tabs.get(self.active).map(|t| tilde(&t.repo.root.display().to_string())).unwrap_or_else(|| "Merge Craft".into());
            let x = r.min.x + 84.0;
            folder_icon(ui.painter(), pos2(x + 7.0, r.center().y + 1.0), theme::hsl(205.0, 80.0, 62.0), true);
            ui.painter().text(pos2(x + 18.0, r.center().y + 1.0), Align2::LEFT_CENTER, path, theme::bold_font(), pal.title_fg);
        });
    }

    fn repo_tab_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        egui::Panel::top("repo_tabs").exact_size(REPO_TABS_H).show_separator_line(false).frame(egui::Frame::NONE.fill(pal.repo_tab_bar_bg)).show(ui, |ui| {
            let full = ui.max_rect();
            let mut x = full.min.x;
            let mut switch = None;
            let mut close = None;
            let mut to_window: Option<(usize, Option<egui::Pos2>)> = None;
            let mut reorder: Option<(usize, usize)> = None;
            let mut drop_out: Option<(usize, egui::Pos2)> = None;
            let sep = theme::with_alpha(if pal.dark { Color32::WHITE } else { Color32::BLACK }, 0.15);
            let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
            let mut tab_rects: Vec<Rect> = vec![];
            let can_move_out = self.tabs.len() > 1 || self.secondary;
            for (i, t) in self.tabs.iter().enumerate() {
                let name = t.repo.name();
                let tab_w = (widgets::text_width(ui, &name, theme::ui_font()) + 74.0).clamp(90.0, 240.0);
                let rect = Rect::from_min_size(pos2(x, full.min.y), vec2(tab_w, full.height()));
                tab_rects.push(rect);
                let resp = ui.interact(rect, ui.scope_id().with(("repo_tab", i)), Sense::click_and_drag());
                // Drag a tab: along the bar to reorder it, out of the bar (and drop) to give it
                // a window of its own.
                if resp.drag_started() {
                    self.tab_drag = Some(i);
                }
                if self.tab_drag == Some(i) && resp.drag_stopped() {
                    if let Some(p) = pointer {
                        let out = p.y > full.max.y + 40.0 || p.y < full.min.y - 20.0 || !ui.ctx().content_rect().contains(p);
                        if out && can_move_out {
                            drop_out = Some((i, p));
                        }
                    }
                    self.tab_drag = None;
                }
                resp.context_menu(|ui| {
                    // Tab Context menu: Close Tab; and moving it to a window of its own.
                    if ui.button("Close Tab").clicked() {
                        close = Some(i);
                    }
                    if ui.add_enabled(can_move_out, egui::Button::new("Move to New Window")).on_hover_text("Open this repository in a window of its own (or drag the tab out)").clicked() {
                        to_window = Some((i, None));
                    }
                });
                let selected = i == self.active;
                if selected {
                    ui.painter().rect_filled(rect, 0, pal.repo_tab_selected_bg);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 0, theme::with_alpha(pal.repo_tab_selected_bg, 0.4));
                }
                ui.painter().line_segment([pos2(rect.max.x, rect.min.y + 7.0), pos2(rect.max.x, rect.max.y - 7.0)], Stroke::new(1.0, sep));
                let fg = if selected { pal.header_fg } else { theme::with_alpha(pal.header_fg, 0.8) };
                folder_icon(ui.painter(), pos2(rect.min.x + 19.0, rect.center().y), theme::with_alpha(fg, 0.75), false);
                let g = widgets::elided(ui, &name, theme::ui_font(), fg, tab_w - 60.0);
                ui.painter().galley(pos2(rect.min.x + 31.0, rect.center().y - g.size().y / 2.0), g, fg);
                // The dot (tab_dirty) turns into a close button on hover.
                let cr = Rect::from_center_size(pos2(rect.max.x - 16.0, rect.center().y), vec2(14.0, 14.0));
                let cresp = ui.interact(cr, ui.scope_id().with(("repo_tab_close", i)), Sense::click());
                if resp.hovered() || cresp.hovered() {
                    widgets::draw_icon(ui.painter(), Icon::Close, cr.center(), theme::with_alpha(fg, if cresp.hovered() { 0.9 } else { 0.6 }));
                    if cresp.clicked() {
                        close = Some(i);
                    }
                } else {
                    ui.painter().circle_filled(cr.center(), 3.0, theme::with_alpha(fg, 0.55));
                }
                if resp.clicked() {
                    switch = Some(i);
                }
                x += tab_w;
            }
            // While dragging: the tab's name follows the pointer; over another tab, they swap.
            if let (Some(i), Some(p)) = (self.tab_drag, pointer) {
                if ui.input(|inp| inp.pointer.primary_down()) {
                    if full.expand2(vec2(0.0, 30.0)).contains(p) {
                        if let Some(j) = tab_rects.iter().position(|r| r.x_range().contains(p.x)) {
                            if j != i {
                                reorder = Some((i, j));
                            }
                        }
                    }
                    if let Some(t) = self.tabs.get(i) {
                        let out = p.y > full.max.y + 40.0 || p.y < full.min.y - 20.0;
                        let label = if out && can_move_out { format!("{}  →  New Window", t.repo.name()) } else { t.repo.name() };
                        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("tab_drag_ghost")));
                        let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(label, theme::ui_font(), pal.header_fg));
                        let r = Rect::from_min_size(p + vec2(10.0, 8.0), g.size() + vec2(20.0, 12.0));
                        painter.rect_filled(r, 5, theme::with_alpha(pal.repo_tab_selected_bg, 0.95));
                        painter.rect_stroke(r, 5, Stroke::new(1.0, theme::with_alpha(pal.border, 0.8)), egui::StrokeKind::Inside);
                        painter.galley(r.min + vec2(10.0, 6.0), g, pal.header_fg);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                } else {
                    self.tab_drag = None;
                }
            }
            let plus = Rect::from_center_size(pos2(full.max.x - 16.0, full.center().y), vec2(24.0, 24.0));
            let presp = ui.interact(plus, ui.scope_id().with("repo_tab_new"), Sense::click()).on_hover_text("Open Repository (⌘O)");
            widgets::draw_icon(ui.painter(), Icon::Plus, plus.center(), theme::with_alpha(pal.header_fg, if presp.hovered() { 0.9 } else { 0.6 }));
            ui.painter().line_segment([pos2(plus.min.x - 6.0, full.min.y + 7.0), pos2(plus.min.x - 6.0, full.max.y - 7.0)], Stroke::new(1.0, sep));
            let dd = Rect::from_center_size(pos2(full.max.x - 58.0, full.center().y), vec2(22.0, 22.0));
            let dresp = ui.interact(dd, ui.scope_id().with("repo_tab_list"), Sense::click()).on_hover_text("Open repositories");
            widgets::draw_icon(ui.painter(), Icon::Dropdown, dd.center(), theme::with_alpha(pal.header_fg, if dresp.hovered() { 0.9 } else { 0.55 }));
            egui::Popup::menu(&dresp).show(|ui| {
                for (i, t) in self.tabs.iter().enumerate() {
                    if ui.button(t.repo.name()).clicked() {
                        switch = Some(i);
                    }
                }
            });
            if presp.clicked() {
                self.open_repo_dialog();
            }
            if let Some((i, j)) = reorder {
                let t = self.tabs.remove(i);
                self.tabs.insert(j, t);
                // Keep the same repository active, wherever it moved.
                if self.active == i {
                    self.active = j;
                } else if i < self.active && j >= self.active {
                    self.active -= 1;
                } else if i > self.active && j <= self.active {
                    self.active += 1;
                }
                self.tab_drag = Some(j);
                self.save_settings();
            }
            // Where a new window opens: under the pointer, in screen points.
            let screen_at = |p: egui::Pos2| ui.ctx().input(|i| i.viewport().outer_rect).map(|r| r.min + p.to_vec2() - vec2(60.0, 16.0));
            if let Some((i, p)) = drop_out {
                let at = screen_at(p);
                self.move_tab_to_window(i, at);
            } else if let Some((i, _)) = to_window {
                self.move_tab_to_window(i, None);
            } else if let Some(i) = close {
                self.close_tab(i);
                // A secondary window goes away with its last tab (close_windows_when_empty).
                if self.tabs.is_empty() && self.secondary {
                    self.window_requests.push(crate::windows::WindowRequest::Close);
                }
            } else if let Some(i) = switch {
                self.active = i;
                self.save_settings();
            }
        });
    }

    fn tool_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        egui::Panel::top("tool_bar").exact_size(TOOLBAR_H).show_separator_line(false).frame(egui::Frame::NONE.fill(pal.header_bg)).show(ui, |ui| {
            let has_tab = !self.tabs.is_empty();
            let (can_back, can_fwd, has_stash, branch, ahead, behind, upstream, detached) = match self.tabs.get(self.active) {
                Some(t) => {
                    let (a, b, u) = t.head_ahead_behind();
                    (
                        !t.back.is_empty(),
                        !t.forward.is_empty(),
                        !t.stashes.is_empty(),
                        t.head_branch.clone().or_else(|| t.head_hash.as_deref().map(|h| git::short(h).to_string())).unwrap_or_else(|| "No commits".into()),
                        a,
                        b,
                        u,
                        t.head_branch.is_none(),
                    )
                }
                None => (false, false, false, String::new(), 0, 0, None, false),
            };
            let full = ui.max_rect();
            let cy = full.center().y;
            let btn = |ui: &mut Ui, x: f32, w: f32, icon: Icon, tip: &str, enabled: bool, id: &str| -> egui::Response {
                let r = Rect::from_min_size(pos2(x, cy - 12.5), vec2(w, 25.0));
                tool_button(ui, pal, r, icon, tip, enabled, id)
            };

            // Left: side bar (+ layout options), back, forward.
            let x0 = full.min.x + 6.0;
            if btn(ui, x0, 30.0, Icon::SideBar, "Toggle Side Bar (⌘K ⌘B)", true, "sb").clicked() {
                self.sidebar_open = !self.sidebar_open;
            }
            let lo = btn(ui, x0 + 30.0, 18.0, Icon::Dropdown, "Layout Options", true, "lo");
            egui::Popup::menu(&lo).show(|ui| {
                if ui.button(if self.sidebar_open { "Hide Side Bar" } else { "Show Side Bar" }).clicked() {
                    self.sidebar_open = !self.sidebar_open;
                }
                if ui.button(if self.show_output { "Hide Git Output" } else { "Show Git Output" }).clicked() {
                    self.show_output = !self.show_output;
                }
            });
            if btn(ui, x0 + 56.0, 32.0, Icon::Back, "Back (⌘←)", can_back, "back").clicked() {
                if let Some(t) = self.tab() {
                    t.navigate_back();
                }
            }
            if btn(ui, x0 + 92.0, 32.0, Icon::Forward, "Forward (⌘→)", can_fwd, "fwd").clicked() {
                if let Some(t) = self.tab() {
                    t.navigate_forward();
                }
            }

            // Centre: stash (+ options), pop stash, info area, search, more.
            let info_w = 240.0;
            let ix = full.center().x - info_w / 2.0;
            let sx = ix - 6.0 - 32.0 - 6.0 - 50.0;
            let stash = btn(ui, sx, 32.0, Icon::Stash, "Stash — moves any uncommitted changes into a temporary stash to restore later\nRuns \"git stash\"", has_tab, "stash");
            if stash.clicked() {
                self.pending.push(Action::Stash { message: String::new(), untracked: false, keep_index: false, staged: false });
            }
            if btn(ui, sx + 32.0, 18.0, Icon::Dropdown, "Stash Options", has_tab, "stash_opts").clicked() {
                self.dialog = Some(Dialog::Stash { message: String::new(), untracked: false, keep_index: false, staged: false });
            }
            if btn(ui, sx + 56.0, 32.0, Icon::PopStash, "Pop Stash — restores the most recent stashed changes\nRuns \"git stash pop\"", has_stash && has_tab, "pop").clicked() {
                self.pending.push(Action::PopStash(0));
            }
            let rect = Rect::from_min_size(pos2(ix, cy - 12.5), vec2(info_w, 25.0));
            let resp = ui.interact(rect, ui.scope_id().with("info_area"), Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::same(4), if resp.hovered() { widgets::shade(pal.info_bg, 0.12) } else { pal.info_bg });
            // Git output button inside the info area, at its left.
            let out_r = Rect::from_min_size(rect.min, vec2(30.0, rect.height()));
            let out_resp = ui.interact(out_r, ui.scope_id().with("git_output_btn"), Sense::click()).on_hover_text("Show Git Output");
            widgets::draw_icon(ui.painter(), Icon::Output, out_r.center(), theme::with_alpha(pal.header_fg, if out_resp.hovered() { 0.9 } else { 0.55 }));
            if out_resp.clicked() {
                self.show_output = !self.show_output;
            }
            if let Some((text, _)) = &self.busy {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::ui_font(), pal.header_fg);
                ui.ctx().request_repaint();
            } else if has_tab {
                let mut label = if detached { format!("Detached HEAD - {branch}") } else { branch.clone() };
                if ahead > 0 || behind > 0 {
                    let mut parts = vec![];
                    if ahead > 0 {
                        parts.push(format!("{ahead}↑"));
                    }
                    if behind > 0 {
                        parts.push(format!("{behind}↓"));
                    }
                    label = format!("{label}  {}", parts.join(" "));
                }
                let g = widgets::elided(ui, &label, theme::ui_font(), pal.header_fg, info_w - 70.0);
                ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, cy - g.size().y / 2.0), g, pal.header_fg);
                let tip = match (&upstream, ahead, behind) {
                    (Some(u), 0, 0) => format!("{branch} is tracking {u}\nClick to checkout another branch"),
                    (Some(u), a, 0) => format!("{branch} is {a} ahead of {u}\nYou can use Push to publish the changes"),
                    (Some(u), 0, b) => format!("{branch} is {b} behind {u}\nYou can use Pull to merge the changes"),
                    (Some(u), a, b) => format!("{branch} has diverged from {u} ({a} ahead) and ({b} behind)"),
                    _ => format!("{branch}\nClick to checkout another branch"),
                };
                if resp.on_hover_text(tip).clicked() && !out_resp.hovered() {
                    self.open_palette(PaletteMode::Checkout);
                }
            }
            let ax = rect.max.x + 6.0;
            if btn(ui, ax, 32.0, Icon::Search, "Search (⌘F)", has_tab, "search").clicked() {
                if let Some(t) = self.tab() {
                    t.search_open = !t.search_open;
                    t.search_focus = t.search_open;
                    t.files_tab = false;
                    if !t.search_open {
                        t.search.clear();
                    }
                }
            }
            let more = btn(ui, ax + 38.0, 32.0, Icon::More, "More Actions…", true, "more");
            egui::Popup::menu(&more).show(|ui| {
                if ui.button("Create Branch…").clicked() {
                    self.dialog = Some(Dialog::CreateBranch { name: String::new(), at: None });
                }
                if ui.button("Merge Branch…").clicked() {
                    self.open_palette(PaletteMode::Merge);
                }
                if ui.button("Copy Repository Path").clicked() {
                    if let Some(t) = self.tabs.get(self.active) {
                        ui.ctx().copy_text(t.repo.root.display().to_string());
                    }
                }
                if ui.button("Open Containing Folder…").clicked() {
                    if let Some(t) = self.tabs.get(self.active) {
                        let _ = std::process::Command::new("open").arg(&t.repo.root).spawn();
                    }
                }
                if ui.button("Open Repository in Terminal").clicked() {
                    if let Some(t) = self.tabs.get(self.active) {
                        let _ = std::process::Command::new("open").args(["-a", "Terminal"]).arg(&t.repo.root).spawn();
                    }
                }
                ui.separator();
                ui.menu_button("Diffs", |ui| {
                    if ui.radio(!self.view.side_by_side, "Inline").clicked() {
                        self.view.side_by_side = false;
                        self.save_settings();
                    }
                    if ui.radio(self.view.side_by_side, "Side by Side").clicked() {
                        self.view.side_by_side = true;
                        self.save_settings();
                    }
                    ui.separator();
                    let mut ws = self.view.ignore_ws;
                    if crate::widgets::checkbox(ui, pal, &mut ws, "Hide Whitespace Changes").clicked() {
                        self.view.ignore_ws = ws;
                        self.apply_view();
                    }
                    let mut wrap = self.view.wrap;
                    if crate::widgets::checkbox(ui, pal, &mut wrap, "Word Wrap").clicked() {
                        self.view.wrap = wrap;
                        self.save_settings();
                    }
                    ui.separator();
                    let mut md = self.view.render_markdown;
                    if crate::widgets::checkbox(ui, pal, &mut md, "Render Markdown").on_hover_text("Show Markdown files rendered instead of as source").clicked() {
                        self.view.render_markdown = md;
                        for t in &mut self.tabs {
                            t.md_override.clear();
                        }
                        self.save_settings();
                    }
                });
                ui.menu_button("Navigate", |ui| {
                    if ui.button("Go to Parent  ⌥↓").clicked() {
                        self.pending_nav = Some(crate::app::Nav::Parent(0));
                    }
                    if ui.button("Go to Second Parent  ⌥⇧↓").clicked() {
                        self.pending_nav = Some(crate::app::Nav::Parent(1));
                    }
                    if ui.button("Go to Child  ⌥↑").clicked() {
                        self.pending_nav = Some(crate::app::Nav::Child);
                    }
                    if ui.button("Navigate to Commit…").clicked() {
                        self.palette_request = Some(PaletteMode::NavigateCommit);
                    }
                    if ui.button("Navigate to Branch…  ⌘R").clicked() {
                        self.palette_request = Some(PaletteMode::NavigateBranch);
                    }
                    if ui.button("Navigate to Tag…").clicked() {
                        self.palette_request = Some(PaletteMode::NavigateTag);
                    }
                    if ui.button("File History…").clicked() {
                        self.palette_request = Some(PaletteMode::FileHistory);
                    }
                });
                ui.menu_button("Theme", |ui| {
                    let ctx = ui.ctx().clone();
                    for (m, label) in [(crate::app::ThemeMode::Auto, "Auto (follow system)"), (crate::app::ThemeMode::Light, "Light"), (crate::app::ThemeMode::Dark, "Dark")] {
                        if ui.radio(self.theme_mode == m, label).clicked() {
                            self.set_theme(&ctx, m);
                        }
                    }
                });
                if ui.button("New Window  ⇧⌘N").clicked() {
                    self.open_window(&[], None);
                }
                if ui.button("Preferences…  ⌘,").clicked() {
                    self.prefs_open = true;
                }
                if ui.button("Command Palette…  ⌘P").clicked() {
                    self.open_palette(PaletteMode::Commands);
                }
            });

            // Right: pull (+ fetch/pull options), push (+ options).
            let rx = full.max.x - 6.0;
            let push_dd = btn(ui, rx - 18.0, 18.0, Icon::Dropdown, "Push Options", has_tab, "push_opts");
            if btn(ui, rx - 50.0, 32.0, Icon::Push, "Push — sends changes from the current local branch to the remote\nRuns \"git push\"", has_tab, "push").clicked() {
                self.pending.push(Action::Push);
            }
            egui::Popup::menu(&push_dd).show(|ui| {
                if ui.button("Push").clicked() {
                    self.pending.push(Action::Push);
                }
            });
            let pull_dd = btn(ui, rx - 74.0, 18.0, Icon::Dropdown, "Pull Options", has_tab, "pull_opts");
            if btn(ui, rx - 106.0, 32.0, Icon::Pull, "Pull — retrieves changes from the remote and fast-forwards the current branch\nRuns \"git pull --ff-only\"", has_tab, "pull").clicked() {
                self.pending.push(Action::Pull);
            }
            egui::Popup::menu(&pull_dd).show(|ui| {
                if ui.button("Fetch — retrieves changes from the remote (git fetch)").clicked() {
                    self.pending.push(Action::Fetch);
                }
                if ui.button("Pull (fast-forward only)").clicked() {
                    self.pending.push(Action::Pull);
                }
            });
            let _ = ui.allocate_rect(full, Sense::hover());
        });
    }

    fn status_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some((text, ok, at)) = self.flash.clone() else { return };
        if at.elapsed().as_secs_f32() > 6.0 {
            self.flash = None;
            return;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        let fill = if ok { pal.dialog_bg } else { pal.hint_bg };
        egui::Panel::bottom("flash").exact_size(26.0).frame(egui::Frame::NONE.fill(fill).inner_margin(egui::Margin::symmetric(10, 4))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(4.0, 16.0), Sense::hover());
                ui.painter().rect_filled(r, 2, if ok { pal.success_fg } else { pal.error_fg });
                ui.label(egui::RichText::new(text).color(if ok || pal.dark { pal.text_heading } else { Color32::BLACK }));
            });
        });
    }

    fn output_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.horizontal(|ui| {
            widgets::bold_label(ui, "Git Output", pal.text_heading);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::button(ui, "Close", pal.button_bg, pal.button_fg, vec2(60.0, 20.0)).clicked() {
                    self.show_output = false;
                }
                if widgets::button(ui, "Clear", pal.button_bg, pal.button_fg, vec2(60.0, 20.0)).clicked() {
                    self.log.clear();
                }
            });
        });
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            if self.log.is_empty() {
                ui.label(egui::RichText::new("No git commands run yet").color(pal.help_text));
            }
            for rec in &self.log {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, if rec.ok { pal.success_fg } else { pal.error_fg });
                    ui.label(egui::RichText::new(&rec.command).font(theme::mono_font()).color(pal.text_heading));
                });
                if !rec.output.trim().is_empty() {
                    ui.label(egui::RichText::new(rec.output.trim_end()).font(theme::mono_font()).color(pal.text));
                }
                ui.add_space(4.0);
            }
        });
    }

    // ------------------------------------------------------------------
    // Side bar: Branches, Remotes, Tags, Stashes, Submodules, Worktrees
    // (render_location_bar_locations)
    // ------------------------------------------------------------------

    fn side_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        // "Locations" header, with the filter's magnifier (toggle_ref_filter) and, when open,
        // the filter under it.
        {
            let Some(tab) = self.tabs.get_mut(self.active) else { return };
            let (hdr, _) = ui.allocate_exact_size(vec2(ui.available_width(), PANEL_TABS_H), Sense::hover());
            ui.painter().text(hdr.center(), Align2::CENTER_CENTER, "Locations", theme::ui_font(), pal.location_fg);
            let icon_r = Rect::from_center_size(pos2(hdr.max.x - 20.0, hdr.center().y), vec2(30.0, 25.0));
            if search_toggle(ui, pal, icon_r, tab.locations_filter.open, "locations_filter_btn", "Filter branches, remotes, tags, stashes and worktrees").clicked() {
                tab.locations_filter.toggle();
            }
            if tab.locations_filter.open {
                filter_field(ui, pal, &mut tab.locations_filter, "e.g., main", "locations");
            }
        }
        let Some(tab) = self.tabs.get(self.active) else { return };
        let mut select: Option<Selection> = None;
        let mut actions: Vec<Action> = vec![];
        let mut dialog: Option<Dialog> = None;
        let mut confirm: Option<(String, String, String, Action)> = None;
        let mut toggle_section: Option<String> = None;
        let mut copy: Option<String> = None;
        let mut open_tab: Option<std::path::PathBuf> = None;
        let mut hide: Option<HideOp> = None;
        let mut compare_side: Option<(Option<String>, String)> = None;
        // (branch to compare with, branch's commit)
        let mut compare_ref_side: Option<(String, String)> = None;
        let hidden_set = tab.hidden_refs.clone();
        let head_name = tab.head_branch.clone();

        // The filter keeps only matching names; while it has text, every section with a match
        // is open and the others are hidden.
        let lf = &tab.locations_filter;
        let filtering = lf.filtering();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(2.0);
            // Rows sit flush: 19 pt apart, as measured in the reference pictures.
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            // location_bar_tree: rows 19 pt apart; headings bold, uppercase, "(count)".
            let heading = |ui: &mut Ui, name: &str, count: usize, collapsed: bool| -> egui::Response {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 19.0), Sense::click());
                widgets::disclosure(ui.painter(), pos2(rect.min.x + 10.0, rect.center().y), !collapsed, theme::with_alpha(pal.location_fg, 0.55));
                ui.painter().text(pos2(rect.min.x + 19.0, rect.center().y), Align2::LEFT_CENTER, format!("{} ({count})", name.to_uppercase()), theme::bold_font(), pal.location_fg);
                resp
            };
            let row = |ui: &mut Ui, indent: f32, text: &str, bold: bool, selected: bool, badge: Option<&str>| -> egui::Response {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 19.0), Sense::click());
                if selected {
                    ui.painter().rect_filled(rect, 0, pal.location_row_hover);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 0, theme::with_alpha(pal.location_row_hover, 0.6));
                }
                let font = if bold { theme::bold_font() } else { theme::ui_font() };
                let mut right = rect.max.x - 4.0;
                if let Some(b) = badge {
                    // location_bar_annotation: a soft grey pill
                    let bw = widgets::text_width(ui, b, theme::ui_font()) + 10.0;
                    let br = Rect::from_min_max(pos2(right - bw, rect.min.y + 1.0), pos2(right, rect.max.y - 1.0));
                    ui.painter().rect_filled(br, 3, if pal.dark { theme::hsl(210.0, 10.0, 19.0) } else { theme::with_alpha(pal.text, 0.125) });
                    ui.painter().text(br.center(), Align2::CENTER_CENTER, b, theme::ui_font(), pal.location_fg);
                    right -= bw + 4.0;
                }
                let g = widgets::elided(ui, text, font, pal.location_fg, right - rect.min.x - indent - 4.0);
                ui.painter().galley(pos2(rect.min.x + indent, rect.center().y - g.size().y / 2.0), g, pal.location_fg);
                resp
            };
            let sel_hash = match &tab.selection {
                Selection::Commit(h) => Some(h.clone()),
                _ => None,
            };
            let indent = 19.0;

            // Branches
            let branches: Vec<&git::Branch> = tab.branches.iter().filter(|b| lf.matches(&b.name)).collect();
            let show = !filtering || !branches.is_empty();
            let collapsed = tab.collapsed_sections.contains("Branches") && !filtering;
            if show && heading(ui, "Branches", branches.len(), collapsed).clicked() {
                toggle_section = Some("Branches".into());
            }
            if show && !collapsed {
                for b in branches {
                    let mut badge = String::new();
                    if b.ahead > 0 {
                        badge.push_str(&format!("{}↑", b.ahead));
                    }
                    if b.behind > 0 {
                        badge.push_str(&format!("{}↓", b.behind));
                    }
                    let r = row(ui, indent, &b.name, b.is_head, sel_hash.as_deref() == Some(b.hash.as_str()), if badge.is_empty() { None } else { Some(&badge) });
                    let refname = format!("refs/heads/{}", b.name);
                    let hidden = git::is_hidden(&refname, &hidden_set);
                    if hidden {
                        hidden_mark(ui, pal, r.rect);
                    }
                    let r = r.on_hover_text(match &b.upstream {
                        Some(u) => format!("{} — tracking {u}\nDouble-click to checkout", b.name),
                        None => format!("{}\nDouble-click to checkout", b.name),
                    });
                    if r.double_clicked() && !b.is_head {
                        actions.push(Action::Checkout(b.name.clone()));
                    } else if r.clicked() && ui.input(|i| i.modifiers.command) {
                        compare_side = Some((None, b.hash.clone()));
                    } else if r.clicked() {
                        select = Some(Selection::Commit(b.hash.clone()));
                    }
                    r.context_menu(|ui| {
                        if !b.is_head && ui.button(format!("Checkout {}", b.name)).clicked() {
                            actions.push(Action::Checkout(b.name.clone()));
                        }
                        if let Some(h) = &head_name {
                            if !b.is_head {
                                if ui.button(format!("Merge {} into {h}", b.name)).clicked() {
                                    actions.push(Action::Merge(b.name.clone()));
                                }
                                if ui.button(format!("Rebase {h} onto {}", b.name)).clicked() {
                                    actions.push(Action::Rebase(b.name.clone()));
                                }
                            }
                        }
                        if ui.button("Create Branch Here…").clicked() {
                            dialog = Some(Dialog::CreateBranch { name: String::new(), at: Some(b.hash.clone()) });
                        }
                        if let (false, Some(h)) = (b.is_head, &head_name) {
                            if ui.button(format!("Compare {} with {h}", b.name)).on_hover_text("What this branch changed since it split from yours, like a merge request").clicked() {
                                compare_ref_side = Some((h.clone(), b.hash.clone()));
                            }
                        }
                        if let Some(base) = compare_with_menu(ui, &format!("Compare {} with", b.name), tab, Some(&b.name)) {
                            compare_ref_side = Some((base, b.hash.clone()));
                        }
                        ui.separator();
                        if ui.button(format!("Copy '{}'", b.name)).clicked() {
                            copy = Some(b.name.clone());
                        }
                        ui.separator();
                        hide_menu(ui, &refname, &b.name, &hidden_set, &mut hide);
                        // Branch Folder menu: the folder it's in (renovate/).
                        if let Some((dir, _)) = b.name.rsplit_once('/') {
                            folder_menu(ui, &format!("refs/heads/{dir}/"), &format!("{dir}/"), &hidden_set, &mut hide);
                        }
                        if !b.is_head && ui.button(format!("Delete {}…", b.name)).clicked() {
                            confirm = Some((
                                "Delete Branch".into(),
                                format!("Delete the branch {}?\n\nGit refuses if it has commits that aren't merged anywhere.", b.name),
                                "Delete".into(),
                                Action::DeleteBranch(b.name.clone()),
                            ));
                        }
                    });
                }
            }

            // Remotes
            // A remote whose own name matches shows all its branches.
            let remotes: Vec<(&String, Vec<&String>)> = tab
                .remotes
                .iter()
                .filter_map(|(r, l)| {
                    let all = lf.matches(r);
                    let bs: Vec<&String> = l.iter().filter(|b| all || lf.matches(&format!("{r}/{b}"))).collect();
                    (all || !bs.is_empty()).then_some((r, bs))
                })
                .collect();
            let show = !filtering || !remotes.is_empty();
            let collapsed = tab.collapsed_sections.contains("Remotes") && !filtering;
            if show && heading(ui, "Remotes", remotes.len(), collapsed).clicked() {
                toggle_section = Some("Remotes".into());
            }
            if show && !collapsed {
                for (r, list) in remotes {
                    let folder = format!("refs/remotes/{r}/");
                    let hr = row(ui, indent, r, true, false, None);
                    if hidden_set.contains(&folder) {
                        hidden_mark(ui, pal, hr.rect);
                    }
                    hr.context_menu(|ui| folder_menu(ui, &folder, r, &hidden_set, &mut hide));
                    for b in list {
                        let full = format!("{r}/{b}");
                        let refname = format!("refs/remotes/{full}");
                        let resp = row(ui, indent + 12.0, b, false, false, None);
                        if git::is_hidden(&refname, &hidden_set) {
                            hidden_mark(ui, pal, resp.rect);
                        }
                        if resp.double_clicked() {
                            actions.push(Action::CheckoutRemote(full.clone()));
                        } else if resp.clicked() {
                            if let Some(c) = tab.commits.iter().find(|c| c.refs.iter().any(|x| x.name == full)) {
                                select = Some(Selection::Commit(c.hash.clone()));
                            }
                        }
                        resp.context_menu(|ui| {
                            if ui.button(format!("Checkout {full} as a new local branch")).clicked() {
                                actions.push(Action::CheckoutRemote(full.clone()));
                            }
                            if ui.button(format!("Merge {full}")).clicked() {
                                actions.push(Action::Merge(full.clone()));
                            }
                            if let Some(c) = tab.commits.iter().find(|c| c.refs.iter().any(|x| x.name == full)) {
                                if let Some(h) = &head_name {
                                    if ui.button(format!("Compare {full} with {h}")).clicked() {
                                        compare_ref_side = Some((h.clone(), c.hash.clone()));
                                    }
                                }
                                if let Some(base) = compare_with_menu(ui, &format!("Compare {full} with"), tab, Some(&full)) {
                                    compare_ref_side = Some((base, c.hash.clone()));
                                }
                            }
                            if ui.button(format!("Copy '{full}'")).clicked() {
                                copy = Some(full.clone());
                            }
                            ui.separator();
                            hide_menu(ui, &refname, &full, &hidden_set, &mut hide);
                            // Remote Branch Folder menu: the folder it's in (origin/renovate/).
                            if let Some((dir, _)) = full.rsplit_once('/') {
                                if dir != r.as_str() {
                                    folder_menu(ui, &format!("refs/remotes/{dir}/"), &format!("{dir}/"), &hidden_set, &mut hide);
                                }
                            }
                        });
                    }
                }
            }

            // Tags
            let tags: Vec<&(String, String)> = tab.tags.iter().filter(|(n, _)| lf.matches(n)).collect();
            let show = !filtering || !tags.is_empty();
            let collapsed = tab.collapsed_sections.contains("Tags") && !filtering;
            if show && heading(ui, "Tags", tags.len(), collapsed).clicked() {
                toggle_section = Some("Tags".into());
            }
            if show && !collapsed {
                for (name, hash) in tags {
                    let r = row(ui, indent, name, false, sel_hash.as_deref() == Some(hash.as_str()), None);
                    if r.clicked() {
                        select = Some(Selection::Commit(hash.clone()));
                    }
                    r.context_menu(|ui| {
                        if ui.button(format!("Copy '{name}'")).clicked() {
                            copy = Some(name.clone());
                        }
                        if ui.button(format!("Delete tag {name}…")).clicked() {
                            confirm = Some(("Delete Tag".into(), format!("Delete the tag {name}?"), "Delete".into(), Action::DeleteTag(name.clone())));
                        }
                    });
                }
            }

            // Stashes
            let stashes: Vec<&git::Stash> = tab.stashes.iter().filter(|s| lf.matches(&s.message)).collect();
            let show = !filtering || !stashes.is_empty();
            let collapsed = tab.collapsed_sections.contains("Stashes") && !filtering;
            let sh = if show { heading(ui, "Stashes", stashes.len(), collapsed) } else { ui.allocate_response(vec2(0.0, 0.0), Sense::hover()) };
            if sh.clicked() {
                toggle_section = Some("Stashes".into());
            }
            sh.context_menu(|ui| {
                // Stash section menu: Clear All Stashes
                if ui.button("Clear All Stashes").clicked() {
                    confirm = Some((
                        "Confirm Clear Stashes".into(),
                        "This will permanently erase all stashes.\n\nAre you sure you want to continue?".into(),
                        "Clear All Stashes".into(),
                        Action::ClearStashes,
                    ));
                }
            });
            if show && !collapsed {
                for s in stashes {
                    let sel = tab.selection == Selection::Stash(s.index);
                    let label = s.message.trim_start_matches("On ").to_string();
                    let r = row(ui, indent, &label, false, sel, None);
                    let r = r.on_hover_text(format!("stash@{{{}}}: {}\nDouble-click to pop", s.index, s.message));
                    if r.double_clicked() {
                        actions.push(Action::PopStash(s.index));
                    } else if r.clicked() {
                        select = Some(Selection::Stash(s.index));
                    }
                    // Stash menu: Pop / Apply / Drop
                    r.context_menu(|ui| {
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
                    });
                }
            }

            // Submodules
            let submodules: Vec<&String> = tab.submodules.iter().filter(|s| lf.matches(s)).collect();
            let show = !filtering || !submodules.is_empty();
            let collapsed = tab.collapsed_sections.contains("Submodules") && !filtering;
            if show && heading(ui, "Submodules", submodules.len(), collapsed).clicked() {
                toggle_section = Some("Submodules".into());
            }
            if show && !collapsed {
                for s in submodules {
                    row(ui, indent, s, false, false, None);
                }
            }

            // Worktrees
            let worktrees: Vec<&git::Worktree> = tab.worktrees.iter().filter(|w| lf.matches(&format!("{} {}", w.path, w.branch))).collect();
            let show = !filtering || !worktrees.is_empty();
            let collapsed = tab.collapsed_sections.contains("Worktrees") && !filtering;
            if show && heading(ui, "Worktrees", worktrees.len(), collapsed).clicked() {
                toggle_section = Some("Worktrees".into());
            }
            if show && !collapsed {
                for wt in worktrees {
                    let path = &wt.path;
                    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
                    // The checkout this tab shows is bold.
                    let here = std::path::Path::new(path) == tab.repo.root;
                    let shown = if wt.locked { format!("{name} (locked)") } else { name.clone() };
                    let tip = if here { format!("{path}\nThis tab shows this checkout") } else { format!("{path}\nDouble-click to open it in its own tab") };
                    let r = row(ui, indent, &shown, here, false, Some(&wt.branch)).on_hover_text(tip);
                    if r.double_clicked() {
                        open_tab = Some(std::path::PathBuf::from(path));
                    }
                    // Worktree menu
                    r.context_menu(|ui| {
                        if ui.button(format!("Open {name}")).clicked() {
                            open_tab = Some(std::path::PathBuf::from(path));
                        }
                        if !here {
                            if wt.locked {
                                if ui.button(format!("Unlock {name}")).clicked() {
                                    actions.push(Action::UnlockWorktree(path.clone()));
                                }
                            } else if ui.button(format!("Lock {name}")).clicked() {
                                actions.push(Action::LockWorktree(path.clone()));
                            }
                            if ui.button(format!("Remove {name}…")).clicked() {
                                confirm = Some((
                                    "Remove Worktree".into(),
                                    format!("Remove the worktree {name}?\n\n{path}\n\nIts folder is deleted. Git refuses if it has changes that aren't committed."),
                                    "Remove".into(),
                                    Action::RemoveWorktree(path.clone()),
                                ));
                            }
                        }
                        if ui.button(format!("Copy '{name}'")).clicked() {
                            copy = Some(name.clone());
                        }
                    });
                }
            }
            ui.add_space(12.0);
        });

        if let Some(c) = copy {
            ui.ctx().copy_text(c);
        }
        let tab = &mut self.tabs[self.active];
        if let Some(s) = toggle_section {
            if !tab.collapsed_sections.remove(&s) {
                tab.collapsed_sections.insert(s);
            }
        }
        if let Some(s) = select {
            tab.select(s);
        }
        self.pending.extend(actions);
        if dialog.is_some() {
            self.dialog = dialog;
        }
        if let Some((t, b, btn, a)) = confirm {
            self.confirm(&t, &b, &btn, a);
        }
        // open_worktree: the checkout opens as its own repository tab (or comes to the front).
        if let Some(p) = open_tab {
            self.open_repo(p);
        }
        if let Some(op) = hide {
            self.hide_refs(op);
        }
        if let Some(t) = self.tabs.get_mut(self.active) {
            match compare_side {
                Some((None, other)) => t.compare_with(&other),
                Some((Some(a), other)) => t.compare_pair(a, other),
                None => {}
            }
            if let Some((base, target)) = compare_ref_side {
                t.compare_with_ref(&base, target);
            }
        }
    }

    // ------------------------------------------------------------------
    // Middle column: "Commits" | "Files" tabs
    // ------------------------------------------------------------------

    fn commit_column(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let (hdr, _) = ui.allocate_exact_size(vec2(ui.available_width(), PANEL_TABS_H), Sense::hover());
        let half = hdr.width() / 2.0;
        for (i, name) in ["Commits", "Files"].iter().enumerate() {
            let r = Rect::from_min_size(pos2(hdr.min.x + half * i as f32, hdr.min.y), vec2(half, hdr.height()));
            let selected = (i == 1) == tab.files_tab;
            ui.painter().rect_filled(r, 0, if selected { pal.commit_list_bg } else { pal.header_bg });
            ui.painter().text(r.center(), Align2::CENTER_CENTER, *name, theme::ui_font(), if selected { pal.text_heading } else { theme::with_alpha(pal.text_heading, 0.8) });
            // The tab first, then the Files tab's filter button (magnifier) on top of it, so
            // the button gets the pointer: hover and click.
            let resp = ui.interact(r, ui.scope_id().with(("col_tab", i)), Sense::click());
            let resp = if i == 1 { resp.on_hover_text("View a list of changed files (⌘3)") } else { resp };
            // The magnifier shows only while the Files tab is open.
            // ⌥⌘F works anywhere.
            if i == 1 && tab.files_tab {
                let icon_r = Rect::from_center_size(pos2(r.max.x - 20.0, r.center().y), vec2(30.0, 25.0));
                if search_toggle(ui, pal, icon_r, tab.files_filter.open, "files_filter_btn", "Filter files (⌥⌘F)").clicked() {
                    tab.files_filter.toggle();
                    continue;
                }
            }
            if resp.clicked() {
                tab.files_tab = i == 1;
            }
        }
        if tab.files_tab {
            let mut actions = vec![];
            let was_tree = self.view.files_tree;
            files_list(ui, pal, tab, &mut self.view.files_tree, &mut actions);
            self.pending.extend(actions);
            if self.view.files_tree != was_tree {
                self.save_settings();
            }
        } else {
            self.commit_list(ui, pal);
        }
    }

    // ------------------------------------------------------------------
    // Commit list with graph (render_history_table)
    // ------------------------------------------------------------------

    fn commit_list(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.search_open {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let te = egui::TextEdit::singleline(&mut tab.search).hint_text("Search: words, author:name, file:\"path\", message:text, commit:hash").desired_width(ui.available_width() - 70.0);
                let r = ui.add(te);
                if tab.search_focus {
                    r.request_focus();
                    tab.search_focus = false;
                }
                if widgets::button(ui, "Close", pal.button_bg, pal.button_fg, vec2(50.0, 21.0)).clicked() {
                    tab.search_open = false;
                    tab.search.clear();
                }
            });
            ui.add_space(4.0);
        }
        tab.update_search_cache();
        let rows = tab.visible_rows();
        let searching = tab.search_open && !tab.search.trim().is_empty();
        let show_wd = !searching;
        let n = rows.len() + show_wd as usize;
        // The graph may take at most 45% of the list's width; lanes squeeze closer together
        // further right (lane_offset), and each row's text starts right after that row's own
        // lanes, so a row with few lanes gets nearly the whole width.
        let graph_cap = (ui.available_width() * 0.45).max(40.0);
        let max_lanes = (1..=256).take_while(|&n| 12.0 + lane_offset(n - 1) + DOT / 2.0 + 2.0 <= graph_cap).last().unwrap_or(1);
        let text_x_after = |lane: usize| -> f32 { if searching { 6.0 } else { (12.0 + lane_offset(lane.min(max_lanes - 1)) + DOT / 2.0 + 10.0).round() } };
        let head_col = tab.head_hash.as_ref().and_then(|h| tab.commits.iter().position(|c| &c.hash == h)).map(|i| tab.graph[i].col);
        let head_lane_color = tab.head_hash.as_ref().and_then(|h| tab.commits.iter().position(|c| &c.hash == h)).map(|i| row_color(&tab.graph[i])).unwrap_or(0);

        let sel_index: Option<usize> = match &tab.selection {
            Selection::WorkingDir if show_wd => Some(0),
            Selection::WorkingDir => None,
            _ => tab.selected_row().and_then(|r| rows.iter().position(|&i| i == r)).map(|p| p + show_wd as usize),
        };
        // The working directory's dashed line runs down to HEAD, through the stash rows that
        // may sit between them (never through real commits).
        let head_vis = tab.head_hash.as_ref().and_then(|h| rows.iter().position(|&i| tab.commits[i].stash.is_none() && &tab.commits[i].hash == h));
        // HEAD's line keeps the first lane (graph::layout), which stays free above HEAD, so the
        // dashed line runs straight down it, past newer commits on other branches.
        let wd_to_head = show_wd && head_vis.is_some_and(|hv| head_col == Some(0) || rows[..hv].iter().all(|&i| tab.commits[i].stash.is_some()));
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("commits", self.active));
        // Scroll only when the selected row is out of view, and only as far as needed to
        // show it — never on a click (the clicked row is already on screen).
        if tab.scroll_to_selection && tab.list_view_h > 0.0 {
            if let Some(si) = sel_index {
                let top = si as f32 * ROW_H;
                let bottom = top + ROW_H;
                let (off, view_h) = (tab.list_offset, tab.list_view_h);
                if top < off {
                    scroll = scroll.vertical_scroll_offset(top);
                } else if bottom > off + view_h {
                    scroll = scroll.vertical_scroll_offset((bottom - view_h).max(0.0));
                }
            }
            tab.scroll_to_selection = false;
        }
        let mut clicked: Option<Selection> = None;
        let mut actions: Vec<Action> = vec![];
        let mut dialog: Option<Dialog> = None;
        let mut confirm: Option<(String, String, String, Action)> = None;
        let mut copy: Option<String> = None;
        let mut hide: Option<HideOp> = None;
        let mut compare: Option<(Option<String>, String)> = None;
        // (branch to compare with, commit or working directory to compare)
        let mut compare_ref: Option<(String, String)> = None;
        let any_hidden = !tab.hidden_refs.is_empty();
        // A comparison highlights both of its commits.
        let range_vis: Option<(usize, usize)> = match &tab.selection {
            // Compared with the working directory: its row (the first) and the commit's.
            Selection::Range { from, to, .. } if to == git::WORKTREE && show_wd => tab
                .commits
                .iter()
                .position(|c| c.stash.is_none() && &c.hash == from)
                .and_then(|r| rows.iter().position(|&i| i == r))
                .map(|p| (p + 1, 0)),
            _ => tab.range_rows().and_then(|(a, b)| {
                let p = |r: usize| rows.iter().position(|&i| i == r).map(|p| p + show_wd as usize);
                Some((p(a)?, p(b)?))
            }),
        };
        let head_hash_c = tab.head_hash.clone();
        let head_branch = tab.head_branch.clone();
        let self_commit_date = self.view.commit_date;
        let (staged_n, unstaged_n) = (tab.status.staged.len() + tab.status.unmerged.len(), tab.status.unstaged.len() + tab.status.untracked.len());

        let list_out = scroll.show_rows(ui, ROW_H, n, |ui, range| {
            let w = ui.available_width();
            for vi in range {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                let p = ui.painter_at(rect);
                let selected = sel_index == Some(vi) || range_vis.is_some_and(|(a, b)| vi == a || vi == b);
                if selected {
                    p.rect_filled(rect, 0, pal.commit_row_selected);
                } else if resp.hovered() {
                    p.rect_filled(rect, 0, theme::with_alpha(pal.commit_row_selected, 0.45));
                }
                // commit_summary_control: line 1 at +15.5 pt, line 2 at +35 pt.
                let y1 = rect.min.y + 15.5;
                let y2 = rect.min.y + 35.0;
                let right = rect.max.x - 8.0;
                if show_wd && vi == 0 {
                    let tx = rect.min.x + text_x_after(head_col.unwrap_or(0)) + 2.0;
                    // Working directory row: a dot above HEAD with a dashed line down to it.
                    let col = head_col.unwrap_or(0);
                    let x = lane_x(rect, col);
                    let c = pal.edge(head_lane_color);
                    if head_col.is_some() {
                        dashed_v(&p, x, y1 + DOT / 2.0, rect.max.y, c);
                    }
                    dot(&p, pos2(x, y1), c, false, pal);
                    let text = if staged_n + unstaged_n == 0 {
                        "No changes".to_string()
                    } else {
                        let mut parts = vec![];
                        if staged_n > 0 {
                            parts.push(format!("{staged_n} staged file{}", if staged_n == 1 { "" } else { "s" }));
                        }
                        if unstaged_n > 0 {
                            parts.push(format!("{unstaged_n} unstaged file{}", if unstaged_n == 1 { "" } else { "s" }));
                        }
                        parts.join(", ")
                    };
                    let g = widgets::elided(ui, &text, theme::ui_font(), pal.summary_primary, right - tx);
                    p.galley(pos2(tx, y1 - g.size().y / 2.0), g, pal.summary_primary);
                    p.text(pos2(tx, y2), Align2::LEFT_CENTER, "Commit Changes", theme::italic_font(), pal.summary_secondary);
                    // Stashes have their own rows; only those whose commit isn't loaded are counted here.
                    let unplaced = tab.stashes.len().saturating_sub(tab.stashes_in_list);
                    if unplaced > 0 {
                        let label = format!("{unplaced} stash{}", if unplaced == 1 { "" } else { "es" });
                        widgets::outlined_annotation(&p, ui, right, y2, &label, pal.stash_fg, pal.stash_border);
                    }
                    let resp = resp.on_hover_text_at_pointer("⌘-click to compare the working directory with the selected commit");
                    // Uncommitted changes against a branch: what this checkout (its commits and
                    // everything not committed) changes since it split from that branch.
                    resp.context_menu(|ui| {
                        if let Some(b) = compare_with_menu(ui, "Compare Uncommitted Changes with", tab, None) {
                            compare_ref = Some((b, git::WORKTREE.to_string()));
                        }
                    });
                    if resp.clicked() {
                        if ui.input(|i| i.modifiers.command) {
                            compare = Some((None, git::WORKTREE.to_string()));
                        } else {
                            clicked = Some(Selection::WorkingDir);
                        }
                    }
                    continue;
                }
                let ci = rows[vi - show_wd as usize];
                let c = &tab.commits[ci];
                let g = &tab.graph[ci];
                // This row's rightmost lane (its own dot, lines through it, the dashed line from
                // the working directory row) decides where its text starts.
                let mut last_lane = g.col;
                for &(a, b, _) in g.top.iter().chain(g.bottom.iter()) {
                    last_lane = last_lane.max(a).max(b);
                }
                let row_pos_ = vi - show_wd as usize;
                if wd_to_head && head_vis.is_some_and(|hv| row_pos_ <= hv) {
                    last_lane = last_lane.max(head_col.unwrap_or(0));
                }
                let tx = rect.min.x + text_x_after(last_lane) + 2.0;
                if !searching {
                    let row_pos = vi - show_wd as usize;
                    let is_head_row = head_vis == Some(row_pos);
                    if wd_to_head && head_vis.is_some_and(|hv| row_pos < hv) {
                        if let Some(hc) = head_col {
                            dashed_v(&p, lane_x(rect, hc), rect.min.y - 1.0, rect.max.y, pal.edge(head_lane_color));
                        }
                    }
                    // The graph stays inside its column: lanes past the edge are cut off (a
                    // commit out there keeps its dot at the edge), with a fade to show it.
                    let graph_w = 12.0 + lane_offset(max_lanes - 1) + DOT / 2.0 + 2.0;
                    let gp = ui.painter_at(Rect::from_min_max(rect.min, pos2(rect.min.x + graph_w, rect.max.y)));
                    draw_graph_row(&gp, rect, g, pal, wd_to_head && is_head_row, max_lanes);
                    if last_lane >= max_lanes {
                        let edge = rect.min.x + graph_w;
                        let bg = if selected { pal.commit_row_selected } else { pal.commit_list_bg };
                        for k in 0..6 {
                            let x = edge - 12.0 + k as f32 * 2.0;
                            gp.rect_filled(Rect::from_min_max(pos2(x, rect.min.y), pos2(x + 2.0, rect.max.y)), 0, theme::with_alpha(bg, 0.15 + 0.14 * k as f32));
                        }
                    }
                }
                let is_head = tab.head_hash.as_deref() == Some(&c.hash);

                // Line 1, right: grey badge with the number of files changed.
                let mut r1 = right;
                if let Some(&nf) = tab.file_counts.get(&c.hash) {
                    if nf > 0 {
                        let t = nf.to_string();
                        let bw = (widgets::text_width(ui, &t, theme::ui_font()) + 8.0).max(15.0);
                        let br = Rect::from_center_size(pos2(r1 - bw / 2.0, y1), vec2(bw, 15.0));
                        p.rect_filled(br, 3, pal.count_badge_bg);
                        p.text(br.center(), Align2::CENTER_CENTER, t, theme::ui_font(), pal.summary_primary);
                        r1 -= bw + 6.0;
                    }
                }
                let color = if c.parents.len() > 1 { pal.summary_secondary } else { pal.summary_primary };
                let font = if is_head { theme::bold_font() } else { theme::ui_font() };
                let sg = widgets::elided(ui, &c.summary, font, color, (r1 - tx).max(20.0));
                p.galley(pos2(tx, y1 - sg.size().y / 2.0), sg, color);

                // Line 2: author (italic) on the left; branch labels, or else the date, on the right.
                let mut r2 = right;
                if c.refs.is_empty() {
                    let shown_time = if self_commit_date { c.committer_time } else { c.author_time };
                    let dg = widgets::elided(ui, &git::list_date(shown_time), theme::italic_font(), pal.summary_secondary, 160.0);
                    p.galley(pos2(r2 - dg.size().x, y2 - dg.size().y / 2.0), dg.clone(), pal.summary_secondary);
                    r2 -= dg.size().x + 10.0;
                } else {
                    for r in c.refs.iter().rev() {
                        let lane = pal.edge(row_color(g));
                        // A label may use the free space on its line (the author gets cut
                        // first).
                        let max_w = (r2 - tx - 60.0).max(60.0);
                        let used = match r.kind {
                            RefKind::Tag => widgets::annotation_w(&p, ui, r2, y2, &r.name, pal.tag_bg, pal.tag_fg, None, max_w),
                            RefKind::Stash => widgets::outlined_annotation(&p, ui, r2, y2, &r.name, pal.stash_fg, pal.stash_border),
                            _ if r.is_head => widgets::annotation_w(&p, ui, r2, y2, &r.name, lane, pal.annotation_fg_inverted, None, max_w),
                            _ => widgets::annotation_w(&p, ui, r2, y2, &r.name, pal.annotation_bg, pal.annotation_fg, Some(lane), max_w),
                        };
                        r2 -= used + 4.0;
                        if r2 < tx + 90.0 {
                            break;
                        }
                    }
                    r2 -= 6.0;
                }
                let ag = widgets::elided(ui, &c.author, theme::italic_font(), pal.summary_secondary, (r2 - tx).max(10.0));
                p.galley(pos2(tx, y2 - ag.size().y / 2.0), ag, pal.summary_secondary);

                if let Some(si) = c.stash {
                    // A stash row: select it to see its changes; its menu is the Stash menu.
                    let resp = resp.on_hover_text_at_pointer(format!("stash@{{{si}}}  {}\n{}\nDouble-click to pop", c.author, git::detail_date(c.author_time)));
                    if resp.double_clicked() {
                        actions.push(Action::PopStash(si));
                    } else if resp.clicked() {
                        clicked = Some(Selection::Stash(si));
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Pop Stash").clicked() {
                            actions.push(Action::PopStash(si));
                        }
                        if ui.button("Apply Stash").clicked() {
                            actions.push(Action::ApplyStash(si));
                        }
                        if ui.button("Drop Stash").clicked() {
                            confirm = Some((
                                "Confirm Stash Drop".into(),
                                "This will permanently erase the stash.\n\nAre you sure you want to continue?".into(),
                                "Drop Stash".into(),
                                Action::DropStash(si),
                            ));
                        }
                    });
                    continue;
                }
                let resp = resp.on_hover_text_at_pointer(format!("{}  {}\n{}\n⌘-click to compare with the selected commit", git::short(&c.hash), c.author, git::detail_date(c.author_time)));
                if resp.clicked() {
                    if ui.input(|i| i.modifiers.command) {
                        compare = Some((None, c.hash.clone()));
                    } else {
                        clicked = Some(Selection::Commit(c.hash.clone()));
                    }
                }
                // Commit menu
                resp.context_menu(|ui| {
                    if ui.button("Checkout Commit").clicked() {
                        actions.push(Action::CheckoutCommit(c.hash.clone()));
                    }
                    if ui.button("Compare with Working Directory").on_hover_text("This commit against your files now: committed or not, staged or not, and new files").clicked() {
                        compare = Some((Some(git::WORKTREE.to_string()), c.hash.clone()));
                    }
                    if let Some(b) = compare_with_menu(ui, "Compare with Branch", tab, None) {
                        compare_ref = Some((b, c.hash.clone()));
                    }
                    if let Some(h) = head_hash_c.as_ref().filter(|h| **h != c.hash) {
                        if ui.button(format!("Compare with {}", head_branch.clone().unwrap_or_else(|| "HEAD".into()))).on_hover_text("Show the difference between this commit and the one checked out").clicked() {
                            compare = Some((Some(h.clone()), c.hash.clone()));
                        }
                    }
                    if ui.button(format!("Copy '{}…'", git::short(&c.hash))).clicked() {
                        copy = Some(c.hash.clone());
                    }
                    ui.separator();
                    if ui.button("Create Branch at Commit…").clicked() {
                        dialog = Some(Dialog::CreateBranch { name: String::new(), at: Some(c.hash.clone()) });
                    }
                    if ui.button("Create Tag at Commit…").clicked() {
                        dialog = Some(Dialog::CreateTag { name: String::new(), message: String::new(), at: c.hash.clone() });
                    }
                    ui.separator();
                    if ui.button("Cherry Pick Commit").clicked() {
                        actions.push(Action::CherryPick(c.hash.clone()));
                    }
                    if ui.button("Revert Commit").clicked() {
                        actions.push(Action::Revert(c.hash.clone()));
                    }
                    // Commit Visibility menu: hide the branches here from the graph.
                    let on_commit: Vec<String> = c
                        .refs
                        .iter()
                        .filter_map(|r| match r.kind {
                            RefKind::Branch => Some(format!("refs/heads/{}", r.name)),
                            RefKind::Remote => Some(format!("refs/remotes/{}", r.name)),
                            _ => None,
                        })
                        .collect();
                    if !on_commit.is_empty() || any_hidden {
                        ui.separator();
                    }
                    if !on_commit.is_empty() {
                        if ui.button("Hide All Branches on Commit").on_hover_text("Leave this commit's branches out of the graph").clicked() {
                            hide = Some(HideOp::Hide(on_commit.clone()));
                        }
                        if ui.button("Hide All Branches Except Branches on Commit").clicked() {
                            hide = Some(HideOp::OnlyShow(on_commit.clone()));
                        }
                    }
                    if any_hidden && ui.button("Show All Hidden Branches").clicked() {
                        hide = Some(HideOp::ShowAll);
                    }
                    let target = head_branch.clone().unwrap_or_else(|| "HEAD".into());
                    ui.menu_button(format!("Reset {target} to This Commit"), |ui| {
                        if ui.button("Soft - Keep index and working directory, differences will show as staged").clicked() {
                            actions.push(Action::Reset { mode: "soft", to: c.hash.clone() });
                        }
                        if ui.button("Mixed (Default) - Keep working directory, differences will show as modifications").clicked() {
                            actions.push(Action::Reset { mode: "mixed", to: c.hash.clone() });
                        }
                        if ui.button("Hard - Reset index and working directory, ALL local changes are discarded").clicked() {
                            confirm = Some((
                                "Hard Reset".into(),
                                format!("Hard reset {target} to {}?\n\nALL local changes are discarded.", git::short(&c.hash)),
                                "Hard Reset".into(),
                                Action::Reset { mode: "hard", to: c.hash.clone() },
                            ));
                        }
                    });
                });
            }
        });
        tab.list_offset = list_out.state.clamped_offset().y;
        tab.list_view_h = list_out.inner_rect.height();

        if let Some(s) = clicked {
            tab.select(s);
            tab.scroll_to_selection = false;
        }
        match compare {
            Some((None, other)) => {
                tab.compare_with(&other);
                tab.scroll_to_selection = false;
            }
            Some((Some(a), other)) => tab.compare_pair(a, other),
            None => {}
        }
        if let Some((base, target)) = compare_ref {
            tab.compare_with_ref(&base, target);
        }
        if let Some(c) = copy {
            ui.ctx().copy_text(c);
        }
        self.pending.extend(actions);
        if dialog.is_some() {
            self.dialog = dialog;
        }
        if let Some((t, b, btn, a)) = confirm {
            self.confirm(&t, &b, &btn, a);
        }
        if let Some(op) = hide {
            self.hide_refs(op);
        }
    }
}

/// Hide / Show one branch (Branch and Remote Branch menus: hide_ref, show_ref,
/// hide_all_refs_except, show_all_refs).
fn hide_menu(ui: &mut Ui, refname: &str, label: &str, hidden: &std::collections::HashSet<String>, hide: &mut Option<HideOp>) {
    let covering: Vec<String> = hidden.iter().filter(|h| if h.ends_with('/') { refname.starts_with(h.as_str()) } else { h.as_str() == refname }).cloned().collect();
    if covering.is_empty() {
        if ui.button(format!("Hide {label}")).on_hover_text("Leave it out of the commit graph").clicked() {
            *hide = Some(HideOp::Hide(vec![refname.to_string()]));
        }
    } else if ui.button(format!("Show {label}")).clicked() {
        *hide = Some(HideOp::Show(covering));
    }
    if ui.button(format!("Hide All Branches Except {label}")).clicked() {
        *hide = Some(HideOp::OnlyShow(vec![refname.to_string()]));
    }
    if !hidden.is_empty() && ui.button("Show All Branches").clicked() {
        *hide = Some(HideOp::ShowAll);
    }
}

/// Hide / Show every branch in a folder (Remote Branch Folder menu): "Hide Branches in origin/renovate/".
fn folder_menu(ui: &mut Ui, folder: &str, label: &str, hidden: &std::collections::HashSet<String>, hide: &mut Option<HideOp>) {
    if hidden.contains(folder) {
        if ui.button(format!("Show Branches in {label}")).clicked() {
            *hide = Some(HideOp::Show(vec![folder.to_string()]));
        }
    } else if ui.button(format!("Hide Branches in {label}")).on_hover_text("Leave them all out of the commit graph").clicked() {
        *hide = Some(HideOp::Hide(vec![folder.to_string()]));
    }
}

/// A hidden branch's row in the side bar: dimmed, with a crossed-out eye (icon_hidden_slash).
fn hidden_mark(ui: &Ui, pal: &Palette, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect, 0, theme::with_alpha(pal.side_bar_bg, 0.55));
    let c = pos2(rect.max.x - 14.0, rect.center().y);
    let col = theme::with_alpha(pal.location_fg, 0.7);
    let st = Stroke::new(1.2, col);
    for dy in [-5.0, 5.0] {
        p.add(egui::epaint::QuadraticBezierShape::from_points_stroke([pos2(c.x - 7.0, c.y), pos2(c.x, c.y + dy), pos2(c.x + 7.0, c.y)], false, Color32::TRANSPARENT, st));
    }
    p.circle_filled(c, 1.8, col);
    p.line_segment([pos2(c.x - 5.5, c.y + 5.0), pos2(c.x + 5.5, c.y - 5.0)], st);
}

/// "Files" tab: the selection's changed files; clicking one opens its tab on the right.
/// For the working directory the files are grouped:
/// Merge Conflicts, Unstaged, Untracked and Staged, each with its count.
fn files_list(ui: &mut Ui, pal: &Palette, tab: &mut crate::app::RepoTab, tree: &mut bool, actions: &mut Vec<Action>) {
    // (section title, [(key, path)], kind).
    let mut groups: Vec<(&str, Vec<(String, String)>, u8)> = vec![];
    if tab.files_filter.open {
        filter_field(ui, pal, &mut tab.files_filter, "e.g., main.c", "files");
    }
    let tree_mode = tree;
    let tree = *tree_mode;
    let all = tab.visible_changed_files();
    let of = |sec: &str| -> Vec<(String, String)> { all.iter().filter(|(k, _, _)| k.starts_with(&format!("{sec}:"))).map(|(k, _, p)| (k.clone(), p.clone())).collect() };
    if tab.selection == Selection::WorkingDir {
        groups.push(("Merge Conflicts", of("unmerged"), 0));
        groups.push(("Modified Files", of("unstaged"), 1));
        groups.push(("Untracked Files", of("untracked"), 2));
        groups.push(("Staged Files", of("staged"), 3));
    } else {
        groups.push(("Changes", of("commit"), 4));
    }
    let mut pick = None;
    let mut toggle = None;
    // Lines added / removed per file, shown at the right of each row.
    let mut stats: std::collections::HashMap<String, (u32, u32)> = std::collections::HashMap::new();
    for (sec, list) in [("commit", &tab.detail_files), ("unstaged", &tab.unstaged), ("staged", &tab.staged), ("untracked", &tab.untracked)] {
        for f in list.iter() {
            if !f.binary {
                stats.insert(crate::app::FileKey::of(sec, &f.path), (f.added, f.removed));
            }
        }
    }
    // The Changes | Tree switch sits under the list, at the bottom of the tab.
    let list_h = (ui.available_height() - TOC_STYLE_H).max(0.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(list_h).id_salt("files_list").show(ui, |ui| {
        // Rows touch: table_of_contents_label_container min 18 + row_padding 2+2 = 22pt each.
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        ui.add_space(2.0);
        let mut any = false;
        for (title, files, kind) in &groups {
            if files.is_empty() && *kind != 4 {
                continue;
            }
            any = true;
            let key = format!("files:{title}");
            let collapsed = tab.collapsed_sections.contains(&key);
            let (rect, hresp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
            // The group heading sits on a grey band in the light theme (#bbc1c7 in the pictures).
            if !pal.dark {
                ui.painter().rect_filled(rect, 0, Color32::from_rgb(0xbb, 0xc1, 0xc7));
            }
            widgets::disclosure(ui.painter(), pos2(rect.min.x + 12.0, rect.center().y), !collapsed, theme::with_alpha(pal.location_fg, 0.55));
            ui.painter().text(pos2(rect.min.x + 22.0, rect.center().y), Align2::LEFT_CENTER, format!("{} ({})", title.to_uppercase(), files.len()), theme::bold_font(), pal.location_fg);
            if hresp.clicked() {
                toggle = Some(key.clone());
            }
            hresp.context_menu(|ui| match kind {
                1 => {
                    if ui.button("Stage All Modified Files").clicked() {
                        actions.push(Action::StageAllModified);
                    }
                }
                2 => {
                    if ui.button("Stage All").clicked() {
                        actions.push(Action::StageAll);
                    }
                }
                3 => {
                    if ui.button("Unstage All").clicked() {
                        actions.push(Action::UnstageAll);
                    }
                }
                _ => {}
            });
            if collapsed {
                continue;
            }
            if !tree {
                for (k, p) in files {
                    let selected = tab.detail_file.as_deref() == Some(k.as_str());
                    file_row(ui, pal, w, k, p, p, 24.0, 0, selected, *kind, stats.get(k).copied(), &mut pick, actions);
                }
                continue;
            }
            let closed = |id: &str| tab.collapsed_sections.contains(&tree_key(title, id));
            for row in crate::file_tree::rows(files, &closed) {
                match row {
                    crate::file_tree::Row::File { key: k, path: p, name, depth } => {
                        let selected = tab.detail_file.as_deref() == Some(k.as_str());
                        file_row(ui, pal, w, &k, &p, &name, tree_x(depth) + 10.0, depth, selected, *kind, stats.get(&k).copied(), &mut pick, actions);
                    }
                    crate::file_tree::Row::Dir { id, name, depth, files: n, open } => {
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 0, theme::with_alpha(pal.commit_row_selected, 0.45));
                        }
                        tree_guides(ui, pal, rect, depth);
                        let x = rect.min.x + tree_x(depth);
                        widgets::disclosure(ui.painter(), pos2(x + 4.0, rect.center().y), open, theme::with_alpha(pal.location_fg, 0.55));
                        folder_icon(ui.painter(), pos2(x + 17.0, rect.center().y), theme::with_alpha(pal.location_fg, 0.4), true);
                        let g = widgets::elided(ui, &name, theme::ui_font(), pal.location_fg, w - tree_x(depth) - 40.0);
                        ui.painter().galley(pos2(x + 29.0, rect.center().y - g.size().y / 2.0), g, pal.location_fg);
                        let resp = resp.on_hover_text(format!("{id}/ — {n} file{}", if n == 1 { "" } else { "s" }));
                        if resp.clicked() {
                            toggle = Some(tree_key(title, &id));
                        }
                        // Folder actions act on every changed file inside it.
                        let inside: Vec<String> = files.iter().filter(|(_, p)| p.starts_with(&format!("{id}/"))).map(|(_, p)| p.clone()).collect();
                        resp.context_menu(|ui| {
                            match kind {
                                1 | 2 => {
                                    if ui.button("Stage Folder").clicked() {
                                        actions.extend(inside.iter().cloned().map(Action::StageFile));
                                    }
                                }
                                3 => {
                                    if ui.button("Unstage Folder").clicked() {
                                        actions.extend(inside.iter().cloned().map(Action::UnstageFile));
                                    }
                                }
                                _ => {}
                            }
                            if ui.button("Copy Folder Path").clicked() {
                                ui.ctx().copy_text(id.clone());
                            }
                        });
                    }
                }
            }
        }
        if !any {
            ui.add_space(8.0);
            let msg = if tab.files_filter.open && !tab.files_filter.text.trim().is_empty() { "   No files match the filter" } else { "   No changed files" };
            ui.label(egui::RichText::new(msg).color(pal.help_text));
        }
    });
    toc_style_selector(ui, pal, tree_mode);
    if let Some(k) = toggle {
        if !tab.collapsed_sections.remove(&k) {
            tab.collapsed_sections.insert(k);
        }
    }
    if let Some(p) = pick {
        tab.detail_file = if tab.detail_file.as_deref() == Some(p.as_str()) { None } else { Some(p) };
        if let Some(path) = tab.detail_file.as_deref().and_then(|k| k.strip_prefix("untracked:")).map(str::to_string) {
            tab.refresh_untracked(&path);
        }
    }
}

/// Remembers a closed folder of the Files tree, per group.
fn tree_key(group: &str, dir: &str) -> String {
    format!("tree:{group}:{dir}")
}

/// Left edge of a tree row's content at `depth` (the tree indents 12pt per level).
fn tree_x(depth: usize) -> f32 {
    14.0 + 12.0 * depth as f32
}

/// Faint vertical lines under each open folder, so nesting is easy to follow.
fn tree_guides(ui: &Ui, pal: &Palette, rect: Rect, depth: usize) {
    for d in 0..depth {
        let x = (rect.min.x + tree_x(d) + 4.0).round() + 0.5;
        ui.painter().line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], Stroke::new(1.0, theme::with_alpha(pal.location_fg, 0.14)));
    }
}

/// One file row of the Files tab: `label` drawn from `x` (the full path in Changes mode,
/// the file name in Tree mode).
#[allow(clippy::too_many_arguments)]
fn file_row(ui: &mut Ui, pal: &Palette, w: f32, k: &str, p: &str, label: &str, x: f32, depth: usize, selected: bool, kind: u8, stats: Option<(u32, u32)>, pick: &mut Option<String>, actions: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, 0, pal.file_row_selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 0, theme::with_alpha(pal.commit_row_selected, 0.45));
    }
    tree_guides(ui, pal, rect, depth);
    // "+12 −3" at the right: lines added in green, removed in red; a zero side is left out.
    // Selecting a row never moves anything in it (no × appears; click it again to close it).
    let mut right = rect.max.x - 10.0;
    if let Some((add, del)) = stats {
        let (green, red) = if pal.dark { (theme::hsl(140.0, 45.0, 62.0), theme::hsl(0.0, 65.0, 68.0)) } else { (theme::hsl(150.0, 50.0, 32.0), theme::hsl(350.0, 62.0, 46.0)) };
        for (n, sign, col) in [(del, "−", red), (add, "+", green)] {
            if n == 0 {
                continue;
            }
            let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(format!("{sign}{n}"), theme::ui_font(), col));
            right -= g.size().x;
            ui.painter().galley(pos2(right, rect.center().y - g.size().y / 2.0), g, col);
            right -= 6.0;
        }
    }
    let g = widgets::elided(ui, label, theme::ui_font(), pal.location_fg, (right - rect.min.x - x - 6.0).max(20.0));
    ui.painter().galley(pos2(rect.min.x + x, rect.center().y - g.size().y / 2.0), g, pal.location_fg);
    let resp = if label != p { resp.on_hover_text(p) } else { resp };
    if resp.clicked() {
        *pick = Some(k.to_string());
    }
    resp.context_menu(|ui| match kind {
        0 => {
            if ui.button("Mark Resolved").clicked() {
                actions.push(Action::StageFile(p.to_string()));
            }
        }
        1 | 2 => {
            if ui.button("Stage File").clicked() {
                actions.push(Action::StageFile(p.to_string()));
            }
        }
        3 => {
            if ui.button("Unstage File").clicked() {
                actions.push(Action::UnstageFile(p.to_string()));
            }
        }
        _ => {
            if ui.button("Copy File Path").clicked() {
                ui.ctx().copy_text(p.to_string());
            }
        }
    });
}

/// Height of the Changes | Tree strip under the Files list: 20pt buttons with 8pt above and below.
const TOC_STYLE_H: f32 = 36.0;

/// The Files tab's style switch: two joined toggle buttons, "Changes" (flat
/// paths) and "Tree", at the bottom of the Files tab (96x20pt each, 8pt from
/// the bottom).
fn toc_style_selector(ui: &mut Ui, pal: &Palette, tree: &mut bool) {
    let w = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(vec2(w, TOC_STYLE_H), Sense::hover());
    let bw = 96.0f32.min((w - 16.0) / 2.0).max(40.0);
    let r = Rect::from_min_size(pos2((outer.center().x - bw).round(), outer.min.y + 8.0), vec2(bw * 2.0, 20.0));
    if let Some(i) = widgets::segmented(ui, pal, r, &["Changes", "Tree"], usize::from(*tree), ui.scope_id().with("toc_style"), false) {
        *tree = i == 1;
    }
}

/// The magnifier that opens a filter (search_button): no fill at rest, a soft fill under the
/// pointer, #bec5ca (light) while its filter is open.
fn search_toggle(ui: &mut Ui, pal: &Palette, r: Rect, on: bool, id: &str, tip: &str) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    let on_fill = if pal.dark { theme::with_alpha(Color32::WHITE, 0.16) } else { Color32::from_rgb(0xbe, 0xc5, 0xca) };
    let hover_fill = if pal.dark { theme::with_alpha(Color32::WHITE, 0.09) } else { Color32::from_rgb(0xd3, 0xd8, 0xdc) };
    if on {
        ui.painter().rect_filled(r, 4, if resp.hovered() { widgets::shade(on_fill, -0.04) } else { on_fill });
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 4, hover_fill);
    }
    let alpha = if on || resp.hovered() { 0.9 } else { 0.55 };
    widgets::draw_icon(ui.painter(), Icon::Search, r.center(), theme::with_alpha(pal.text_heading, alpha));
    resp
}

/// A filter field (the Files filter, the Locations filter): white, a code-font placeholder,
/// and × to close it (Esc too).
fn filter_field(ui: &mut Ui, pal: &Palette, f: &mut crate::app::FilterBox, hint: &str, id: &str) {
    ui.add_space(6.0);
    let w = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let field = Rect::from_min_max(pos2(outer.min.x + 8.0, outer.min.y), pos2(outer.max.x - 8.0, outer.max.y));
    let bg = if pal.dark { pal.input_bg } else { Color32::WHITE };
    ui.painter().rect_filled(field, 3, bg);
    let x_r = Rect::from_center_size(pos2(field.max.x - 15.0, field.center().y), vec2(20.0, 20.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(field.min.x + 6.0, field.center().y - 8.0), pos2(x_r.min.x - 4.0, field.center().y + 9.0))));
    let te = egui::TextEdit::singleline(&mut f.text)
        .id_salt(("filter_field", id))
        .hint_text(egui::RichText::new(hint).font(theme::mono_font()))
        .font(theme::mono_font())
        .frame(egui::Frame::NONE)
        .desired_width(f32::INFINITY);
    let r = child.add(te);
    if f.focus {
        r.request_focus();
        f.focus = false;
    }
    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        f.close();
    }
    let xr = ui.interact(x_r, ui.scope_id().with(("filter_close", id)), Sense::click()).on_hover_text("Close the filter");
    ui.painter().rect_filled(x_r, 3, if xr.hovered() { theme::with_alpha(pal.text, 0.12) } else { theme::with_alpha(pal.text, 0.06) });
    widgets::draw_icon(ui.painter(), Icon::Close, x_r.center(), theme::with_alpha(pal.text_heading, 0.85));
    if xr.clicked() {
        f.close();
    }
    ui.add_space(6.0);
}

/// A toolbar icon button with the measured fill (#dde0e3 light).
fn tool_button(ui: &mut Ui, pal: &Palette, r: Rect, icon: Icon, tip: &str, enabled: bool, id: &str) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(("tool", id)), if enabled { Sense::click() } else { Sense::hover() });
    let fill = if enabled && resp.is_pointer_button_down_on() {
        widgets::shade(pal.toolbar_btn, -0.06)
    } else if enabled && resp.hovered() {
        widgets::shade(pal.toolbar_btn, 0.2)
    } else {
        pal.toolbar_btn
    };
    let small = r.width() < 24.0;
    let rounding = if small { CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 } } else { CornerRadius::same(4) };
    ui.painter().rect_filled(r, rounding, fill);
    if small {
        ui.painter().line_segment([pos2(r.min.x, r.min.y + 5.0), pos2(r.min.x, r.max.y - 5.0)], Stroke::new(1.0, theme::with_alpha(pal.header_bg, 0.9)));
    }
    let alpha = if !enabled { 0.25 } else if resp.hovered() { 0.85 } else { 0.7 };
    let col = theme::with_alpha(pal.header_fg, alpha);
    widgets::draw_icon(ui.painter(), icon, r.center(), col);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

fn folder_icon(p: &egui::Painter, c: egui::Pos2, color: Color32, filled: bool) {
    let body = Rect::from_center_size(pos2(c.x, c.y + 1.0), vec2(14.0, 10.0));
    let tabr = Rect::from_min_size(pos2(body.min.x, body.min.y - 2.0), vec2(6.0, 3.0));
    if filled {
        p.rect_filled(tabr, 1, color);
        p.rect_filled(body, 2, color);
    } else {
        p.rect_filled(tabr, 1, color);
        p.rect_filled(body, 2, color);
    }
}

fn tilde(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let h = home.to_string_lossy().to_string();
        if let Some(rest) = path.strip_prefix(&h) {
            return format!("~{rest}");
        }
    }
    path.to_string()
}

/// Distance of lane `col` from the first lane. The first five lanes are LANE_W apart; after
/// that each step is 20% narrower, down to 3pt, so many branches squeeze together on the
/// right.
fn lane_offset(col: usize) -> f32 {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut v = vec![0.0f32; 1024];
        for c in 1..v.len() {
            let k = c - 1;
            let step = if k < 5 { LANE_W } else { (LANE_W * 0.8f32.powi(k as i32 - 4)).max(3.0) };
            v[c] = v[c - 1] + step;
        }
        v
    });
    t[col.min(t.len() - 1)]
}

fn lane_x(rect: Rect, col: usize) -> f32 {
    // First lane centred 12 pt from the column's edge, as in the reference pictures.
    rect.min.x + 12.0 + lane_offset(col)
}

fn dashed_v(p: &egui::Painter, x: f32, y0: f32, y1: f32, c: Color32) {
    let mut y = y0 + 1.0;
    while y < y1 {
        p.line_segment([pos2(x, y), pos2(x, (y + 2.0).min(y1))], Stroke::new(1.5, c));
        y += 4.0;
    }
}

fn dot(p: &egui::Painter, c: egui::Pos2, color: Color32, hollow: bool, pal: &Palette) {
    let r = Rect::from_center_size(c, vec2(DOT, DOT));
    p.rect_filled(r, 2, color);
    if hollow {
        p.rect_filled(r.shrink(1.8), 1, pal.commit_list_bg);
    }
}

fn row_color(g: &crate::graph::GraphRow) -> usize {
    g.top
        .iter()
        .find(|t| t.1 == g.col && t.0 == g.col)
        .map(|t| t.2)
        // The lane going on down from the dot is the commit's own (a stash's line may end here).
        .or_else(|| g.bottom.iter().find(|b| b.0 == g.col && b.1 == g.col).map(|b| b.2))
        .or_else(|| g.top.iter().find(|t| t.1 == g.col).map(|t| t.2))
        .or_else(|| g.bottom.iter().find(|b| b.0 == g.col).map(|b| b.2))
        .or_else(|| g.bottom.first().map(|b| b.2))
        .unwrap_or(0)
}

fn draw_graph_row(p: &egui::Painter, rect: Rect, g: &crate::graph::GraphRow, pal: &Palette, dashed_top: bool, max_lanes: usize) {
    let top = rect.min.y;
    let mid = rect.center().y;
    let bot = rect.max.y;
    let width = 2.0;
    let seg = |from: egui::Pos2, to: egui::Pos2, color: Color32| {
        if (from.x - to.x).abs() < 0.5 {
            p.line_segment([from, to], Stroke::new(width, color));
        } else {
            let c1 = pos2(from.x, (from.y + to.y) / 2.0);
            let c2 = pos2(to.x, (from.y + to.y) / 2.0);
            let curve = egui::epaint::CubicBezierShape::from_points_stroke([from, c1, c2, to], false, Color32::TRANSPARENT, Stroke::new(width, color));
            p.add(curve);
        }
    };
    for &(from, to, color) in &g.top {
        if dashed_top && from == g.col && to == g.col {
            continue;
        }
        seg(pos2(lane_x(rect, from), top), pos2(lane_x(rect, to), mid), pal.edge(color));
    }
    for &(from, to, color) in &g.bottom {
        seg(pos2(lane_x(rect, from), mid), pos2(lane_x(rect, to), bot), pal.edge(color));
    }
    if dashed_top {
        dashed_v(p, lane_x(rect, g.col), top, mid - DOT / 2.0, pal.edge(row_color(g)));
    }
    dot(p, pos2(lane_x(rect, g.col.min(max_lanes.saturating_sub(1))), mid), pal.edge(row_color(g)), g.is_merge || g.stash, pal);
}

/// "Compare with Branch ▸": the branches to compare with (see `RepoTab::compare_candidates`),
/// remote ones in a submenu per remote. Returns the one chosen.
pub fn compare_with_menu(ui: &mut Ui, label: &str, tab: &crate::app::RepoTab, skip: Option<&str>) -> Option<String> {
    let (local, remotes) = tab.compare_candidates();
    let mut chosen = None;
    ui.menu_button(label, |ui| {
        ui.set_max_height(420.0);
        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
            for name in local.iter().filter(|n| Some(n.as_str()) != skip) {
                let here = tab.head_branch.as_deref() == Some(name.as_str());
                let shown = if here { format!("{name}  (current)") } else { name.clone() };
                if ui.button(shown).clicked() {
                    chosen = Some(name.clone());
                    ui.close();
                }
            }
            for (remote, list) in remotes.iter().filter(|(_, l)| !l.is_empty()) {
                ui.separator();
                ui.menu_button(remote.as_str(), |ui| {
                    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                        for name in list.iter().take(500) {
                            if ui.button(name.as_str()).clicked() {
                                chosen = Some(name.clone());
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
    })
    .response
    .on_hover_text("What this changed since it split from that branch, like a merge request into it");
    chosen
}
