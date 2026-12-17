//! App state, git actions, keyboard shortcuts, command palette and dialogs.

use crate::git::{self, Branch, Commit, CommandRecord, CommitDetails, FileDiff, Repo, Stash, WorkingStatus};
use crate::graph::{self, GraphRow};
use crate::startup::{PhotoOptions, StartOptions};
use crate::theme::{self, Palette};
use crate::windows::WindowRequest;
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashSet;
use std::path::PathBuf;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const LOG_LIMIT: usize = 5000;
/// Commits that change more files than this open with their files folded.
pub const FOLD_FILES_OVER: usize = 25;

#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    WorkingDir,
    Commit(String),
    Stash(usize),
    /// Two commits compared (⌘-click a second one): `from` is the older (lower in the list),
    /// `to` the newer. Unless `direct`, the diff is what `to` changed since the two split
    /// (from their merge base), as a merge request shows it.
    Range { from: String, to: String, direct: bool },
}

#[derive(Clone, Debug)]
pub enum Action {
    StageFile(String),
    UnstageFile(String),
    DiscardFile(String),
    DeleteUntracked(String),
    StageAllModified,
    StageAll,
    UnstageAll,
    DiscardAllModified,
    ApplyPatch { patch: String, cached: bool, reverse: bool, what: &'static str },
    Commit { message: String, amend: bool, no_verify: bool },
    Stash { message: String, untracked: bool, keep_index: bool, staged: bool },
    PopStash(usize),
    ApplyStash(usize),
    DropStash(usize),
    ClearStashes,
    Checkout(String),
    CheckoutRemote(String),
    CheckoutCommit(String),
    CreateBranch { name: String, at: Option<String>, checkout: bool },
    DeleteBranch(String),
    Merge(String),
    Rebase(String),
    CherryPick(String),
    Revert(String),
    Reset { mode: &'static str, to: String },
    CreateTag { name: String, message: String, at: String },
    DeleteTag(String),
    /// Worktree menu: Lock / Unlock / Remove $worktree_name.
    LockWorktree(String),
    UnlockWorktree(String),
    RemoveWorktree(String),
    Fetch,
    Pull,
    Push,
}

impl Action {
    fn args(&self) -> (Vec<String>, Option<String>) {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        match self {
            Action::StageFile(p) => (s(&["add", "--", p]), None),
            Action::UnstageFile(p) => (s(&["restore", "--staged", "--", p]), None),
            Action::DiscardFile(p) => (s(&["checkout", "--", p]), None),
            Action::DeleteUntracked(p) => (s(&["clean", "-f", "--", p]), None),
            Action::StageAllModified => (s(&["add", "-u"]), None),
            Action::StageAll => (s(&["add", "-A"]), None),
            Action::UnstageAll => (s(&["reset", "-q"]), None),
            Action::DiscardAllModified => (s(&["checkout", "--", "."]), None),
            Action::ApplyPatch { patch, cached, reverse, .. } => {
                let mut a = s(&["apply", "--recount", "--unidiff-zero", "--whitespace=nowarn"]);
                if *cached {
                    a.push("--cached".into());
                }
                if *reverse {
                    a.push("-R".into());
                }
                a.push("-".into());
                (a, Some(patch.clone()))
            }
            Action::Commit { message, amend, no_verify } => {
                // Advanced Commit menu: --amend, --no-verify. Amending with no new message
                // keeps the previous one (--no-edit).
                let mut a = s(&["commit"]);
                if *amend {
                    a.push("--amend".into());
                }
                if *no_verify {
                    a.push("--no-verify".into());
                }
                if *amend && message.trim().is_empty() {
                    a.push("--no-edit".into());
                    (a, None)
                } else {
                    a.extend(["-F".to_string(), "-".to_string()]);
                    (a, Some(message.clone()))
                }
            }
            Action::Stash { message, untracked, keep_index, staged } => {
                let mut a = s(&["stash", "push"]);
                if *untracked {
                    a.push("--include-untracked".into());
                }
                if *keep_index {
                    a.push("--keep-index".into());
                }
                if *staged {
                    a.push("--staged".into());
                }
                if !message.trim().is_empty() {
                    a.push("-m".into());
                    a.push(message.trim().into());
                }
                (a, None)
            }
            Action::PopStash(i) => (s(&["stash", "pop", &format!("stash@{{{i}}}")]), None),
            Action::ApplyStash(i) => (s(&["stash", "apply", &format!("stash@{{{i}}}")]), None),
            Action::DropStash(i) => (s(&["stash", "drop", &format!("stash@{{{i}}}")]), None),
            Action::ClearStashes => (s(&["stash", "clear"]), None),
            Action::Checkout(b) => (s(&["checkout", b]), None),
            Action::CheckoutRemote(r) => {
                let local = r.split_once('/').map(|x| x.1).unwrap_or(r);
                (s(&["checkout", "-b", local, "--track", r]), None)
            }
            Action::CheckoutCommit(h) => (s(&["checkout", "--detach", h]), None),
            Action::CreateBranch { name, at, checkout } => {
                let mut a = if *checkout { s(&["checkout", "-b", name]) } else { s(&["branch", name]) };
                if let Some(h) = at {
                    a.push(h.clone());
                }
                (a, None)
            }
            Action::DeleteBranch(b) => (s(&["branch", "-d", b]), None),
            Action::Merge(b) => (s(&["merge", b]), None),
            Action::Rebase(b) => (s(&["rebase", b]), None),
            Action::CherryPick(h) => (s(&["cherry-pick", h]), None),
            Action::Revert(h) => (s(&["revert", "--no-edit", h]), None),
            Action::Reset { mode, to } => (s(&["reset", &format!("--{mode}"), to]), None),
            Action::CreateTag { name, message, at } => {
                if message.trim().is_empty() {
                    (s(&["tag", name, at]), None)
                } else {
                    (s(&["tag", "-a", name, "-m", message, at]), None)
                }
            }
            Action::DeleteTag(t) => (s(&["tag", "-d", t]), None),
            Action::LockWorktree(p) => (s(&["worktree", "lock", p]), None),
            Action::UnlockWorktree(p) => (s(&["worktree", "unlock", p]), None),
            Action::RemoveWorktree(p) => (s(&["worktree", "remove", p]), None),
            Action::Fetch => (s(&["fetch", "--all", "--prune"]), None),
            // Pull: "Runs git pull --ff-only".
            Action::Pull => (s(&["pull", "--ff-only"]), None),
            Action::Push => (s(&["push"]), None),
        }
    }

    fn is_network(&self) -> bool {
        matches!(self, Action::Fetch | Action::Pull | Action::Push)
    }

    /// The "Running git stash" style message shown while it runs.
    fn running_text(&self) -> String {
        let (a, _) = self.args();
        format!("Running git {}", a.first().cloned().unwrap_or_default())
    }
}

#[derive(Clone, Debug)]
pub enum Dialog {
    CreateBranch { name: String, at: Option<String> },
    CreateTag { name: String, message: String, at: String },
    Stash { message: String, untracked: bool, keep_index: bool, staged: bool },
    Confirm { title: String, body: String, button: String, action: Action },
    About,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaletteMode {
    Commands,
    Checkout,
    Merge,
    Rebase,
    DeleteBranch,
    PopStash,
    NavigateCommit,
    SelectTheme,
    NavigateBranch,
    NavigateTag,
    NavigateStash,
    FileHistory,
}

pub struct PaletteState {
    pub mode: PaletteMode,
    pub query: String,
    pub selected: usize,
    pub just_opened: bool,
}

/// A filter box (the Files filter, the Locations filter): whether it's open, its text, and
/// whether the keyboard should go to it on the next frame. Every word typed must appear in a
/// name, in any case.
#[derive(Clone, Debug, Default)]
pub struct FilterBox {
    pub open: bool,
    pub text: String,
    pub focus: bool,
}

impl FilterBox {
    /// Whether `name` passes (everything passes while the box is closed).
    pub fn matches(&self, name: &str) -> bool {
        if !self.open {
            return true;
        }
        let name = name.to_lowercase();
        self.text.split_whitespace().all(|w| name.contains(&w.to_lowercase()))
    }

    /// Open with text in it: lists show only what matches.
    pub fn filtering(&self) -> bool {
        self.open && !self.text.trim().is_empty()
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open = true;
            self.focus = true;
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.text.clear();
    }
}

/// Most new files listed (each is read to count its lines).
const MAX_UNTRACKED_FILES: usize = 200;

/// A new file as last read: its size and modification time when read, its line count (and
/// whether it's binary), and its whole diff once it has been shown.
type FileStamp = Option<(Option<std::time::SystemTime>, u64)>;

struct UntrackedEntry {
    stamp: FileStamp,
    summary: FileDiff,
    full: Option<FileDiff>,
}

pub struct FileKey;
impl FileKey {
    pub fn of(section: &str, path: &str) -> String {
        format!("{section}:{path}")
    }
}

pub struct RepoTab {
    pub repo: Repo,
    pub commits: Vec<Commit>,
    pub graph: Vec<GraphRow>,
    pub branches: Vec<Branch>,
    pub remotes: Vec<(String, Vec<String>)>,
    pub tags: Vec<(String, String)>,
    pub stashes: Vec<Stash>,
    /// How many stashes have their own row in the commit list (the rest have no base commit
    /// among the loaded ones and are counted on the working directory row).
    pub stashes_in_list: usize,
    pub status: WorkingStatus,
    pub head_branch: Option<String>,
    pub head_hash: Option<String>,

    pub selection: Selection,
    pub back: Vec<Selection>,
    pub forward: Vec<Selection>,
    pub scroll_to_selection: bool,
    /// The commit list's scroll position and height last frame, to scroll only as much
    /// as needed to show the selection.
    pub list_offset: f32,
    pub list_view_h: f32,
    /// Commit details and diffs load on a worker thread and stay cached, so changing the
    /// selected commit never blocks drawing.
    pub detail_cache: HashMap<String, Arc<Loaded>>,
    pub want_key: Option<String>,
    pub loading_since: Option<Instant>,
    jobs: Sender<LoadJob>,
    results: Receiver<(String, Arc<Loaded>)>,

    pub details: Option<CommitDetails>,
    pub details_dates: (String, String),
    /// The two commits being compared, when the selection is a range.
    pub compare: Option<Compare>,
    pub detail_files: Vec<FileDiff>,
    pub unstaged: Vec<FileDiff>,
    pub staged: Vec<FileDiff>,
    pub untracked: Vec<FileDiff>,
    pub collapsed: HashSet<String>,
    pub expanded: HashSet<String>,
    /// (file key, hunk index) -> selected line indexes for "Stage Lines".
    pub line_sel: Option<(String, usize, Vec<usize>)>,
    /// Text selected in a diff (click and drag), and whether the mouse is still dragging.
    pub text_sel: Option<TextSel>,
    pub sel_dragging: bool,

    pub commit_message: String,
    pub amend: bool,
    /// Commit without running commit hooks (--no-verify).
    pub no_verify: bool,
    pub search: String,
    pub search_open: bool,
    pub search_focus: bool,
    pub collapsed_sections: HashSet<String>,
    pub fingerprint: String,
    pub fp_rx: Option<Receiver<String>>,
    pub last_fp: Instant,
    pub file_counts: std::collections::HashMap<String, u32>,
    pub counts_rx: Option<Receiver<std::collections::HashMap<String, u32>>>,
    pub worktrees: Vec<git::Worktree>,
    pub submodules: Vec<String>,
    /// Commit column shows "Files" (changed files) instead of "Commits".
    pub files_tab: bool,
    /// The Files tab's filter (toggle_files_filter, ⌥⌘F).
    pub files_filter: FilterBox,
    /// New files as last read (see `untracked_file`).
    untracked_cache: HashMap<String, UntrackedEntry>,
    /// New files' diffs coloured by a worker: (the file's stamp when read, the diff).
    colour_tx: Sender<(FileStamp, FileDiff)>,
    colour_rx: Receiver<(FileStamp, FileDiff)>,
    /// The side bar's filter over branches, remotes, tags, stashes, submodules and worktrees.
    pub locations_filter: FilterBox,
    /// Details panel shows one file's tab ("section:path") instead of "Summary".
    pub detail_file: Option<String>,
    /// "Name <email>" shown under the commit message, from git config.
    pub identity: String,
    /// Sideways scroll of the details tab row, and the tab last brought into view.
    pub detail_tab_scroll: f32,
    pub detail_tab_seen: Option<String>,
    /// "Hide Whitespace Changes" (git diff -w).
    pub ignore_ws: bool,
    /// Untracked files open expanded (preference "Expand by Default").
    pub expand_untracked: bool,
    /// File keys shown with their entire contents ("Show entire file").
    pub full_context: HashSet<String>,
    /// Branches hidden from the graph (full ref names; a name ending in "/" is a folder).
    pub hidden_refs: HashSet<String>,
    /// Markdown files switched to source or rendered by hand (path → rendered), over
    /// the Render Markdown setting.
    pub md_override: HashMap<String, bool>,
    /// Commits touching the path in a `file:` search: (path, hashes).
    pub search_file_cache: Option<(String, HashSet<String>)>,
}

impl RepoTab {
    pub fn new(repo: Repo) -> Self {
        let (jobs, results) = spawn_loader(repo.clone());
        let (colour_tx, colour_rx) = channel();
        let mut t = RepoTab {
            repo,
            commits: vec![],
            graph: vec![],
            branches: vec![],
            remotes: vec![],
            tags: vec![],
            stashes: vec![],
            stashes_in_list: 0,
            status: WorkingStatus::default(),
            head_branch: None,
            head_hash: None,
            selection: Selection::WorkingDir,
            back: vec![],
            forward: vec![],
            scroll_to_selection: true,
            list_offset: 0.0,
            list_view_h: 0.0,
            detail_cache: HashMap::new(),
            want_key: None,
            loading_since: None,
            jobs,
            results,
            details: None,
            details_dates: Default::default(),
            compare: None,
            detail_files: vec![],
            unstaged: vec![],
            staged: vec![],
            untracked: vec![],
            collapsed: HashSet::new(),
            expanded: HashSet::new(),
            line_sel: None,
            text_sel: None,
            sel_dragging: false,
            commit_message: String::new(),
            amend: false,
            no_verify: false,
            search: String::new(),
            search_open: false,
            search_focus: false,
            collapsed_sections: ["Tags".to_string(), "Remotes".to_string()].into_iter().collect(),
            fingerprint: String::new(),
            fp_rx: None,
            last_fp: Instant::now(),
            file_counts: Default::default(),
            counts_rx: None,
            worktrees: vec![],
            submodules: vec![],
            files_tab: false,
            files_filter: FilterBox::default(),
            locations_filter: FilterBox::default(),
            untracked_cache: HashMap::new(),
            colour_tx,
            colour_rx,
            detail_file: None,
            identity: String::new(),
            detail_tab_scroll: 0.0,
            detail_tab_seen: None,
            ignore_ws: false,
            expand_untracked: false,
            full_context: HashSet::new(),
            md_override: HashMap::new(),
            search_file_cache: None,
            hidden_refs: HashSet::new(),
        };
        t.hidden_refs = crate::settings::hidden_refs(&t.repo.root);
        t.reload();
        if t.status.total() == 0 {
            if let Some(h) = t.head_hash.clone() {
                t.selection = Selection::Commit(h);
            }
        }
        t.load_selection();
        t
    }

    pub fn reload(&mut self) {
        let remotes = self.repo.remotes();
        git::set_remote_names(remotes.iter().map(|r| r.0.clone()).collect());
        self.remotes = remotes;
        self.stashes = self.repo.stashes();
        // Stashes appear in the list as rows branching out of the commit they were made on.
        let head = self.repo.head_hash();
        let (commits, graph, placed) = graph::with_stashes(self.repo.log(LOG_LIMIT, &self.hidden_refs), &self.stashes, head.as_deref());
        self.commits = commits;
        self.graph = graph;
        self.stashes_in_list = placed;
        self.branches = self.repo.branches();
        self.tags = self.repo.tags();
        self.status = self.repo.status();
        self.head_branch = self.repo.head_branch();
        self.head_hash = head;
        self.fingerprint = self.repo.fingerprint();
        self.worktrees = self.repo.worktrees();
        let name = self.repo.run(&["config", "user.name"]).unwrap_or_default().trim().to_string();
        let email = self.repo.run(&["config", "user.email"]).unwrap_or_default().trim().to_string();
        self.identity = if email.is_empty() { name } else { format!("{name} <{email}>") };
        self.submodules = self.repo.submodules();
        let (tx, rx) = channel();
        let repo = self.repo.clone();
        let hidden = self.hidden_refs.clone();
        std::thread::spawn(move || {
            let _ = tx.send(repo.file_counts(2000, &hidden));
        });
        self.counts_rx = Some(rx);
        self.reload_working();
        if let Selection::Stash(i) = self.selection {
            if i >= self.stashes.len() {
                self.selection = Selection::WorkingDir;
            }
        }
        if let Selection::Commit(h) = &self.selection {
            if !self.commits.iter().any(|c| &c.hash == h) {
                self.selection = Selection::WorkingDir;
            }
        }
    }

    pub fn reload_working(&mut self) {
        self.unstaged = self.load_diff(git::DiffKind::Unstaged, "unstaged");
        self.staged = self.load_diff(git::DiffKind::Staged, "staged");
        let paths: Vec<String> = self.status.untracked.iter().take(MAX_UNTRACKED_FILES).cloned().collect();
        self.untracked = paths.iter().map(|p| self.untracked_file(p)).collect();
        // Forget files that are no longer new.
        self.untracked_cache.retain(|p, _| paths.contains(p));
        self.line_sel = None;
    }

    /// Whether a new file's diff is on show (open on its own, or expanded in the list).
    fn untracked_shown(&self, path: &str) -> bool {
        let key = FileKey::of("untracked", path);
        self.detail_file.as_deref() == Some(key.as_str()) || if self.expand_untracked { !self.collapsed.contains(&key) } else { self.expanded.contains(&key) }
    }

    /// A new file for the list: its whole diff when it's on show, else only its line count.
    /// Both come from a cache checked against the file's size and modification time, so a
    /// reload reads only files that changed, and never starts a git process for them.
    fn untracked_file(&mut self, path: &str) -> FileDiff {
        let want_full = self.untracked_shown(path);
        let stamp = std::fs::metadata(self.repo.root.join(path)).ok().map(|m| (m.modified().ok(), m.len()));
        if let Some(e) = self.untracked_cache.get(path) {
            if e.stamp == stamp {
                if let Some(d) = e.full.as_ref().filter(|_| want_full) {
                    return d.clone();
                }
                if !want_full {
                    return e.summary.clone();
                }
            }
        }
        let summary = |d: &FileDiff| FileDiff { header: vec![], hunks: vec![], ..d.clone() };
        let entry = if want_full {
            // Shown at once in plain text; its colours come from a worker (see poll_colours).
            let d = match std::fs::read(self.repo.root.join(path)) {
                Ok(bytes) => {
                    let d = git::untracked_diff(path, &bytes);
                    if !d.binary && !d.hunks.is_empty() {
                        let (tx, mut plain, stamp) = (self.colour_tx.clone(), d.clone(), stamp);
                        std::thread::spawn(move || {
                            git::decorate_untracked(&mut plain, &bytes);
                            let _ = tx.send((stamp, plain));
                            if let Some(ctx) = REPAINT.get() {
                                ctx.request_repaint();
                            }
                        });
                    }
                    d
                }
                Err(_) => empty_untracked(path),
            };
            UntrackedEntry { stamp, summary: summary(&d), full: Some(d) }
        } else {
            let mut d = empty_untracked(path);
            if let Ok(bytes) = std::fs::read(self.repo.root.join(path)) {
                d.binary = git::looks_binary(&bytes) || bytes.len() > git::MAX_UNTRACKED_BYTES;
                if !d.binary {
                    d.added = git::count_lines(&bytes);
                }
            }
            UntrackedEntry { stamp, summary: d, full: None }
        };
        let d = entry.full.clone().unwrap_or_else(|| entry.summary.clone());
        self.untracked_cache.insert(path.to_string(), entry);
        d
    }

    /// Take the colours a worker finished for new files still as they were when read.
    fn poll_colours(&mut self) {
        while let Ok((stamp, d)) = self.colour_rx.try_recv() {
            let Some(e) = self.untracked_cache.get_mut(&d.path) else { continue };
            if e.stamp != stamp || e.full.is_none() {
                continue; // the file changed (or was folded) since
            }
            if let Some(slot) = self.untracked.iter_mut().find(|f| f.path == d.path) {
                if !slot.hunks.is_empty() {
                    *slot = d.clone();
                }
            }
            e.full = Some(d);
        }
    }

    /// Bring one new file's entry up to date (it was opened, expanded or collapsed), without
    /// reloading anything else.
    pub fn refresh_untracked(&mut self, path: &str) {
        let d = self.untracked_file(path);
        if let Some(slot) = self.untracked.iter_mut().find(|f| f.path == path) {
            *slot = d;
        }
    }

    /// Load one diff source with the current whitespace setting, then swap in the files the
    /// person asked to see in full.
    fn load_diff(&self, kind: git::DiffKind, section: &str) -> Vec<FileDiff> {
        let mut files = self.repo.diff_with(&kind, self.ignore_ws, None);
        for f in files.iter_mut() {
            if self.full_context.contains(&FileKey::of(section, &f.path)) {
                if let Some(full) = self.repo.diff_with(&kind, self.ignore_ws, Some(&f.path)).into_iter().find(|x| x.path == f.path) {
                    *f = full;
                }
            }
        }
        crate::highlight::highlight_files(&mut files);
        self.repo.annotate_markdown(&kind, &mut files);
        files
    }

    fn load_job(&self) -> Option<LoadJob> {
        let (id, stash_hash) = match &self.selection {
            Selection::WorkingDir => return None,
            Selection::Commit(h) => (format!("c:{h}"), None),
            // The working directory changes by itself: its comparisons are keyed by its state.
            Selection::Range { from, to, direct } if to == git::WORKTREE => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                self.fingerprint.hash(&mut h);
                (format!("r:{from}:{to}:{direct}:{:x}", h.finish()), None)
            }
            Selection::Range { from, to, direct } => (format!("r:{from}:{to}:{direct}"), None),
            Selection::Stash(i) => {
                let h = self.stashes.get(*i)?.hash.clone();
                (format!("s:{i}:{h}"), Some(h))
            }
        };
        let mut full: Vec<&String> = self.full_context.iter().filter(|k| k.starts_with("commit:")).collect();
        full.sort();
        let key = format!("{id}|{}|{}", self.ignore_ws, full.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","));
        Some(LoadJob { key, sel: self.selection.clone(), stash_hash, ignore_ws: self.ignore_ws, full: self.full_context.clone() })
    }

    /// Show the selection's details: at once from the cache, otherwise ask the worker and
    /// keep the previous details on screen until they arrive (see `poll_loads`).
    pub fn load_selection(&mut self) {
        let Some(job) = self.load_job() else {
            self.details = None;
            self.detail_files.clear();
            self.want_key = None;
            self.loading_since = None;
            return;
        };
        if let Some(l) = self.detail_cache.get(&job.key).cloned() {
            self.apply_loaded(&l);
            self.want_key = None;
            self.loading_since = None;
            self.prefetch_neighbours();
        } else {
            if self.want_key.as_deref() != Some(job.key.as_str()) {
                self.loading_since = Some(Instant::now());
            }
            self.want_key = Some(job.key.clone());
            let _ = self.jobs.send(job);
        }
    }

    fn apply_loaded(&mut self, l: &Loaded) {
        self.details = l.details.clone();
        self.compare = l.compare.clone();
        self.details_dates = l.dates.clone();
        self.detail_files = l.files.clone();
    }

    /// Load the commits just above and below the selection ahead of time, so moving
    /// through the list with the arrow keys is instant.
    fn prefetch_neighbours(&mut self) {
        let Some(i) = self.selected_row() else { return };
        for j in [i + 1, i.wrapping_sub(1), i + 2] {
            if j >= self.commits.len() {
                continue;
            }
            let sel = self.row_selection(j);
            let saved = std::mem::replace(&mut self.selection, sel);
            let job = self.load_job();
            self.selection = saved;
            if let Some(job) = job {
                if !self.detail_cache.contains_key(&job.key) {
                    let _ = self.jobs.send(job);
                }
            }
        }
    }

    /// Take finished loads from the worker; show the one the selection is waiting for.
    pub fn poll_loads(&mut self) {
        self.poll_colours();
        let mut got_wanted = false;
        while let Ok((key, l)) = self.results.try_recv() {
            if self.detail_cache.len() > 300 {
                self.detail_cache.clear();
            }
            if self.want_key.as_deref() == Some(key.as_str()) {
                self.apply_loaded(&l);
                self.want_key = None;
                self.loading_since = None;
                got_wanted = true;
            }
            self.detail_cache.insert(key, l);
        }
        if got_wanted {
            self.prefetch_neighbours();
        }
    }

    /// True once a load has taken long enough that a "Loading…" note helps.
    pub fn slow_loading(&self) -> bool {
        self.want_key.is_some() && self.loading_since.is_some_and(|t| t.elapsed() > Duration::from_millis(150))
    }

    /// The file open on its own may have moved to another section (staged, unstaged...),
    /// for example when it was staged: keep showing it there. Staging prefers its staged copy,
    /// unstaging its unstaged one; it's closed only when the file is gone from every section
    /// (committed, discarded) or isn't part of this selection at all.
    pub fn follow_detail_file(&mut self, keys: &[(String, &'static str, String)]) {
        let Some(cur) = self.detail_file.clone() else { return };
        if keys.iter().any(|(k, _, _)| *k == cur) {
            return;
        }
        let (section, path) = cur.split_once(':').unwrap_or(("", cur.as_str()));
        let order: &[&str] = match section {
            "staged" => &["unstaged", "untracked", "unmerged"],
            "unstaged" | "untracked" | "unmerged" => &["staged", "unstaged", "untracked", "unmerged"],
            _ => &[],
        };
        self.detail_file = order.iter().map(|s| FileKey::of(s, path)).find(|k| keys.iter().any(|(kk, _, _)| kk == k));
    }

    pub fn select(&mut self, sel: Selection) {
        if sel == self.selection {
            return;
        }
        self.back.push(self.selection.clone());
        self.forward.clear();
        self.selection = sel;
        self.detail_file = None;
        self.text_sel = None;
        self.scroll_to_selection = true;
        self.load_selection();
    }

    pub fn navigate_back(&mut self) {
        if let Some(s) = self.back.pop() {
            self.detail_file = None;
            self.forward.push(std::mem::replace(&mut self.selection, s));
            self.scroll_to_selection = true;
            self.load_selection();
        }
    }

    pub fn navigate_forward(&mut self) {
        if let Some(s) = self.forward.pop() {
            self.detail_file = None;
            self.back.push(std::mem::replace(&mut self.selection, s));
            self.scroll_to_selection = true;
            self.load_selection();
        }
    }

    /// The selection's changed files as (key, status letter, path). The key is
    /// "section:path", so a file with staged and unstaged edits gets two entries:
    /// "M" for its unstaged changes and "S" for its staged ones.
    pub fn changed_files(&self) -> Vec<(String, &'static str, String)> {
        let mut v = vec![];
        match self.selection {
            Selection::WorkingDir => {
                for p in &self.status.unmerged {
                    v.push((FileKey::of("unmerged", p), "U", p.clone()));
                }
                for (p, st) in &self.status.unstaged {
                    v.push((FileKey::of("unstaged", p), st.badge(), p.clone()));
                }
                for p in &self.status.untracked {
                    v.push((FileKey::of("untracked", p), "?", p.clone()));
                }
                for (p, _) in &self.status.staged {
                    v.push((FileKey::of("staged", p), "S", p.clone()));
                }
            }
            _ => {
                for f in &self.detail_files {
                    v.push((FileKey::of("commit", &f.path), f.status.badge(), f.path.clone()));
                }
            }
        }
        v
    }

    pub fn head_ahead_behind(&self) -> (u32, u32, Option<String>) {
        self.branches.iter().find(|b| b.is_head).map(|b| (b.ahead, b.behind, b.upstream.clone())).unwrap_or((0, 0, None))
    }

    /// Commits matching the search box (summary, author, hash or ref name).
    /// Is this file's diff folded away? An explicit choice (header click, Collapse all /
    /// Expand all) wins; otherwise commits with many files start folded so they open fast.
    pub fn is_folded(&self, key: &str) -> bool {
        if self.collapsed.contains(key) {
            return true;
        }
        if self.expanded.contains(key) {
            return false;
        }
        key.starts_with("commit:") && self.detail_files.len() > FOLD_FILES_OVER
    }

    pub fn set_folded(&mut self, key: &str, folded: bool) {
        if folded {
            self.collapsed.insert(key.to_string());
            self.expanded.remove(key);
        } else {
            self.collapsed.remove(key);
            self.expanded.insert(key.to_string());
        }
    }

    pub fn toggle_folded(&mut self, key: &str) {
        let folded = self.is_folded(key);
        self.set_folded(key, !folded);
    }

    /// Does a path pass the Files filter? Every word typed must appear in the path
    /// (any case), so "ui swift" finds "Sources/BraidUI/Blocks.swift".
    pub fn file_matches(&self, path: &str) -> bool {
        self.files_filter.matches(path)
    }

    /// The changed files that pass the Files filter.
    pub fn visible_changed_files(&self) -> Vec<(String, &'static str, String)> {
        self.changed_files().into_iter().filter(|(_, _, p)| self.file_matches(p)).collect()
    }

    /// The diff a file key ("section:path") refers to.
    pub fn file_by_key(&self, key: &str) -> Option<&FileDiff> {
        let (sec, path) = key.split_once(':')?;
        let list = match sec {
            "commit" => &self.detail_files,
            "unstaged" => &self.unstaged,
            "staged" => &self.staged,
            "untracked" => &self.untracked,
            _ => return None,
        };
        list.iter().find(|f| f.path == path)
    }

    /// The selected diff text, line by line, as ⌘C copies it.
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.text_sel.as_ref()?;
        let (s, e) = sel.ordered();
        if s == e {
            return None;
        }
        let f = self.file_by_key(&sel.key)?;
        let mut out: Vec<String> = vec![];
        for (hi, h) in f.hunks.iter().enumerate() {
            for (li, l) in h.lines.iter().enumerate() {
                if l.kind == git::LineKind::NoNewline || !sel.side_shows(&l.kind) {
                    continue;
                }
                if let Some((from, to)) = sel_range_on(s, e, hi, li) {
                    let shown = sel.rendered.then(|| crate::md_view::role(l, sel.side).map(|m| crate::md_view::row_text(m, l))).flatten();
                    let text = shown.as_deref().unwrap_or(&l.text);
                    let from = clamp_boundary(text, from);
                    let to = clamp_boundary(text, to.min(text.len()));
                    out.push(text[from..to.max(from)].to_string());
                }
            }
        }
        if out.is_empty() { None } else { Some(out.join("\n")) }
    }

    /// Stage exactly the changed lines inside the text selection, so keep
    /// "Stage Lines" in step with what is selected.
    pub fn sync_line_sel_from_text(&mut self) {
        let Some(sel) = &self.text_sel else {
            self.line_sel = None;
            return;
        };
        if !(sel.key.starts_with("unstaged:") || sel.key.starts_with("staged:")) {
            return;
        }
        let (s, e) = sel.ordered();
        if s == e || s.hunk != e.hunk {
            self.line_sel = None;
            return;
        }
        let Some(f) = self.file_by_key(&sel.key) else { return };
        let Some(h) = f.hunks.get(s.hunk) else { return };
        let lines: Vec<usize> = (s.line..=e.line.min(h.lines.len().saturating_sub(1)))
            .filter(|&li| matches!(h.lines[li].kind, git::LineKind::Added | git::LineKind::Removed) && sel.side_shows(&h.lines[li].kind))
            .collect();
        self.line_sel = if lines.is_empty() { None } else { Some((sel.key.clone(), s.hunk, lines)) };
    }

    /// Look up the commits for a `file:` search once per query.
    pub fn update_search_cache(&mut self) {
        let path = parse_query(&self.search).into_iter().find(|(k, _)| k == "file").map(|(_, v)| v);
        match path {
            Some(p) if self.search_open && !p.is_empty() => {
                if self.search_file_cache.as_ref().map(|c| c.0 != p).unwrap_or(true) {
                    let hits = self.repo.file_history(&p);
                    self.search_file_cache = Some((p, hits));
                }
            }
            _ => self.search_file_cache = None,
        }
    }

    /// Commits matching the search box. Plain words match the summary, author, hash or a
    /// branch name; `author:`, `message:`, `commit:` and `file:` narrow to one field,
    /// as in search.
    /// What selecting list row `ci` (an index into `commits`) shows: a commit, or a stash.
    pub fn row_selection(&self, ci: usize) -> Selection {
        let c = &self.commits[ci];
        match c.stash {
            Some(i) => Selection::Stash(i),
            None => Selection::Commit(c.hash.clone()),
        }
    }

    /// The list row (index into `commits`) showing the current selection.
    pub fn selected_row(&self) -> Option<usize> {
        match &self.selection {
            Selection::Commit(h) => self.commits.iter().position(|c| c.stash.is_none() && &c.hash == h),
            Selection::Stash(i) => self.commits.iter().position(|c| c.stash == Some(*i)),
            Selection::Range { to, .. } => self.commits.iter().position(|c| c.stash.is_none() && &c.hash == to),
            Selection::WorkingDir => None,
        }
    }

    /// Both rows of a comparison (indexes into `commits`), to highlight them.
    pub fn range_rows(&self) -> Option<(usize, usize)> {
        let Selection::Range { from, to, .. } = &self.selection else { return None };
        let at = |h: &String| self.commits.iter().position(|c| c.stash.is_none() && &c.hash == h);
        Some((at(from)?, at(to)?))
    }

    /// ⌘-click: compare the selected commit with `other` (the older one, lower in the list,
    /// becomes `from`). Clicking the selected commit itself, or with nothing comparable
    /// selected, just selects `other`.
    pub fn compare_with(&mut self, other: &str) {
        let anchor = match &self.selection {
            Selection::Commit(h) => Some(h.clone()),
            Selection::Range { to, .. } => Some(to.clone()),
            Selection::WorkingDir => Some(git::WORKTREE.to_string()),
            _ => None,
        };
        let Some(a) = anchor.filter(|a| a != other) else {
            self.select(Selection::Commit(other.to_string()));
            return;
        };
        self.compare_pair(a, other.to_string());
    }

    /// Compare `target` (a commit, or `git::WORKTREE`) with a branch: what `target` changed
    /// since it split from `base_ref` (a branch or other ref name), like a merge request into
    /// that branch. The branch is always the base, whatever their dates.
    pub fn compare_with_ref(&mut self, base_ref: &str, target: String) {
        let Ok(out) = self.repo.run(&["rev-parse", "--verify", "-q", &format!("{base_ref}^{{commit}}")]) else { return };
        let base = out.trim().to_string();
        if base == target {
            self.select(Selection::Commit(base));
        } else {
            self.select(Selection::Range { from: base, to: target, direct: false });
        }
    }

    /// Branches to compare with, most likely first: the usual main lines (main, master,
    /// develop), the current branch, then the other local branches; and per remote, its
    /// branches. Names as git takes them ("main", "origin/main").
    pub fn compare_candidates(&self) -> (Vec<String>, Vec<(String, Vec<String>)>) {
        let mut local: Vec<String> = vec![];
        for name in ["main", "master", "develop"] {
            if self.branches.iter().any(|b| b.name == name) {
                local.push(name.to_string());
            }
        }
        if let Some(h) = &self.head_branch {
            if !local.contains(h) {
                local.push(h.clone());
            }
        }
        for b in &self.branches {
            if !local.contains(&b.name) {
                local.push(b.name.clone());
            }
        }
        let remotes = self.remotes.iter().map(|(r, list)| (r.clone(), list.iter().map(|b| format!("{r}/{b}")).collect())).collect();
        (local, remotes)
    }

    /// Compare two commits; the one lower in the list (older) becomes `from`.
    pub fn compare_pair(&mut self, a: String, other: String) {
        let other = other.as_str();
        if a == other {
            if a == git::WORKTREE {
                self.select(Selection::WorkingDir);
            } else {
                self.select(Selection::Commit(a));
            }
            return;
        }
        // The working directory is always the newer side.
        if a == git::WORKTREE || other == git::WORKTREE {
            let commit = if a == git::WORKTREE { other.to_string() } else { a };
            self.select(Selection::Range { from: commit, to: git::WORKTREE.to_string(), direct: false });
            return;
        }
        let pos = |h: &str| self.commits.iter().position(|c| c.stash.is_none() && c.hash == h);
        // Lower in the list = older. Unknown positions: let git order them by date.
        let (from, to) = match (pos(&a), pos(other)) {
            (Some(i), Some(j)) if i < j => (other.to_string(), a),
            (Some(_), Some(_)) => (a, other.to_string()),
            _ => (a, other.to_string()),
        };
        self.select(Selection::Range { from, to, direct: false });
    }

    pub fn visible_rows(&self) -> Vec<usize> {
        let terms = parse_query(&self.search);
        if !self.search_open || terms.is_empty() {
            return (0..self.commits.len()).collect();
        }
        self.commits
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                terms.iter().all(|(k, v)| {
                    let v = v.to_lowercase();
                    match k.as_str() {
                        "author" => c.author.to_lowercase().contains(&v) || c.author_email.to_lowercase().contains(&v),
                        "message" | "msg" => c.summary.to_lowercase().contains(&v),
                        "commit" | "hash" => c.hash.starts_with(&v),
                        "file" | "path" => self.search_file_cache.as_ref().map(|(_, h)| h.contains(&c.hash)).unwrap_or(false),
                        "branch" | "ref" => c.refs.iter().any(|r| r.name.to_lowercase().contains(&v)),
                        _ => {
                            c.summary.to_lowercase().contains(&v)
                                || c.author.to_lowercase().contains(&v)
                                || c.hash.starts_with(&v)
                                || c.refs.iter().any(|r| r.name.to_lowercase().contains(&v))
                        }
                    }
                })
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Commits that have `hash` as a parent (for "Go to Child").
    pub fn children_of(&self, hash: &str) -> Vec<String> {
        self.commits.iter().filter(|c| c.parents.iter().any(|p| p == hash)).map(|c| c.hash.clone()).collect()
    }

    /// Start a background check for changes made outside the app (every 2 s).
    pub fn poll_changes(&mut self) -> bool {
        if let Some(rx) = &self.counts_rx {
            if let Ok(m) = rx.try_recv() {
                self.file_counts = m;
                self.counts_rx = None;
            }
        }
        if let Some(rx) = &self.fp_rx {
            if let Ok(fp) = rx.try_recv() {
                self.fp_rx = None;
                self.last_fp = Instant::now();
                if fp != self.fingerprint {
                    return true;
                }
            }
        } else if self.last_fp.elapsed() > Duration::from_secs(2) {
            let (tx, rx) = channel();
            let repo = self.repo.clone();
            std::thread::spawn(move || {
                let _ = tx.send(repo.fingerprint());
            });
            self.fp_rx = Some(rx);
        }
        false
    }
}

/// The content fills the whole window (its title row is ours), so whatever sits at an edge
/// (the diff's text cursor, a list's arrow) would hide the system's resize cursor there. Near
/// the window's edges, show the resize cursor for that edge or corner; the system still does
/// the resizing.
pub fn window_edge_cursor(ctx: &egui::Context) {
    const EDGE: f32 = 4.0;
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    if ctx.input(|i| i.pointer.any_down()) {
        return; // a drag inside the window keeps its own cursor
    }
    let r = ctx.content_rect();
    let (left, right) = (p.x - r.min.x < EDGE, r.max.x - p.x < EDGE);
    let (top, bottom) = (p.y - r.min.y < EDGE, r.max.y - p.y < EDGE);
    use egui::CursorIcon as C;
    let icon = match (left, right, top, bottom) {
        (true, _, true, _) => C::ResizeNorthWest,
        (_, true, true, _) => C::ResizeNorthEast,
        (true, _, _, true) => C::ResizeSouthWest,
        (_, true, _, true) => C::ResizeSouthEast,
        (true, ..) => C::ResizeWest,
        (_, true, ..) => C::ResizeEast,
        (_, _, true, _) => C::ResizeNorth,
        (_, _, _, true) => C::ResizeSouth,
        _ => return,
    };
    ctx.set_cursor_icon(icon);
}

fn empty_untracked(p: &str) -> FileDiff {
    FileDiff {
        path: p.to_string(),
        old_path: None,
        status: git::FileStatus::Untracked,
        header: vec![],
        hunks: vec![],
        binary: false,
        added: 0,
        removed: 0,
    }
}

pub struct Shot {
    pub path: PathBuf,
    pub frames: u32,
    pub requested: bool,
    pub done: Arc<Mutex<Option<Result<(), String>>>>,
}

pub struct MergeApp {
    pub pal: Palette,
    pub dark: bool,
    pub tabs: Vec<RepoTab>,
    pub active: usize,
    pub sidebar_open: bool,
    pub show_output: bool,
    pub log: Vec<CommandRecord>,
    pub flash: Option<(String, bool, Instant)>,
    pub pending: Vec<Action>,
    pub dialog: Option<Dialog>,
    pub palette: Option<PaletteState>,
    pub busy: Option<(String, Receiver<(Action, String, Result<String, String>)>)>,
    pub chord_k: Option<Instant>,
    pub shot: Option<Shot>,
    /// A window opened by New Window or by dragging a tab out: it doesn't overwrite the main
    /// window's saved tabs, and closes when its last tab does.
    pub secondary: bool,
    /// The repository tab being dragged (index), to reorder it or move it to a new window.
    pub tab_drag: Option<usize>,
    /// Whether this window writes the settings file (not in photo runs and tests, nor in
    /// windows opened from them).
    pub persist: bool,
    /// What this window asks of the window manager (open, close, focus another window).
    pub window_requests: Vec<crate::windows::WindowRequest>,
    pub focus_message: bool,
    pub last_palette_mode: Option<PaletteMode>,
    pub view: DiffView,
    pub prefs_open: bool,
    /// Text to put on the clipboard on the next frame (Copy from a menu).
    pub copy_request: Option<String>,
    pub pref_section: PrefSection,
    pub pending_nav: Option<Nav>,
    pub palette_request: Option<PaletteMode>,
    pub theme_mode: ThemeMode,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn key(&self) -> &'static str {
        match self {
            ThemeMode::Auto => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
    pub fn from_key(k: &str) -> Self {
        match k {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::Auto,
        }
    }
}

impl MergeApp {
    /// Set up what all windows share, once: the redraw hook for worker threads, the syntax
    /// sets and the fonts.
    pub fn init_context(ctx: &egui::Context) {
        set_repaint_context(ctx);
        crate::highlight::warm_up();
        theme::install_fonts(ctx);
    }

    /// The first window, as the program was started: the repositories given, else the ones
    /// open last time (or the current folder, or the sample repository).
    pub fn start(ctx: &egui::Context, opts: &StartOptions) -> Self {
        Self::init_context(ctx);
        let settings = crate::settings::Settings::load();
        let shot = opts.screenshot.clone();
        let photo = &opts.photo;
        // --dark / --light force a theme; a check run without them is light; otherwise the saved choice.
        let theme_mode = match opts.dark {
            Some(true) => ThemeMode::Dark,
            Some(false) => ThemeMode::Light,
            None if shot.is_some() => ThemeMode::Light,
            None => ThemeMode::from_key(&settings.theme),
        };
        let view = DiffView {
            side_by_side: settings.side_by_side || photo.side_by_side,
            auto_style: settings.diff_auto,
            ignore_ws: settings.ignore_ws,
            wrap: settings.wrap,
            time_24h: settings.time_24h,
            commit_date: settings.commit_date,
            expand_untracked: settings.expand_untracked,
            files_tree: settings.files_tree || photo.files_tree,
            render_markdown: (settings.render_markdown || photo.render_markdown) && !photo.markdown_source,
        };

        let mut paths = opts.repos.clone();
        if paths.is_empty() && shot.is_none() {
            paths = settings.repos.clone();
            if paths.is_empty() {
                if let Ok(cwd) = std::env::current_dir() {
                    if Repo::open(&cwd).is_some() && cwd.join(".git").exists() {
                        paths.push(cwd);
                    }
                }
            }
        }
        let mut tabs: Vec<RepoTab> = paths.iter().filter_map(|p| Repo::open(p)).map(RepoTab::new).collect();
        if tabs.is_empty() {
            if let Some(r) = crate::demo::ensure_demo().and_then(|d| Repo::open(&d)) {
                tabs.push(RepoTab::new(r));
            }
        }
        let active = if shot.is_none() { settings.active.min(tabs.len().saturating_sub(1)) } else { 0 };
        let mut app = Self::assemble(ctx, theme_mode, view, tabs, active, shot, false);
        app.apply_photo_options(photo);
        app
    }

    /// Build the app on a given egui context with only these options (tests).
    #[cfg(test)]
    pub fn with_ctx(ctx: &egui::Context, repos: Vec<PathBuf>, dark: Option<bool>, shot: Option<PathBuf>) -> Self {
        Self::start(ctx, &StartOptions { repos, dark, screenshot: shot, ..Default::default() })
    }

    /// Another window (New Window, or a tab dragged out): these repositories as its tabs, the
    /// same preferences as this one. It doesn't own the saved session.
    pub fn new_window(&self, ctx: &egui::Context, repos: &[PathBuf]) -> Self {
        let tabs: Vec<RepoTab> = repos.iter().filter_map(|p| Repo::open(p)).map(RepoTab::new).collect();
        let mut w = Self::assemble(ctx, self.theme_mode, self.view.clone(), tabs, 0, None, true);
        w.persist = self.persist;
        w
    }

    /// The window's title: its repository.
    pub fn window_title(&self) -> String {
        self.tabs.get(self.active).map(|t| t.repo.name()).unwrap_or_else(|| "New Window".into())
    }

    /// One frame of this window: keep up with the system theme and background work, take
    /// keys, draw, then run what was asked for.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx, false);
        self.poll_background();
        self.shortcuts(&ctx);
        self.draw(ui);
        self.palette_ui(&ctx);
        self.dialog_ui(&ctx);
        self.prefs_ui(&ctx);
        if !self.pending.is_empty() || self.pending_nav.is_some() || self.palette_request.is_some() {
            self.run_pending();
            ctx.request_repaint();
        }
        // Keep checking for outside changes even when idle.
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        window_edge_cursor(&ctx);
    }

    fn assemble(ctx: &egui::Context, theme_mode: ThemeMode, view: DiffView, tabs: Vec<RepoTab>, active: usize, shot: Option<PathBuf>, secondary: bool) -> Self {
        let dark = match theme_mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::Auto => ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(false),
        };
        let pal = if dark { Palette::dark() } else { Palette::light() };
        pal.apply(ctx);
        let persist = shot.is_none();
        MergeApp {
            pal,
            dark,
            tabs,
            active,
            sidebar_open: true,
            show_output: false,
            log: vec![],
            flash: None,
            pending: vec![],
            palette: None,
            busy: None,
            chord_k: None,
            shot: shot.map(|path| Shot { path, frames: 0, requested: false, done: Arc::new(Mutex::new(None)) }),
            secondary,
            tab_drag: None,
            window_requests: vec![],
            persist,
            focus_message: false,
            last_palette_mode: None,
            pending_nav: None,
            palette_request: None,
            view,
            copy_request: None,
            dialog: None,
            prefs_open: false,
            pref_section: PrefSection::General,
            theme_mode,
        }
    }

    /// Set up a view for a photo (see `startup::PhotoOptions`).
    fn apply_photo_options(&mut self, photo: &PhotoOptions) {
        if photo.stash_dialog {
            self.dialog = Some(Dialog::Stash { message: String::new(), untracked: true, keep_index: false, staged: false });
        }
        self.prefs_open = photo.preferences;
        if photo.preferences_diffs {
            self.pref_section = PrefSection::Diffs;
        }
        for t in &mut self.tabs {
            if let Some((a, b)) = &photo.compare {
                let rev = |r: &str| if r == "worktree" { Some(git::WORKTREE.to_string()) } else { t.repo.run(&["rev-parse", r]).ok().map(|s| s.trim().to_string()) };
                if let (Some(x), Some(y)) = (rev(a), rev(b)) {
                    t.compare_pair(x, y);
                }
            }
            if let Some(f) = &photo.locations_filter {
                t.locations_filter = FilterBox { open: true, text: f.clone(), focus: false };
            }
            if let Some(r) = &photo.hide_refs {
                t.hidden_refs.insert(r.clone());
                t.reload();
            }
            if photo.working_files {
                t.selection = Selection::WorkingDir;
                t.files_tab = true;
                t.load_selection();
                t.detail_file = photo.open_file.clone();
                if let Some(f) = &photo.files_filter {
                    t.files_filter.open = true;
                    t.files_filter.text = f.clone();
                }
                if let Some((key, hunk, from, to)) = &photo.select {
                    t.text_sel = Some(TextSel {
                        key: key.clone(),
                        side: 2,
                        anchor: SelPos { hunk: *hunk, line: *from, byte: 0 },
                        head: SelPos { hunk: *hunk, line: *to, byte: usize::MAX },
                        rendered: self.view.render_markdown && crate::markdown::is_markdown(key.split_once(':').map_or(key.as_str(), |(_, p)| p)),
                    });
                    t.sync_line_sel_from_text();
                }
            } else if self.shot.is_some() && photo.compare.is_none() {
                // Screenshots show a commit's details; show HEAD's for the check.
                if let Some(h) = t.head_hash.clone() {
                    t.selection = Selection::Commit(h);
                    t.load_selection();
                }
            }
        }
    }

    pub fn tab(&mut self) -> Option<&mut RepoTab> {
        self.tabs.get_mut(self.active)
    }

    /// Choose Auto (follow the system),
    /// Light or Dark.
    pub fn set_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        self.theme_mode = mode;
        self.sync_theme(ctx, true);
        self.save_settings();
    }

    /// Apply the palette the current mode asks for; in Auto it follows the system each frame.
    pub fn sync_theme(&mut self, ctx: &egui::Context, force: bool) {
        let dark = match self.theme_mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::Auto => ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(self.dark),
        };
        if force || dark != self.dark {
            self.dark = dark;
            self.pal = if dark { Palette::dark() } else { Palette::light() };
            self.pal.apply(ctx);
        }
    }

