//! The Files tab's Tree mode: changed files laid
//! out under their folders. Folders holding only one folder are shown as one row
//! ("lib/express-zod-schema/src"), folders come before files, and a folder can be closed.

use std::collections::BTreeMap;

/// One visible row of the tree.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A folder: `id` is its full path (used to remember whether it's closed), `name` what's shown.
    Dir { id: String, name: String, depth: usize, files: usize, open: bool },
    /// A file: `key` as in the list ("unstaged:src/main.py"), `path` the repository path.
    File { key: String, path: String, name: String, depth: usize },
}

#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, Node>,
    files: Vec<(String, String, String)>,
}

impl Node {
    fn count(&self) -> usize {
        self.files.len() + self.dirs.values().map(Node::count).sum::<usize>()
    }
}

fn sort_key(s: &str) -> (String, String) {
    (s.to_lowercase(), s.to_string())
}

/// The rows to show for `files` (key, path), skipping what's inside closed folders.
pub fn rows(files: &[(String, String)], is_closed: &dyn Fn(&str) -> bool) -> Vec<Row> {
    let mut root = Node::default();
    for (key, path) in files {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let Some((name, dirs)) = parts.split_last() else { continue };
        let mut node = &mut root;
        for d in dirs {
            node = node.dirs.entry((*d).to_string()).or_default();
        }
        node.files.push((key.clone(), path.clone(), (*name).to_string()));
    }
    let mut out = vec![];
    walk(&root, "", 0, is_closed, &mut out);
    out
}

fn walk(node: &Node, prefix: &str, depth: usize, is_closed: &dyn Fn(&str) -> bool, out: &mut Vec<Row>) {
    let mut dirs: Vec<(&String, &Node)> = node.dirs.iter().collect();
    dirs.sort_by_key(|(n, _)| sort_key(n));
    for (name, mut child) in dirs {
        // Fold a chain of folders that each hold only one folder into one row.
        let mut label = name.clone();
        while child.files.is_empty() && child.dirs.len() == 1 {
            let (n, c) = child.dirs.iter().next().unwrap();
            label = format!("{label}/{n}");
            child = c;
        }
        let id = if prefix.is_empty() { label.clone() } else { format!("{prefix}/{label}") };
        let open = !is_closed(&id);
        out.push(Row::Dir { id: id.clone(), name: label, depth, files: child.count(), open });
        if open {
            walk(child, &id, depth + 1, is_closed, out);
        }
    }
    let mut files: Vec<&(String, String, String)> = node.files.iter().collect();
    files.sort_by_key(|(_, _, n)| sort_key(n));
    for (key, path, name) in files {
        out.push(Row::File { key: key.clone(), path: path.clone(), name: name.clone(), depth });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(paths: &[&str]) -> Vec<(String, String)> {
        paths.iter().map(|p| (format!("unstaged:{p}"), p.to_string())).collect()
    }

    fn show(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Dir { name, depth, files, open, .. } => format!("{}{}{name}/ ({files})", "  ".repeat(*depth), if *open { "v " } else { "> " }),
                Row::File { name, depth, .. } => format!("{}{name}", "  ".repeat(*depth)),
            })
            .collect()
    }

    #[test]
    fn folders_first_and_single_folder_chains_fold_into_one_row() {
        let files = f(&[
            "README.md",
            "api-core/.types/api-core/lib/express-zod-schema/src/types/paths.d.ts",
            "api-core/.types/api-core/lib/express-zod-schema/src/types/endpointOpts.d.ts",
            "api-core/.types/api-core/lib/express-zod-schema/src/zod/brand.d.ts",
            "src/main.py",
            "src/sensors.py",
        ]);
        let rows = rows(&files, &|_| false);
        assert_eq!(
            show(&rows),
            vec![
                "v api-core/.types/api-core/lib/express-zod-schema/src/ (3)",
                "  v types/ (2)",
                "    endpointOpts.d.ts",
                "    paths.d.ts",
                "  v zod/ (1)",
                "    brand.d.ts",
                "v src/ (2)",
                "  main.py",
                "  sensors.py",
                "README.md",
            ]
        );
        // Every file is still reachable by its key.
        let keys: Vec<&str> = rows.iter().filter_map(|r| if let Row::File { key, .. } = r { Some(key.as_str()) } else { None }).collect();
        assert_eq!(keys.len(), 6);
        assert!(keys.contains(&"unstaged:src/main.py"));
    }

    #[test]
    fn a_closed_folder_hides_what_is_inside() {
        let files = f(&["src/a.rs", "src/util/b.rs", "c.txt"]);
        let rows = rows(&files, &|id| id == "src");
        assert_eq!(show(&rows), vec!["> src/ (2)", "c.txt"]);
        let rows2 = super::rows(&files, &|id| id == "src/util");
        assert_eq!(show(&rows2), vec!["v src/ (2)", "  > util/ (1)", "  a.rs", "c.txt"]);
    }
}
