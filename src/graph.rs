//! Lays the commit graph out in lanes, one row per commit.
//! Lanes keep their column for as long as they live, so lines stay straight
//! and colours stay with their branch (6 colours: commit_color_count in the theme).

use crate::git::{Commit, RefKind, RefLabel, Stash};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct GraphRow {
    /// Column of this commit's dot.
    pub col: usize,
    /// Lines in the top half of the row: (from column at the top edge, to column at the dot or passing through).
    pub top: Vec<(usize, usize, usize)>, // (from, to, colour lane)
    /// Lines in the bottom half: (from column at the dot / middle, to column at the bottom edge).
    pub bottom: Vec<(usize, usize, usize)>,
    pub width: usize,
    pub is_merge: bool,
    /// A stash row: drawn with a hollow node.
    pub stash: bool,
}

/// `head`: HEAD's commit. Its line always takes the first lane (the
/// working directory row sits above it there, with a dashed line down to HEAD); until HEAD's
/// row, that lane is kept free and isn't drawn (the list draws the dashed line in it).
pub fn layout(commits: &[Commit], head: Option<&str>) -> Vec<GraphRow> {
    let index: HashMap<&str, usize> = commits.iter().enumerate().map(|(i, c)| (c.hash.as_str(), i)).collect();
    // lanes[i] = (hash this lane is waiting for, colour id)
    let mut lanes: Vec<Option<(String, usize)>> = vec![];
    let mut next_color = 0usize;
    // Lane 0 waits for HEAD from the top, without a line, until HEAD's row.
    let mut reserved = false;
    if let Some(h) = head.filter(|h| index.contains_key(h)) {
        lanes.push(Some((h.to_string(), 0)));
        next_color = 1;
        reserved = true;
    }
    let mut rows = Vec::with_capacity(commits.len());

    for c in commits {
        let mut row = GraphRow { is_merge: c.parents.len() > 1, ..Default::default() };
        let before = lanes.clone();

        // Which lanes end at this commit?
        let incoming: Vec<usize> = before
            .iter()
            .enumerate()
            .filter_map(|(i, l)| l.as_ref().filter(|(h, _)| *h == c.hash).map(|_| i))
            .collect();
        let col = match incoming.first() {
            Some(&i) => i,
            None => {
                let free = lanes.iter().position(|l| l.is_none()).unwrap_or(lanes.len());
                if free == lanes.len() {
                    lanes.push(None);
                }
                lanes[free] = Some((c.hash.clone(), next_color));
                next_color += 1;
                free
            }
        };
        row.col = col;
        let my_color = lanes[col].as_ref().map(|l| l.1).unwrap_or(0);

        // Top half: lanes that pass through, and lanes that end here (not the free lane kept
        // for HEAD).
        for (i, l) in before.iter().enumerate() {
            if reserved && i == 0 {
                continue;
            }
            if let Some((h, color)) = l {
                if *h == c.hash {
                    row.top.push((i, col, *color));
                } else {
                    row.top.push((i, i, *color));
                }
            }
        }
        for &i in incoming.iter().skip(1) {
            lanes[i] = None;
        }

        // Bottom half: parents.
        let parents: Vec<&String> = c.parents.iter().filter(|p| index.contains_key(p.as_str())).collect();
        if parents.is_empty() {
            lanes[col] = None;
        } else {
            lanes[col] = Some((parents[0].clone(), my_color));
            row.bottom.push((col, col, my_color));
            for p in parents.iter().skip(1) {
                let existing = lanes.iter().position(|l| l.as_ref().map(|x| &x.0) == Some(*p));
                let target = match existing {
                    Some(i) => i,
                    None => {
                        let free = lanes.iter().position(|l| l.is_none()).unwrap_or(lanes.len());
                        if free == lanes.len() {
                            lanes.push(None);
                        }
                        lanes[free] = Some(((*p).clone(), next_color));
                        next_color += 1;
                        free
                    }
                };
                let color = lanes[target].as_ref().map(|l| l.1).unwrap_or(0);
                row.bottom.push((col, target, color));
            }
        }
        if reserved && col == 0 {
            reserved = false; // HEAD's row: from here lane 0 is HEAD's line
        }
        // Lanes that keep going past this row.
        for (i, l) in lanes.iter().enumerate() {
            if i == col || (reserved && i == 0) {
                continue;
            }
            if let Some((_, color)) = l {
                if before.get(i).map(|b| b.is_some()).unwrap_or(false) && !incoming.contains(&i) {
                    row.bottom.push((i, i, *color));
                }
            }
        }
        while lanes.last().map(|l| l.is_none()).unwrap_or(false) {
            lanes.pop();
        }
        row.width = before.len().max(lanes.len()).max(col + 1);
        rows.push(row);
    }
    rows
}

