//! Markdown, read line by line so a diff can show it rendered.
//!
//! A diff only holds pieces of a file, and a piece can start inside a code block, show
//! table rows without their header, or end on a line whose underline (`===`) is outside
//! it. So each line is classified against the whole file at that version (old or new), and
//! the diff's lines take the role their line number has there. When a version can't be
//! read, the hunk's own lines are classified instead (best effort).
//!
//! Inline marks (`**bold**`, `*italic*`, `` `code` ``, `~~strike~~`, links) are read per
//! line; a mark left open on a line (cut by the diff, or spread over lines) stays literal.

use std::sync::Arc;

/// What one line of a Markdown file is.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Blank,
    /// `# Title`: level 1..=6.
    Heading(u8),
    /// A text line underlined by the next line (`===` level 1, `---` level 2).
    SetextText(u8),
    /// The `===` / `---` underline itself.
    SetextRule,
    Para,
    /// `> text`: depth, then what the text inside is (Para, Heading, Item, Blank...).
    Quote(u8, Box<Block>),
    /// A list item: nesting level (0 = top) and its marker.
    Item(u8, Marker),
    /// A line continuing a list item (indented, or lazily right after it).
    ItemCont(u8),
    /// ```` ```lang ```` opening a fenced code block.
    FenceOpen(String),
    FenceClose,
    /// A line inside a fenced code block, with the block's language.
    Code(String),
    IndentCode,
    Rule,
    /// A table row; `header` for the row above the `|---|` line.
    TableRow { header: bool, table: Arc<Table> },
    /// The `|---|:---:|` line.
    TableSep(Arc<Table>),
    Html,
    Comment,
    /// YAML front matter between `---` lines at the top of the file.
    FrontMatter,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    /// "1." / "2)": the number as written.
    Ordered(String),
    /// "- [ ]" / "- [x]".
    Task(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A whole table, shared by its rows so every row lines its columns up the same way.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub aligns: Vec<Align>,
    /// Every cell's text (inline marks removed), per column, to measure column widths.
    pub cols: Vec<Vec<String>>,
}

/// One classified line: its role, and its text without the block marks (`# `, `> `, `- `...).
#[derive(Clone, Debug, PartialEq)]
pub struct MdLine {
    pub block: Block,
    pub content: String,
    /// Table cells (TableRow only).
    pub cells: Vec<String>,
}

/// A diff line's role in the old and the new version of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct MdPair {
    pub old: Option<MdLine>,
    pub new: Option<MdLine>,
}

pub fn is_markdown(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [".md", ".markdown", ".mdown", ".mkd", ".mkdn", ".mdx"].iter().any(|e| p.ends_with(e))
}

fn indent_of(line: &str) -> usize {
    let mut n = 0;
    for c in line.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4 - n % 4,
            _ => break,
        }
    }
    n
}

fn fence_of(line: &str) -> Option<(char, usize, String)> {
    let t = line.trim_start();
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|&x| x == c).count();
    if n < 3 {
        return None;
    }
    let info = t[n..].trim().to_string();
    if c == '`' && info.contains('`') {
        return None;
    }
    let lang = info.split_whitespace().next().unwrap_or("").trim_start_matches('{').trim_end_matches('}').to_string();
    Some((c, n, lang))
}

fn is_rule(t: &str) -> bool {
    let t = t.trim();
    let Some(c) = t.chars().next() else { return false };
    if !matches!(c, '-' | '*' | '_') {
        return false;
    }
    t.chars().all(|x| x == c || x == ' ' || x == '\t') && t.chars().filter(|&x| x == c).count() >= 3
}

