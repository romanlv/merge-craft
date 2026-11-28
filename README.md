# Merge Craft

A fast native git client for reviewing commits, changes and stashes, written in Rust with [egui](https://github.com/emilk/egui).

> **Work in progress.** It's already usable day to day, but expect rough edges and missing features.

## Features

- Commit graph with branches, tags and stashes; branches can be hidden from the graph
- Commit, stash and working-directory diffs, inline or side by side
- Stage, unstage and discard by file, hunk or selected lines
- Syntax highlighting in diffs and whole-file views
- Rendered Markdown view right inside diffs (Source | Rendered)
- Files list as flat changes or a folder tree, with a filter
- Worktrees in their own tabs, multiple windows, light / dark / auto themes
- Preferences (⌘,) and a command palette

## Build and run

Requires a recent stable Rust toolchain (edition 2024) and `git` on your `PATH`.

```sh
cargo run --release -- /path/to/repo
```

Options: `merge_craft [repository folder ...] [--dark|--light]`.

Developed and tested on macOS.

## License

[MIT](LICENSE)
