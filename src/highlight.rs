//! Code highlighting for diffs and whole files.
//!
//! Languages are recognised with Sublime-format syntax definitions (syntect, plus the
//! extra ones bundled by two-face, e.g. Swift and TypeScript). Colours come from a light
//! and a dark diff colour scheme; their scope rules are written below as a table.
//!
//! Each hunk is highlighted as two continuous streams — the old side (context + removed
//! lines) and the new side (context + added lines) — so strings and comments that span
//! lines keep their colour. With "Show entire file" the hunk is the whole file.

use crate::git::{DiffLine, FileDiff, LineKind};
use crate::theme::hsl;
use eframe::egui::Color32;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};
use syntect::highlighting::{
    Color as SColor, FontStyle, HighlightState, Highlighter, RangedHighlightIterator, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

/// One coloured run of a line's text (byte offsets).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub color: Color32,
    pub italic: bool,
}

/// A line's colours under both themes, so switching theme needs no re-highlighting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineColors {
    pub light: Vec<Span>,
    pub dark: Vec<Span>,
}

/// Lines longer than this, or files with more lines than this, are left plain (as editors
/// do) so a minified file can't stall the diff.
const MAX_LINE_LEN: usize = 3000;
const MAX_FILE_LINES: usize = 20000;

static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
static THEMES: OnceLock<(Theme, Theme)> = OnceLock::new();

fn syntaxes() -> &'static SyntaxSet {
    SYNTAXES.get_or_init(two_face::syntax::extra_newlines)
}

fn themes() -> &'static (Theme, Theme) {
    THEMES.get_or_init(|| (build_theme(false), build_theme(true)))
}

/// Load the grammars in the background at start-up, so the first diff isn't delayed.
pub fn warm_up() {
    std::thread::spawn(|| {
        let _ = syntaxes();
        let _ = themes();
    });
}

fn to_scolor(c: Color32) -> SColor {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    SColor { r, g, b, a }
}

/// Colour roles: (light value, dark value).
fn role(name: &str) -> (Color32, Color32) {
    match name {
        "blue" => (hsl(210.0, 50.0, 60.0), hsl(210.0, 50.0, 60.0)),
        // The teal used for functions and punctuation marks.
        "teal" => (hsl(180.0, 36.0, 54.0), hsl(180.0, 36.0, 54.0)),
        "green" => (hsl(114.0, 31.0, 60.0), hsl(114.0, 31.0, 68.0)),
        // Comments.
        "comment" => (hsl(0.0, 0.0, 60.0), hsl(221.0, 12.0, 69.0)),
        // Plain text.
        "text" => (hsl(0.0, 0.0, 20.0), hsl(219.0, 28.0, 88.0)),
        "orange" => (hsl(32.0, 93.0, 66.0), hsl(32.0, 93.0, 66.0)),
        "pink" => (hsl(300.0, 30.0, 68.0), hsl(300.0, 30.0, 68.0)),
        "red" => (hsl(357.0, 79.0, 65.0), hsl(357.0, 79.0, 65.0)),
        "red2" => (hsl(13.0, 93.0, 66.0), hsl(13.0, 93.0, 66.0)),
        // Separators.
        "separator" => (hsl(16.0, 29.0, 54.0), hsl(221.0, 12.0, 69.0)),
        // Accessors (.).
        "accessor" => (hsl(13.0, 93.0, 66.0), hsl(221.0, 12.0, 69.0)),
        // Brackets: plain text in light / white in dark.
        "section" => (hsl(0.0, 0.0, 20.0), hsl(0.0, 0.0, 100.0)),
        _ => (hsl(0.0, 0.0, 20.0), hsl(219.0, 28.0, 88.0)),
    }
}