/// Put each stash in the list as its own row, right above the commit it was made from, the
/// way stashes are shown: its node sits in a lane of its own to the right of the lanes
/// passing there, and its line curves into its base commit. Stashes made on the same commit
/// sit one above the other, each in its own lane. Returns the rows and how many stashes
/// found their base among the loaded commits.
pub fn with_stashes(commits: Vec<Commit>, stashes: &[Stash], head: Option<&str>) -> (Vec<Commit>, Vec<GraphRow>, usize) {
    let rows = layout(&commits, head);
    let mut by_base: HashMap<&str, Vec<&Stash>> = HashMap::new();
    for s in stashes {
        by_base.entry(s.base.as_str()).or_default().push(s);
    }
    let mut out_c = Vec::with_capacity(commits.len() + stashes.len());
    let mut out_g = Vec::with_capacity(commits.len() + stashes.len());
    let mut placed = 0;
    for (c, mut row) in commits.into_iter().zip(rows) {
        if let Some(group) = by_base.get(c.hash.as_str()) {
            // First free lane: right of every lane that reaches this commit from above.
            let w = row.top.iter().map(|t| t.0.max(t.1) + 1).max().unwrap_or(0).max(row.col + 1);
            let base_color = row.top.iter().find(|t| t.1 == row.col).map(|t| t.2).or_else(|| row.bottom.first().map(|b| b.2)).unwrap_or(0);
            let lanes: Vec<(usize, usize)> = (0..group.len()).map(|j| (w + j, base_color + 1 + j)).collect();
            for (j, s) in group.iter().enumerate() {
                let (col, color) = lanes[j];
                let mut g = GraphRow { col, stash: true, ..Default::default() };
                for &(from, _, cl) in &row.top {
                    g.top.push((from, from, cl));
                    g.bottom.push((from, from, cl));
                }
                for &(c2, cl2) in &lanes[..j] {
                    g.top.push((c2, c2, cl2));
                    g.bottom.push((c2, c2, cl2));
                }
                g.bottom.push((col, col, color));
                g.width = (col + 1).max(row.width);
                out_g.push(g);
                out_c.push(Commit {
                    hash: s.hash.clone(),
                    parents: vec![c.hash.clone()],
                    author: s.author.clone(),
                    author_email: String::new(),
                    author_time: s.time,
                    committer_time: s.time,
                    refs: vec![RefLabel { name: "stash".into(), kind: RefKind::Stash, is_head: false }],
                    summary: s.message.clone(),
                    stash: Some(s.index),
                });
                placed += 1;
            }
            for &(col, color) in &lanes {
                row.top.push((col, row.col, color));
            }
            row.width = row.width.max(w + group.len());
        }
        out_c.push(c);
        out_g.push(row);
    }
    (out_c, out_g, placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(h: &str, parents: &[&str]) -> Commit {
        Commit {
            hash: h.into(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            author: "a".into(),
            author_email: String::new(),
            author_time: 0,
            committer_time: 0,
            refs: vec![],
            summary: h.into(),
            stash: None,
        }
    }

    fn stash(i: usize, base: &str) -> Stash {
        Stash { index: i, hash: format!("s{i}"), message: format!("On main: s{i}"), time: 0, author: "a".into(), base: base.into() }
    }

    /// A stash on the newest commit sits right above it, one lane to the right, and its line
    /// joins that commit; two stashes on an older commit stack up in their own lanes; one
    /// whose commit isn't loaded is left out.
    #[test]
    fn stashes_branch_out_of_their_base() {
        let commits = vec![commit("c3", &["c2"]), commit("c2", &["c1"]), commit("c1", &[])];
        let (cs, gs, placed) = with_stashes(commits, &[stash(0, "c3"), stash(1, "c1"), stash(2, "c1"), stash(3, "gone")], Some("c3"));
        assert_eq!(placed, 3);
        let order: Vec<&str> = cs.iter().map(|c| c.hash.as_str()).collect();
        assert_eq!(order, vec!["s0", "c3", "c2", "s1", "s2", "c1"]);
        assert_eq!(cs[0].stash, Some(0));
        assert_eq!(cs[0].refs[0].kind, RefKind::Stash);
        // s0: lane 1 (lane 0 is the branch), node hollow, its line goes down into c3's node.
        assert_eq!((gs[0].col, gs[0].stash), (1, true));
        assert!(gs[1].top.iter().any(|t| t.0 == 1 && t.1 == gs[1].col), "{:?}", gs[1].top);
        // s1 and s2 above c1: lanes 1 and 2; s1's line passes through s2's row.
        assert_eq!((gs[3].col, gs[4].col), (1, 2));
        assert!(gs[4].top.iter().any(|t| t.0 == 1 && t.1 == 1) && gs[4].bottom.iter().any(|t| t.0 == 1 && t.1 == 1));
        // The branch line (lane 0) runs straight through both stash rows.
        assert!(gs[3].top.iter().any(|t| *t == (0, 0, t.2)) && gs[3].bottom.iter().any(|t| *t == (0, 0, t.2)));
        assert_eq!(gs[5].top.iter().filter(|t| t.1 == gs[5].col).count(), 3, "c1 is joined by its branch and both stashes");
    }

    /// HEAD's line takes the first lane even when newer commits on other branches come
    /// before it; those get lanes to its right, and nothing is drawn in lane 0 above HEAD.
    #[test]
    fn head_keeps_the_first_lane() {
        // Newest first: two other branches' tips, then HEAD (h2), then the shared history.
        let commits = vec![commit("x1", &["b1"]), commit("y1", &["b1"]), commit("h2", &["b1"]), commit("b1", &[])];
        let rows = layout(&commits, Some("h2"));
        assert_eq!(rows[2].col, 0, "HEAD is in lane 0");
        assert!(rows[0].col > 0 && rows[1].col > 0, "the other branches move right: {:?}", rows.iter().map(|r| r.col).collect::<Vec<_>>());
        for r in &rows[..2] {
            assert!(r.top.iter().chain(r.bottom.iter()).all(|t| t.0 != 0 && t.1 != 0), "nothing drawn in lane 0 above HEAD: {r:?}");
        }
        assert!(rows[2].top.iter().all(|t| !(t.0 == 0 && t.1 == 0)), "no solid line into HEAD from above");
        assert!(rows[2].bottom.iter().any(|t| t.0 == 0), "HEAD's line goes on down");
        // Without HEAD, the layout is as before.
        assert_eq!(layout(&commits, None)[0].col, 0);
    }
}