fn atx(t: &str) -> Option<(u8, String)> {
    let n = t.chars().take_while(|&c| c == '#').count();
    if n == 0 || n > 6 {
        return None;
    }
    let rest = &t[n..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    // Closing #s are optional decoration.
    let mut s = rest.trim();
    let trimmed = s.trim_end_matches('#');
    if trimmed.is_empty() || trimmed.ends_with(' ') {
        s = trimmed.trim_end();
    }
    Some((n as u8, s.to_string()))
}

/// A list marker at the start of `t` (already left-trimmed): (marker, content).
fn list_item(t: &str) -> Option<(Marker, String)> {
    let mut chars = t.char_indices();
    let (_, c) = chars.next()?;
    let after;
    let mut marker;
    if matches!(c, '-' | '*' | '+') {
        after = &t[1..];
        marker = Marker::Bullet;
    } else if c.is_ascii_digit() {
        let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 9 {
            return None;
        }
        let d = t[digits..].chars().next()?;
        if d != '.' && d != ')' {
            return None;
        }
        marker = Marker::Ordered(t[..digits + 1].to_string());
        after = &t[digits + 1..];
    } else {
        return None;
    }
    if !(after.is_empty() || after.starts_with(' ') || after.starts_with('\t')) {
        return None;
    }
    let mut content = after.trim_start().to_string();
    if marker == Marker::Bullet {
        for (pre, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if content.starts_with(pre) || content == pre.trim_end() {
                marker = Marker::Task(done);
                content = content.get(pre.len()..).unwrap_or("").to_string();
                break;
            }
        }
    }
    Some((marker, content))
}

fn is_table_sep(t: &str) -> bool {
    let t = t.trim();
    if !t.contains('-') || !(t.contains('|') || t.starts_with(':')) {
        return false;
    }
    let cells = split_cells(t);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let c = c.trim();
            let core = c.trim_start_matches(':').trim_end_matches(':');
            !core.is_empty() && core.chars().all(|x| x == '-')
        })
}

/// The cells of a table row: `| a | b |` → ["a", "b"] (escaped `\|` stays inside a cell).
pub fn split_cells(t: &str) -> Vec<String> {
    let mut t = t.trim();
    if let Some(s) = t.strip_prefix('|') {
        t = s;
    }
    if t.ends_with('|') && !t.ends_with("\\|") {
        t = &t[..t.len() - 1];
    }
    let mut cells = vec![];
    let mut cur = String::new();
    let mut code = false;
    let mut prev = '\0';
    for c in t.chars() {
        if c == '`' {
            code = !code;
        }
        if c == '|' && prev != '\\' && !code {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        prev = c;
    }
    cells.push(cur.trim().to_string());
    cells
}

fn aligns_of(t: &str) -> Vec<Align> {
    split_cells(t)
        .iter()
        .map(|c| {
            let c = c.trim();
            match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            }
        })
        .collect()
}

fn is_html_start(t: &str) -> bool {
    let mut it = t.chars();
    it.next() == Some('<') && it.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!')
}

fn quote_depth(line: &str) -> (u8, &str) {
    let mut depth = 0u8;
    let mut rest = line.trim_start();
    while let Some(r) = rest.strip_prefix('>') {
        depth += 1;
        rest = r.strip_prefix(' ').unwrap_or(r);
        if rest.trim_start().starts_with('>') {
            rest = rest.trim_start();
        }
    }
    (depth, rest)
}

/// A line that isn't a code line: what it is on its own (no context needed).
fn simple(t: &str) -> (Block, String) {
    let tt = t.trim_start();
    if tt.is_empty() {
        return (Block::Blank, String::new());
    }
    if let Some((lvl, s)) = atx(tt) {
        return (Block::Heading(lvl), s);
    }
    if is_rule(tt) {
        return (Block::Rule, String::new());
    }
    if let Some((m, c)) = list_item(tt) {
        return (Block::Item(0, m), c);
    }
    (Block::Para, tt.trim_end().to_string())
}

/// Classify every line of one version of a Markdown file.
pub fn classify(lines: &[&str]) -> Vec<MdLine> {
    classify_from(lines, None)
}

/// Classify a piece of a file (a hunk's lines) with nothing before it to go on. If its
/// first fence has no language and the fences don't pair up (or the next one has a
/// language), the piece began inside a code block.
pub fn classify_piece(lines: &[&str]) -> Vec<MdLine> {
    let fences: Vec<(char, usize, String)> = lines.iter().filter_map(|l| fence_of(l)).collect();
    let inside = match fences.first() {
        Some((_, _, lang)) if lang.is_empty() => fences.len() % 2 == 1 || fences.get(1).is_some_and(|f| !f.2.is_empty()),
        _ => false,
    };
    classify_from(lines, if inside { fences.first().cloned() } else { None })
}