    pub fn save_settings(&self) {
        if !self.persist {
            return;
        }
        crate::settings::Settings {
            dark: self.dark,
            theme: self.theme_mode.key().into(),
            side_by_side: self.view.side_by_side,
            ignore_ws: self.view.ignore_ws,
            wrap: self.view.wrap,
            diff_auto: self.view.auto_style,
            time_24h: self.view.time_24h,
            commit_date: self.view.commit_date,
            expand_untracked: self.view.expand_untracked,
            files_tree: self.view.files_tree,
            render_markdown: self.view.render_markdown,
            repos: self.tabs.iter().map(|t| t.repo.root.clone()).collect(),
            active: self.active,
        }
        .save_keeping_tabs(self.secondary);
    }

    /// Ask for another window with these repositories as its tabs (none: an empty one), near
    /// `at` (screen points) when given. The window manager opens it after this frame.
    pub fn open_window(&mut self, repos: &[PathBuf], at: Option<egui::Pos2>) {
        self.window_requests.push(WindowRequest::Open { repos: repos.to_vec(), at });
    }

    /// Move a repository tab to a new window of its own (drag it out, or its menu). A
    /// secondary window left without tabs closes (close_windows_when_empty).
    pub fn move_tab_to_window(&mut self, i: usize, at: Option<egui::Pos2>) {
        let Some(t) = self.tabs.get(i) else { return };
        let root = t.repo.root.clone();
        self.open_window(&[root], at);
        self.close_tab(i);
        if self.tabs.is_empty() && self.secondary {
            self.window_requests.push(WindowRequest::Close);
        }
    }

