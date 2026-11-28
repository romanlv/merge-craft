//! Reads and changes a repository by running the `git` command line.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub author_email: String,
    pub author_time: i64,
    pub committer_time: i64,
    pub refs: Vec<RefLabel>,
    pub summary: String,
    /// A stash shown in the commit list (`stash@{n}`), not a commit on a branch.
    pub stash: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RefKind {
    Head,
    Branch,
    Remote,
    Tag,
    Stash,
}

#[derive(Clone, Debug)]
pub struct RefLabel {
    pub name: String,
    pub kind: RefKind,
    /// The branch HEAD points at.
    pub is_head: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Branch {
    pub name: String,
    pub hash: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub is_head: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Stash {
    pub index: usize,
    pub hash: String,
    pub message: String,
    pub time: i64,
    pub author: String,
    /// The commit the stash was made on (its first parent).
    pub base: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChange,
    Untracked,
}

impl FileStatus {
    pub fn badge(&self) -> &'static str {
        match self {
            FileStatus::Modified => "M",
            FileStatus::Added => "A",
            FileStatus::Deleted => "D",
            FileStatus::Renamed => "R",
            FileStatus::Copied => "C",
            FileStatus::TypeChange => "T",
            FileStatus::Untracked => "?",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkingStatus {
    pub unstaged: Vec<(String, FileStatus)>,
    pub staged: Vec<(String, FileStatus)>,
    pub untracked: Vec<String>,
    pub unmerged: Vec<String>,
}

impl WorkingStatus {
    pub fn total(&self) -> usize {
        self.unstaged.len() + self.staged.len() + self.untracked.len() + self.unmerged.len()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
    NoNewline,
}

#[derive(Clone, Debug)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    /// Byte ranges inside `text` that changed within the line (word diff).
    pub changed: Vec<(usize, usize)>,
    /// Whole line drawn with the stronger `diff.*.char` colour: a line added or removed
    /// outright, or rewritten so much that a character highlight wouldn't help.
    pub strong: bool,
    /// Syntax colours (light and dark), filled in by `highlight::highlight_files`.
    pub hl: Option<std::sync::Arc<crate::highlight::LineColors>>,
    /// For Markdown files: the line's role in the old and new version (`markdown::annotate`).
    pub md: Option<std::sync::Arc<crate::markdown::MdPair>>,
}

#[derive(Clone, Debug)]
pub struct Hunk {
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// Header lines (diff --git, index, ---, +++) needed to rebuild a patch.
    pub header: Vec<String>,
    pub hunks: Vec<Hunk>,
    pub binary: bool,
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, Debug, Default)]
pub struct CommitDetails {
    pub hash: String,
    pub tree: String,
    pub parents: Vec<String>,
    pub author: String,
    pub author_email: String,
    pub author_time: i64,
    pub committer: String,
    pub committer_email: String,
    pub committer_time: i64,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct CommandRecord {
    pub command: String,
    pub output: String,
    pub ok: bool,
}

/// Stands for the working directory (uncommitted changes, staged or not, and new files) as one
/// side of a comparison.
pub const WORKTREE: &str = "WORKTREE";

/// Where a diff comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum DiffKind {
    Unstaged,
    Staged,
    Commit(String),
    Stash(usize),
    /// The difference between two commits (from → to).
    Range(String, String),
}

#[derive(Clone)]
pub struct Repo {
    pub root: PathBuf,
}

pub type GitResult = Result<String, String>;

fn git_bin() -> &'static str {
    "git"
}

impl Repo {
    pub fn open(path: &Path) -> Option<Repo> {
        let out = Command::new(git_bin())
            .arg("-C")
            .arg(path)
            .args(["rev-parse", "--show-toplevel"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Some(Repo { root: PathBuf::from(root) })
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "repository".into())
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(git_bin());
        c.arg("-C").arg(&self.root);
        c.args(["-c", "core.quotepath=false", "-c", "color.ui=false"]);
        c.args(args);
        c.env("GIT_TERMINAL_PROMPT", "0");
        c.env("LC_ALL", "C");
        c
    }

    /// Run git and return stdout, or stderr as the error.
    pub fn run(&self, args: &[&str]) -> GitResult {
        self.run_input(args, None)
    }

    pub fn run_input(&self, args: &[&str], input: Option<&str>) -> GitResult {
        let mut c = self.cmd(args);
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
        let mut child = c.spawn().map_err(|e| format!("could not start git: {e}"))?;
        if let Some(text) = input {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if out.status.success() {
            Ok(stdout)
        } else {
            let mut err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err.is_empty() {
                err = stdout.trim().to_string();
            }
            Err(err)
        }
    }

    pub fn head_branch(&self) -> Option<String> {
        self.run(&["symbolic-ref", "--short", "-q", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn head_hash(&self) -> Option<String> {
        self.run(&["rev-parse", "-q", "--verify", "HEAD"]).ok().map(|s| s.trim().to_string())
    }

    /// Every branch, remote branch and tag, as full ref names (refs/heads/main ...).
    pub fn all_refs(&self) -> Vec<String> {
        self.run(&["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes", "refs/tags"])
            .unwrap_or_default()
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.ends_with("/HEAD"))
            .collect()
    }

    /// Run `git log` over the refs the graph shows: everything, or (with hidden refs) the
    /// rest of them, given on stdin; HEAD always stays.
    fn log_over(&self, hidden: &HashSet<String>, rest: &[&str]) -> GitResult {
        if hidden.is_empty() {
            let mut a = vec!["log", "--branches", "--remotes", "--tags", "HEAD"];
            a.extend_from_slice(rest);
            return self.run(&a).or_else(|_| {
                let mut a = vec!["log", "--branches", "--remotes", "--tags"];
                a.extend_from_slice(rest);
                self.run(&a)
            });
        }
        let shown: Vec<String> = self.all_refs().into_iter().filter(|r| !is_hidden(r, hidden)).collect();
        let mut input = shown.join("\n");
        let has_head = self.head_hash().is_some();
        if has_head {
            input.push_str("\nHEAD");
        }
        if input.trim().is_empty() {
            return Ok(String::new());
        }
        let mut a = vec!["log", "--stdin"];
        a.extend_from_slice(rest);
        self.run_input(&a, Some(&format!("{input}\n")))
    }

    /// The commit graph's rows: every branch, remote and tag (but those hidden from the
    /// graph), newest first by commit date (commit_graph_ordering "commit_date").
    pub fn log(&self, limit: usize, hidden: &HashSet<String>) -> Vec<Commit> {
        let n = format!("-n{limit}");
        let fmt = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%D%x1f%s%x1e";
        let Ok(out) = self.log_over(hidden, &["--date-order", &n, fmt, "--"]) else { return vec![] };
        let head = self.head_branch();
        let mut commits = vec![];
        for rec in out.split('\x1e') {
            let rec = rec.trim_start_matches('\n');
            if rec.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = rec.split('\x1f').collect();
            if f.len() < 9 {
                continue;
            }
            let refs = parse_decorations(f[7], head.as_deref());
            commits.push(Commit {
                hash: f[0].to_string(),
                parents: f[1].split_whitespace().map(|s| s.to_string()).collect(),
                author: f[2].to_string(),
                author_email: f[3].to_string(),
                author_time: f[4].parse().unwrap_or(0),
                committer_time: f[6].parse().unwrap_or(0),
                refs,
                summary: f[8].trim_end().to_string(),
                stash: None,
            });
        }
        commits
    }

    /// How many files each commit changed (the grey badge in commit rows).
    pub fn file_counts(&self, limit: usize, hidden: &HashSet<String>) -> std::collections::HashMap<String, u32> {
        let n = format!("-n{limit}");
        let out = self.log_over(hidden, &["--date-order", &n, "--format=%x1e%H", "--shortstat", "--"]).unwrap_or_default();
        let mut m = std::collections::HashMap::new();
        for rec in out.split('\x1e') {
            let mut lines = rec.lines();
            let Some(h) = lines.next() else { continue };
            let h = h.trim();
            if h.is_empty() {
                continue;
            }
            let count = lines
                .find(|l| l.contains("changed"))
                .and_then(|l| l.split_whitespace().next())
                .and_then(|x| x.parse().ok())
                .unwrap_or(0);
            m.insert(h.to_string(), count);
        }
        m
    }

    /// Every checkout of this repository (`git worktree list --porcelain`), the main one first.
    pub fn worktrees(&self) -> Vec<Worktree> {
        parse_worktrees(&self.run(&["worktree", "list", "--porcelain"]).unwrap_or_default())
    }

    pub fn submodules(&self) -> Vec<String> {
        self.run(&["submodule", "status"])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1).map(|s| s.to_string()))
            .collect()
    }

    pub fn branches(&self) -> Vec<Branch> {
        let out = self
            .run(&["for-each-ref", "--format=%(HEAD)%1f%(refname:short)%1f%(objectname)%1f%(upstream:short)%1f%(upstream:track)", "refs/heads"])
            .unwrap_or_default();
        out.lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\x1f').collect();
                if f.len() < 5 {
                    return None;
                }
                let (ahead, behind) = parse_track(f[4]);
                Some(Branch {
                    is_head: f[0] == "*",
                    name: f[1].to_string(),
                    hash: f[2].to_string(),
                    upstream: Some(f[3].to_string()).filter(|s| !s.is_empty()),
                    ahead,
                    behind,
                })
            })
            .collect()
    }

    pub fn remotes(&self) -> Vec<(String, Vec<String>)> {
        let names: Vec<String> = self.run(&["remote"]).unwrap_or_default().lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let refs = self.run(&["for-each-ref", "--format=%(refname:short)", "refs/remotes"]).unwrap_or_default();
        names
            .into_iter()
            .map(|r| {
                let prefix = format!("{r}/");
                let list = refs
                    .lines()
                    .filter_map(|l| l.strip_prefix(&prefix))
                    .filter(|b| *b != "HEAD")
                    .map(|s| s.to_string())
                    .collect();
                (r, list)
            })
            .collect()
    }

    pub fn tags(&self) -> Vec<(String, String)> {
        self.run(&["for-each-ref", "--sort=-creatordate", "--format=%(refname:short)%1f%(*objectname)%(objectname)", "refs/tags"])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut it = l.split('\x1f');
                let name = it.next()?.to_string();
                let rest = it.next().unwrap_or("");
                Some((name, rest.chars().take(40).collect()))
            })
            .collect()
    }