fn classify_from(lines: &[&str], start_fence: Option<(char, usize, String)>) -> Vec<MdLine> {
    let mut out: Vec<MdLine> = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize, String)> = start_fence;
    let mut comment = false;
    let mut front = false;
    // Marker indents of the open list items, outermost first.
    let mut list: Vec<usize> = vec![];
    // Rows of the table being read (indexes into `out`), and its alignment line.
    let mut table_rows: Vec<usize> = vec![];
    let mut table_sep: Option<usize> = None;
    let ml = |block: Block, content: String| MdLine { block, content, cells: vec![] };

    // Front matter: "---" on the first line, closed by "---" or "..." further down.
    if lines.first().is_some_and(|l| l.trim_end() == "---") && lines.iter().skip(1).take(200).any(|l| matches!(l.trim_end(), "---" | "...")) {
        front = true;
    }

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_end_matches(['\r', '\n']);
        let prev_block = out.last().map(|m| m.block.clone());
        // Close a table when its rows stop.
        if table_sep.is_some() && !(t.contains('|') && !t.trim().is_empty() && fence.is_none()) {
            finish_table(&mut out, &mut table_rows, &mut table_sep);
        }
        if front {
            out.push(ml(Block::FrontMatter, t.to_string()));
            if i > 0 && matches!(t.trim_end(), "---" | "...") {
                front = false;
            }
            i += 1;
            continue;
        }
        if let Some((c, n, lang)) = &fence {
            let closes = fence_of(t).is_some_and(|(c2, n2, info)| c2 == *c && n2 >= *n && info.is_empty());
            if closes {
                out.push(ml(Block::FenceClose, String::new()));
                fence = None;
            } else {
                out.push(ml(Block::Code(lang.clone()), t.to_string()));
            }
            i += 1;
            continue;
        }
        if comment {
            out.push(ml(Block::Comment, t.to_string()));
            if t.contains("-->") {
                comment = false;
            }
            i += 1;
            continue;
        }
        let tt = t.trim_start();
        let ind = indent_of(t);
        if tt.is_empty() {
            out.push(ml(Block::Blank, String::new()));
            i += 1;
            continue;
        }
        // A non-indented line after a blank ends the lists.
        if ind == 0 && matches!(prev_block, Some(Block::Blank)) && list_item(tt).is_none() {
            list.clear();
        }
        let in_list = !list.is_empty();
        let para_before = matches!(prev_block, Some(Block::Para) | Some(Block::ItemCont(_)) | Some(Block::SetextText(_)));
        if ind >= 4 && !in_list && !para_before {
            out.push(ml(Block::IndentCode, t.chars().skip(4).collect::<String>().replace('\t', "    ")));
            i += 1;
            continue;
        }
        if let Some(f) = fence_of(t) {
            if ind < 4 || in_list {
                out.push(ml(Block::FenceOpen(f.2.clone()), String::new()));
                fence = Some(f);
                i += 1;
                continue;
            }
        }
        if tt.starts_with("<!--") {
            out.push(ml(Block::Comment, tt.to_string()));
            comment = !tt.contains("-->");
            i += 1;
            continue;
        }
        if tt.starts_with('>') {
            let (depth, rest) = quote_depth(tt);
            let (inner, content) = simple(rest);
            out.push(ml(Block::Quote(depth, Box::new(inner)), content));
            i += 1;
            continue;
        }
        // Setext underline under a paragraph line.
        if ind < 4 && matches!(prev_block, Some(Block::Para)) && (tt.trim_end().chars().all(|c| c == '=') || (tt.trim_end().chars().all(|c| c == '-') && !in_list)) {
            let lvl = if tt.starts_with('=') { 1 } else { 2 };
            if let Some(p) = out.last_mut() {
                p.block = Block::SetextText(lvl);
            }
            out.push(ml(Block::SetextRule, String::new()));
            i += 1;
            continue;
        }
        if let Some((lvl, s)) = atx(tt) {
            if ind < 4 {
                out.push(ml(Block::Heading(lvl), s));
                list.clear();
                i += 1;
                continue;
            }
        }
        if is_rule(tt) && ind < 4 {
            out.push(ml(Block::Rule, String::new()));
            list.clear();
            i += 1;
            continue;
        }
        if let Some((m, content)) = list_item(tt) {
            // A "1." in the middle of a paragraph doesn't start a list (CommonMark), but
            // a bullet does; keep it simple: any marker starts or continues a list.
            while list.last().is_some_and(|&top| top >= ind) {
                list.pop();
            }
            let level = list.len().min(8) as u8;
            list.push(ind);
            out.push(ml(Block::Item(level, m), content));
            i += 1;
            continue;
        }
        // Tables: a row with pipes over a |---| line starts one; rows go on until a line
        // without a pipe.
        if table_sep.is_some() {
            let idx = out.len();
            out.push(MdLine { block: Block::Para, content: String::new(), cells: split_cells(tt) });
            table_rows.push(idx);
            i += 1;
            continue;
        }
        if tt.contains('|') && lines.get(i + 1).is_some_and(|n| is_table_sep(n)) {
            let hdr = out.len();
            out.push(MdLine { block: Block::Para, content: String::new(), cells: split_cells(tt) });
            table_rows.push(hdr);
            out.push(MdLine { block: Block::Para, content: lines[i + 1].trim().to_string(), cells: vec![] });
            table_sep = Some(hdr + 1);
            i += 2;
            continue;
        }
        if is_html_start(tt) && ind < 4 {
            out.push(ml(Block::Html, tt.to_string()));
            i += 1;
            continue;
        }
        if in_list && (ind > 0 || matches!(prev_block, Some(Block::Item(..)) | Some(Block::ItemCont(_)))) {
            let level = list.iter().filter(|&&m| m < ind).count().saturating_sub(1).min(8) as u8;
            let level = if ind == 0 { (list.len().saturating_sub(1)).min(8) as u8 } else { level };
            out.push(ml(Block::ItemCont(level), tt.trim_end().to_string()));
            i += 1;
            continue;
        }
        out.push(ml(Block::Para, tt.trim_end().to_string()));
        i += 1;
    }
    finish_table(&mut out, &mut table_rows, &mut table_sep);
    // Fallback for pieces: pipe rows with no header in sight still read as a table.
    let mut k = 0;
    while k < out.len() {
        let loose = |m: &MdLine, l: &str| m.block == Block::Para && { let t = l.trim(); t.starts_with('|') && t.ends_with('|') && t.len() > 1 };
        if loose(&out[k], lines[k]) {
            let start = k;
            while k < out.len() && loose(&out[k], lines[k]) {
                out[k].cells = split_cells(lines[k].trim());
                k += 1;
            }
            let mut rows: Vec<usize> = (start..k).collect();
            let mut sep = None;
            build_table(&mut out, &mut rows, &mut sep, false);
        } else {
            k += 1;
        }
    }
    out
}