    /// The preferences all windows share (theme, diff view).
    pub fn prefs(&self) -> (ThemeMode, DiffView) {
        (self.theme_mode, self.view.clone())
    }

    /// Whether this window's preferences are these (no copying; checked every frame).
    pub fn has_prefs(&self, theme_mode: ThemeMode, view: &DiffView) -> bool {
        self.theme_mode == theme_mode && self.view == *view
    }

    /// Take preferences another window changed, without saving them again.
    pub fn adopt_prefs(&mut self, ctx: &egui::Context, theme_mode: ThemeMode, view: DiffView) {
        let ws_changed = view.ignore_ws != self.view.ignore_ws;
        self.theme_mode = theme_mode;
        self.view = view;
        self.sync_theme(ctx, true);
        crate::git::set_time_24h(self.view.time_24h);
        for t in &mut self.tabs {
            t.expand_untracked = self.view.expand_untracked;
            if ws_changed {
                t.ignore_ws = self.view.ignore_ws;
                t.reload_working();
                t.load_selection();
            }
        }
    }

    /// Hide or show branches in the active tab's graph, then redraw it and remember the choice.
    pub fn hide_refs(&mut self, op: HideOp) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        match op {
            HideOp::Hide(refs) => t.hidden_refs.extend(refs),
            HideOp::Show(refs) => {
                for r in refs {
                    t.hidden_refs.remove(&r);
                }
            }
            HideOp::OnlyShow(keep) => {
                t.hidden_refs = t.repo.all_refs().into_iter().filter(|r| !r.starts_with("refs/tags/") && !keep.contains(r)).collect();
            }
            HideOp::ShowAll => t.hidden_refs.clear(),
        }
        t.reload();
        t.load_selection();
        if self.shot.is_none() {
            let t = &self.tabs[self.active];
            crate::settings::save_hidden_refs(&t.repo.root, &t.hidden_refs);
        }
    }

    pub fn open_repo_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().set_title("Open Repository").pick_folder() {
            self.open_repo(dir);
        }
    }

    pub fn open_repo(&mut self, dir: PathBuf) {
        match Repo::open(&dir) {
            Some(r) => {
                if let Some(i) = self.tabs.iter().position(|t| t.repo.root == r.root) {
                    self.active = i;
                } else {
                    self.tabs.push(RepoTab::new(r));
                    self.active = self.tabs.len() - 1;
                }
                self.save_settings();
            }
            None => self.flash(format!("{} is not a git repository", dir.display()), false),
        }
    }

    pub fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs.remove(i);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
            self.save_settings();
        }
    }

    pub fn flash(&mut self, text: String, ok: bool) {
        self.flash = Some((text, ok, Instant::now()));
    }

    /// Ask before anything that throws work away.
    pub fn confirm(&mut self, title: &str, body: &str, button: &str, action: Action) {
        self.dialog = Some(Dialog::Confirm { title: title.into(), body: body.into(), button: button.into(), action });
    }

    pub fn run_pending(&mut self) {
        if let Some(n) = self.pending_nav.take() {
            self.navigate(n);
        }
        if let Some(m) = self.palette_request.take() {
            self.open_palette(m);
        }
        let actions: Vec<Action> = std::mem::take(&mut self.pending);
        for a in actions {
            self.run_action(a);
        }
    }

    pub fn run_action(&mut self, action: Action) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        let repo = tab.repo.clone();
        let (args, input) = action.args();
        if action.is_network() {
            if self.busy.is_some() {
                self.flash("Another command is still running".into(), false);
                return;
            }
            let (tx, rx) = channel();
            let a2 = action.clone();
            std::thread::spawn(move || {
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                let r = repo.run_input(&refs, input.as_deref());
                let _ = tx.send((a2, format!("git {}", args.join(" ")), r));
            });
            self.busy = Some((action.running_text(), rx));
            return;
        }
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let r = repo.run_input(&refs, input.as_deref());
        let shown = match &action {
            Action::ApplyPatch { what, .. } => format!("git apply ({what})"),
            Action::Commit { .. } => "git commit".to_string(),
            _ => format!("git {}", args.join(" ")),
        };
        self.finish(action, shown, r);
    }

    fn finish(&mut self, action: Action, shown: String, r: Result<String, String>) {
        let ok = r.is_ok();
        let out = match &r {
            Ok(o) => o.clone(),
            Err(e) => e.clone(),
        };
        self.log.push(CommandRecord { command: shown.clone(), output: out.clone(), ok });
        if self.log.len() > 200 {
            self.log.remove(0);
        }
        // A removed worktree that's open in another tab: close that tab.
        if let (true, Action::RemoveWorktree(p)) = (ok, &action) {
            let gone = std::path::Path::new(p).to_path_buf();
            if let Some(i) = self.tabs.iter().position(|t| t.repo.root == gone) {
                if i != self.active {
                    let current = self.tabs[self.active].repo.root.clone();
                    self.tabs.remove(i);
                    self.active = self.tabs.iter().position(|t| t.repo.root == current).unwrap_or(0);
                    self.save_settings();
                }
            }
        }
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if ok {
            match &action {
                Action::Commit { .. } => {
                    tab.commit_message.clear();
                    tab.amend = false;
                }
                _ => {}
            }
            let first = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            let msg = match action {
                Action::Commit { .. } => first,
                Action::Fetch => "Fetch complete".into(),
                Action::Push => "Push complete".into(),
                Action::Pull => "Pull complete".into(),
                _ => String::new(),
            };
            tab.reload();
            tab.load_selection();
            if !msg.is_empty() {
                self.flash(msg, true);
            }
        } else {
            tab.reload();
            tab.load_selection();
            let msg = out.lines().find(|l| !l.trim().is_empty()).unwrap_or("git command failed").to_string();
            self.flash(format!("{shown} failed: {msg}"), false);
        }
    }

    pub fn poll_background(&mut self) {
        for t in &mut self.tabs {
            t.poll_loads();
        }
        git::set_time_24h(self.view.time_24h);
        let expand = self.view.expand_untracked;
        for t in &mut self.tabs {
            if t.expand_untracked != expand {
                t.expand_untracked = expand;
                t.reload_working();
            }
        }
        // New tabs pick up the whitespace setting.
        let ws = self.view.ignore_ws;
        for t in &mut self.tabs {
            if t.ignore_ws != ws {
                t.ignore_ws = ws;
                t.reload_working();
                t.load_selection();
            }
        }
        let mut done = None;
        if let Some((_, rx)) = &self.busy {
            if let Ok(r) = rx.try_recv() {
                done = Some(r);
            }
        }
        if let Some((a, shown, r)) = done {
            self.busy = None;
            self.finish(a, shown, r);
        }
        let mut reload = false;
        if let Some(t) = self.tabs.get_mut(self.active) {
            reload = t.poll_changes();
        }
        if reload {
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.reload();
                let worktree_compare = matches!(&t.selection, Selection::Range { to, .. } if to == git::WORKTREE);
                if t.selection != Selection::WorkingDir && !worktree_compare {
                    // keep the details panel as it is
                } else {
                    t.load_selection();
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Shortcuts
    // ------------------------------------------------------------------

    pub fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.prefs_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
                self.prefs_open = false;
            }
            return;
        }
        if self.palette.is_some() || self.dialog.is_some() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.palette = None;
                self.dialog = None;
            }
            return;
        }
        let cmd = Modifiers::COMMAND;
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let ca = Modifiers::COMMAND | Modifiers::ALT;
        let k = |m: Modifiers, key: Key| ctx.input_mut(|i| i.consume_key(m, key));

        // super+shift+n: new_window; super+shift+w: close_window.
        if k(cs, Key::N) {
            self.open_window(&[], None);
        }
        if k(cs, Key::W) {
            self.window_requests.push(WindowRequest::Close);
        }
        // ⌘` / ⇧⌘`: the next / previous window, as in other Mac apps.
        if k(cs, Key::Backtick) {
            self.window_requests.push(WindowRequest::FocusPrevious);
        } else if k(cmd, Key::Backtick) {
            self.window_requests.push(WindowRequest::FocusNext);
        }

        // super+k, super+b: toggle side bar (two-key chord)
        if let Some(t) = self.chord_k {
            if t.elapsed() > Duration::from_secs(2) {
                self.chord_k = None;
            } else if k(cmd, Key::B) {
                self.sidebar_open = !self.sidebar_open;
                self.chord_k = None;
                return;
            } else if k(cmd, Key::A) {
                self.pending.push(Action::StageAll);
                self.chord_k = None;
                return;
            }
        }
        if k(cmd, Key::K) {
            self.chord_k = Some(Instant::now());
        }
        if k(cs, Key::P) || k(cmd, Key::P) {
            self.open_palette(PaletteMode::Commands);
        }
        if k(cs, Key::B) {
            self.dialog = Some(Dialog::CreateBranch { name: String::new(), at: None });
        } else if k(cmd, Key::B) {
            self.open_palette(PaletteMode::Checkout);
        }
        if k(cmd, Key::Enter) {
            self.commit_now();
        }
        if k(cs, Key::S) {
            self.pending.push(Action::PopStash(0));
        } else if k(cmd, Key::S) {
            self.pending.push(Action::Stash { message: String::new(), untracked: false, keep_index: false, staged: false });
        }
        if k(cs, Key::A) {
            self.pending.push(Action::StageAllModified);
        }
        if k(cs, Key::R) {
            self.pending.push(Action::UnstageAll);
        }
        if k(cs, Key::H) || k(Modifiers::NONE, Key::F5) {
            self.refresh();
        }
        if k(ca, Key::ArrowUp) || k(Modifiers::NONE, Key::F8) {
            self.pending.push(Action::Push);
        }
        if k(ca, Key::ArrowDown) || k(Modifiers::NONE, Key::F7) {
            self.pending.push(Action::Pull);
        }
        if k(Modifiers::SHIFT, Key::F7) {
            self.pending.push(Action::Fetch);
        }
        if k(cmd, Key::Comma) {
            self.prefs_open = true;
        }
        if k(cmd, Key::O) {
            self.open_repo_dialog();
        }
        if k(cmd, Key::T) {
            self.open_repo_dialog();
        }
        if k(cmd, Key::W) && self.tabs.len() > 1 {
            let a = self.active;
            self.close_tab(a);
        }
        if k(Modifiers::CTRL, Key::Tab) && !self.tabs.is_empty() {
            self.active = (self.active + 1) % self.tabs.len();
        }
        if k(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) && !self.tabs.is_empty() {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        // ⌘C copies the diff text selection (macOS delivers ⌘C as a Copy event).
        if !typing && tab.text_sel.is_some() {
            let copy = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) || ctx.input_mut(|i| i.consume_key(cmd, Key::C));
            if copy {
                if let Some(t) = tab.selected_text() {
                    ctx.copy_text(t);
                }
            }
        }
        if k(Modifiers::COMMAND | Modifiers::ALT, Key::F) {
            // toggle_files_filter (super+alt+f): show the Files tab with its filter.
            tab.files_filter.toggle();
            tab.files_tab = true;
        }
        if k(cmd, Key::F) {
            tab.search_open = true;
            tab.search_focus = true;
        }
        if k(Modifiers::NONE, Key::Escape) {
            tab.search_open = false;
            tab.search.clear();
            tab.line_sel = None;
            tab.text_sel = None;
        }
        if !typing {
            if k(cmd, Key::ArrowLeft) {
                tab.navigate_back();
            }
            if k(cmd, Key::ArrowRight) {
                tab.navigate_forward();
            }
            let rows = tab.visible_rows();
            let cur = match &tab.selection {
                Selection::WorkingDir => Some(-1),
                _ => tab.selected_row().and_then(|r| rows.iter().position(|&i| i == r)).map(|p| p as i64),
            };
            if let Some(cur) = cur {
                let mut next = None;
                if k(Modifiers::NONE, Key::ArrowDown) {
                    next = Some(cur + 1);
                }
                if k(Modifiers::NONE, Key::ArrowUp) {
                    next = Some(cur - 1);
                }
                if let Some(n) = next {
                    if n < 0 {
                        tab.select(Selection::WorkingDir);
                    } else if (n as usize) < rows.len() {
                        let sel = tab.row_selection(rows[n as usize]);
                        tab.select(sel);
                    }
                }
            }
        }
        if k(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowDown) {
            self.pending_nav = Some(Nav::Parent(1));
        } else if k(Modifiers::ALT, Key::ArrowDown) {
            self.pending_nav = Some(Nav::Parent(0));
        }
        if k(Modifiers::ALT, Key::ArrowUp) {
            self.pending_nav = Some(Nav::Child);
        }
        if k(cmd, Key::R) {
            self.palette_request = Some(PaletteMode::NavigateBranch);
        }
        if k(cmd, Key::Num0) {
            if let Some(h) = tab.head_hash.clone() {
                tab.select(Selection::Commit(h));
            }
        }
        if k(cmd, Key::Num9) {
            tab.select(Selection::WorkingDir);
            self.focus_message = true;
        }
    }

    pub fn refresh(&mut self) {
        if let Some(t) = self.tab() {
            t.reload();
            t.load_selection();
        }
    }

    pub fn commit_now(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let msg = t.commit_message.trim().to_string();
        if msg.is_empty() && !t.amend {
            self.flash("Enter a commit message first".into(), false);
            return;
        }
        if t.status.staged.is_empty() && !t.amend {
            self.flash("Nothing staged to commit — stage files or hunks first".into(), false);
            return;
        }
        let (amend, no_verify) = (t.amend, t.no_verify);
        self.pending.push(Action::Commit { message: msg, amend, no_verify });
    }

    // ------------------------------------------------------------------
    // Command palette (super+p / super+shift+p)
    // ------------------------------------------------------------------

    pub fn open_palette(&mut self, mode: PaletteMode) {
        self.palette = Some(PaletteState { mode, query: String::new(), selected: 0, just_opened: true });
    }

    fn palette_items(&self) -> Vec<(String, String, PaletteItem)> {
        let Some(tab) = self.tabs.get(self.active) else {
            return vec![("Open Repository…".into(), "⌘O".into(), PaletteItem::OpenRepo)];
        };
        let mode = self.palette.as_ref().map(|p| p.mode.clone()).unwrap_or(PaletteMode::Commands);
        let branches = |skip_head: bool| -> Vec<(String, String, PaletteItem)> {
            tab.branches
                .iter()
                .filter(|b| !(skip_head && b.is_head))
                .map(|b| (b.name.clone(), git::short(&b.hash).to_string(), PaletteItem::Branch(b.name.clone())))
                .collect()
        };
        match mode {
            PaletteMode::Checkout => {
                let mut v = branches(true);
                for (r, list) in &tab.remotes {
                    for b in list {
                        let full = format!("{r}/{b}");
                        if !tab.branches.iter().any(|x| &x.name == b) {
                            v.push((full.clone(), "remote".into(), PaletteItem::Remote(full)));
                        }
                    }
                }
                v
            }
            PaletteMode::Merge | PaletteMode::Rebase | PaletteMode::DeleteBranch => branches(true),
            PaletteMode::SelectTheme => {
                // select_theme_command: Light, Dark, Auto.
                let mark = |m: ThemeMode| if self.theme_mode == m { "current".to_string() } else { String::new() };
                vec![
                    ("Light".to_string(), mark(ThemeMode::Light), PaletteItem::Theme(ThemeMode::Light)),
                    ("Dark".to_string(), mark(ThemeMode::Dark), PaletteItem::Theme(ThemeMode::Dark)),
                    ("Auto".to_string(), mark(ThemeMode::Auto), PaletteItem::Theme(ThemeMode::Auto)),
                ]
            }
            PaletteMode::NavigateCommit => tab
                .commits
                .iter()
                .take(3000)
                .map(|c| (c.summary.clone(), format!("{}  {}", git::short(&c.hash), c.author), PaletteItem::GoCommit(c.hash.clone())))
                .collect(),
            PaletteMode::NavigateBranch => tab.branches.iter().map(|b| (b.name.clone(), git::short(&b.hash).to_string(), PaletteItem::GoCommit(b.hash.clone()))).collect(),
            PaletteMode::NavigateTag => tab.tags.iter().map(|(n, h)| (n.clone(), git::short(h).to_string(), PaletteItem::GoCommit(h.clone()))).collect(),
            PaletteMode::NavigateStash => tab
                .stashes
                .iter()
                .map(|s| (s.message.clone(), format!("stash@{{{}}}", s.index), PaletteItem::GoStash(s.index)))
                .collect(),
            PaletteMode::FileHistory => tab.repo.tracked_files().into_iter().take(20000).map(|p| (p.clone(), String::new(), PaletteItem::FileHistory(p))).collect(),
            PaletteMode::PopStash => tab
                .stashes
                .iter()
                .map(|s| (s.message.clone(), format!("stash@{{{}}}", s.index), PaletteItem::Stash(s.index)))
                .collect(),
            PaletteMode::Commands => {
                let c = |name: &str, key: &str, a: PaletteItem| (name.to_string(), key.to_string(), a);
                vec![
                    c("Commit", "⌘↩", PaletteItem::Commit),
                    c("Stage All Modified Files", "⌘⇧A", PaletteItem::Act(Action::StageAllModified)),
                    c("Stage All", "⌘K ⌘A", PaletteItem::Act(Action::StageAll)),
                    c("Unstage All", "⌘⇧R", PaletteItem::Act(Action::UnstageAll)),
                    c("Discard All Modified Files…", "", PaletteItem::DiscardAll),
                    c("Stash", "⌘S", PaletteItem::Act(Action::Stash { message: String::new(), untracked: false, keep_index: false, staged: false })),
                    c("Stash…  (with message and options)", "", PaletteItem::StashDialog),
                    c("Pop Stash", "⌘⇧S", PaletteItem::Act(Action::PopStash(0))),
                    c("Pop Stash…  (choose)", "", PaletteItem::Mode(PaletteMode::PopStash)),
                    c("Clear All Stashes…", "", PaletteItem::ClearStashes),
                    c("Checkout Branch…", "⌘B", PaletteItem::Mode(PaletteMode::Checkout)),
                    c("Create Branch…", "⌘⇧B", PaletteItem::CreateBranch),
                    c("Merge Branch…", "", PaletteItem::Mode(PaletteMode::Merge)),
                    c("Rebase Onto Branch…", "", PaletteItem::Mode(PaletteMode::Rebase)),
                    c("Delete Branch…", "", PaletteItem::Mode(PaletteMode::DeleteBranch)),
                    c("Fetch", "⇧F7", PaletteItem::Act(Action::Fetch)),
                    c("Pull", "⌘⌥↓", PaletteItem::Act(Action::Pull)),
                    c("Push", "⌘⌥↑", PaletteItem::Act(Action::Push)),
                    c("Navigate to HEAD", "⌘0", PaletteItem::Head),
                    c("Go to Parent", "⌥↓", PaletteItem::Nav(Nav::Parent(0))),
                    c("Go to Second Parent", "⌥⇧↓", PaletteItem::Nav(Nav::Parent(1))),
                    c("Go to Child", "⌥↑", PaletteItem::Nav(Nav::Child)),
                    c("Go to Commit Changes", "⌘9", PaletteItem::WorkingDir),
                    c("Navigate to Commit…", "", PaletteItem::Mode(PaletteMode::NavigateCommit)),
                    c("Navigate to Branch…", "⌘R", PaletteItem::Mode(PaletteMode::NavigateBranch)),
                    c("Navigate to Tag…", "", PaletteItem::Mode(PaletteMode::NavigateTag)),
                    c("Navigate to Stash…", "", PaletteItem::Mode(PaletteMode::NavigateStash)),
                    c("File History…", "", PaletteItem::Mode(PaletteMode::FileHistory)),
                    c(if self.view.ignore_ws { "Show Whitespace Changes" } else { "Hide Whitespace Changes" }, "", PaletteItem::ToggleWhitespace),
                    c(if self.view.side_by_side { "Diffs: Inline" } else { "Diffs: Side by Side" }, "", PaletteItem::ToggleSideBySide),
                    c(if self.view.wrap { "Word Wrap: Disabled" } else { "Word Wrap: Enabled" }, "", PaletteItem::ToggleWrap),
                    c("Navigate to Commit Message", "⌘9", PaletteItem::WorkingDir),
                    c("Search Commits", "⌘F", PaletteItem::Search),
                    c("Show Git Output", "", PaletteItem::Output),
                    c("Toggle Side Bar", "⌘K ⌘B", PaletteItem::SideBar),
                    c("Preferences…", "⌘,", PaletteItem::Preferences),
                    c("Select Theme…", "", PaletteItem::Mode(PaletteMode::SelectTheme)),
                    c("Theme: Auto (follow system)", if self.theme_mode == ThemeMode::Auto { "✓" } else { "" }, PaletteItem::Theme(ThemeMode::Auto)),
                    c("Theme: Light", if self.theme_mode == ThemeMode::Light { "✓" } else { "" }, PaletteItem::Theme(ThemeMode::Light)),
                    c("Theme: Dark", if self.theme_mode == ThemeMode::Dark { "✓" } else { "" }, PaletteItem::Theme(ThemeMode::Dark)),
                    c("Open Repository…", "⌘O", PaletteItem::OpenRepo),
                    c("Refresh", "F5", PaletteItem::Refresh),
                    c("About", "", PaletteItem::About),
                ]
            }
        }
    }

    pub fn palette_ui(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            return;
        }
        let pal = self.pal.clone();
        let items = self.palette_items();
        let ps = self.palette.as_mut().unwrap();
        let q = ps.query.to_lowercase();
        let filtered: Vec<&(String, String, PaletteItem)> = items.iter().filter(|(n, d, _)| q.is_empty() || fuzzy(&n.to_lowercase(), &q) || d.to_lowercase().contains(&q)).collect();
        if ps.selected >= filtered.len() {
            ps.selected = filtered.len().saturating_sub(1);
        }
        let mut chosen: Option<PaletteItem> = None;
        let screen = ctx.content_rect();
        let width = 560.0_f32.min(screen.width() - 40.0);
        let title = match ps.mode {
            PaletteMode::Commands => "",
            PaletteMode::Checkout => "Checkout Branch",
            PaletteMode::Merge => "Merge Branch into the current branch",
            PaletteMode::Rebase => "Rebase the current branch onto",
            PaletteMode::DeleteBranch => "Delete Branch",
            PaletteMode::PopStash => "Pop Stash",
            PaletteMode::NavigateCommit => "Navigate to Commit",
            PaletteMode::SelectTheme => "Select Theme",
            PaletteMode::NavigateBranch => "Navigate to Branch",
            PaletteMode::NavigateTag => "Navigate to Tag",
            PaletteMode::NavigateStash => "Navigate to Stash",
            PaletteMode::FileHistory => "File History",
        };
        egui::Area::new(egui::Id::unique("command_palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - width / 2.0, screen.min.y + 70.0))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal.quick_panel_bg)
                    .corner_radius(6)
                    .stroke(egui::Stroke::new(1.0, pal.border))
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: theme::with_alpha(egui::Color32::BLACK, 0.3) })
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(width);
                        if !title.is_empty() {
                            ui.label(egui::RichText::new(title).font(theme::bold_font()).color(pal.text));
                        }
                        let te = egui::TextEdit::singleline(&mut ps.query)
                            .desired_width(f32::INFINITY)
                            .font(egui::FontId::proportional(theme::FONT_SIZE_LG))
                            .hint_text("Type a command or a name…");
                        let r = ui.add(te);
                        if ps.just_opened {
                            r.request_focus();
                            ps.just_opened = false;
                        }
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                            ps.selected = (ps.selected + 1).min(filtered.len().saturating_sub(1));
                        }
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                            ps.selected = ps.selected.saturating_sub(1);
                        }
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            if let Some(it) = filtered.get(ps.selected) {
                                chosen = Some(it.2.clone());
                            }
                        }
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            for (i, (name, detail, item)) in filtered.iter().enumerate() {
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                                if i == ps.selected {
                                    ui.painter().rect_filled(rect, 3, pal.quick_panel_row_bg);
                                } else if resp.hovered() {
                                    ui.painter().rect_filled(rect, 3, theme::with_alpha(pal.quick_panel_row_bg, 0.5));
                                }
                                ui.painter().text(rect.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, name, theme::ui_font(), pal.text_heading);
                                ui.painter().text(rect.right_center() - egui::vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, detail, theme::small_font(), pal.help_text);
                                if resp.clicked() {
                                    chosen = Some(item.clone());
                                }
                            }
                            if filtered.is_empty() {
                                ui.label(egui::RichText::new("No matches").color(pal.help_text));
                            }
                        });
                    });
            });
        if let Some(item) = chosen {
            self.last_palette_mode = self.palette.as_ref().map(|p| p.mode.clone());
            self.palette = None;
            self.palette_choose(ctx, item);
        }
    }

    fn palette_choose(&mut self, ctx: &egui::Context, item: PaletteItem) {
        match item {
            PaletteItem::Act(a) => self.pending.push(a),
            PaletteItem::Commit => self.commit_now(),
            PaletteItem::DiscardAll => self.confirm(
                "Discard All Modified Files",
                "This will discard every unstaged change in tracked files.\n\nAre you sure you want to continue?",
                "Discard",
                Action::DiscardAllModified,
            ),
            PaletteItem::StashDialog => {
                self.dialog = Some(Dialog::Stash { message: String::new(), untracked: false, keep_index: false, staged: false })
            }
            PaletteItem::ClearStashes => self.confirm(
                "Confirm Clear Stashes",
                "This will permanently erase all stashes.\n\nAre you sure you want to continue?",
                "Clear All Stashes",
                Action::ClearStashes,
            ),
            PaletteItem::Mode(m) => self.open_palette(m),
            PaletteItem::CreateBranch => self.dialog = Some(Dialog::CreateBranch { name: String::new(), at: None }),
            PaletteItem::Head => {
                if let Some(t) = self.tab() {
                    if let Some(h) = t.head_hash.clone() {
                        t.select(Selection::Commit(h));
                    }
                }
            }
            PaletteItem::WorkingDir => {
                if let Some(t) = self.tab() {
                    t.select(Selection::WorkingDir);
                }
                self.focus_message = true;
            }
            PaletteItem::Search => {
                if let Some(t) = self.tab() {
                    t.search_open = true;
                    t.search_focus = true;
                }
            }
            PaletteItem::Output => self.show_output = !self.show_output,
            PaletteItem::SideBar => self.sidebar_open = !self.sidebar_open,
            PaletteItem::Theme(m) => self.set_theme(ctx, m),
            PaletteItem::OpenRepo => self.open_repo_dialog(),
            PaletteItem::Refresh => self.refresh(),
            PaletteItem::About => self.dialog = Some(Dialog::About),
            PaletteItem::Branch(b) => {
                // The palette mode decides what a branch means; it was stored in `last_mode`.
                let action = match self.last_palette_mode.take().unwrap_or(PaletteMode::Checkout) {
                    PaletteMode::Merge => Action::Merge(b),
                    PaletteMode::Rebase => Action::Rebase(b),
                    PaletteMode::DeleteBranch => Action::DeleteBranch(b),
                    _ => Action::Checkout(b),
                };
                self.pending.push(action);
            }
            PaletteItem::Remote(r) => self.pending.push(Action::CheckoutRemote(r)),
            PaletteItem::Stash(i) => self.pending.push(Action::PopStash(i)),
            PaletteItem::GoCommit(h) => {
                if let Some(t) = self.tab() {
                    t.search_open = false;
                    t.select(Selection::Commit(h));
                }
            }
            PaletteItem::GoStash(i) => {
                if let Some(t) = self.tab() {
                    t.select(Selection::Stash(i));
                }
            }
            PaletteItem::FileHistory(p) => self.file_history(&p),
            PaletteItem::Nav(n) => self.navigate(n),
            PaletteItem::ToggleWhitespace => {
                self.view.ignore_ws = !self.view.ignore_ws;
                self.apply_view();
            }
            PaletteItem::ToggleSideBySide => {
                self.view.side_by_side = !self.view.side_by_side;
                self.save_settings();
            }
            PaletteItem::Preferences => self.prefs_open = true,
            PaletteItem::ToggleWrap => {
                self.view.wrap = !self.view.wrap;
                self.save_settings();
            }
        }
    }

    /// File History: search the commit list for `file:"path"`.
    pub fn file_history(&mut self, path: &str) {
        if let Some(t) = self.tab() {
            t.search = format!("file:\"{path}\"");
            t.search_open = true;
            t.files_tab = false;
            t.update_search_cache();
            let first = t.visible_rows().first().map(|&i| t.commits[i].hash.clone());
            if let Some(h) = first {
                t.select(Selection::Commit(h));
            }
        }
    }

    /// Go to Parent / Second Parent / Child of the selected commit (Navigate menu).
    pub fn navigate(&mut self, n: Nav) {
        let Some(t) = self.tab() else { return };
        let cur = match &t.selection {
            Selection::Commit(h) => h.clone(),
            Selection::WorkingDir => match (&n, t.head_hash.clone()) {
                (Nav::Parent(_), Some(h)) => {
                    t.select(Selection::Commit(h));
                    return;
                }
                _ => return,
            },
            _ => return,
        };
        match n {
            Nav::Parent(i) => {
                let p = t.commits.iter().find(|c| c.hash == cur).and_then(|c| c.parents.get(i).cloned());
                if let Some(p) = p {
                    t.select(Selection::Commit(p));
                }
            }
            Nav::Child => {
                if let Some(c) = t.children_of(&cur).into_iter().next() {
                    t.select(Selection::Commit(c));
                } else if t.head_hash.as_deref() == Some(cur.as_str()) {
                    t.select(Selection::WorkingDir);
                }
            }
        }
    }

    /// Push the whitespace setting to every tab and reload its diffs.
    pub fn apply_view(&mut self) {
        let ws = self.view.ignore_ws;
        for t in &mut self.tabs {
            t.ignore_ws = ws;
            t.reload_working();
            t.load_selection();
        }
        self.save_settings();
    }

    // ------------------------------------------------------------------
    // Dialogs
    // ------------------------------------------------------------------

    pub fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let pal = self.pal.clone();
        let mut close = false;
        let mut act: Option<Action> = None;
        let title = match &d {
            Dialog::CreateBranch { .. } => "Create Branch",
            Dialog::CreateTag { .. } => "Create Tag",
            Dialog::Stash { .. } => "Stash",
            Dialog::Confirm { title, .. } => title.as_str(),
            Dialog::About => "About",
        }
        .to_string();
        let modal = egui::Modal::new(egui::Id::unique("dialog"))
            // Dialogs appear at once, without fading in.
            .area(egui::Modal::default_area(egui::Id::unique("dialog")).fade_in(false))
            .frame(
            egui::Frame::NONE.fill(pal.dialog_bg).corner_radius(6).inner_margin(egui::Margin::same(16)).stroke(egui::Stroke::new(1.0, pal.border)),
        );
        let resp = modal.show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(egui::RichText::new(&title).font(egui::FontId::new(theme::FONT_SIZE_LG, theme::bold_family())).color(pal.text_heading));
            ui.add_space(8.0);
            let enter = ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            match &mut d {
                Dialog::CreateBranch { name, at } => {
                    ui.label("Branch name");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("feature/my-change"));
                    r.request_focus();
                    if let Some(h) = at {
                        ui.label(egui::RichText::new(format!("Starts at commit {}", git::short(h))).color(pal.help_text));
                    } else {
                        ui.label(egui::RichText::new("Starts at the current commit and checks it out").color(pal.help_text));
                    }
                    ui.add_space(8.0);
                    let ok = !name.trim().is_empty();
                    if dialog_buttons(ui, &pal, "Create Branch", ok, &mut close) || (enter && ok) {
                        act = Some(Action::CreateBranch { name: name.trim().to_string(), at: at.clone(), checkout: true });
                    }
                }
                Dialog::CreateTag { name, message, at } => {
                    ui.label("Tag name");
                    let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("v1.1"));
                    r.request_focus();
                    ui.label("Message (optional)");
                    ui.add(egui::TextEdit::singleline(message).desired_width(f32::INFINITY));
                    ui.label(egui::RichText::new(format!("At commit {}", git::short(at))).color(pal.help_text));
                    ui.add_space(8.0);
                    let ok = !name.trim().is_empty();
                    if dialog_buttons(ui, &pal, "Create Tag", ok, &mut close) || (enter && ok) {
                        act = Some(Action::CreateTag { name: name.trim().into(), message: message.clone(), at: at.clone() });
                    }
                }
                Dialog::Stash { message, untracked, keep_index, staged } => {
                    // Stash options.
                    ui.label("Stash Message");
                    let r = ui.add(egui::TextEdit::singleline(message).desired_width(f32::INFINITY).hint_text("Optional"));
                    r.request_focus();
                    ui.add_space(4.0);
                    crate::widgets::checkbox(ui, &pal, untracked, "Include untracked files in the stash");
                    crate::widgets::checkbox(ui, &pal, keep_index, "Keep staged changes in the working directory");
                    crate::widgets::checkbox(ui, &pal, staged, "Stash staged changes only");
                    ui.add_space(8.0);
                    if dialog_buttons(ui, &pal, "Stash", true, &mut close) || enter {
                        act = Some(Action::Stash { message: message.clone(), untracked: *untracked, keep_index: *keep_index, staged: *staged });
                    }
                }
                Dialog::Confirm { body, button, action, .. } => {
                    ui.label(body.as_str());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::widgets::button(ui, button, pal.hazard_bg, egui::Color32::WHITE, egui::vec2(90.0, 25.0)).clicked() {
                                act = Some(action.clone());
                            }
                            if crate::widgets::button(ui, "Cancel", pal.button_bg, pal.button_fg, egui::vec2(90.0, 25.0)).clicked() {
                                close = true;
                            }
                        });
                    });
                }
                Dialog::About => {
                    ui.label("A git client for reviewing commits, changes and stashes,");
                    ui.label("modelled on the layout and themes of a well-known merge tool.");
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("Built with Rust and egui. Uses the git command line.").color(pal.help_text));
                    ui.add_space(8.0);
                    if crate::widgets::button(ui, "Close", pal.button_bg, pal.button_fg, egui::vec2(90.0, 25.0)).clicked() {
                        close = true;
                    }
                }
            }
        });
        if resp.should_close() {
            close = true;
        }
        if let Some(a) = act {
            self.pending.push(a);
            close = true;
        }
        if !close {
            self.dialog = Some(d);
        }
    }
}

