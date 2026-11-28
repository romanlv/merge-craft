//! The app's windows. Each window is a `MergeApp` (its own tabs, dialogs, palette...); they
//! all live in this one program, so macOS treats them as one app (one Dock icon, ⌘` between
//! them). The first window is egui's root viewport; the others are drawn as immediate
//! viewports from the same frame.
//!
//! Windows never touch each other: they ask for things with `WindowRequest`s, which are
//! carried out here after the frame. Preferences (theme, diff view) are shared: a change in
//! one window is passed on to the rest.

use crate::app::{DiffView, MergeApp, ThemeMode};
use crate::startup::StartOptions;
use eframe::egui::{self, Pos2, Rect, ViewportBuilder, ViewportCommand, ViewportId};

/// What a window can ask the window manager for.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowRequest {
    /// A new window with these repositories as its tabs (none: an empty one), its top-left
    /// corner at `at` (screen points) when given.
    Open { repos: Vec<std::path::PathBuf>, at: Option<Pos2> },
    /// Close the window that asked.
    Close,
    /// Bring the next / previous window to the front (⌘` / ⇧⌘`).
    FocusNext,
    FocusPrevious,
}

struct Window {
    id: ViewportId,
    app: MergeApp,
    /// Where to put the window when it's first shown (screen points).
    place_at: Option<Pos2>,
    size: egui::Vec2,
    /// Its frame on screen, as last seen.
    outer: Option<Rect>,
}

pub struct Windows {
    /// The first is the root window.
    windows: Vec<Window>,
    /// The preferences every window has; a window that differs has just changed them.
    shared: (ThemeMode, DiffView),
    focused: usize,
    next_id: u64,
    /// False for a photo run: windows are never opened then.
    opens_windows: bool,
}

pub const WINDOW_SIZE: egui::Vec2 = egui::vec2(1440.0, 1058.0);

/// How every window looks: our own title row under the traffic lights (themed_title_bar).
pub fn window_builder() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title("Merge Craft")
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size([760.0, 480.0])
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
}

impl Windows {
    pub fn new(ctx: &egui::Context, opts: &StartOptions) -> Self {
        let app = MergeApp::start(ctx, opts);
        let shared = app.prefs();
        Windows {
            windows: vec![Window { id: ViewportId::ROOT, app, place_at: None, size: WINDOW_SIZE, outer: None }],
            shared,
            focused: 0,
            next_id: 1,
            opens_windows: opts.screenshot.is_none(),
        }
    }

    /// Pass on preferences one window changed, then carry out what windows asked for.
    fn after_frame(&mut self, ctx: &egui::Context) {
        if let Some(changed) = self.windows.iter().position(|w| !w.app.has_prefs(self.shared.0, &self.shared.1)) {
            self.shared = self.windows[changed].app.prefs();
            let (mode, view) = self.shared.clone();
            for (i, w) in self.windows.iter_mut().enumerate() {
                if i != changed {
                    w.app.adopt_prefs(ctx, mode, view.clone());
                }
            }
        }
        let requests: Vec<(ViewportId, WindowRequest)> = self.windows.iter_mut().flat_map(|w| w.app.window_requests.drain(..).map(|r| (w.id, r)).collect::<Vec<_>>()).collect();
        for (from, req) in requests {
            let Some(k) = self.windows.iter().position(|w| w.id == from) else { continue };
            match req {
                WindowRequest::Open { repos, at } => self.open(ctx, k, &repos, at),
                WindowRequest::Close => self.close(ctx, k),
                WindowRequest::FocusNext => self.focus(ctx, k + 1),
                WindowRequest::FocusPrevious => self.focus(ctx, k + self.windows.len() - 1),
            }
        }
    }

    fn open(&mut self, ctx: &egui::Context, from: usize, repos: &[std::path::PathBuf], at: Option<Pos2>) {
        if !self.opens_windows {
            return;
        }
        let app = self.windows[from].app.new_window(ctx, repos);
        let size = self.windows[from].outer.map(|r| r.size()).unwrap_or(WINDOW_SIZE);
        // Without a drop point, cascade from the window that asked.
        let at = at.or_else(|| self.windows[from].outer.map(|r| r.min + egui::vec2(28.0, 28.0)));
        let id = ViewportId::from_hash_of(("merge-craft-window", self.next_id));
        self.next_id += 1;
        self.windows.push(Window { id, app, place_at: at, size, outer: None });
    }

    /// Close window `k`. The root window can't go while others are open (egui would quit), so
    /// it takes over the next window's tabs and place instead, and that window goes.
    fn close(&mut self, ctx: &egui::Context, k: usize) {
        if k > 0 {
            self.windows.remove(k);
        } else if self.windows.len() > 1 {
            let next = self.windows.remove(1);
            let root = &mut self.windows[0];
            root.app = next.app;
            root.app.secondary = false; // it now holds the session that's saved
            root.app.save_settings();
            if let Some(r) = next.outer {
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::OuterPosition(r.min));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::InnerSize(r.size()));
            }
        } else {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            return;
        }
        self.focused = self.focused.min(self.windows.len() - 1);
    }

    fn focus(&mut self, ctx: &egui::Context, k: usize) {
        if self.windows.len() < 2 {
            return;
        }
        let k = k % self.windows.len();
        self.focused = k;
        ctx.send_viewport_cmd_to(self.windows[k].id, ViewportCommand::Focus);
    }

    /// A photo run: after enough frames, save a picture of the root window and quit.
    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.windows[0].app.shot else { return };
        ctx.request_repaint();
        shot.frames += 1;
        let done = shot.done.lock().ok().and_then(|g| g.clone());
        if let Some(result) = done {
            if let Err(e) = result {
                eprintln!("screenshot failed: {e}");
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if shot.frames >= 120 && !shot.requested {
            shot.requested = true;
            let (path, slot) = (shot.path.clone(), shot.done.clone());
            ctx.request_screenshot(move |img| {
                let r = save_png(&path, &img);
                if let Ok(mut g) = slot.lock() {
                    *g = Some(r);
                }
            });
        }
    }
}