/// (scope selector, colour role, italic). Selectors are the schemes' own, written in the
/// subset syntect reads (alternatives split, exclusions as "a - b - c").
const RULES: &[(&str, &str, bool)] = &[
    ("comment, punctuation.definition.comment", "comment", false),
    ("string", "green", false),
    ("meta.mapping.key string", "teal", false),
    ("punctuation.definition - punctuation.definition.numeric.base", "teal", false),
    ("constant.numeric", "orange", false),
    ("storage.type.numeric", "pink", true),
    ("constant.language", "red", true),
    ("constant.character, constant.other", "pink", false),
    ("variable.member", "red", false),
    ("keyword - keyword.operator, keyword.operator.word", "pink", false),
    ("keyword.operator", "red2", false),
    ("punctuation.separator, punctuation.terminator", "separator", false),
    ("punctuation.section", "section", false),
    ("punctuation.accessor", "accessor", false),
    ("punctuation.definition.annotation", "teal", false),
    ("storage", "red", false),
    ("storage.type", "pink", true),
    ("entity.name.function", "teal", false),
    ("entity.name - entity.name.section - entity.name.tag - entity.name.label", "orange", false),
    ("entity.other.inherited-class", "teal", true),
    ("variable.parameter", "orange", false),
    ("variable.language", "red", true),
    ("entity.name.tag", "red", false),
    ("entity.other.attribute-name", "pink", false),
    ("variable.function, variable.annotation", "blue", false),
    ("support.function, support.macro", "blue", true),
    ("support.constant", "pink", true),
    ("support.type, support.class", "blue", true),
    ("entity.name.tag.yaml", "teal", false),
    ("source.yaml string.unquoted", "text", false),
    ("markup.heading punctuation.definition.heading", "red2", false),
    ("markup.heading.1 punctuation.definition.heading", "red", false),
    ("string.other.link, markup.underline.link", "blue", false),
    ("punctuation.definition.thematic-break", "orange", false),
    ("markup.list.numbered.bullet", "green", false),
    ("markup.quote punctuation.definition.blockquote, markup.list punctuation.definition.list_item", "orange", false),
    ("markup.deleted", "red", false),
    ("markup.inserted", "green", false),
    ("markup.changed", "orange", false),
    ("support.type.property-name", "text", false),
];

fn build_theme(dark: bool) -> Theme {
    let pick = |name: &str| if dark { role(name).1 } else { role(name).0 };
    let mut scopes = vec![];
    for (sel, name, italic) in RULES {
        if let Ok(scope) = ScopeSelectors::from_str(sel) {
            scopes.push(ThemeItem {
                scope,
                style: StyleModifier { foreground: Some(to_scolor(pick(name))), background: None, font_style: italic.then_some(FontStyle::ITALIC) },
            });
        }
    }
    // Markup emphasis keeps the text colour.
    if let Ok(scope) = ScopeSelectors::from_str("markup.italic") {
        scopes.push(ThemeItem { scope, style: StyleModifier { foreground: None, background: None, font_style: Some(FontStyle::ITALIC) } });
    }
    Theme {
        name: Some(if dark { "Merge Craft Dark".into() } else { "Merge Craft Light".into() }),
        author: None,
        settings: ThemeSettings { foreground: Some(to_scolor(pick("text"))), ..Default::default() },
        scopes,
    }
}

fn find_syntax<'a>(ss: &'a SyntaxSet, f: &FileDiff) -> Option<&'a SyntaxReference> {
    let name = f.path.rsplit('/').next().unwrap_or(&f.path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or(name);
    ss.find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_extension(name))
        .or_else(|| {
            let first = f.hunks.first()?.lines.iter().find(|l| l.kind != LineKind::Removed)?;
            ss.find_syntax_by_first_line(&first.text)
        })
        .filter(|s| s.name != "Plain Text")
}

/// Colour every line of these files (skips binary, huge and unknown-language files).
pub fn highlight_files(files: &mut [FileDiff]) {
    for f in files {
        highlight_file(f);
    }
}