fn dialog_buttons(ui: &mut egui::Ui, pal: &Palette, ok_text: &str, enabled: bool, close: &mut bool) -> bool {
    let mut ok = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let bg = if enabled { pal.commit_button_bg } else { pal.button_bg };
            if crate::widgets::button(ui, ok_text, bg, pal.button_fg, egui::vec2(90.0, 25.0)).clicked() && enabled {
                ok = true;
            }
            if crate::widgets::button(ui, "Cancel", pal.button_bg, pal.button_fg, egui::vec2(90.0, 25.0)).clicked() {
                *close = true;
            }
        });
    });
    ok
}

fn fuzzy(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars();
    needle.chars().filter(|c| !c.is_whitespace()).all(|c| it.any(|h| h == c))
}

#[derive(Clone, Debug)]
pub enum PaletteItem {
    Act(Action),
    Commit,
    DiscardAll,
    StashDialog,
    ClearStashes,
    Mode(PaletteMode),
    CreateBranch,
    Head,
    WorkingDir,
    Search,
    Output,
    SideBar,
    Theme(ThemeMode),
    OpenRepo,
    Refresh,
    About,
    Branch(String),
    Remote(String),
    Stash(usize),
    GoCommit(String),
    GoStash(usize),
    FileHistory(String),
    Nav(Nav),
    ToggleWhitespace,
    ToggleSideBySide,
    ToggleWrap,
    Preferences,
}

