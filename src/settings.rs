//! Remembers the open repositories and the chosen theme between runs.

use std::path::PathBuf;

#[derive(Default)]
pub struct Settings {
    pub dark: bool,
    /// "auto" (follow the system), "light" or "dark".
    pub theme: String,
    pub side_by_side: bool,
    pub ignore_ws: bool,
    pub wrap: bool,
    /// Text Diff Style "auto": side by side when there's room.
    pub diff_auto: bool,
    pub time_24h: bool,
    /// Commit Date Display: true = commit (committer) date, false = author date.
    pub commit_date: bool,
    pub expand_untracked: bool,
    pub files_tree: bool,
    pub render_markdown: bool,
    pub repos: Vec<PathBuf>,
    pub active: usize,
}

fn file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let base = if cfg!(target_os = "macos") {
        PathBuf::from(home).join("Library/Application Support/MergeCraft")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(&home)).join("MergeCraft")
    } else {
        PathBuf::from(home).join(".config/merge-craft")
    };
    Some(base.join("settings.txt"))
}

impl Settings {
    pub fn load() -> Self {
        // word_wrap is "auto": wrap by default.
        let mut s = Settings { wrap: true, ..Default::default() };
        let Some(f) = file() else { return s };
        let Ok(text) = std::fs::read_to_string(f) else { return s };
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k {
                    "dark" => s.dark = v == "true",
                    "theme" => s.theme = v.to_string(),
                    "side_by_side" => s.side_by_side = v == "true",
                    "ignore_ws" => s.ignore_ws = v == "true",
                    "wrap" => s.wrap = v == "true",
                    "diff_auto" => s.diff_auto = v == "true",
                    "time_24h" => s.time_24h = v == "true",
                    "commit_date" => s.commit_date = v == "true",
                    "expand_untracked" => s.expand_untracked = v == "true",
                    "files_tree" => s.files_tree = v == "true",
                    "render_markdown" => s.render_markdown = v == "true",
                    "repo" => s.repos.push(PathBuf::from(v)),
                    "active" => s.active = v.parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
        if !text.contains("wrap=") {
            s.wrap = true; // word_wrap "auto"
        }
        if s.theme.is_empty() {
            s.theme = if s.dark { "dark".into() } else { "auto".into() };
        }
        s
    }

    /// Save; a secondary window keeps the main window's saved tabs (`repo=` / `active=`).
    pub fn save_keeping_tabs(mut self, keep: bool) {
        if keep {
            let prev = Settings::load();
            self.repos = prev.repos;
            self.active = prev.active;
        }
        self.save();
    }

    pub fn save(&self) {
        let Some(f) = file() else { return };
        if let Some(p) = f.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut out = format!(
            "dark={}\ntheme={}\nactive={}\nside_by_side={}\nignore_ws={}\nwrap={}\n",
            self.dark, self.theme, self.active, self.side_by_side, self.ignore_ws, self.wrap
        );
        out.push_str(&format!(
            "diff_auto={}\ntime_24h={}\ncommit_date={}\nexpand_untracked={}\nfiles_tree={}\nrender_markdown={}\n",
            self.diff_auto, self.time_24h, self.commit_date, self.expand_untracked, self.files_tree, self.render_markdown
        ));
        for r in &self.repos {
            out.push_str(&format!("repo={}\n", r.display()));
        }
        let _ = std::fs::write(f, out);
    }
}

/// Branches hidden from the graph, per repository, kept in
/// hidden-refs.txt beside settings.txt as "<repository folder><TAB><ref>" lines.
fn hidden_file() -> Option<PathBuf> {
    Some(file()?.with_file_name("hidden-refs.txt"))
}

pub fn hidden_refs(root: &std::path::Path) -> std::collections::HashSet<String> {
    let Some(f) = hidden_file() else { return Default::default() };
    let text = std::fs::read_to_string(f).unwrap_or_default();
    let key = root.to_string_lossy();
    text.lines().filter_map(|l| l.split_once('\t')).filter(|(r, _)| *r == key).map(|(_, h)| h.to_string()).collect()
}

pub fn save_hidden_refs(root: &std::path::Path, hidden: &std::collections::HashSet<String>) {
    let Some(f) = hidden_file() else { return };
    let key = root.to_string_lossy().to_string();
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().filter(|l| l.split_once('\t').is_some_and(|(r, _)| r != key)).map(|l| l.to_string()).collect();
    let mut mine: Vec<&String> = hidden.iter().collect();
    mine.sort();
    lines.extend(mine.into_iter().map(|h| format!("{key}\t{h}")));
    if let Some(p) = f.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let _ = std::fs::write(f, lines.join("\n") + "\n");
}
