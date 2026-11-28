//! Command-line options, read once at start-up.
//!
//! `merge_craft [repository folder ...] [--dark|--light] [--screenshot out.png]`, plus options
//! that only set up a view for photos (`--working-files`, `--compare a b`...). Everything else
//! takes its options from here rather than reading the command line itself.

use std::path::PathBuf;
use std::sync::OnceLock;

/// Start the app in a given state, for photos and checks (never needed in normal use).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhotoOptions {
    /// Open on the working directory with the Files tab showing.
    pub working_files: bool,
    /// With `working_files`: open this file key (`unstaged:src/main.py`) on its own.
    pub open_file: Option<String>,
    /// Open the Files filter with this text.
    pub files_filter: Option<String>,
    /// Open the Locations filter with this text.
    pub locations_filter: Option<String>,
    /// Pre-select diff text: file key, hunk, from line, to line.
    pub select: Option<(String, usize, usize, usize)>,
    /// Compare two commits or branches ("worktree" for the working directory).
    pub compare: Option<(String, String)>,
    /// Hide this ref (or folder, ending in "/") from the graph.
    pub hide_refs: Option<String>,
    pub side_by_side: bool,
    pub files_tree: bool,
    pub render_markdown: bool,
    pub markdown_source: bool,
    pub stash_dialog: bool,
    pub preferences: bool,
    pub preferences_diffs: bool,
    /// Show the hazard button with this label armed ("Delete").
    pub arm: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartOptions {
    pub repos: Vec<PathBuf>,
    /// `--dark` / `--light`: force a theme.
    pub dark: Option<bool>,
    /// `--screenshot out.png`: draw, save a picture, quit.
    pub screenshot: Option<PathBuf>,
    pub photo: PhotoOptions,
}

impl StartOptions {
    /// Read the options from the arguments after the program name.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut o = StartOptions::default();
        let mut it = args.into_iter();
        let p = &mut o.photo;
        while let Some(s) = it.next() {
            let mut next = || it.next();
            match s.as_str() {
                "--screenshot" => o.screenshot = next().map(PathBuf::from),
                "--dark" => o.dark = Some(true),
                "--light" => o.dark = Some(false),
                "--working-files" => p.working_files = true,
                "--open-file" => p.open_file = next(),
                "--files-filter" => p.files_filter = next(),
                "--locations-filter" => p.locations_filter = next(),
                "--select" => {
                    let key = next();
                    let n = |v: Option<String>| v.and_then(|v| v.parse().ok()).unwrap_or(0);
                    let (h, a, b) = (n(next()), n(next()), n(next()));
                    p.select = key.map(|k| (k, h, a, b));
                }
                "--compare" => {
                    let (a, b) = (next(), next());
                    p.compare = a.zip(b);
                }
                "--hide-refs" => p.hide_refs = next(),
                "--arm" => p.arm = next(),
                "--side-by-side" => p.side_by_side = true,
                "--files-tree" => p.files_tree = true,
                "--render-markdown" => p.render_markdown = true,
                "--markdown-source" => p.markdown_source = true,
                "--stash-dialog" => p.stash_dialog = true,
                "--preferences" => p.preferences = true,
                "--preferences-diffs" => {
                    p.preferences = true;
                    p.preferences_diffs = true;
                }
                _ if s.starts_with("--") => {}
                _ => o.repos.push(PathBuf::from(s)),
            }
        }
        o
    }

    /// The options this program was started with (read on first use).
    pub fn current() -> &'static StartOptions {
        static OPTS: OnceLock<StartOptions> = OnceLock::new();
        OPTS.get_or_init(|| StartOptions::parse(std::env::args().skip(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_read_once_in_one_place() {
        let a = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let o = StartOptions::parse(a("repo1 --dark --compare main worktree --select unstaged:a.txt 1 2 3 repo2 --screenshot out.png --preferences-diffs"));
        assert_eq!(o.repos, vec![PathBuf::from("repo1"), PathBuf::from("repo2")]);
        assert_eq!(o.dark, Some(true));
        assert_eq!(o.screenshot, Some(PathBuf::from("out.png")));
        assert_eq!(o.photo.compare, Some(("main".into(), "worktree".into())));
        assert_eq!(o.photo.select, Some(("unstaged:a.txt".into(), 1, 2, 3)));
        assert!(o.photo.preferences && o.photo.preferences_diffs);
        // Unknown options are ignored, not taken as repositories.
        assert!(StartOptions::parse(a("--something")).repos.is_empty());
    }
}