impl eframe::App for Windows {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let root = &mut self.windows[0];
        root.app.frame(ui);
        root.outer = ctx.input(|i| i.viewport().outer_rect);
        if ctx.input(|i| i.viewport().focused == Some(true)) {
            self.focused = 0;
        }
        // Closing the root window with others open: keep the program, move the next one in.
        if ctx.input(|i| i.viewport().close_requested()) && self.windows.len() > 1 {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.windows[0].app.window_requests.push(WindowRequest::Close);
        }
        let mut closed = vec![];
        for (k, w) in self.windows.iter_mut().enumerate().skip(1) {
            let mut builder = window_builder().with_inner_size(w.size).with_title(format!("Merge Craft — {}", w.app.window_title()));
            if let Some(p) = w.place_at.take() {
                builder = builder.with_position(p);
            }
            let focused = &mut self.focused;
            ctx.show_viewport_immediate(w.id, builder, |ui, _class| {
                w.app.frame(ui);
                let info = ui.ctx().input(|i| (i.viewport().outer_rect, i.viewport().focused, i.viewport().close_requested()));
                w.outer = info.0;
                if info.1 == Some(true) {
                    *focused = k;
                }
                if info.2 {
                    closed.push(w.id);
                }
            });
        }
        for id in closed {
            if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
                w.app.window_requests.push(WindowRequest::Close);
            }
        }
        self.after_frame(&ctx);
        self.screenshot(&ctx);
    }
}

fn save_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    if let Some(p) = path.parent() {
        if !p.as_os_str().is_empty() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
    }
    let [w, h] = img.size;
    let mut bytes = Vec::with_capacity(w * h * 4);
    for c in &img.pixels {
        bytes.extend_from_slice(&c.to_srgba_unmultiplied());
    }
    image::save_buffer(path, &bytes, w as u32, h as u32, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, w: &mut Windows) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW_SIZE)), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            w.windows[0].app.frame(ui);
            w.after_frame(&ctx);
        });
        out.textures_delta.clear();
    }

    fn repo(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("merge-craft-win-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |a: &[&str]| std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=A", "-c", "user.email=a@x", "-c", "commit.gpgsign=false"]).args(a).output().unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["commit", "-q", "--allow-empty", "-m", "first"]);
        dir
    }

    /// Windows are opened, cycled with ⌘`, share preferences and close; closing the first
    /// window hands its place to the next.
    #[test]
    fn several_windows_in_one_app() {
        let (a, b) = (repo("a"), repo("b"));
        let ctx = egui::Context::default();
        // A photo-style start (nothing is saved), but with windows allowed to open.
        let mut w = Windows::new(&ctx, &StartOptions { repos: vec![a.clone()], dark: Some(false), screenshot: Some(std::env::temp_dir().join("unused.png")), ..Default::default() });
        w.opens_windows = true;
        frame(&ctx, &mut w);
        // New Window (⇧⌘N) and a tab moved out (a window for repository b).
        w.windows[0].app.open_window(&[], None);
        w.windows[0].app.open_window(&[b.clone()], Some(egui::pos2(300.0, 200.0)));
        frame(&ctx, &mut w);
        assert_eq!(w.windows.len(), 3);
        assert!(w.windows[1].app.tabs.is_empty() && w.windows[1].app.secondary);
        assert_eq!(w.windows[2].app.tabs.len(), 1);
        assert_eq!(w.windows[2].place_at, Some(egui::pos2(300.0, 200.0)));
        // ⌘` from the root goes to the next window, ⇧⌘` from the root wraps to the last.
        w.windows[0].app.window_requests.push(WindowRequest::FocusNext);
        frame(&ctx, &mut w);
        assert_eq!(w.focused, 1);
        w.windows[0].app.window_requests.push(WindowRequest::FocusPrevious);
        frame(&ctx, &mut w);
        assert_eq!(w.focused, 2);
        // A preference changed in one window reaches the others.
        w.windows[2].app.view.wrap = !w.windows[2].app.view.wrap;
        let wrap = w.windows[2].app.view.wrap;
        frame(&ctx, &mut w);
        assert!(w.windows.iter().all(|x| x.app.view.wrap == wrap));
        // Closing a secondary window removes it; closing the root hands over the next one.
        w.windows[1].app.window_requests.push(WindowRequest::Close);
        frame(&ctx, &mut w);
        assert_eq!(w.windows.len(), 2);
        w.windows[0].app.window_requests.push(WindowRequest::Close);
        frame(&ctx, &mut w);
        assert_eq!(w.windows.len(), 1);
        assert_eq!(w.windows[0].app.tabs.len(), 1, "the root window now shows what the other window had");
        assert!(!w.windows[0].app.secondary);
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }
}