fn finish_table(out: &mut [MdLine], rows: &mut Vec<usize>, sep: &mut Option<usize>) {
    if sep.is_some() {
        build_table(out, rows, sep, true);
    }
    rows.clear();
    *sep = None;
}

fn build_table(out: &mut [MdLine], rows: &mut Vec<usize>, sep: &mut Option<usize>, has_header: bool) {
    let aligns = sep.map(|s| aligns_of(&out[s].content)).unwrap_or_default();
    let ncols = rows.iter().map(|&r| out[r].cells.len()).max().unwrap_or(0).max(aligns.len());
    let mut cols: Vec<Vec<String>> = vec![vec![]; ncols];
    for &r in rows.iter() {
        for (c, cell) in out[r].cells.iter().enumerate() {
            cols[c].push(plain(cell));
        }
    }
    let mut aligns = aligns;
    aligns.resize(ncols, Align::Left);
    let table = Arc::new(Table { aligns, cols });
    for (n, &r) in rows.iter().enumerate() {
        out[r].block = Block::TableRow { header: has_header && n == 0, table: table.clone() };
    }
    if let Some(s) = *sep {
        out[s].block = Block::TableSep(table.clone());
        out[s].content.clear();
    }
    rows.clear();
}

/// Text with the inline marks taken out (for measuring table columns).
pub fn plain(text: &str) -> String {
    inline(text).into_iter().map(|s| s.text).collect()
}

