//! Merge Craft: a git client for reviewing commits, changes and stashes.
//!
//! Usage: merge_craft [repository folder ...] [--dark|--light] [--screenshot out.png]
//! (see `startup` for the rest).

mod app;
mod demo;
mod file_tree;
mod git;
mod graph;
mod highlight;
mod markdown;
mod md_view;
mod prefs;
mod settings;
mod startup;
mod theme;
mod view_detail;
mod view_main;
mod widgets;
mod windows;

use startup::StartOptions;

fn main() -> eframe::Result {
    let opts = StartOptions::current();
    let photo = opts.screenshot.is_some();

    let mut viewport = windows::window_builder();
    if photo {
        // Never steal focus from what the person is doing while a check runs.
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom);
        }
    }
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if photo {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &mut options;

    eframe::run_native("Merge Craft", options, Box::new(move |cc| Ok(Box::new(windows::Windows::new(&cc.egui_ctx, opts)))))
}