#[derive(Clone, Debug)]
pub enum Nav {
    Parent(usize),
    Child,
}

/// Diff display settings (the Diffs preferences and toggles).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiffView {
    pub side_by_side: bool,
    /// Text Diff Style "Auto — select diff layout based on available width".
    pub auto_style: bool,
    pub ignore_ws: bool,
    pub wrap: bool,
    pub time_24h: bool,
    pub commit_date: bool,
    pub expand_untracked: bool,
    /// The Files tab shows a folder tree ("Tree") instead of flat paths ("Changes");
    /// remembered between runs.
    pub files_tree: bool,
    /// Markdown files show rendered (headings, lists, tables...) instead of their source.
    /// A new feature, off by default; each file can also be switched on its own.
    pub render_markdown: bool,
}

/// Hiding branches from the graph (hide_ref / show_ref /
/// hide_all_refs_except / show_all_refs / hide_all_commit_refs). Refs are full names; one
/// ending in "/" is a folder (refs/remotes/origin/renovate/).
#[derive(Clone, Debug, PartialEq)]
pub enum HideOp {
    Hide(Vec<String>),
    Show(Vec<String>),
    /// Hide every branch and remote branch except these (tags stay).
    OnlyShow(Vec<String>),
    ShowAll,
}

/// Which page of Preferences is showing.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum PrefSection {
    #[default]
    General,
    Diffs,
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn many_files_repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("merge-craft-tabs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sources")).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=T", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        let names = ["Blocks", "Controls", "DiffBlock", "Inspector", "RepoViewActions", "RepoViewInspector", "Theme", "NavigationTests", "StashTests", "InlineConfirmTests"];
        for n in names {
            std::fs::write(dir.join(format!("Sources/{n}.swift")), "one\ntwo\n").unwrap();
        }
        g(&["add", "-A"]);
        g(&["commit", "-qm", "init"]);
        for n in names {
            std::fs::write(dir.join(format!("Sources/{n}.swift")), "one changed\ntwo\n").unwrap();
        }
        dir
    }

    fn frame(ctx: &egui::Context, app: &mut MergeApp, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 1058.0))),
            events,
            ..Default::default()
        };
        // The same order as the app's frame: collect finished work, then draw.
        let mut out = ctx.run_ui(raw, |ui| {
            app.poll_background();
            app.draw(ui);
            app.run_pending();
        });
        out.textures_delta.clear();
    }

    /// A small mock repository: three commits touching two files.
    fn mock_repo(name: &str) -> (PathBuf, Repo) {
        let dir = std::env::temp_dir().join(format!("merge-craft-mock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "Ann"]);
        g(&["config", "user.email", "ann@x"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n").unwrap();
        std::fs::write(dir.join("b.txt"), "alpha\nbeta\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "first"]);
        // Commit 2 changes a.txt in two separate places, and b.txt.
        std::fs::write(dir.join("a.txt"), "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\nELEVEN\n12\n").unwrap();
        std::fs::write(dir.join("b.txt"), "alpha\nBETA\n").unwrap();
        g(&["commit", "-qam", "second"]);
        std::fs::write(dir.join("b.txt"), "alpha\nBETA\ngamma\n").unwrap();
        g(&["commit", "-qam", "third"]);
        let repo = Repo::open(&dir).unwrap();
        (dir, repo)
    }

    fn run(repo: &Repo, a: &Action) -> Result<String, String> {
        let (args, input) = a.args();
        let refs: Vec<&str> = args.iter().map(|x| x.as_str()).collect();
        repo.run_input(&refs, input.as_deref())
    }

    fn hash_of(repo: &Repo, rev: &str) -> String {
        repo.run(&["rev-parse", rev]).unwrap().trim().to_string()
    }

    #[test]
    fn revert_and_cherry_pick_hunk_from_a_commit() {
        let (dir, repo) = mock_repo("hunk");
        let second = hash_of(&repo, "HEAD~1");
        let files = repo.diff_with(&git::DiffKind::Commit(second.clone()), false, None);
        let a = files.iter().find(|f| f.path == "a.txt").unwrap();
        assert_eq!(a.hunks.len(), 2, "two separate changes make two hunks");
        // Revert Hunk: undo only the second hunk (ELEVEN) in the working directory.
        let patch = git::hunk_patch(a, &a.hunks[1], None, true);
        run(&repo, &Action::ApplyPatch { patch, cached: false, reverse: true, what: "revert hunk" }).unwrap();
        let text = std::fs::read_to_string(dir.join("a.txt")).unwrap();
        assert!(text.contains("\n11\n") && text.contains("TWO"), "only the second hunk is undone: {text}");
        // Nothing staged: reverting only touches the working directory.
        assert!(repo.diff_with(&git::DiffKind::Staged, false, None).is_empty());
        // Cherry Pick Hunk: apply it again.
        let patch = git::hunk_patch(a, &a.hunks[1], None, false);
        run(&repo, &Action::ApplyPatch { patch, cached: false, reverse: false, what: "cherry pick hunk" }).unwrap();
        assert!(repo.diff_with(&git::DiffKind::Unstaged, false, None).is_empty(), "cherry-picking the hunk back restores HEAD");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn revert_and_cherry_pick_file_from_a_commit() {
        let (dir, repo) = mock_repo("file");
        let second = hash_of(&repo, "HEAD~1");
        let patch = repo.commit_file_patch(&second, "a.txt");
        run(&repo, &Action::ApplyPatch { patch: patch.clone(), cached: false, reverse: true, what: "revert file" }).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n");
        // b.txt untouched by reverting a.txt.
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "alpha\nBETA\ngamma\n");
        run(&repo, &Action::ApplyPatch { patch, cached: false, reverse: false, what: "cherry pick file" }).unwrap();
        assert!(repo.diff_with(&git::DiffKind::Unstaged, false, None).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn commit_amend_and_no_verify() {
        let (dir, repo) = mock_repo("commit");
        std::fs::write(dir.join("c.txt"), "new\n").unwrap();
        run(&repo, &Action::StageFile("c.txt".into())).unwrap();
        run(&repo, &Action::Commit { message: "Add c".into(), amend: false, no_verify: false }).unwrap();
        assert_eq!(repo.run(&["log", "-1", "--format=%s"]).unwrap().trim(), "Add c");
        let count = |r: &Repo| r.run(&["rev-list", "--count", "HEAD"]).unwrap().trim().to_string();
        assert_eq!(count(&repo), "4");
        // Amend with no new message keeps "Add c" and adds no commit.
        std::fs::write(dir.join("c.txt"), "new\nmore\n").unwrap();
        run(&repo, &Action::StageFile("c.txt".into())).unwrap();
        run(&repo, &Action::Commit { message: String::new(), amend: true, no_verify: false }).unwrap();
        assert_eq!(repo.run(&["log", "-1", "--format=%s"]).unwrap().trim(), "Add c");
        assert_eq!(count(&repo), "4");
        assert!(repo.diff_with(&git::DiffKind::Staged, false, None).is_empty());
        // A failing pre-commit hook blocks a normal commit but not --no-verify.
        let hook = dir.join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(dir.join("d.txt"), "d\n").unwrap();
        run(&repo, &Action::StageFile("d.txt".into())).unwrap();
        assert!(run(&repo, &Action::Commit { message: "Add d".into(), amend: false, no_verify: false }).is_err());
        run(&repo, &Action::Commit { message: "Add d".into(), amend: false, no_verify: true }).unwrap();
        assert_eq!(repo.run(&["log", "-1", "--format=%s"]).unwrap().trim(), "Add d");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_search_and_navigation() {
        let (dir, repo) = mock_repo("history");
        let mut t = RepoTab::new(repo.clone());
        assert_eq!(t.commits.len(), 3);
        // file: search shows only commits touching b.txt... all three; a.txt: first two.
        t.search_open = true;
        t.search = "file:\"a.txt\"".into();
        t.update_search_cache();
        let rows: Vec<String> = t.visible_rows().iter().map(|&i| t.commits[i].summary.clone()).collect();
        assert_eq!(rows, vec!["second", "first"]);
        t.search = "message:thi".into();
        t.update_search_cache();
        assert_eq!(t.visible_rows().len(), 1);
        t.search = "author:ann sec".into();
        assert_eq!(t.visible_rows().iter().map(|&i| t.commits[i].summary.clone()).collect::<Vec<_>>(), vec!["second"]);
        assert_eq!(parse_query("author:sam file:\"src/a b.py\" fix"), vec![
            ("author".to_string(), "sam".to_string()),
            ("file".to_string(), "src/a b.py".to_string()),
            ("".to_string(), "fix".to_string()),
        ]);
        // Go to Parent / Child.
        let head = hash_of(&repo, "HEAD");
        let parent = hash_of(&repo, "HEAD~1");
        assert_eq!(t.children_of(&parent), vec![head.clone()]);
        assert_eq!(t.commits.iter().find(|c| c.hash == head).unwrap().parents, vec![parent]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn whitespace_and_entire_file() {
        let (dir, repo) = mock_repo("ws");
        // A whitespace-only change to b.txt and a real change to a.txt.
        std::fs::write(dir.join("b.txt"), "alpha  \nBETA\ngamma\n").unwrap();
        std::fs::write(dir.join("a.txt"), "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\nELEVEN\n12\n13\n").unwrap();
        let shown = repo.diff_with(&git::DiffKind::Unstaged, false, None);
        let hidden = repo.diff_with(&git::DiffKind::Unstaged, true, None);
        let hunks = |v: &Vec<git::FileDiff>, p: &str| v.iter().find(|f| f.path == p).map(|f| f.hunks.len()).unwrap_or(0);
        assert_eq!(hunks(&shown, "b.txt"), 1);
        assert_eq!(hunks(&hidden, "b.txt"), 0, "Hide Whitespace Changes drops the whitespace-only hunk");
        assert_eq!(hunks(&hidden, "a.txt"), 1);
        // Show entire file: every line of a.txt is in the diff.
        let full = repo.diff_with(&git::DiffKind::Unstaged, false, Some("a.txt"));
        let lines: usize = full[0].hunks.iter().map(|h| h.lines.iter().filter(|l| l.kind != git::LineKind::Removed).count()).sum();
        assert_eq!(lines, 13);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn long_history_repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("merge-craft-long-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=T", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        for n in 0..60 {
            std::fs::write(dir.join("f.txt"), format!("version {n}\n")).unwrap();
            g(&["add", "-A"]);
            g(&["commit", "-qm", &format!("change {n}")]);
        }
        dir
    }

    /// Changing the selected commit must not jump the list, must not wait for git on the
    /// drawing thread, and moving to the next commit should find it already loaded.
    #[test]
    fn changing_selection_is_smooth() {
        let dir = long_history_repo();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        for _ in 0..5 {
            frame(&ctx, &mut app, vec![]);
        }
        // Scroll the list down a little, so a jump would show.
        let over_list = egui::pos2(450.0, 600.0);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_list), wheel]);
        for _ in 0..40 {
            frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_list)]);
        }
        let before = app.tabs[0].list_offset;
        assert!(before > 100.0, "the list scrolled down ({before})");
        // Click a row in the middle of the visible list.
        let click = |pos: egui::Pos2| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ]
        };
        let old_sel = app.tabs[0].selection.clone();
        let t0 = std::time::Instant::now();
        frame(&ctx, &mut app, click(over_list));
        let click_frame = t0.elapsed();
        assert_ne!(app.tabs[0].selection, old_sel, "the click selected another commit");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_list)]);
        }
        assert!((app.tabs[0].list_offset - before).abs() < 0.5, "clicking must not scroll the list: {before} -> {}", app.tabs[0].list_offset);
        // The details arrive from the worker shortly after.
        let wanted = match &app.tabs[0].selection {
            Selection::Commit(h) => h.clone(),
            other => panic!("expected a commit, got {other:?}"),
        };
        let start = std::time::Instant::now();
        while app.tabs[0].details.as_ref().map(|d| d.hash != wanted).unwrap_or(true) {
            assert!(start.elapsed() < Duration::from_secs(10), "details never arrived");
            std::thread::sleep(Duration::from_millis(5));
            frame(&ctx, &mut app, vec![]);
        }
        eprintln!("click frame took {click_frame:?}");
        // Its neighbours were preloaded: moving to the next commit shows it at once.
        std::thread::sleep(Duration::from_millis(500));
        frame(&ctx, &mut app, vec![]);
        let next = {
            let t = &app.tabs[0];
            let i = t.commits.iter().position(|c| c.hash == wanted).unwrap();
            t.commits[i + 1].hash.clone()
        };
        app.tabs[0].select(Selection::Commit(next.clone()));
        assert!(app.tabs[0].want_key.is_none(), "the next commit came from the cache");
        assert_eq!(app.tabs[0].details.as_ref().unwrap().hash, next);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// ⌘, opens Preferences and Esc closes it; each theme choice applies its palette, and
    /// Auto follows the system appearance.
    #[test]
    fn preferences_and_theme_choice() {
        let (dir, _repo) = mock_repo("prefs");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        frame(&ctx, &mut app, vec![]);
        assert!(!app.prefs_open);
        let key = |k: egui::Key, m: egui::Modifiers| egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m };
        let open = |ctx: &egui::Context, app: &mut MergeApp| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 1058.0))),
                events: vec![key(egui::Key::Comma, egui::Modifiers::COMMAND)],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let c = ui.ctx().clone();
                app.shortcuts(&c);
            });
            out.textures_delta.clear();
        };
        open(&ctx, &mut app);
        assert!(app.prefs_open, "⌘, opens Preferences");
        let raw = egui::RawInput { events: vec![key(egui::Key::Escape, egui::Modifiers::NONE)], ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            let c = ui.ctx().clone();
            app.shortcuts(&c);
        });
        out.textures_delta.clear();
        assert!(!app.prefs_open, "Esc closes Preferences");

        app.set_theme(&ctx, ThemeMode::Dark);
        assert!(app.dark && app.pal.dark);
        assert_eq!(app.pal.header_bg, crate::theme::Palette::dark().header_bg);
        app.set_theme(&ctx, ThemeMode::Light);
        assert!(!app.dark && !app.pal.dark);
        // Auto: follow what the system reports.
        app.set_theme(&ctx, ThemeMode::Auto);
        let system_dark = ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(app.dark);
        assert_eq!(app.dark, system_dark);
        assert_eq!(ThemeMode::from_key("dark"), ThemeMode::Dark);
        assert_eq!(ThemeMode::from_key("light"), ThemeMode::Light);
        assert_eq!(ThemeMode::from_key("auto"), ThemeMode::Auto);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn frame_out(ctx: &egui::Context, app: &mut MergeApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 1058.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            app.poll_background();
            let c = ui.ctx().clone();
            app.shortcuts(&c);
            app.draw(ui);
            app.run_pending();
        });
        out.textures_delta.clear();
        out
    }

    /// Drag across diff lines selects their text, and ⌘C copies exactly those lines.
    #[test]
    fn select_and_copy_diff_lines() {
        let (dir, repo) = mock_repo("select");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        // Show only b.txt from the "third" commit: alpha / BETA / +gamma.
        let head = hash_of(&repo, "HEAD");
        app.tabs[0].select(Selection::Commit(head.clone()));
        let start = std::time::Instant::now();
        while app.tabs[0].details.as_ref().map(|d| d.hash != head).unwrap_or(true) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            frame_out(&ctx, &mut app, vec![]);
        }
        app.tabs[0].detail_file = Some(FileKey::of("commit", "b.txt"));
        for _ in 0..3 {
            frame_out(&ctx, &mut app, vec![]);
        }
        // Find the diff lines by where the text cursor shows.
        let x = 760.0;
        let mut rows = vec![];
        let mut y = 120.0;
        while y < 1000.0 {
            let out = frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(x, y))]);
            if out.platform_output.cursor_icon == egui::CursorIcon::Text {
                rows.push(y);
            }
            y += 3.0;
        }
        assert!(!rows.is_empty(), "diff lines show a text cursor");
        let first = rows[0] + 4.0;
        // b.txt in the third commit: "alpha", "BETA", "gamma" — three lines, 15 pt apart.
        let last = first + 2.0 * crate::view_detail::LINE_H_PUB;
        let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(678.0, first)), press(egui::pos2(678.0, first), true)]);
        for k in 1..=6 {
            let yy = first + (last + 4.0 - first) * k as f32 / 6.0;
            frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(900.0, yy))]);
        }
        frame_out(&ctx, &mut app, vec![press(egui::pos2(900.0, last + 4.0), false)]);
        let sel = app.tabs[0].text_sel.clone().expect("dragging made a selection");
        let (s, e) = sel.ordered();
        assert_eq!((s.line, e.line), (0, 2), "the selection covers the three lines");
        let text = app.tabs[0].selected_text().unwrap();
        assert_eq!(text, "alpha\nBETA\ngamma");
        // ⌘C (macOS sends it as a Copy event) puts it on the clipboard.
        let out = frame_out(&ctx, &mut app, vec![egui::Event::Copy]);
        let copied: Vec<String> = out.platform_output.commands.iter().filter_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        }).collect();
        assert_eq!(copied, vec!["alpha\nBETA\ngamma".to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Selecting must not move anything: every diff line stays at the same place and size,
    /// including a long line that wraps.
    #[test]
    fn selecting_does_not_move_the_diff() {
        let dir = std::env::temp_dir().join(format!("merge-craft-steady-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=T", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        let long = "let words = [".to_string() + &"one two three four five six ".repeat(14) + "];";
        std::fs::write(dir.join("w.txt"), format!("start\n{long}\nmiddle line here\n{long}\nend\n")).unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "wrapping lines"]);
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.view.wrap = true;
        let head = app.tabs[0].head_hash.clone().unwrap();
        app.tabs[0].select(Selection::Commit(head.clone()));
        let start = std::time::Instant::now();
        while app.tabs[0].details.as_ref().map(|d| d.hash != head).unwrap_or(true) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            frame_out(&ctx, &mut app, vec![]);
        }
        app.tabs[0].detail_file = Some(FileKey::of("commit", "w.txt"));
        for _ in 0..3 {
            frame_out(&ctx, &mut app, vec![]);
        }
        // Where the text cursor shows, at every 2 pt: a fingerprint of the line layout.
        let probe = |app: &mut MergeApp| -> Vec<bool> {
            let mut v = vec![];
            let mut y = 120.0;
            while y < 700.0 {
                let out = frame_out(&ctx, app, vec![egui::Event::PointerMoved(egui::pos2(760.0, y))]);
                v.push(out.platform_output.cursor_icon == egui::CursorIcon::Text);
                y += 2.0;
            }
            v
        };
        let before = probe(&mut app);
        let first_row = 120.0 + 2.0 * before.iter().position(|b| *b).expect("lines found") as f32 + 4.0;
        let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(700.0, first_row)), press(egui::pos2(700.0, first_row), true)]);
        // Drag down slowly through the wrapping lines, checking the layout at every step.
        for k in 1..=12 {
            let y = first_row + k as f32 * 12.0;
            frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(900.0, y))]);
        }
        frame_out(&ctx, &mut app, vec![press(egui::pos2(900.0, first_row + 144.0), false)]);
        let sel = app.tabs[0].text_sel.clone().expect("a selection was made");
        assert!(sel.anchor != sel.head);
        let after = probe(&mut app);
        assert_eq!(before, after, "selecting must not move or resize any diff line");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// ⌥⌘F opens the Files filter; typing narrows the Files list and the file tabs; × closes it.
    #[test]
    fn files_filter_narrows_the_files() {
        let (dir, repo) = mock_repo("filter");
        std::fs::write(dir.join("a.txt"), "changed a\n").unwrap();
        std::fs::write(dir.join("b.txt"), "changed b\n").unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(){}\n").unwrap();
        let _ = repo;
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].selection = Selection::WorkingDir;
        app.tabs[0].reload();
        app.tabs[0].load_selection();
        frame_out(&ctx, &mut app, vec![]);
        assert_eq!(app.tabs[0].visible_changed_files().len(), 3);
        let key = egui::Event::Key { key: egui::Key::F, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND | egui::Modifiers::ALT };
        frame_out(&ctx, &mut app, vec![key]);
        assert!(app.tabs[0].files_filter.open && app.tabs[0].files_tab, "⌥⌘F opens the Files tab with its filter");
        frame_out(&ctx, &mut app, vec![]);
        frame_out(&ctx, &mut app, vec![egui::Event::Text("b.t".into())]);
        assert_eq!(app.tabs[0].files_filter.text, "b.t", "typing goes into the filter");
        let names: Vec<String> = app.tabs[0].visible_changed_files().into_iter().map(|(_, _, p)| p).collect();
        assert_eq!(names, vec!["b.txt".to_string()]);
        // Two words: both must appear.
        app.tabs[0].files_filter.text = "src c".into();
        let names: Vec<String> = app.tabs[0].visible_changed_files().into_iter().map(|(_, _, p)| p).collect();
        assert_eq!(names, vec!["src/main.c".to_string()]);
        // Close with ×: everything is back.
        let x = egui::pos2(250.0 + 364.0 - 8.0 - 15.0, 30.0 + 32.0 + 39.0 + 31.0 + 6.0 + 15.0);
        let b = |pressed| egui::Event::PointerButton { pos: x, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(x), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        assert!(!app.tabs[0].files_filter.open, "× closes the filter");
        assert_eq!(app.tabs[0].visible_changed_files().len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Files tab switches between "Changes" (flat paths) and "Tree" (folders); a folder
    /// closes on click and a file inside opens in the details.
    #[test]
    fn files_tab_tree_mode() {
        let (dir, _repo) = mock_repo("tree");
        std::fs::create_dir_all(dir.join("src/util")).unwrap();
        std::fs::write(dir.join("src/util/x.rs"), "fn x() {}\n").unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.view.files_tree = false;
        app.view.expand_untracked = true;
        app.tabs[0].expand_untracked = true;
        app.tabs[0].selection = Selection::WorkingDir;
        app.tabs[0].files_tab = true;
        app.tabs[0].reload();
        app.tabs[0].load_selection();
        frame_out(&ctx, &mut app, vec![]);
        let click = |ctx: &egui::Context, app: &mut MergeApp, p: egui::Pos2| {
            let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            frame_out(ctx, app, vec![egui::Event::PointerMoved(p), b(true)]);
            frame_out(ctx, app, vec![b(false)]);
            frame_out(ctx, app, vec![]);
        };
        // The switch: centred at the bottom of the commit column (250..614), 8pt up from the
        // window's bottom edge (1058).
        let mid = 250.0 + 364.0 / 2.0;
        click(&ctx, &mut app, egui::pos2(mid + 48.0, 1058.0 - 18.0));
        assert!(app.view.files_tree, "clicking Tree turns on tree mode");
        let files: Vec<(String, String)> = app.tabs[0].visible_changed_files().into_iter().filter(|(k, _, _)| k.starts_with("untracked:")).map(|(k, _, p)| (k, p)).collect();
        assert_eq!(files.len(), 2, "{files:?}");
        let rows = crate::file_tree::rows(&files, &|_| false);
        assert!(matches!(&rows[0], crate::file_tree::Row::Dir { name, .. } if name == "src"));
        // Rows are 22pt from y 134: heading, src/, util/, x.rs (200..222), main.rs.
        click(&ctx, &mut app, egui::pos2(mid, 211.0));
        assert_eq!(app.tabs[0].detail_file.as_deref(), Some("untracked:src/util/x.rs"), "clicking a file in the tree opens it");
        // Close the "src" folder.
        click(&ctx, &mut app, egui::pos2(mid, 167.0));
        assert!(app.tabs[0].collapsed_sections.contains("tree:Untracked Files:src"), "clicking a folder closes it");
        click(&ctx, &mut app, egui::pos2(mid - 48.0, 1058.0 - 18.0));
        assert!(!app.view.files_tree, "clicking Changes goes back to the flat list");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A worktree opens in its own tab, which shows that checkout's branch, history and
    /// changes; Remove closes its tab.
    #[test]
    fn worktree_opens_in_its_own_tab() {
        let (dir, repo) = mock_repo("worktree");
        let wt = dir.with_file_name(format!("{}-feature", dir.file_name().unwrap().to_string_lossy()));
        let _ = std::fs::remove_dir_all(&wt);
        repo.run(&["worktree", "add", "-q", "-b", "feature", wt.to_str().unwrap()]).unwrap();
        // A commit and an uncommitted change that only the feature checkout has.
        let wrepo = Repo::open(&wt).unwrap();
        std::fs::write(wt.join("c.txt"), "new\n").unwrap();
        wrepo.run(&["add", "c.txt"]).unwrap();
        wrepo.run(&["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false", "commit", "-qm", "feature work"]).unwrap();
        std::fs::write(wt.join("a.txt"), "changed only in the feature checkout\n").unwrap();

        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        frame_out(&ctx, &mut app, vec![]);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].worktrees.len(), 2, "{:?}", app.tabs[0].worktrees);
        assert_eq!(app.tabs[0].worktrees[1].branch, "feature");
        // Double-click the second WORKTREES row. Side bar rows are 19pt from y 134: BRANCHES,
        // feature, main, REMOTES, TAGS, STASHES, SUBMODULES, WORKTREES, <main checkout>, <feature>.
        let p = egui::pos2(100.0, 134.0 + 9.0 * 19.0 + 9.5);
        let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(p), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        frame_out(&ctx, &mut app, vec![b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        frame_out(&ctx, &mut app, vec![]);
        assert_eq!(app.tabs.len(), 2, "double-clicking a worktree opens a tab");
        assert_eq!(app.active, 1, "and shows it");
        let t = &mut app.tabs[1];
        assert_eq!(t.repo.root, wrepo.root);
        assert_eq!(t.head_branch.as_deref(), Some("feature"), "the tab follows that checkout's branch");
        t.selection = Selection::WorkingDir;
        t.reload();
        t.load_selection();
        let changed: Vec<String> = t.visible_changed_files().into_iter().map(|(k, _, _)| k).collect();
        assert!(changed.contains(&"unstaged:a.txt".to_string()), "its own uncommitted changes: {changed:?}");
        assert!(t.commits.iter().any(|c| c.summary == "feature work"), "its own history");
        // The main checkout's tab doesn't see the feature checkout's change.
        let m = &mut app.tabs[0];
        m.selection = Selection::WorkingDir;
        m.reload();
        m.load_selection();
        assert!(m.visible_changed_files().is_empty(), "the main checkout is clean");
        assert_eq!(m.head_branch.as_deref(), Some("main"));
        // Opening it again doesn't make a second tab.
        app.open_repo(wt.clone());
        assert_eq!(app.tabs.len(), 2);
        // Put a.txt back so git agrees to remove it; Remove from the main tab closes its tab.
        app.active = 0;
        std::fs::write(wt.join("a.txt"), "1\nTWO\n3\n4\n5\n6\n7\n8\n9\n10\nELEVEN\n12\n").unwrap();
        app.run_action(Action::RemoveWorktree(wrepo.root.to_string_lossy().to_string()));
        assert_eq!(app.tabs.len(), 1, "removing the worktree closes its tab");
        assert!(!wt.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Markdown diffs know each line's role from the whole file, for uncommitted changes and
    /// for commits, and draw rendered when the file is switched to Rendered.
    #[test]
    fn markdown_renders_in_diffs() {
        let (dir, repo) = mock_repo("markdown");
        let mut doc = String::from("# Guide\n\nIntro text.\n\n```python\n");
        for i in 0..12 {
            doc.push_str(&format!("x{i} = {i}\n"));
        }
        doc.push_str("```\n\n| Name | Value |\n|------|------:|\n| a | 1 |\n| b | 2 |\n");
        std::fs::write(dir.join("guide.md"), &doc).unwrap();
        repo.run(&["add", "guide.md"]).unwrap();
        repo.run(&["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false", "commit", "-qm", "guide"]).unwrap();
        // Change a line deep inside the code block (its hunk starts inside it) and a table row.
        let changed = doc.replace("x11 = 11", "x11 = 99").replace("| b | 2 |", "| b | 3 |");
        std::fs::write(dir.join("guide.md"), &changed).unwrap();

        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].selection = Selection::WorkingDir;
        app.tabs[0].reload();
        app.tabs[0].load_selection();
        let f = app.tabs[0].unstaged.iter().find(|f| f.path == "guide.md").expect("guide.md changed").clone();
        let role = |f: &FileDiff, text: &str| -> crate::markdown::Block {
            let l = f.hunks.iter().flat_map(|h| h.lines.iter()).find(|l| l.text == text).unwrap_or_else(|| panic!("no line {text}"));
            let p = l.md.as_ref().expect("annotated");
            p.new.as_ref().or(p.old.as_ref()).unwrap().block.clone()
        };
        // The hunk starts at "x8 = 8": inside the code block, which opened outside the hunk.
        assert_eq!(f.hunks[0].lines[0].text, "x8 = 8");
        assert_eq!(role(&f, "x8 = 8"), crate::markdown::Block::Code("python".into()));
        assert_eq!(role(&f, "x11 = 99"), crate::markdown::Block::Code("python".into()));
        assert!(matches!(role(&f, "| b | 3 |"), crate::markdown::Block::TableRow { header: false, .. }));
        assert!(matches!(role(&f, "| b | 2 |"), crate::markdown::Block::TableRow { header: false, .. }), "the removed row reads as a row of the old table");

        // The same for the commit, once committed.
        repo.run(&["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false", "commit", "-qam", "change"]).unwrap();
        let head = repo.run(&["rev-parse", "HEAD"]).unwrap().trim().to_string();
        let files = load_diff_files(&repo, git::DiffKind::Commit(head), false, &HashSet::new());
        let cf = files.iter().find(|f| f.path == "guide.md").unwrap();
        assert_eq!(role(cf, "x11 = 99"), crate::markdown::Block::Code("python".into()));

        // Draw it rendered (inline and side by side) and as source: nothing breaks, and the
        // switch is per file.
        std::fs::write(dir.join("guide.md"), &doc).unwrap();
        app.tabs[0].reload();
        app.tabs[0].load_selection();
        app.view.render_markdown = false; // (the person's own saved setting may be on)
        assert!(!app.diff_opts().md_on("guide.md"), "off unless switched on");
        app.tabs[0].md_override.insert("guide.md".into(), true);
        assert!(app.diff_opts().md_on("guide.md"));
        for sbs in [false, true] {
            app.view.side_by_side = sbs;
            frame_out(&ctx, &mut app, vec![]);
            frame_out(&ctx, &mut app, vec![]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stash is a row of its own right above the commit it was made on; the arrow keys
    /// step onto it and show the stash.
    #[test]
    fn stash_rows_in_the_commit_list() {
        let (dir, repo) = mock_repo("stashrow");
        std::fs::write(dir.join("b.txt"), "stashed change\n").unwrap();
        repo.run(&["-c", "user.name=Ann", "-c", "user.email=ann@x", "stash", "push", "-m", "try it"]).unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        let t = &app.tabs[0];
        assert_eq!(t.stashes_in_list, 1);
        assert_eq!(t.commits[0].stash, Some(0), "the stash row comes first, above HEAD");
        assert!(t.commits[0].summary.ends_with("try it"));
        assert_eq!(Some(t.commits[1].hash.clone()), t.head_hash, "then the commit it was made on");
        assert!(t.graph[0].stash && t.graph[0].col > t.graph[1].col, "in its own lane, branching out");
        app.tabs[0].select(Selection::WorkingDir);
        frame_out(&ctx, &mut app, vec![]);
        let down = egui::Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![down.clone()]);
        assert_eq!(app.tabs[0].selection, Selection::Stash(0), "↓ from the working directory lands on the stash");
        frame_out(&ctx, &mut app, vec![down]);
        assert_eq!(app.tabs[0].selection, Selection::Commit(app.tabs[0].head_hash.clone().unwrap()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Hiding a branch folder leaves its commits out of the graph (HEAD's stay); showing all
    /// brings them back; hiding everything except one branch keeps that one.
    #[test]
    fn hidden_branches_leave_the_graph() {
        let (dir, repo) = mock_repo("hide");
        let g = |args: &[&str]| repo.run(&[&["-c", "user.name=Bot", "-c", "user.email=b@x", "-c", "commit.gpgsign=false"][..], args].concat()).unwrap();
        for i in 0..3 {
            g(&["checkout", "-q", "-b", &format!("renovate/dep-{i}"), "main"]);
            std::fs::write(dir.join(format!("d{i}.txt")), "x\n").unwrap();
            g(&["add", "-A"]);
            g(&["commit", "-qm", &format!("chore(deps): dep {i}")]);
        }
        g(&["checkout", "-q", "main"]);
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        let deps = |app: &MergeApp| app.tabs[0].commits.iter().filter(|c| c.summary.starts_with("chore(deps)")).count();
        assert_eq!(deps(&app), 3);
        app.hide_refs(HideOp::Hide(vec!["refs/heads/renovate/".into()]));
        assert_eq!(deps(&app), 0, "the renovate/ folder is hidden");
        assert!(app.tabs[0].commits.iter().any(|c| Some(&c.hash) == app.tabs[0].head_hash.as_ref()), "HEAD stays");
        app.hide_refs(HideOp::ShowAll);
        assert_eq!(deps(&app), 3);
        app.hide_refs(HideOp::OnlyShow(vec!["refs/heads/renovate/dep-1".into()]));
        let shown: Vec<String> = app.tabs[0].commits.iter().filter(|c| c.summary.starts_with("chore(deps)")).map(|c| c.summary.clone()).collect();
        assert_eq!(shown, vec!["chore(deps): dep 1".to_string()]);
        assert!(app.tabs[0].hidden_refs.contains("refs/heads/main"), "main is hidden too, but HEAD keeps its commits");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// ⌘-click a second commit: the two are compared. Diverged branches show what the newer
    /// changed since they split (like a merge request), or the direct difference; commits on
    /// one line show everything between them.
    #[test]
    fn compare_two_commits() {
        let (dir, repo) = mock_repo("compare");
        let g = |args: &[&str]| repo.run(&[&["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false"][..], args].concat()).unwrap();
        g(&["checkout", "-q", "-b", "feature"]);
        std::fs::write(dir.join("feature.txt"), "new feature\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "feature work"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(dir.join("main-only.txt"), "main moved on\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "main work"]);
        let feature = repo.run(&["rev-parse", "feature"]).unwrap().trim().to_string();
        let main = repo.run(&["rev-parse", "main"]).unwrap().trim().to_string();

        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].select(Selection::Commit(main.clone()));
        frame_out(&ctx, &mut app, vec![]);
        // ⌘-click the feature commit's row in the list.
        let rows = app.tabs[0].visible_rows();
        let vi = 1 + rows.iter().position(|&i| app.tabs[0].commits[i].hash == feature).unwrap();
        let p = egui::pos2(450.0, 132.0 + 51.0 * vi as f32 + 25.0);
        let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::COMMAND };
        frame_out(&ctx, &mut app, vec![egui::Event::ModifiersChanged(egui::Modifiers::COMMAND), egui::Event::PointerMoved(p), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        frame_out(&ctx, &mut app, vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
        let sel = app.tabs[0].selection.clone();
        let Selection::Range { from, to, direct } = sel.clone() else { panic!("⌘-click compares: {sel:?}") };
        assert!(!direct);
        // The one higher in the list is the newer (`to`).
        let pos = |h: &str| app.tabs[0].commits.iter().position(|c| c.hash == h).unwrap();
        let (older, newer) = if pos(&feature) > pos(&main) { (&feature, &main) } else { (&main, &feature) };
        assert_eq!((&from, &to), (older, newer), "the lower row is `from`");
        let newer_file = if newer == &main { "main-only.txt" } else { "feature.txt" };
        let load = |app: &MergeApp| run_load(&repo, &app.tabs[0].load_job().unwrap());
        let l = load(&app);
        let names: Vec<&str> = l.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, vec![newer_file], "since they split: only what the newer side did");
        let c = l.compare.unwrap();
        assert!(c.base.is_some() && c.ahead == 1 && c.behind == 1);
        // The direct difference also shows feature.txt going away.
        app.tabs[0].select(Selection::Range { from: from.clone(), to: to.clone(), direct: true });
        let l = load(&app);
        let mut names: Vec<String> = l.files.iter().map(|f| f.path.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["feature.txt".to_string(), "main-only.txt".to_string()]);
        // Two commits on one line: everything between them, no merge base involved.
        let first = repo.run(&["rev-list", "--max-parents=0", "HEAD"]).unwrap().trim().to_string();
        app.tabs[0].select(Selection::Commit(main.clone()));
        app.tabs[0].compare_with(&first);
        let Selection::Range { from, .. } = app.tabs[0].selection.clone() else { panic!() };
        assert_eq!(from, first);
        let l = load(&app);
        assert!(l.compare.unwrap().base.is_none());
        assert!(l.files.iter().any(|f| f.path == "main-only.txt") && l.files.iter().any(|f| f.path == "b.txt"));
        // Draw it.
        app.tabs[0].load_selection();
        for _ in 0..3 {
            frame_out(&ctx, &mut app, vec![]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The working directory compared with a commit: staged and unstaged changes and new
    /// files are all in the diff, and it follows the files as they change.
    #[test]
    fn compare_commit_with_working_directory() {
        let (dir, repo) = mock_repo("cmpwd");
        let first = repo.run(&["rev-list", "--max-parents=0", "HEAD"]).unwrap().trim().to_string();
        std::fs::write(dir.join("a.txt"), "unstaged change\n").unwrap();
        std::fs::write(dir.join("b.txt"), "staged change\n").unwrap();
        repo.run(&["add", "b.txt"]).unwrap();
        std::fs::write(dir.join("new.txt"), "brand new\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        // Working directory selected, ⌘-click the first commit.
        app.tabs[0].select(Selection::WorkingDir);
        app.tabs[0].compare_with(&first);
        assert_eq!(app.tabs[0].selection, Selection::Range { from: first.clone(), to: git::WORKTREE.into(), direct: false });
        let job = app.tabs[0].load_job().unwrap();
        let l = run_load(&repo, &job);
        let mut names: Vec<String> = l.files.iter().map(|f| f.path.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["a.txt", "b.txt", "new.txt"], "unstaged, staged and new files are all included");
        let a = l.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert!(a.hunks.iter().flat_map(|h| &h.lines).any(|x| x.text == "unstaged change"));
        assert_eq!(l.compare.as_ref().unwrap().to.hash, git::WORKTREE);
        // Changing a file gives the comparison a new key, so it's loaded again.
        std::fs::write(dir.join("a.txt"), "changed again\n").unwrap();
        app.tabs[0].reload();
        assert_ne!(app.tabs[0].load_job().unwrap().key, job.key);
        // From the menu: Compare with Working Directory (commit selected or not).
        app.tabs[0].select(Selection::Commit(first.clone()));
        app.tabs[0].compare_pair(git::WORKTREE.into(), first.clone());
        assert!(matches!(&app.tabs[0].selection, Selection::Range { to, .. } if to == git::WORKTREE));
        app.tabs[0].load_selection();
        for _ in 0..3 {
            frame_out(&ctx, &mut app, vec![]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Files list's "+N −M": counts for changed files, and new files counted even before
    /// their diff is opened.
    #[test]
    fn files_list_line_counts() {
        let (dir, _repo) = mock_repo("linecounts");
        // b.txt was "alpha\nBETA\ngamma\n": change one line, add two.
        std::fs::write(dir.join("b.txt"), "alpha\nBETA!\ngamma\none\ntwo\n").unwrap();
        std::fs::write(dir.join("new.txt"), "1\n2\n\n4").unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].expand_untracked = false;
        app.tabs[0].selection = Selection::WorkingDir;
        app.tabs[0].reload();
        let b = app.tabs[0].unstaged.iter().find(|f| f.path == "b.txt").unwrap();
        assert_eq!((b.added, b.removed), (3, 1));
        let n = app.tabs[0].untracked.iter().find(|f| f.path == "new.txt").unwrap();
        assert!(n.hunks.is_empty(), "not opened");
        assert_eq!(n.added, 4, "four lines, the last without a newline, one blank");
        app.tabs[0].files_tab = true;
        frame_out(&ctx, &mut app, vec![]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Repository tabs: dragging along the bar reorders them; dragging one out of the bar
    /// opens it in a window of its own and takes it out of this one.
    #[test]
    fn tabs_reorder_and_move_to_a_new_window() {
        let (d1, _r1) = mock_repo("tabs1");
        let (d2, _r2) = mock_repo("tabs2");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![d1.clone(), d2.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        frame_out(&ctx, &mut app, vec![]);
        let name = |app: &MergeApp, i: usize| app.tabs[i].repo.root.file_name().unwrap().to_string_lossy().to_string();
        let first = name(&app, 0);
        // Tab bar: y 30..62; the first tab starts at x 0.
        let drag = |ctx: &egui::Context, app: &mut MergeApp, from: egui::Pos2, path: &[egui::Pos2]| {
            frame_out(ctx, app, vec![egui::Event::PointerMoved(from), egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE }]);
            for p in path {
                frame_out(ctx, app, vec![egui::Event::PointerMoved(*p)]);
            }
            let end = *path.last().unwrap();
            frame_out(ctx, app, vec![egui::Event::PointerButton { pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE }]);
            frame_out(ctx, app, vec![]);
        };
        drag(&ctx, &mut app, egui::pos2(40.0, 46.0), &[egui::pos2(60.0, 46.0), egui::pos2(200.0, 46.0), egui::pos2(260.0, 46.0), egui::pos2(300.0, 46.0)]);
        assert_eq!(name(&app, 1), first, "dragged along the bar, the first tab is now second");
        assert!(app.window_requests.is_empty());
        // Drag the (now second) tab well below the bar and let go: a new window for it.
        let x2 = app.tabs.iter().take(1).map(|t| (widgets_text_w(&ctx, &t.repo.name()) + 74.0).clamp(90.0, 240.0)).sum::<f32>() + 30.0;
        drag(&ctx, &mut app, egui::pos2(x2, 46.0), &[egui::pos2(x2 + 10.0, 80.0), egui::pos2(x2 + 20.0, 300.0), egui::pos2(x2 + 30.0, 400.0)]);
        let [crate::windows::WindowRequest::Open { repos, at }] = app.window_requests.as_slice() else { panic!("dropping outside the bar asks for a new window: {:?}", app.window_requests) };
        assert_eq!(repos, &vec![app_root_of(&d1)]);
        assert!(at.is_none(), "a headless test has no window position");
        assert_eq!(app.tabs.len(), 1, "and the tab leaves this window");
        let _ = std::fs::remove_dir_all(d1);
        let _ = std::fs::remove_dir_all(d2);
    }

    fn widgets_text_w(ctx: &egui::Context, s: &str) -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap(s.to_string(), crate::theme::ui_font(), egui::Color32::WHITE).size().x)
    }

    fn app_root_of(p: &std::path::Path) -> PathBuf {
        Repo::open(p).map(|r| r.root).unwrap_or_else(|| p.to_path_buf())
    }

    /// The window's edges show the resize cursor (the diff's text cursor would hide it), and
    /// the dividers between the panes still do.
    #[test]
    fn resize_cursors_at_edges() {
        let (dir, _r) = mock_repo("resizecursor");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        frame_out(&ctx, &mut app, vec![]);
        let mut cursor_at = |x: f32, y: f32| {
            let p = egui::pos2(x, y);
            frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(p)]);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 1058.0))), events: vec![egui::Event::PointerMoved(p)], ..Default::default() }, |ui| app.frame(ui));
            out.textures_delta.clear();
            out.platform_output.cursor_icon
        };
        assert_eq!(cursor_at(1439.0, 600.0), egui::CursorIcon::ResizeEast, "right edge of the window, over the diff");
        assert_eq!(cursor_at(1439.0, 1057.0), egui::CursorIcon::ResizeSouthEast);
        assert_eq!(cursor_at(700.0, 1057.0), egui::CursorIcon::ResizeSouth);
        assert_eq!(cursor_at(1.0, 600.0), egui::CursorIcon::ResizeWest);
        assert_eq!(cursor_at(250.0, 600.0), egui::CursorIcon::ResizeHorizontal, "the side bar's divider");
        assert_eq!(cursor_at(612.0, 600.0), egui::CursorIcon::ResizeHorizontal, "the commit list's divider");
        assert_ne!(cursor_at(1000.0, 600.0), egui::CursorIcon::ResizeEast, "away from the edges, nothing changes");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// "Compare with Branch": a commit, or the uncommitted changes, against a branch such as
    /// main — what they change since they split from it, like a merge request into it.
    #[test]
    fn compare_with_a_branch() {
        let (dir, repo) = mock_repo("cmpbranch");
        let g = |args: &[&str]| repo.run(&[&["-c", "user.name=Ann", "-c", "user.email=ann@x", "-c", "commit.gpgsign=false"][..], args].concat()).unwrap();
        g(&["checkout", "-q", "-b", "feature"]);
        std::fs::write(dir.join("feature.txt"), "feature work\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "feature work"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(dir.join("main-only.txt"), "main moved on\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "main work"]);
        g(&["checkout", "-q", "feature"]);
        std::fs::write(dir.join("a.txt"), "not committed yet\n").unwrap();
        let feature = repo.run(&["rev-parse", "feature"]).unwrap().trim().to_string();
        let main = repo.run(&["rev-parse", "main"]).unwrap().trim().to_string();

        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        let t = &mut app.tabs[0];
        let (local, _) = t.compare_candidates();
        assert_eq!(local[0], "main", "main comes first in the list");
        // The feature commit against main: only what feature did, whatever the dates.
        t.compare_with_ref("main", feature.clone());
        assert_eq!(t.selection, Selection::Range { from: main.clone(), to: feature.clone(), direct: false });
        let names = |l: &Loaded| { let mut v: Vec<String> = l.files.iter().map(|f| f.path.clone()).collect(); v.sort(); v };
        assert_eq!(names(&run_load(&repo, &t.load_job().unwrap())), vec!["feature.txt"]);
        // The uncommitted changes against main: feature's commit plus what isn't committed.
        t.compare_with_ref("main", git::WORKTREE.into());
        assert!(matches!(&t.selection, Selection::Range { from, to, .. } if from == &main && to == git::WORKTREE));
        assert_eq!(names(&run_load(&repo, &t.load_job().unwrap())), vec!["a.txt", "feature.txt"], "main's own later work isn't shown");
        // A remote-style name that doesn't exist does nothing.
        t.compare_with_ref("origin/nope", feature.clone());
        assert!(matches!(&t.selection, Selection::Range { to, .. } if to == git::WORKTREE));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Staging (or unstaging) the file on show keeps it on show, now in its new section.
    #[test]
    fn staging_keeps_the_file_on_show() {
        let (dir, _repo) = mock_repo("followfile");
        std::fs::write(dir.join("b.txt"), "alpha\nBETA\ngamma\nmore\n").unwrap();
        std::fs::write(dir.join("new.txt"), "brand new\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].select(Selection::WorkingDir);
        app.tabs[0].reload();
        let shown = |app: &MergeApp| app.tabs[0].detail_file.clone();
        let act = |ctx: &egui::Context, app: &mut MergeApp, a: Action| {
            app.pending.push(a);
            frame_out(ctx, app, vec![]);
            frame_out(ctx, app, vec![]);
        };
        app.tabs[0].detail_file = Some("unstaged:b.txt".into());
        frame_out(&ctx, &mut app, vec![]);
        act(&ctx, &mut app, Action::StageFile("b.txt".into()));
        assert_eq!(shown(&app).as_deref(), Some("staged:b.txt"), "staged: still on show, as the staged copy");
        act(&ctx, &mut app, Action::UnstageFile("b.txt".into()));
        assert_eq!(shown(&app).as_deref(), Some("unstaged:b.txt"), "unstaged again: back to the unstaged copy");
        app.tabs[0].detail_file = Some("untracked:new.txt".into());
        frame_out(&ctx, &mut app, vec![]);
        act(&ctx, &mut app, Action::StageFile("new.txt".into()));
        assert_eq!(shown(&app).as_deref(), Some("staged:new.txt"), "a new file, once staged");
        app.tabs[0].detail_file = Some("unstaged:b.txt".into());
        frame_out(&ctx, &mut app, vec![]);
        act(&ctx, &mut app, Action::DiscardFile("b.txt".into()));
        assert_eq!(shown(&app), None, "discarded: nothing left to show");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Locations filter: the magnifier opens it, and the side bar then shows only the
    /// branches, tags and worktrees whose names match.
    #[test]
    fn locations_filter() {
        let (dir, repo) = mock_repo("locfilter");
        for b in ["feature/login", "feature/search", "fix/typo"] {
            repo.run(&["branch", b]).unwrap();
        }
        repo.run(&["tag", "v1.0"]).unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        frame_out(&ctx, &mut app, vec![]);
        // The magnifier: right end of the "Locations" header (side bar 0..250, header y 101..132).
        let icon = egui::pos2(250.0 - 20.0, 30.0 + 32.0 + 39.0 + 15.5);
        let b = |pressed| egui::Event::PointerButton { pos: icon, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(icon), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        assert!(app.tabs[0].locations_filter.open, "the magnifier opens the filter");
        frame_out(&ctx, &mut app, vec![]);
        frame_out(&ctx, &mut app, vec![egui::Event::Text("feat".into())]);
        assert_eq!(app.tabs[0].locations_filter.text, "feat", "typing goes into the filter");
        let f = &app.tabs[0].locations_filter;
        let shown: Vec<&str> = app.tabs[0].branches.iter().filter(|b| f.matches(&b.name)).map(|b| b.name.as_str()).collect();
        assert_eq!(shown, vec!["feature/login", "feature/search"]);
        assert!(!f.matches("v1.0") && !f.matches("main"));
        // Words must all appear, in any case.
        app.tabs[0].locations_filter.text = "SEARCH feat".into();
        assert!(app.tabs[0].locations_filter.matches("feature/search") && !app.tabs[0].locations_filter.matches("feature/login"));
        frame_out(&ctx, &mut app, vec![]);
        // Clicking the magnifier again closes it and shows everything.
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(icon), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        assert!(!app.tabs[0].locations_filter.open && app.tabs[0].locations_filter.matches("main"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A benchmark, not run by default (`cargo test --release time_untracked_open -- --ignored
    /// --nocapture`): how long opening a long new file takes, against a tracked one.
    #[test]
    #[ignore]
    fn time_untracked_open() {
        let (dir, _repo) = mock_repo("timeuntracked");
        let big: String = (0..3000).map(|i| format!("fn f{i}(x: u32) -> u32 {{ x * {i} + 1 }} // line {i}\n")).collect();
        std::fs::write(dir.join("new.rs"), &big).unwrap();
        for i in 0..20 {
            std::fs::write(dir.join(format!("other{i}.txt")), "a\nb\nc\n").unwrap();
        }
        std::fs::write(dir.join("b.txt"), "alpha\nBETA2\ngamma\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].select(Selection::WorkingDir);
        app.tabs[0].reload();
        frame_out(&ctx, &mut app, vec![]);
        let open = |app: &mut MergeApp, key: &str| {
            app.tabs[0].detail_file = None;
            frame_out(&ctx, app, vec![]);
            let t = Instant::now();
            app.tabs[0].detail_file = Some(key.into());
            frame_out(&ctx, app, vec![]);
            t.elapsed()
        };
        let tracked = open(&mut app, "unstaged:b.txt");
        let first = open(&mut app, "untracked:new.rs");
        let t = Instant::now();
        while app.tabs[0].untracked.iter().find(|f| f.path == "new.rs").is_some_and(|f| f.hunks[0].lines[0].hl.is_none()) {
            std::thread::sleep(Duration::from_millis(2));
            frame_out(&ctx, &mut app, vec![]);
        }
        let coloured = t.elapsed();
        let again = open(&mut app, "untracked:new.rs");
        let t = Instant::now();
        app.tabs[0].reload_working();
        let reload = t.elapsed();
        eprintln!("TIMING tracked open {tracked:?} | new file open {first:?} (colours {coloured:?} later) | reopen {again:?} | reload_working {reload:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A new file's diff, built without git, is the one git makes: lines, numbers, counts, the
    /// missing final newline, an empty file and a binary one.
    #[test]
    fn new_file_diff_matches_git() {
        let (dir, repo) = mock_repo("untrackeddiff");
        let cases: [(&str, &[u8]); 4] = [("plain.txt", b"one\ntwo\n\tthree\n"), ("nonl.txt", b"first\nlast"), ("empty.txt", b""), ("bin.dat", b"PK\x00\x01binary")];
        for (name, bytes) in cases {
            std::fs::write(dir.join(name), bytes).unwrap();
            let ours = repo.diff_untracked(name).unwrap();
            let out = std::process::Command::new("git").arg("-C").arg(&dir).args(["diff", "--no-ext-diff", "--no-color", "--no-index", "--", "/dev/null", name]).output().unwrap();
            let theirs = git::parse_diff(&String::from_utf8_lossy(&out.stdout)).into_iter().next();
            let lines = |d: &FileDiff| d.hunks.iter().flat_map(|h| h.lines.iter().map(|l| (format!("{:?}", l.kind), l.text.clone(), l.new_no))).collect::<Vec<_>>();
            match theirs {
                Some(t) => {
                    assert_eq!((ours.added, ours.removed, ours.binary), (t.added, t.removed, t.binary), "{name}");
                    assert_eq!(lines(&ours), lines(&t), "{name}");
                }
                None => assert!(ours.hunks.is_empty() && ours.added == 0, "{name}: git shows nothing for it"),
            }
            assert_eq!(ours.status, git::FileStatus::Untracked);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Rendered Markdown can be selected and copied like source: dragging across the rendered
    /// rows copies the text as shown (no `**` or backticks, table cells split by tabs).
    #[test]
    fn select_and_copy_rendered_markdown() {
        let (dir, repo) = mock_repo("mdselect");
        std::fs::write(dir.join("guide.md"), "old\n").unwrap();
        repo.run(&["add", "guide.md"]).unwrap();
        repo.run(&["-c", "user.name=A", "-c", "user.email=a@x", "-c", "commit.gpgsign=false", "commit", "-qm", "guide"]).unwrap();
        std::fs::write(dir.join("guide.md"), "# Weather Guide\n\nReadings use **degrees** and `wind`.\n\n| Sensor | Pin |\n|---|---|\n| Wind | 6 |\n").unwrap();
        repo.run(&["-c", "user.name=A", "-c", "user.email=a@x", "-c", "commit.gpgsign=false", "commit", "-qam", "write the guide"]).unwrap();
        let head = hash_of(&repo, "HEAD");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.view.render_markdown = true;
        app.view.wrap = false;
        // Show only guide.md from that commit.
        app.tabs[0].select(Selection::Commit(head.clone()));
        let start = Instant::now();
        while app.tabs[0].details.as_ref().is_none_or(|d| d.hash != head) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            frame_out(&ctx, &mut app, vec![]);
        }
        app.tabs[0].detail_file = Some(FileKey::of("commit", "guide.md"));
        for _ in 0..3 {
            frame_out(&ctx, &mut app, vec![]);
        }
        // Find the rendered rows: the text cursor shows over them.
        let x = 1000.0;
        let text_ys: Vec<f32> = (0..250)
            .map(|k| 140.0 + k as f32 * 3.0)
            .filter(|&y| frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(egui::pos2(x, y))]).platform_output.cursor_icon == egui::CursorIcon::Text)
            .collect();
        assert!(text_ys.len() > 20, "the rendered rows are on screen: {text_ys:?}");
        let (top, bottom) = (text_ys[0] + 1.0, *text_ys.last().unwrap() - 1.0);
        let press = |p: egui::Pos2, pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let (from, to) = (egui::pos2(880.0, top), egui::pos2(1430.0, bottom));
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(from), press(from, true)]);
        for k in 1..=10 {
            let p = from + (to - from) * (k as f32 / 10.0);
            frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(p)]);
        }
        frame_out(&ctx, &mut app, vec![press(to, false)]);
        let sel = app.tabs[0].text_sel.clone().expect("dragging selects");
        assert!(sel.rendered, "the selection is on the rendered text");
        let copied = app.tabs[0].selected_text().expect("something is selected");
        for shown in ["Weather Guide", "Readings use degrees and wind.", "Sensor\tPin", "Wind\t6"] {
            assert!(copied.contains(shown), "{shown:?} in {copied:?}");
        }
        assert!(!copied.contains("**") && !copied.contains('`') && !copied.contains('#') && !copied.contains('|'), "no Markdown marks: {copied:?}");
        // ⌘C copies it (the same path as the menu's Copy).
        let out = frame_out(&ctx, &mut app, vec![egui::Event::Copy]);
        let clip = out.platform_output.commands.iter().find_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.clone()) } else { None });
        assert_eq!(clip.as_deref(), Some(copied.as_str()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Files tab's magnifier reacts to the pointer (hover) and toggles the filter on click.
    #[test]
    fn files_filter_button_hovers_and_clicks() {
        let (dir, _repo) = mock_repo("filterbtn");
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        app.tabs[0].files_tab = false;
        frame_out(&ctx, &mut app, vec![]);
        // The magnifier: right end of the Files tab (commit column 250..614), tab row y 101..132.
        let icon = egui::pos2(250.0 + 364.0 - 20.0, 30.0 + 32.0 + 39.0 + 15.5);
        // With the Commits tab open there's no magnifier: the pointer is just over the tab.
        let out = frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(icon)]);
        assert_ne!(out.platform_output.cursor_icon, egui::CursorIcon::PointingHand, "no magnifier while Commits is open");
        app.tabs[0].files_tab = true;
        frame_out(&ctx, &mut app, vec![]);
        let out = frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(icon)]);
        assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::PointingHand, "the magnifier gets the hover");
        let b = |pressed| egui::Event::PointerButton { pos: icon, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame_out(&ctx, &mut app, vec![b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        assert!(app.tabs[0].files_filter.open && app.tabs[0].files_tab, "clicking it opens the filter on the Files tab");
        frame_out(&ctx, &mut app, vec![egui::Event::PointerMoved(icon), b(true)]);
        frame_out(&ctx, &mut app, vec![b(false)]);
        assert!(!app.tabs[0].files_filter.open, "clicking again closes it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// In an unstaged hunk, the changed lines inside the text selection are what
    /// "Stage Lines" stages.
    #[test]
    fn text_selection_drives_stage_lines() {
        let (dir, repo) = mock_repo("selstage");
        std::fs::write(dir.join("b.txt"), "alpha\nBETA\ngamma\ndelta\nepsilon\n").unwrap();
        let mut t = RepoTab::new(repo);
        t.reload_working();
        let key = FileKey::of("unstaged", "b.txt");
        let f = t.file_by_key(&key).unwrap();
        let lines: Vec<(usize, String)> = f.hunks[0].lines.iter().enumerate().map(|(i, l)| (i, l.text.clone())).collect();
        let idx = |s: &str| lines.iter().find(|(_, t)| t == s).unwrap().0;
        // Select from the middle of "gamma" to the start of "epsilon".
        t.text_sel = Some(TextSel {
            key: key.clone(),
            side: 2,
            anchor: SelPos { hunk: 0, line: idx("gamma"), byte: 2 },
            head: SelPos { hunk: 0, line: idx("epsilon"), byte: 3 },
            rendered: false,
        });
        t.sync_line_sel_from_text();
        let (_, _, chosen) = t.line_sel.clone().unwrap();
        assert_eq!(chosen, vec![idx("delta"), idx("epsilon")], "only the added lines inside the selection");
        assert_eq!(t.selected_text().unwrap(), "mma\ndelta\neps");
        // Stage them: the index gets delta and epsilon.
        let fd = t.file_by_key(&key).unwrap().clone();
        let patch = git::hunk_patch(&fd, &fd.hunks[0], Some(&chosen), false);
        t.repo.run_input(&["apply", "--cached", "--recount", "--unidiff-zero", "-"], Some(&patch)).unwrap();
        let staged = t.repo.run(&["diff", "--cached"]).unwrap();
        assert!(staged.contains("+delta") && staged.contains("+epsilon"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The details tab row must move when the person scrolls over it (sideways swipe or wheel).
    #[test]
    fn file_tab_row_scrolls() {
        let dir = many_files_repo();
        let ctx = egui::Context::default();
        let mut app = MergeApp::with_ctx(&ctx, vec![dir.clone()], Some(false), Some(std::env::temp_dir().join("unused.png")));
        {
            let t = &mut app.tabs[0];
            t.selection = Selection::WorkingDir;
            t.files_tab = true;
            t.load_selection();
        }
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.tabs[0].detail_tab_scroll, 0.0);
        // Pointer over the tab row (details panel starts after the 250 + 364 pt columns;
        // the row sits under the 30 + 32 + 39 pt title, tabs and toolbar).
        let over_row = egui::pos2(900.0, 116.0);
        let wheel = |dx: f32, dy: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(dx, dy),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_row), wheel(-120.0, 0.0)]);
        for _ in 0..30 {
            frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_row)]);
        }
        let after_swipe = app.tabs[0].detail_tab_scroll;
        assert!(after_swipe > 50.0, "a sideways swipe should move the tabs, moved {after_swipe}");
        // A plain vertical wheel moves them too.
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_row), wheel(0.0, -120.0)]);
        for _ in 0..30 {
            frame(&ctx, &mut app, vec![egui::Event::PointerMoved(over_row)]);
        }
        assert!(app.tabs[0].detail_tab_scroll > after_swipe, "the mouse wheel should move the tabs further");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Split a search into (field, value) pairs: `author:sam "two words" file:"src/a b.py"`.
/// Words without a field get the field "".
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut chars = q.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut word = String::new();
        let mut field = String::new();
        let mut in_quotes = false;
        while let Some(&c) = chars.peek() {
            if c == '"' {
                in_quotes = !in_quotes;
                chars.next();
                continue;
            }
            if c.is_whitespace() && !in_quotes {
                break;
            }
            if c == ':' && !in_quotes && field.is_empty() && !word.is_empty() && word.chars().all(|x| x.is_ascii_alphabetic()) {
                field = word.to_lowercase();
                word.clear();
                chars.next();
                continue;
            }
            word.push(c);
            chars.next();
        }
        if !word.is_empty() || !field.is_empty() {
            out.push((field, word));
        }
    }
    out
}

/// One commit's (or stash's) details and diff, as shown in the details panel.
/// What a comparison of two commits shows above its files.
#[derive(Clone, Debug)]
pub struct Compare {
    pub from: CommitDetails,
    pub to: CommitDetails,
    /// The merge base the diff starts from, when it isn't `from` itself (the two diverged).
    pub base: Option<String>,
    /// Commits on `to` since the base, and on `from` since the base.
    pub ahead: usize,
    pub behind: usize,
}

pub struct Loaded {
    pub compare: Option<Compare>,
    pub details: Option<CommitDetails>,
    pub dates: (String, String),
    pub files: Vec<FileDiff>,
}

pub struct LoadJob {
    key: String,
    sel: Selection,
    stash_hash: Option<String>,
    ignore_ws: bool,
    full: HashSet<String>,
}

static REPAINT: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// Remember the window's context so worker threads can ask for a redraw when done.
pub fn set_repaint_context(ctx: &egui::Context) {
    let _ = REPAINT.set(ctx.clone());
}

fn load_diff_files(repo: &Repo, kind: git::DiffKind, ws: bool, full: &HashSet<String>) -> Vec<FileDiff> {
    let mut files = repo.diff_with(&kind, ws, None);
    for f in files.iter_mut() {
        if full.contains(&FileKey::of("commit", &f.path)) {
            if let Some(whole) = repo.diff_with(&kind, ws, Some(&f.path)).into_iter().find(|x| x.path == f.path) {
                *f = whole;
            }
        }
    }
    // Colour the code here, on the loader thread, so the window never waits for it.
    crate::highlight::highlight_files(&mut files);
    repo.annotate_markdown(&kind, &mut files);
    files
}

fn run_load(repo: &Repo, job: &LoadJob) -> Loaded {
    let (hash, kind) = match &job.sel {
        Selection::Commit(h) => (h.clone(), git::DiffKind::Commit(h.clone())),
        Selection::Stash(i) => (job.stash_hash.clone().unwrap_or_default(), git::DiffKind::Stash(*i)),
        Selection::WorkingDir => return Loaded { compare: None, details: None, dates: Default::default(), files: vec![] },
        Selection::Range { from, to, direct } if to == git::WORKTREE => {
            // A commit against the working directory: HEAD plus everything not committed yet,
            // staged or not, and new (untracked) files.
            let merge_base = repo.merge_base(from, "HEAD");
            let base = match &merge_base {
                Some(b) if !*direct && b != from => b.clone(),
                _ => from.clone(),
            };
            let from_d = repo.commit_details(from);
            let mut files = load_diff_files(repo, git::DiffKind::Range(base.clone(), to.clone()), job.ignore_ws, &job.full);
            for p in repo.status().untracked.iter().take(200) {
                if let Some(d) = repo.diff_untracked(p) {
                    files.push(d);
                }
            }
            let status = repo.status();
            let now = git::now();
            let ident = repo.run(&["config", "user.name"]).unwrap_or_default().trim().to_string();
            let staged = status.staged.len();
            let unstaged = status.unstaged.len() + status.untracked.len();
            let to_d = CommitDetails {
                hash: git::WORKTREE.to_string(),
                tree: String::new(),
                parents: repo.head_hash().into_iter().collect(),
                author: ident.clone(),
                author_email: String::new(),
                author_time: now,
                committer: ident,
                committer_email: String::new(),
                committer_time: now,
                message: format!("Working directory: HEAD with {staged} staged and {unstaged} unstaged file{}", if unstaged == 1 { "" } else { "s" }),
            };
            let dates = (git::detail_date(now), git::detail_date(now));
            let compare = from_d.map(|f| {
                let mb = merge_base.clone().unwrap_or_else(|| from.clone());
                Compare {
                    from: f,
                    to: to_d.clone(),
                    base: (mb != *from).then_some(mb.clone()),
                    ahead: repo.count_between(&mb, "HEAD"),
                    behind: repo.count_between(&mb, from),
                }
            });
            return Loaded { compare, details: Some(to_d), dates, files };
        }
        Selection::Range { from, to, direct } => {
            let merge_base = repo.merge_base(from, to);
            // Diverged (the older isn't an ancestor of the newer): start from where they split.
            let base = match &merge_base {
                Some(b) if !*direct && b != from => b.clone(),
                _ => from.clone(),
            };
            let to_d = repo.commit_details(to);
            let from_d = repo.commit_details(from);
            let dates = to_d.as_ref().map(|d| (git::detail_date(d.author_time), git::detail_date(d.committer_time))).unwrap_or_default();
            let files = load_diff_files(repo, git::DiffKind::Range(base.clone(), to.clone()), job.ignore_ws, &job.full);
            let compare = match (from_d, to_d.clone()) {
                (Some(f), Some(t)) => {
                    let mb = merge_base.clone().unwrap_or_else(|| from.clone());
                    Some(Compare {
                        from: f,
                        to: t,
                        base: (mb != *from).then_some(mb.clone()),
                        ahead: repo.count_between(&mb, to),
                        behind: repo.count_between(&mb, from),
                        })
                }
                _ => None,
            };
            return Loaded { compare, details: to_d, dates, files };
        }
    };
    let details = repo.commit_details(&hash);
    let dates = details.as_ref().map(|d| (git::detail_date(d.author_time), git::detail_date(d.committer_time))).unwrap_or_default();
    let files = load_diff_files(repo, kind, job.ignore_ws, &job.full);
    Loaded { compare: None, details, dates, files }
}

/// A worker thread per repository tab. It always does the newest request first, so
/// holding an arrow key doesn't queue up a backlog in front of the commit you stop on.
fn spawn_loader(repo: Repo) -> (Sender<LoadJob>, Receiver<(String, Arc<Loaded>)>) {
    let (job_tx, job_rx) = channel::<LoadJob>();
    let (res_tx, res_rx) = channel();
    std::thread::spawn(move || {
        while let Ok(first) = job_rx.recv() {
            let mut jobs = vec![first];
            while let Ok(j) = job_rx.try_recv() {
                jobs.push(j);
            }
            let mut done = HashSet::new();
            for job in jobs.into_iter().rev() {
                if !done.insert(job.key.clone()) {
                    continue;
                }
                let loaded = run_load(&repo, &job);
                if res_tx.send((job.key, Arc::new(loaded))).is_err() {
                    return;
                }
                if let Some(ctx) = REPAINT.get() {
                    ctx.request_repaint();
                }
            }
        }
    });
    (job_tx, res_rx)
}

/// A position in a diff: hunk, line within the hunk, byte within the line's text
/// (`usize::MAX` = past the end, taking the line break).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SelPos {
    pub hunk: usize,
    pub line: usize,
    pub byte: usize,
}

/// Text selected in one file's diff. `side`: 0 = left (old) column of a side-by-side
/// diff, 1 = right (new) column, 2 = inline.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSel {
    pub key: String,
    pub side: u8,
    pub anchor: SelPos,
    pub head: SelPos,
    /// Made on rendered Markdown: `byte`s count in each line's shown text
    /// (`md_view::row_text`), and that's what's copied.
    pub rendered: bool,
}

impl TextSel {
    pub fn ordered(&self) -> (SelPos, SelPos) {
        if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    /// Whether a line of this kind is on the selected side.
    pub fn side_shows(&self, kind: &git::LineKind) -> bool {
        match self.side {
            0 => *kind != git::LineKind::Added,
            1 => *kind != git::LineKind::Removed,
            _ => true,
        }
    }
}

/// The part of line (hunk, line) inside the ordered selection s..e, as a byte range
/// (`to` may be usize::MAX for "to the end, with the line break").
pub fn sel_range_on(s: SelPos, e: SelPos, hunk: usize, line: usize) -> Option<(usize, usize)> {
    let here = (hunk, line);
    if here < (s.hunk, s.line) || here > (e.hunk, e.line) {
        return None;
    }
    let from = if here == (s.hunk, s.line) { s.byte } else { 0 };
    let to = if here == (e.hunk, e.line) { e.byte } else { usize::MAX };
    Some((from, to))
}

pub fn clamp_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}