/// A run of text with one look.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
    /// Images and inline HTML: shown quieter.
    pub muted: bool,
}

#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    link: bool,
    muted: bool,
}

fn push(out: &mut Vec<Span>, text: &str, st: Style, code: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.bold == st.bold && last.italic == st.italic && last.strike == st.strike && last.link == st.link && last.muted == st.muted && last.code == code {
            last.text.push_str(text);
            return;
        }
    }
    out.push(Span { text: text.to_string(), bold: st.bold, italic: st.italic, code, strike: st.strike, link: st.link, muted: st.muted });
}

/// Find `delim` closing a run that starts at `from`: preceded by a non-space, not inside a
/// code span.
fn find_close(s: &str, from: usize, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut k = from;
    let mut code = false;
    while k < s.len() {
        if bytes[k] == b'\\' {
            k += 2;
            continue;
        }
        if bytes[k] == b'`' {
            code = !code;
        }
        if !code && s[k..].starts_with(delim) && k > from {
            let before = s[..k].chars().last().unwrap_or(' ');
            let after = s[k + delim.len()..].chars().next().unwrap_or(' ');
            let ok_under = !delim.starts_with('_') || !after.is_alphanumeric();
            // `**` must not be the start of a longer run of the same mark.
            let longer = delim.len() == 1 && s[k + 1..].starts_with(delim);
            if !before.is_whitespace() && ok_under && !longer {
                return Some(k);
            }
            if longer {
                k += 2;
                continue;
            }
        }
        k += s[k..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

/// Read inline Markdown into styled runs.
pub fn inline(s: &str) -> Vec<Span> {
    let mut out = vec![];
    inline_into(s, Style::default(), &mut out);
    out
}

fn inline_into(s: &str, st: Style, out: &mut Vec<Span>) {
    let mut i = 0;
    let mut lit = String::new();
    let flush = |lit: &mut String, out: &mut Vec<Span>| {
        push(out, lit, st, false);
        lit.clear();
    };
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        // Escapes.
        if c == '\\' {
            if let Some(n) = rest[1..].chars().next() {
                if n.is_ascii_punctuation() {
                    lit.push(n);
                    i += 1 + n.len_utf8();
                    continue;
                }
            }
        }
        // Code spans: a run of n backticks closed by another run of n.
        if c == '`' {
            let n = rest.chars().take_while(|&x| x == '`').count();
            let ticks = &rest[..n];
            if let Some(end) = rest[n..].find(ticks) {
                let inner = &rest[n..n + end];
                let inner = if inner.len() >= 2 && inner.starts_with(' ') && inner.ends_with(' ') { &inner[1..inner.len() - 1] } else { inner };
                flush(&mut lit, out);
                push(out, inner, st, true);
                i += n + end + n;
                continue;
            }
            lit.push_str(ticks);
            i += n;
            continue;
        }
        // Images and links: ![alt](src), [text](url), [text][ref].
        if c == '[' || (c == '!' && rest[1..].starts_with('[')) {
            let img = c == '!';
            let open = if img { 1 } else { 0 };
            if let Some((text, used)) = link_at(&rest[open..]) {
                flush(&mut lit, out);
                if img {
                    let alt = if text.is_empty() { "image".to_string() } else { text };
                    push(out, &format!("[{alt}]"), Style { muted: true, italic: true, ..st }, false);
                } else {
                    inline_into(&text, Style { link: true, ..st }, out);
                }
                i += open + used;
                continue;
            }
        }
        // Autolinks <https://...> and bare URLs.
        if c == '<' {
            if let Some(end) = rest.find('>') {
                let inner = &rest[1..end];
                if inner.starts_with("http://") || inner.starts_with("https://") || inner.starts_with("mailto:") {
                    flush(&mut lit, out);
                    push(out, inner, Style { link: true, ..st }, false);
                    i += end + 1;
                    continue;
                }
                // Inline HTML tags: <br> breaks nothing here; other tags are hidden.
                let tagish = inner.chars().next().is_some_and(|x| x.is_ascii_alphabetic() || x == '/') && !inner.contains(' ') || inner.starts_with("a ") || inner.starts_with("img ") || inner.starts_with("span ");
                if tagish && end < 200 {
                    flush(&mut lit, out);
                    i += end + 1;
                    continue;
                }
            }
        }
        if (rest.starts_with("https://") || rest.starts_with("http://")) && !st.link {
            let end = rest.find(|x: char| x.is_whitespace() || x == ')' || x == '>').unwrap_or(rest.len());
            let url = rest[..end].trim_end_matches(['.', ',', ';', ':']);
            flush(&mut lit, out);
            push(out, url, Style { link: true, ..st }, false);
            i += url.len();
            continue;
        }
        // Emphasis: ** __ * _ and ~~, only when closed later on the same line.
        if c == '*' || c == '_' || (c == '~' && rest.starts_with("~~")) {
            let run = rest.chars().take_while(|&x| x == c).count();
            let prev = s[..i].chars().last();
            let next = rest[run..].chars().next();
            let can_open = next.is_some_and(|n| !n.is_whitespace()) && (c != '_' || !prev.is_some_and(|p| p.is_alphanumeric()));
            if can_open {
                let tries: &[(&str, u8)] = match (c, run) {
                    ('~', _) => &[("~~", 3)],
                    (_, 1) => &[("*", 1)],
                    (_, 2) => &[("**", 2)],
                    _ => &[("***", 0), ("**", 2), ("*", 1)],
                };
                let mut done = false;
                for (d, kind) in tries {
                    let d = if c == '_' { d.replace('*', "_") } else { d.to_string() };
                    if rest.len() < d.len() || !rest.starts_with(&d) {
                        continue;
                    }
                    if let Some(close) = find_close(rest, d.len(), &d) {
                        flush(&mut lit, out);
                        let inner = &rest[d.len()..close];
                        let st2 = match kind {
                            0 => Style { bold: true, italic: true, ..st },
                            1 => Style { italic: true, ..st },
                            2 => Style { bold: true, ..st },
                            _ => Style { strike: true, ..st },
                        };
                        inline_into(inner, st2, out);
                        i += close + d.len();
                        done = true;
                        break;
                    }
                }
                if done {
                    continue;
                }
            }
            lit.push_str(&rest[..run]);
            i += run;
            continue;
        }
        lit.push(c);
        i += c.len_utf8();
    }
    flush(&mut lit, out);
}

/// `[text](url "title")` or `[text][ref]` / `[text][]` at the start of `s`: (text, bytes used).
fn link_at(s: &str) -> Option<(String, usize)> {
    if !s.starts_with('[') {
        return None;
    }
    let mut depth = 0;
    let mut end = None;
    let mut prev = '\0';
    for (k, c) in s.char_indices() {
        if prev != '\\' {
            if c == '[' {
                depth += 1;
            } else if c == ']' {
                depth -= 1;
                if depth == 0 {
                    end = Some(k);
                    break;
                }
            }
        }
        prev = c;
    }
    let end = end?;
    let text = s[1..end].to_string();
    let after = &s[end + 1..];
    if after.starts_with('(') {
        let mut d = 0;
        for (k, c) in after.char_indices() {
            if c == '(' {
                d += 1;
            } else if c == ')' {
                d -= 1;
                if d == 0 {
                    return Some((text, end + 1 + k + 1));
                }
            }
        }
        return None;
    }
    if after.starts_with('[') {
        let close = after.find(']')?;
        return Some((text, end + 1 + close + 1));
    }
    None
}

/// Give each line of a Markdown file's diff its role in the old and the new version.
/// `old` / `new` are the whole file at each version, when they could be read.
pub fn annotate(f: &mut crate::git::FileDiff, old: Option<&str>, new: Option<&str>) {
    use crate::git::LineKind;
    if f.binary {
        return;
    }
    let read = |text: Option<&str>| -> Option<Vec<MdLine>> {
        let text = text?;
        let lines: Vec<&str> = text.lines().collect();
        (lines.len() <= 50_000).then(|| classify(&lines))
    };
    let old_c = read(old);
    let new_c = read(new);
    for h in &mut f.hunks {
        // Without a whole version, the hunk's own lines on that side are the best guess.
        let side_lines = |want_old: bool| -> Vec<MdLine> {
            let lines: Vec<&str> = h.lines.iter().filter(|l| l.kind == LineKind::Context || l.kind == if want_old { LineKind::Removed } else { LineKind::Added }).map(|l| l.text.as_str()).collect();
            classify_piece(&lines)
        };
        let old_h = if old_c.is_none() { Some(side_lines(true)) } else { None };
        let new_h = if new_c.is_none() { Some(side_lines(false)) } else { None };
        let (mut oi, mut ni) = (0usize, 0usize);
        for l in &mut h.lines {
            let on_old = matches!(l.kind, LineKind::Context | LineKind::Removed);
            let on_new = matches!(l.kind, LineKind::Context | LineKind::Added);
            let pick = |whole: &Option<Vec<MdLine>>, piece: &Option<Vec<MdLine>>, no: Option<u32>, k: usize| -> Option<MdLine> {
                match whole {
                    Some(w) => no.and_then(|n| w.get(n as usize - 1)).cloned(),
                    None => piece.as_ref().and_then(|p| p.get(k)).cloned(),
                }
            };
            let o = if on_old { pick(&old_c, &old_h, l.old_no, oi) } else { None };
            let n = if on_new { pick(&new_c, &new_h, l.new_no, ni) } else { None };
            if on_old {
                oi += 1;
            }
            if on_new {
                ni += 1;
            }
            if o.is_some() || n.is_some() {
                l.md = Some(Arc::new(MdPair { old: o, new: n }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<String> {
        let lines: Vec<&str> = text.lines().collect();
        classify(&lines)
            .into_iter()
            .map(|m| match m.block {
                Block::Heading(n) => format!("h{n}:{}", m.content),
                Block::SetextText(n) => format!("h{n}:{}", m.content),
                Block::SetextRule => "underline".into(),
                Block::Para => format!("p:{}", m.content),
                Block::Blank => "blank".into(),
                Block::Item(l, Marker::Bullet) => format!("li{l}:{}", m.content),
                Block::Item(l, Marker::Ordered(n)) => format!("ol{l}:{n}{}", m.content),
                Block::Item(l, Marker::Task(d)) => format!("task{l}:{d}:{}", m.content),
                Block::ItemCont(l) => format!("cont{l}:{}", m.content),
                Block::FenceOpen(lang) => format!("fence:{lang}"),
                Block::FenceClose => "endfence".into(),
                Block::Code(lang) => format!("code({lang}):{}", m.content),
                Block::IndentCode => format!("icode:{}", m.content),
                Block::Rule => "rule".into(),
                Block::TableRow { header, table } => format!("{}:{}:{}", if header { "th" } else { "tr" }, m.cells.join("|"), table.cols.len()),
                Block::TableSep(_) => "tsep".into(),
                Block::Quote(d, inner) => format!("quote{d}:{:?}:{}", inner, m.content),
                Block::Html => "html".into(),
                Block::Comment => "comment".into(),
                Block::FrontMatter => "front".into(),
            })
            .collect()
    }

    #[test]
    fn blocks_of_a_whole_file() {
        let md = "---\ntitle: x\n---\n# Title\n\nSome *text*.\n\nSub\n---\n\n- one\n  more of one\n  - nested\n- [x] done\n1. first\n\n```rust\nlet a = 1;\n# not a heading\n```\n\n| A | B |\n|:--|--:|\n| 1 | 2 |\n\n> quoted\n> - item\n\n***\n    indented code\n<!-- note\n-->\n";
        assert_eq!(
            kinds(md),
            vec![
                "front", "front", "front", "h1:Title", "blank", "p:Some *text*.", "blank", "h2:Sub", "underline", "blank", "li0:one", "cont0:more of one", "li1:nested", "task0:true:done",
                "ol0:1.first", "blank", "fence:rust", "code(rust):let a = 1;", "code(rust):# not a heading", "endfence", "blank", "th:A|B:2", "tsep", "tr:1|2:2", "blank",
                "quote1:Para:quoted", "quote1:Item(0, Bullet):item", "blank", "rule", "icode:indented code", "comment", "comment",
            ]
        );
    }

    /// A hunk that starts inside a code block and ends on a table row: with the whole file,
    /// its lines get the right roles.
    #[test]
    fn partial_hunks_take_roles_from_the_whole_file() {
        let new = "# Doc\n\n```python\ndef f():\n    # a comment, not a heading\n    return 1\n```\n\n| Name | Value |\n|------|-------|\n| a    | 1     |\n| b    | 2     |\n";
        let old = new.replace("return 1", "return 0").replace("| b    | 2     |", "| b    | 3     |");
        let diff = format!(
            "diff --git a/x.md b/x.md\nindex 1..2 100644\n--- a/x.md\n+++ b/x.md\n@@ -5,8 +5,8 @@\n     # a comment, not a heading\n-    return 0\n+    return 1\n ```\n \n | Name | Value |\n |------|-------|\n | a    | 1     |\n-| b    | 3     |\n+| b    | 2     |\n"
        );
        let mut f = crate::git::parse_diff(&diff).remove(0);
        annotate(&mut f, Some(&old), Some(new));
        let roles: Vec<(String, Block)> = f.hunks[0]
            .lines
            .iter()
            .map(|l| {
                let p = l.md.as_ref().unwrap();
                let m = p.new.as_ref().or(p.old.as_ref()).unwrap();
                (l.text.clone(), m.block.clone())
            })
            .collect();
        assert_eq!(roles[0].1, Block::Code("python".into()), "the hunk starts inside the code block: {:?}", roles[0]);
        assert_eq!(roles[1].1, Block::Code("python".into()));
        assert_eq!(roles[3].1, Block::FenceClose);
        assert!(matches!(roles[5].1, Block::TableRow { header: true, .. }));
        assert!(matches!(roles[6].1, Block::TableSep(_)));
        assert!(matches!(roles[8].1, Block::TableRow { header: false, .. }), "{:?}", roles[8]);
        // Without the file versions the piece is still read sensibly (rows as a table).
        let mut g = crate::git::parse_diff(&diff).remove(0);
        annotate(&mut g, None, None);
        let last = g.hunks[0].lines.last().unwrap().md.as_ref().unwrap().new.clone().unwrap();
        assert!(matches!(last.block, Block::TableRow { .. }), "{last:?}");
    }

    #[test]
    fn setext_underline_beyond_the_hunk_still_makes_a_heading() {
        let new = "Intro\n\nChapter one\n===========\n\ntext\n";
        let lines: Vec<&str> = new.lines().collect();
        let c = classify(&lines);
        assert_eq!(c[2].block, Block::SetextText(1));
        assert_eq!(c[3].block, Block::SetextRule);
    }

    #[test]
    fn inline_marks() {
        let s = |t: &str| inline(t).into_iter().map(|s| (s.text, s.bold, s.italic, s.code, s.strike, s.link)).collect::<Vec<_>>();
        assert_eq!(s("a **b** c"), vec![("a ".into(), false, false, false, false, false), ("b".into(), true, false, false, false, false), (" c".into(), false, false, false, false, false)]);
        assert_eq!(s("*it* and `x*y*`"), vec![("it".into(), false, true, false, false, false), (" and ".into(), false, false, false, false, false), ("x*y*".into(), false, false, true, false, false)]);
        assert_eq!(s("[docs](https://x.y/z) ~~old~~"), vec![("docs".into(), false, false, false, false, true), (" ".into(), false, false, false, false, false), ("old".into(), false, false, false, true, false)]);
        // Marks cut by the diff (or spread over lines) stay literal.
        assert_eq!(s("starts **bold but never"), vec![("starts **bold but never".into(), false, false, false, false, false)]);
        assert_eq!(s("snake_case_name here"), vec![("snake_case_name here".into(), false, false, false, false, false)]);
        assert_eq!(s("an ![logo](a.png) here").into_iter().map(|x| x.0).collect::<String>(), "an [logo] here");
        assert_eq!(plain("**A** `b` \\*c\\*"), "A b *c*");
    }
}