pub fn highlight_file(f: &mut FileDiff) {
    if f.binary || f.hunks.iter().map(|h| h.lines.len()).sum::<usize>() > MAX_FILE_LINES {
        return;
    }
    let ss = syntaxes();
    let Some(syntax) = find_syntax(ss, f) else { return };
    let (light, dark) = themes();
    let (hl_light, hl_dark) = (Highlighter::new(light), Highlighter::new(dark));
    for h in &mut f.hunks {
        // Old side: context + removed lines. New side: context + added lines.
        for new_side in [false, true] {
            let mut parse = ParseState::new(syntax);
            let mut st_light = HighlightState::new(&hl_light, ScopeStack::new());
            let mut st_dark = HighlightState::new(&hl_dark, ScopeStack::new());
            for l in h.lines.iter_mut() {
                let on_side = match l.kind {
                    LineKind::Context => true,
                    LineKind::Removed => !new_side,
                    LineKind::Added => new_side,
                    LineKind::NoNewline => false,
                };
                if !on_side {
                    continue;
                }
                if l.text.len() > MAX_LINE_LEN {
                    // Too long to colour: restart the state so the next lines aren't confused.
                    parse = ParseState::new(syntax);
                    st_light = HighlightState::new(&hl_light, ScopeStack::new());
                    st_dark = HighlightState::new(&hl_dark, ScopeStack::new());
                    continue;
                }
                let line = format!("{}\n", l.text);
                let Ok(ops) = parse.parse_line(&line, ss) else { continue };
                let spans = |state: &mut HighlightState, hl: &Highlighter| -> Vec<Span> {
                    RangedHighlightIterator::new(state, &ops, &line, hl)
                        .filter_map(|(style, _, range)| {
                            let end = range.end.min(l.text.len());
                            (range.start < end).then(|| Span {
                                start: range.start as u32,
                                end: end as u32,
                                color: Color32::from_rgba_unmultiplied(style.foreground.r, style.foreground.g, style.foreground.b, style.foreground.a),
                                italic: style.font_style.contains(FontStyle::ITALIC),
                            })
                        })
                        .collect()
                };
                let colors = LineColors { light: spans(&mut st_light, &hl_light), dark: spans(&mut st_dark, &hl_dark) };
                // Context lines are coloured on the old pass; the new pass only keeps state.
                if !(new_side && l.kind == LineKind::Context) {
                    l.hl = Some(Arc::new(colors));
                }
            }
        }
    }
}

/// The schemes adjust syntax colours on changed lines: diff.deleted / diff.inserted have
/// `foreground_adjust` l(-20%) in light and l(+5%) in dark.
pub fn adjust_for_line(c: Color32, l: &DiffLine, dark: bool) -> Color32 {
    match l.kind {
        LineKind::Added | LineKind::Removed => adjust_lightness(c, if dark { 0.05 } else { -0.20 }),
        _ => c,
    }
}

fn adjust_lightness(c: Color32, delta: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    let (h, s) = if d == 0.0 {
        (0.0, 0.0)
    } else {
        let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } * 60.0;
        (h, s)
    };
    let c2 = crate::theme::hsla(h, s * 100.0, ((l + delta).clamp(0.0, 1.0)) * 100.0, 1.0);
    let [r2, g2, b2, _] = c2.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r2, g2, b2, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_and_swift_get_scheme_colours() {
        let diff = "diff --git a/x.py b/x.py\n--- a/x.py\n+++ b/x.py\n@@ -1,2 +1,2 @@\n def f():\n-    return \"a\"\n+    return 42  # answer\n";
        let mut files = crate::git::parse_diff(diff);
        highlight_files(&mut files);
        let lines = &files[0].hunks[0].lines;
        let color_of = |li: usize, word: &str, dark: bool| -> Color32 {
            let l = &lines[li];
            let at = l.text.find(word).unwrap() as u32;
            let spans = &l.hl.as_ref().expect("highlighted").as_ref();
            let v = if dark { &spans.dark } else { &spans.light };
            v.iter().find(|s| s.start <= at && at < s.end).unwrap().color
        };
        // Keywords pink, strings green, numbers orange, comments grey (light).
        assert_eq!(color_of(0, "def", false), role("pink").0);
        assert_eq!(color_of(1, "a\"", false), role("green").0, "string text is green");
        assert_eq!(color_of(1, "\"a", false), role("teal").0, "quote marks are teal (punctuation.definition)");
        assert_eq!(color_of(2, "42", false), role("orange").0);
        assert_eq!(color_of(2, "# answer", false), role("comment").0);
        // Dark scheme.
        assert_eq!(color_of(1, "a\"", true), role("green").1);
        // Swift comes from the extra syntaxes.
        let swift = "diff --git a/A.swift b/A.swift\n--- a/A.swift\n+++ b/A.swift\n@@ -1 +1 @@\n-let x = 1\n+var y = \"s\"\n";
        let mut files = crate::git::parse_diff(swift);
        highlight_files(&mut files);
        assert!(files[0].hunks[0].lines[1].hl.is_some(), "Swift is recognised");
    }

    #[test]
    fn multi_line_comment_keeps_its_colour() {
        let diff = "diff --git a/m.c b/m.c\n--- a/m.c\n+++ b/m.c\n@@ -1,3 +1,3 @@\n /* start\n  still comment\n */\n";
        let mut files = crate::git::parse_diff(diff);
        highlight_files(&mut files);
        let l = &files[0].hunks[0].lines[1];
        let spans = &l.hl.as_ref().unwrap().light;
        assert!(spans.iter().all(|s| s.color == role("comment").0), "the middle line is still a comment: {spans:?}");
    }
}