    pub fn stashes(&self) -> Vec<Stash> {
        self.run(&["stash", "list", "--format=%H%x1f%ct%x1f%gs%x1f%an%x1f%P"])
            .unwrap_or_default()
            .lines()
            .enumerate()
            .filter_map(|(i, l)| {
                let f: Vec<&str> = l.split('\x1f').collect();
                if f.len() < 3 {
                    return None;
                }
                Some(Stash {
                    index: i,
                    hash: f[0].into(),
                    time: f[1].parse().unwrap_or(0),
                    message: f[2].into(),
                    author: f.get(3).map(|s| s.to_string()).unwrap_or_default(),
                    base: f.get(4).and_then(|p| p.split_whitespace().next()).unwrap_or("").to_string(),
                })
            })
            .collect()
    }

    pub fn status(&self) -> WorkingStatus {
        let mut st = WorkingStatus::default();
        let out = match self.run(&["status", "--porcelain=v1", "-z", "--untracked-files=all"]) {
            Ok(o) => o,
            Err(_) => return st,
        };
        let mut parts = out.split('\0');
        while let Some(entry) = parts.next() {
            if entry.len() < 4 {
                continue;
            }
            let x = entry.as_bytes()[0] as char;
            let y = entry.as_bytes()[1] as char;
            let path = entry[3..].to_string();
            if x == 'R' || x == 'C' {
                parts.next(); // original path
            }
            if x == '?' {
                st.untracked.push(path);
                continue;
            }
            if x == '!' {
                continue;
            }
            if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
                st.unmerged.push(path);
                continue;
            }
            if x != ' ' {
                st.staged.push((path.clone(), status_from_char(x)));
            }
            if y != ' ' {
                st.unstaged.push((path, status_from_char(y)));
            }
        }
        st
    }

    /// The diff of one source, optionally hiding whitespace-only changes (`-w`,
    /// "Hide Whitespace Changes") and optionally for one file with its entire contents as
    /// context ("Show entire file").
    pub fn diff_with(&self, kind: &DiffKind, ignore_ws: bool, full_file: Option<&str>) -> Vec<FileDiff> {
        let mut args: Vec<String> = match kind {
            DiffKind::Unstaged => vec!["diff".into()],
            DiffKind::Staged => vec!["diff".into(), "--cached".into()],
            DiffKind::Commit(h) => vec!["show".into(), "--format=".into(), "--diff-merges=first-parent".into(), h.clone()],
            DiffKind::Stash(i) => vec!["stash".into(), "show".into(), "-p".into(), "--include-untracked".into(), format!("stash@{{{i}}}")],
            // To the working directory: staged and unstaged changes of tracked files.
            DiffKind::Range(a, b) if b == WORKTREE => vec!["diff".into(), a.clone()],
            DiffKind::Range(a, b) => vec!["diff".into(), a.clone(), b.clone()],
        };
        args.extend(["--no-ext-diff".into(), "--no-color".into(), "-M".into()]);
        args.push(if full_file.is_some() { "-U100000".into() } else { "-U3".into() });
        if ignore_ws {
            args.push("-w".into());
        }
        if let Some(p) = full_file {
            args.push("--".into());
            args.push(p.into());
        }
        let refs: Vec<&str> = args.iter().map(|x| x.as_str()).collect();
        let out = match self.run(&refs) {
            Ok(o) => o,
            Err(_) if matches!(kind, DiffKind::Stash(_)) => {
                // Older git: no --include-untracked for stash show.
                let refs2: Vec<&str> = refs.iter().copied().filter(|a| *a != "--include-untracked").collect();
                self.run(&refs2).unwrap_or_default()
            }
            Err(_) => String::new(),
        };
        parse_diff(&out)
    }

    /// Commits that touched a path (File History: search `file:"path"`).
    pub fn file_history(&self, path: &str) -> std::collections::HashSet<String> {
        self.run(&["log", "--branches", "--remotes", "--tags", "HEAD", "--format=%H", "--", path])
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// Every tracked file, for the File History picker.
    pub fn tracked_files(&self) -> Vec<String> {
        self.run(&["ls-files"]).unwrap_or_default().lines().map(|s| s.to_string()).collect()
    }

    /// The patch a commit made to one file (Revert File / Cherry Pick File / Create Patch).
    pub fn commit_file_patch(&self, hash: &str, path: &str) -> String {
        self.run(&["show", "--format=", "--no-ext-diff", "--no-color", "--binary", "--diff-merges=first-parent", hash, "--", path]).unwrap_or_default()
    }

    /// The whole text of a file at a revision (`HEAD:path`, `:path` for the staged copy).
    pub fn show_text(&self, spec: &str) -> Option<String> {
        let out = self.cmd(&["show", "--no-color", spec]).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
    }

    /// The old and new whole text of a diffed file (for rendering Markdown).
    pub fn versions(&self, kind: &DiffKind, f: &FileDiff) -> (Option<String>, Option<String>) {
        let old_path = f.old_path.clone().unwrap_or_else(|| f.path.clone());
        let work = || std::fs::read_to_string(self.root.join(&f.path)).ok();
        match kind {
            DiffKind::Unstaged => (self.show_text(&format!(":{old_path}")), work()),
            DiffKind::Staged => (self.show_text(&format!("HEAD:{old_path}")), self.show_text(&format!(":{}", f.path))),
            DiffKind::Commit(h) => (self.show_text(&format!("{h}^:{old_path}")), self.show_text(&format!("{h}:{}", f.path))),
            DiffKind::Range(a, b) if b == WORKTREE => (self.show_text(&format!("{a}:{old_path}")), work()),
            DiffKind::Range(a, b) => (self.show_text(&format!("{a}:{old_path}")), self.show_text(&format!("{b}:{}", f.path))),
            DiffKind::Stash(i) => (
                self.show_text(&format!("stash@{{{i}}}^1:{old_path}")),
                self.show_text(&format!("stash@{{{i}}}:{}", f.path)).or_else(|| self.show_text(&format!("stash@{{{i}}}^3:{}", f.path))),
            ),
        }
    }

    /// Give Markdown files' lines their roles (see `markdown::annotate`).
    pub fn annotate_markdown(&self, kind: &DiffKind, files: &mut [FileDiff]) {
        for f in files.iter_mut() {
            if crate::markdown::is_markdown(&f.path) && !f.binary {
                let (old, new) = self.versions(kind, f);
                crate::markdown::annotate(f, old.as_deref(), new.as_deref());
            }
        }
    }

    /// A new (untracked) file as a diff that adds every line, read straight from the file (no
    /// git process), coloured and, for Markdown, given its roles. (On a worker thread: the
    /// colouring of a long file takes a while.)
    pub fn diff_untracked(&self, path: &str) -> Option<FileDiff> {
        let bytes = std::fs::read(self.root.join(path)).ok()?;
        let mut d = untracked_diff(path, &bytes);
        decorate_untracked(&mut d, &bytes);
        Some(d)
    }

    /// The best common ancestor of two commits (`git merge-base`).
    pub fn merge_base(&self, a: &str, b: &str) -> Option<String> {
        self.run(&["merge-base", a, b]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// How many commits are reachable from `to` but not from `from`.
    pub fn count_between(&self, from: &str, to: &str) -> usize {
        self.run(&["rev-list", "--count", &format!("{from}..{to}")]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }

    pub fn commit_details(&self, hash: &str) -> Option<CommitDetails> {
        let out = self.run(&["show", "-s", "--format=%H%x1f%T%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ce%x1f%ct%x1f%B", hash]).ok()?;
        let f: Vec<&str> = out.splitn(10, '\x1f').collect();
        if f.len() < 10 {
            return None;
        }
        Some(CommitDetails {
            hash: f[0].into(),
            tree: f[1].into(),
            parents: f[2].split_whitespace().map(|s| s.to_string()).collect(),
            author: f[3].into(),
            author_email: f[4].into(),
            author_time: f[5].parse().unwrap_or(0),
            committer: f[6].into(),
            committer_email: f[7].into(),
            committer_time: f[8].parse().unwrap_or(0),
            message: f[9].trim_end().to_string(),
        })
    }

    /// Cheap snapshot used to notice changes made outside the app.
    pub fn fingerprint(&self) -> String {
        let a = self.run(&["for-each-ref", "--format=%(refname)%(objectname)"]).unwrap_or_default();
        let b = self.run(&["status", "--porcelain=v1", "--untracked-files=all"]).unwrap_or_default();
        let idx = std::fs::metadata(self.root.join(".git/index")).and_then(|m| m.modified()).ok();
        let head = std::fs::read_to_string(self.root.join(".git/HEAD")).unwrap_or_default();
        format!("{a}|{b}|{idx:?}|{head}|{}", working_mtimes(&self.root, &b))
    }
}

fn working_mtimes(root: &Path, porcelain: &str) -> String {
    let mut s = String::new();
    for l in porcelain.lines().take(200) {
        if l.len() > 3 {
            if let Ok(m) = std::fs::metadata(root.join(&l[3..])).and_then(|m| m.modified()) {
                s.push_str(&format!("{m:?}"));
            }
        }
    }
    s
}

fn status_from_char(c: char) -> FileStatus {
    match c {
        'A' => FileStatus::Added,
        'D' => FileStatus::Deleted,
        'R' => FileStatus::Renamed,
        'C' => FileStatus::Copied,
        'T' => FileStatus::TypeChange,
        _ => FileStatus::Modified,
    }
}

fn parse_track(s: &str) -> (u32, u32) {
    let mut ahead = 0;
    let mut behind = 0;
    let s = s.trim_matches(|c| c == '[' || c == ']');
    for part in s.split(',') {
        let part = part.trim();
        if let Some(n) = part.strip_prefix("ahead ") {
            ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            behind = n.parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

fn parse_decorations(d: &str, head_branch: Option<&str>) -> Vec<RefLabel> {
    let mut out = vec![];
    for raw in d.split(", ") {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some(b) = raw.strip_prefix("HEAD -> ") {
            out.push(RefLabel { name: b.to_string(), kind: RefKind::Branch, is_head: true });
        } else if raw == "HEAD" {
            if head_branch.is_none() {
                out.push(RefLabel { name: "HEAD".into(), kind: RefKind::Head, is_head: true });
            }
        } else if let Some(t) = raw.strip_prefix("tag: ") {
            out.push(RefLabel { name: t.to_string(), kind: RefKind::Tag, is_head: false });
        } else if raw.ends_with("/HEAD") {
            continue;
        } else if raw == "refs/stash" {
            out.push(RefLabel { name: "stash".into(), kind: RefKind::Stash, is_head: false });
        } else if raw.contains('/') && !raw.starts_with("refs/heads") && is_remote_name(raw) {
            out.push(RefLabel { name: raw.to_string(), kind: RefKind::Remote, is_head: false });
        } else {
            out.push(RefLabel { name: raw.to_string(), kind: RefKind::Branch, is_head: false });
        }
    }
    // Local branches first, then remotes, then tags.
    out.sort_by_key(|r| match r.kind {
        RefKind::Head => 0,
        RefKind::Branch => if r.is_head { 0 } else { 1 },
        RefKind::Remote => 2,
        RefKind::Tag => 3,
        RefKind::Stash => 4,
    });
    out
}

thread_local! {
    static REMOTE_NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn set_remote_names(names: Vec<String>) {
    REMOTE_NAMES.with(|r| *r.borrow_mut() = names);
}

fn is_remote_name(s: &str) -> bool {
    REMOTE_NAMES.with(|r| r.borrow().iter().any(|n| s.starts_with(&format!("{n}/"))))
}

fn parse_range(s: &str) -> u32 {
    s.trim_start_matches(['-', '+']).split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = vec![];
    let mut cur: Option<FileDiff> = None;
    let mut old_no = 0;
    let mut new_no = 0;
    let mut in_hunk = false;
    for line in text.split('\n') {
        if line.starts_with("diff --git ") || line.starts_with("diff --cc ") {
            if let Some(f) = cur.take() {
                files.push(f);
            }
            let path = line
                .rsplit_once(" b/")
                .map(|(_, p)| p.to_string())
                .unwrap_or_else(|| line.trim_start_matches("diff --git ").to_string());
            cur = Some(FileDiff {
                path,
                old_path: None,
                status: FileStatus::Modified,
                header: vec![line.to_string()],
                hunks: vec![],
                binary: false,
                added: 0,
                removed: 0,
            });
            in_hunk = false;
            continue;
        }
        let Some(f) = cur.as_mut() else { continue };
        if line.starts_with("@@") {
            in_hunk = true;
            let inner: Vec<&str> = line.split("@@").collect();
            let ranges: Vec<&str> = inner.get(1).map(|s| s.split_whitespace().collect()).unwrap_or_default();
            old_no = ranges.first().map(|r| parse_range(r)).unwrap_or(0);
            new_no = ranges.get(1).map(|r| parse_range(r)).unwrap_or(0);
            f.hunks.push(Hunk { old_start: old_no, new_start: new_no, lines: vec![] });
            continue;
        }
        if !in_hunk {
            if let Some(p) = line.strip_prefix("rename from ") {
                f.old_path = Some(p.to_string());
                f.status = FileStatus::Renamed;
            } else if line.starts_with("new file mode") {
                f.status = FileStatus::Added;
            } else if line.starts_with("deleted file mode") {
                f.status = FileStatus::Deleted;
            } else if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
                f.binary = true;
            } else if let Some(p) = line.strip_prefix("+++ b/") {
                f.path = p.to_string();
            }
            if !line.is_empty() {
                f.header.push(line.to_string());
            }
            continue;
        }
        let Some(h) = f.hunks.last_mut() else { continue };
        if let Some(rest) = line.strip_prefix('+') {
            h.lines.push(DiffLine { kind: LineKind::Added, text: rest.to_string(), old_no: None, new_no: Some(new_no), changed: vec![], strong: false, hl: None, md: None });
            new_no += 1;
            f.added += 1;
        } else if let Some(rest) = line.strip_prefix('-') {
            h.lines.push(DiffLine { kind: LineKind::Removed, text: rest.to_string(), old_no: Some(old_no), new_no: None, changed: vec![], strong: false, hl: None, md: None });
            old_no += 1;
            f.removed += 1;
        } else if let Some(rest) = line.strip_prefix(' ') {
            h.lines.push(DiffLine { kind: LineKind::Context, text: rest.to_string(), old_no: Some(old_no), new_no: Some(new_no), changed: vec![], strong: false, hl: None, md: None });
            old_no += 1;
            new_no += 1;
        } else if line.starts_with('\\') {
            h.lines.push(DiffLine { kind: LineKind::NoNewline, text: line.to_string(), old_no: None, new_no: None, changed: vec![], strong: false, hl: None, md: None });
        }
    }
    if let Some(f) = cur.take() {
        files.push(f);
    }
    for f in &mut files {
        for h in &mut f.hunks {
            mark_word_changes(h);
        }
    }
    files
}

/// Pair each run of removed lines with the following run of added lines and mark the
/// characters that differ (shown with the darker `diff.*.char` colour).
fn mark_word_changes(h: &mut Hunk) {
    let mut i = 0;
    while i < h.lines.len() {
        if !matches!(h.lines[i].kind, LineKind::Removed | LineKind::Added) {
            i += 1;
            continue;
        }
        let rs = i;
        while i < h.lines.len() && h.lines[i].kind == LineKind::Removed {
            i += 1;
        }
        let as_ = i;
        while i < h.lines.len() && h.lines[i].kind == LineKind::Added {
            i += 1;
        }
        let (nr, na) = (as_ - rs, i - as_);
        let n = nr.min(na);
        for k in 0..nr.max(na) {
            if k >= n {
                // Unpaired: added or removed outright.
                if k < nr {
                    h.lines[rs + k].strong = true;
                }
                if k < na {
                    h.lines[as_ + k].strong = true;
                }
                continue;
            }
            let (a, b) = (h.lines[rs + k].text.clone(), h.lines[as_ + k].text.clone());
            let same = common_len(&a, &b);
            let longest = a.len().max(b.len()).max(1);
            if (same as f32) / (longest as f32) < 0.4 {
                h.lines[rs + k].strong = true;
                h.lines[as_ + k].strong = true;
                continue;
            }
            let (ra, rb) = changed_span(&a, &b);
            if let Some(r) = ra {
                h.lines[rs + k].changed.push(r);
            }
            if let Some(r) = rb {
                h.lines[as_ + k].changed.push(r);
            }
        }
    }
}

fn common_len(a: &str, b: &str) -> usize {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let mut p = 0;
    while p < ab.len() && p < bb.len() && ab[p] == bb[p] {
        p += 1;
    }
    let mut s = 0;
    while s < ab.len() - p && s < bb.len() - p && ab[ab.len() - 1 - s] == bb[bb.len() - 1 - s] {
        s += 1;
    }
    p + s
}

fn changed_span(a: &str, b: &str) -> (Option<(usize, usize)>, Option<(usize, usize)>) {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut p = 0;
    while p < ab.len() && p < bb.len() && ab[p] == bb[p] {
        p += 1;
    }
    let mut s = 0;
    while s < ab.len() - p && s < bb.len() - p && ab[ab.len() - 1 - s] == bb[bb.len() - 1 - s] {
        s += 1;
    }
    let fix = |t: &str, mut x: usize| {
        while x > 0 && !t.is_char_boundary(x) {
            x -= 1;
        }
        x
    };
    let ra = (fix(a, p), fix(a, ab.len() - s));
    let rb = (fix(b, p), fix(b, bb.len() - s));
    // Whole-line rewrites are already clear from the line colour.
    let useful = |r: (usize, usize), len: usize| if r.1 > r.0 && (r.1 - r.0) < len { Some(r) } else { None };
    (useful(ra, ab.len()), useful(rb, bb.len()))
}

/// Build a patch for one hunk (optionally only some of its lines) that `git apply` accepts.
/// `reverse` = the patch will be applied with -R (unstaging), which changes how
/// unselected lines are kept.
pub fn hunk_patch(file: &FileDiff, hunk: &Hunk, selected: Option<&[usize]>, reverse: bool) -> String {
    let mut out = String::new();
    for h in &file.header {
        out.push_str(h);
        out.push('\n');
    }
    if !file.header.iter().any(|h| h.starts_with("--- ")) {
        let old = if file.status == FileStatus::Added || file.status == FileStatus::Untracked {
            "/dev/null".to_string()
        } else {
            format!("a/{}", file.old_path.as_deref().unwrap_or(&file.path))
        };
        out.push_str(&format!("--- {old}\n+++ b/{}\n", file.path));
    }
    out.push_str(&format!("@@ -{},0 +{},0 @@\n", hunk.old_start, hunk.new_start));
    for (i, l) in hunk.lines.iter().enumerate() {
        let take = selected.map(|s| s.contains(&i)).unwrap_or(true);
        match l.kind {
            LineKind::Context => out.push_str(&format!(" {}\n", l.text)),
            LineKind::NoNewline => out.push_str(&format!("{}\n", l.text)),
            LineKind::Added => {
                if take {
                    out.push_str(&format!("+{}\n", l.text));
                } else if reverse {
                    out.push_str(&format!(" {}\n", l.text));
                }
            }
            LineKind::Removed => {
                if take {
                    out.push_str(&format!("-{}\n", l.text));
                } else if !reverse {
                    out.push_str(&format!(" {}\n", l.text));
                }
            }
        }
    }
    out
}

pub fn short(hash: &str) -> &str {
    &hash[..hash.len().min(7)]
}

fn local_offset() -> i64 {
    static OFF: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| {
        let out = Command::new("date").arg("+%z").output().ok();
        let s = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        if s.len() == 5 {
            let sign = if s.starts_with('-') { -1 } else { 1 };
            let h: i64 = s[1..3].parse().unwrap_or(0);
            let m: i64 = s[3..5].parse().unwrap_or(0);
            sign * (h * 3600 + m * 60)
        } else {
            0
        }
    })
}

struct Parts {
    year: i64,
    month: &'static str,
    day: i64,
    weekday: &'static str,
    hour: i64,
    minute: i64,
}

fn parts(t: i64) -> Parts {
    let t = t + local_offset();
    let days = t.div_euclid(86400);
    let secs = t.rem_euclid(86400);
    let (y, m, d) = civil(days);
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const W: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    Parts { year: y, month: M[(m - 1) as usize], day: d, weekday: W[days.rem_euclid(7) as usize], hour: secs / 3600, minute: (secs % 3600) / 60 }
}

/// "Time Format" preference: 12 hour (the default) or 24 hour.
static TIME_24H: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_time_24h(on: bool) {
    TIME_24H.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn time_24h() -> bool {
    TIME_24H.load(std::sync::atomic::Ordering::Relaxed)
}

fn hour12(h: i64) -> (i64, &'static str) {
    let ampm = if h < 12 { "AM" } else { "PM" };
    let h = h % 12;
    (if h == 0 { 12 } else { h }, ampm)
}

/// Commit list date, as in the reference pictures: "Tue, Oct 20, 10 PM"
/// (older years: "Oct 20, 2024").
pub fn list_date(t: i64) -> String {
    let p = parts(t);
    if p.year != parts(now()).year {
        return format!("{} {}, {}", p.month, p.day, p.year);
    }
    if time_24h() {
        return format!("{}, {} {}, {:02}:{:02}", p.weekday, p.month, p.day, p.hour, p.minute);
    }
    let (h, ap) = hour12(p.hour);
    format!("{}, {} {}, {h} {ap}", p.weekday, p.month, p.day)
}

/// Details panel date: "Tue, Oct 20, 2026, 10:20 PM".
pub fn detail_date(t: i64) -> String {
    let p = parts(t);
    if time_24h() {
        return format!("{}, {} {}, {}, {:02}:{:02}", p.weekday, p.month, p.day, p.year, p.hour, p.minute);
    }
    let (h, ap) = hour12(p.hour);
    format!("{}, {} {}, {}, {h}:{:02} {ap}", p.weekday, p.month, p.day, p.year, p.minute)
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> Repo {
        let dir = std::env::temp_dir().join(format!("merge-craft-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=T", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("f.txt"), "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\n").unwrap();
        g(&["add", "-A"]);
        g(&["commit", "-qm", "one"]);
        // Two separate hunks: change line 2, and lines 12-13.
        std::fs::write(dir.join("f.txt"), "a\nB\nc\nd\ne\nf\ng\nh\ni\nj\nk\nL\nM\nn\n").unwrap();
        Repo::open(&dir).unwrap()
    }

    fn apply(r: &Repo, patch: &str, cached: bool, reverse: bool) -> GitResult {
        let mut a = vec!["apply", "--recount", "--unidiff-zero", "--whitespace=nowarn"];
        if cached {
            a.push("--cached");
        }
        if reverse {
            a.push("-R");
        }
        a.push("-");
        r.run_input(&a, Some(patch))
    }

    #[test]
    fn stage_hunk_and_lines() {
        let r = setup("hunk");
        let d = r.diff_with(&DiffKind::Unstaged, false, None);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].hunks.len(), 2);
        // Stage only the second hunk.
        apply(&r, &hunk_patch(&d[0], &d[0].hunks[1], None, false), true, false).unwrap();
        let staged = r.diff_with(&DiffKind::Staged, false, None);
        assert_eq!(staged[0].added, 2);
        assert_eq!(r.diff_with(&DiffKind::Unstaged, false, None)[0].hunks.len(), 1);
        // Unstage just one line ("+L") of the staged hunk.
        let s = &staged[0];
        let h = &s.hunks[0];
        let idx: Vec<usize> = h.lines.iter().enumerate().filter(|(_, l)| (l.kind == LineKind::Added && l.text == "L") || (l.kind == LineKind::Removed && l.text == "l")).map(|(i, _)| i).collect();
        apply(&r, &hunk_patch(s, h, Some(&idx), true), true, true).unwrap();
        let staged2 = r.diff_with(&DiffKind::Staged, false, None);
        assert_eq!(staged2[0].added, 1, "only M stays staged");
        assert!(staged2[0].hunks[0].lines.iter().any(|l| l.kind == LineKind::Added && l.text == "M"));
        // Stage just the "B" line of the first unstaged hunk.
        let u = r.diff_with(&DiffKind::Unstaged, false, None);
        let f = &u[0];
        let h0 = &f.hunks[0];
        let idx: Vec<usize> = h0.lines.iter().enumerate().filter(|(_, l)| l.kind != LineKind::Context && (l.text == "B" || l.text == "b")).map(|(i, _)| i).collect();
        apply(&r, &hunk_patch(f, h0, Some(&idx), false), true, false).unwrap();
        assert_eq!(r.diff_with(&DiffKind::Staged, false, None)[0].added, 2);
        // Discard the remaining unstaged change (L) from the working tree.
        let u = r.diff_with(&DiffKind::Unstaged, false, None);
        apply(&r, &hunk_patch(&u[0], &u[0].hunks[0], None, true), false, true).unwrap();
        assert!(r.diff_with(&DiffKind::Unstaged, false, None).is_empty());
        let text = std::fs::read_to_string(r.root.join("f.txt")).unwrap();
        assert!(text.contains("\nl\nM\n") && text.contains("\nB\n"), "{text}");
    }

    #[test]
    fn word_changes_marked() {
        let d = parse_diff("diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-HEAT = 30.0\n+HEAT = 32.0\n");
        assert_eq!(d[0].hunks[0].lines[0].changed, vec![(8, 9)]);
    }
}

/// One checkout of a repository: its folder, what it has checked out, and whether it's locked.
#[derive(Clone, Debug, PartialEq)]
pub struct Worktree {
    pub path: String,
    /// The branch, or "detached" (or "bare").
    pub branch: String,
    pub locked: bool,
}

pub fn parse_worktrees(out: &str) -> Vec<Worktree> {
    let mut v: Vec<Worktree> = vec![];
    for l in out.lines() {
        if let Some(p) = l.strip_prefix("worktree ") {
            v.push(Worktree { path: p.to_string(), branch: String::new(), locked: false });
        } else if let Some(w) = v.last_mut() {
            if let Some(b) = l.strip_prefix("branch refs/heads/") {
                w.branch = b.to_string();
            } else if let Some(b) = l.strip_prefix("branch ") {
                w.branch = b.to_string();
            } else if l == "detached" || l == "bare" {
                w.branch = l.to_string();
            } else if l == "locked" || l.starts_with("locked ") {
                w.locked = true;
            }
        }
    }
    v
}

/// Whether a ref is hidden from the graph: named exactly, or inside a hidden folder (an entry
/// ending in "/", such as refs/remotes/origin/renovate/).
pub fn is_hidden(refname: &str, hidden: &HashSet<String>) -> bool {
    hidden.iter().any(|h| if h.ends_with('/') { refname.starts_with(h.as_str()) } else { refname == h })
}

/// Syntax colours and Markdown roles for a new file's diff.
pub fn decorate_untracked(d: &mut FileDiff, bytes: &[u8]) {
    crate::highlight::highlight_file(d);
    if crate::markdown::is_markdown(&d.path) && !d.binary {
        crate::markdown::annotate(d, None, std::str::from_utf8(bytes).ok());
    }
}

/// Biggest new file shown line by line; larger ones are shown as binary (not read into lines).
pub const MAX_UNTRACKED_BYTES: usize = 16 << 20;

/// The lines a new file adds, counted as git counts them (a last line without a newline counts).
pub fn count_lines(bytes: &[u8]) -> u32 {
    (bytes.iter().filter(|&&b| b == b'\n').count() + usize::from(bytes.last().is_some_and(|&b| b != b'\n'))) as u32
}

/// Whether bytes look binary, as git decides: a NUL in the first 8000 bytes.
pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8000)].contains(&0)
}

/// The diff git would show for a new file (`git diff --no-index /dev/null path`), built from its
/// bytes: one hunk adding every line, through the same parser as every other diff.
pub fn untracked_diff(path: &str, bytes: &[u8]) -> FileDiff {
    let mut d = if looks_binary(bytes) || bytes.len() > MAX_UNTRACKED_BYTES {
        FileDiff { path: path.to_string(), old_path: None, status: FileStatus::Untracked, header: vec![], hunks: vec![], binary: true, added: 0, removed: 0 }
    } else {
        let text = String::from_utf8_lossy(bytes);
        let n = count_lines(bytes);
        let mut patch = String::with_capacity(text.len() + n as usize + 128);
        patch.push_str(&format!("diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n"));
        if n > 0 {
            patch.push_str(&format!("@@ -0,0 +1,{n} @@\n"));
            for line in text.split_inclusive('\n') {
                patch.push('+');
                patch.push_str(line);
            }
            if !text.ends_with('\n') {
                patch.push_str("\n\\ No newline at end of file\n");
            }
        }
        parse_diff(&patch).into_iter().next().unwrap_or_else(|| FileDiff { path: path.to_string(), old_path: None, status: FileStatus::Untracked, header: vec![], hunks: vec![], binary: false, added: 0, removed: 0 })
    };
    d.path = path.to_string();
    d.status = FileStatus::Untracked;
    d
}
