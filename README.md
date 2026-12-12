# notes

A fast, terminal-based notes manager written in Rust. Organize your notes (project docs, knowledge bases, to-do lists, meeting notes, and more) in plain Markdown files, browse and edit them in a Neovim-style split-pane TUI, and query them with KQL (Kusto Query Language).

## Features

- **Markdown-native notes** — Headings (`#`–`######`) define a hierarchy of notes with custom key-value properties and full Markdown bodies.
- **Neovim-style TUI** — Split-pane interface with a collapsible tree (all items expanded by default) and pretty-printed Markdown preview.
- **Editor integration** — Press `Enter` on any note to jump straight to its exact line in your configured editor (defaults to `nvim`), and automatically reload changes when you return.
- **Built-in KQL engine** — Run single-table and `union` KQL queries from `.kql` files or inline strings, outputting JSON or CSV.

---

## Installation

### Prerequisites

- [Rust toolchain](https://rustup.rs/) (`cargo` and `rustc`)
- Optional: [Neovim](https://neovim.io/) (`nvim`) or another text editor of your choice on your `PATH`

### Install locally with Cargo

Clone the repository and install the `notes` binary onto your `PATH`:

```powershell
git clone https://github.com/niquefaDiego/todo.git
cd todo
cargo install --path .
```

Verify the installation:

```powershell
notes --version
notes --help
```

*(Alternatively, run directly without installing via `cargo run -- <args>`.)*

---

## Quick Start

1. **Open a Markdown file or folder in the TUI:**

   ```powershell
   # Open a single file (e.g. a project to-do list)
   notes specs\ExampleTodoFile.md

   # Recursively load all .md files in a directory (defaults to current directory)
   notes C:\path\to\my-notes

   # Load matching notes and their ancestors, preserving the tree
   notes MyNotes.md --where "priority == 'low'"
   ```

2. **Configure your default editor (optional):**

   By default, `notes` opens files with `nvim`. You can switch it to VS Code, Notepad, Nano, Vim, etc.:

   ```powershell
   notes config set-editor code
   notes config set-editor notepad
   notes config set-editor nvim

   # Check current config and file location
   notes config show
   ```

   Settings are stored in your OS config folder (on Windows: `%APPDATA%\notes\config\config.toml`).
   Exact line-number jumping is built in for `nvim`, `vim`, `vi`, `nano`, `hx`/`helix`, `emacs`, `code`/`cursor`/`codium`, `subl`, `zed`, and `notepad++`. Other editors open the file directly.

---

## Markdown Format

Every Markdown heading (`#` through `######`, outside fenced code blocks) starts a note item:

- Files must start with a level-1 heading (`#`). Multiple level-1 headings per file are supported.
- Heading levels cannot skip (e.g., jumping from `#` directly to `###` reports a parse error with the exact file and line number).
- Custom properties go immediately after a heading (after 0 or more blank lines) as consecutive `- key: value` lines.

### Example: Tracking To-Do Items (`ExampleTodoFile.md`)

```markdown
# MyProject

Overview of the project.

## Design

- priority: critical
- deadline: 2027-01-10

Make a C4 design diagram for the solution.

## Infrastructure

### Bicep files

- priority: high
- deadline: 2027-01-20

Define all Azure resources in Bicep files.
```

---

## Filtering Notes

Use `-w` / `--where` with a KQL predicate to load matching notes and their full ancestor chain, even when those ancestors do not match. Other notes are excluded; the tree and original document order are preserved. Matching a parent does not automatically include its descendants.

```powershell
notes MyNotes.md -w "priority == 'low'"
notes specs\ExampleTodoFile.md --where "priority == 'high' and isnotempty(deadline)"
```

Use KQL's `==` for equality in `--where`; single `=` is rejected. Other KQL expressions and built-in columns are supported too. Supply only the predicate, not a table name or pipeline. The filter is reapplied when reloading or returning from the editor, and runs before `--query` when both flags are supplied.

Priority colors are green for `low`, yellow for `medium`, light red for `high`, and red for `critical`. Other values have no priority coloring.

---

## TUI Keybindings

| Key | Action |
| --- | --- |
| `j` / `k` or `↓` / `↑` | Move selection down/up (or scroll preview when focused) |
| `h` / `l` or `←` / `→` | Collapse / expand node (or jump to parent / first child) |
| `Space` | Toggle expand/collapse |
| `o` / `c` | Open / close current fold |
| `O` / `C` | Expand all / reset to top 2 levels |
| `gg` / `G` | Jump to top / bottom |
| `Ctrl-d` / `Ctrl-u` | Half-page down / up |
| `Ctrl-w w` / `Ctrl-w h` / `Ctrl-w l` / `Tab` | Switch focus between Tree and Preview panes |
| `/` then `n` / `N` | Search notes; jump to next / previous match |
| `Enter` | Open selected note in your editor at its exact line |
| `r` | Reload Markdown files from disk |
| `?` | Toggle keybinding help overlay |
| `q` / `Ctrl-c` | Quit |

---

## Querying with KQL

Each Markdown file becomes a table named after its filename (without `.md`). If multiple files in subdirectories share the same filename, their notes are combined into the same table. Filenames with spaces or special characters can be escaped as `['My Notes File']`.

### Built-in Columns

In addition to your custom properties (which are strings and default to `""` when omitted), every row includes:

- `$title` — Heading text
- `$body` — Markdown body (excluding the property block)
- `$file` — Source file path
- `$parent` — Dynamic object with the parent note's properties (`null` for root notes)
- `$children` — Dynamic array of child note objects

### Running Queries

Pass a `.kql` file or an inline query string with `-q` / `--query`, and choose JSON (default) or CSV output with `-f` / `--format`:

```powershell
# Run a .kql query file
notes C:\path\to\my-notes -q queries\upcoming.kql -f csv

# Inline query (JSON output)
notes specs\ExampleTodoFile.md -q "ExampleTodoFile | where priority == 'high' | project `$title, deadline | sort by deadline asc"

# Filter by parent and summarize
notes specs\ExampleTodoFile.md -q "ExampleTodoFile | where `$parent.`$title == 'Infrastructure' | summarize count() by priority" -f json

# Query across all loaded Markdown files with union *
notes C:\path\to\my-notes -q "union withsource=TableName * | where isnotempty(deadline) | sort by todatetime(deadline) asc | take 10" -f csv
```

> **PowerShell tip:** Inside double-quoted strings, escape `$` as `` `$ `` (e.g., `` `$title ``) so PowerShell doesn't treat it as a shell variable, or put your query in a `.kql` file.

### Supported KQL Features

- **Tabular operators:** `where` / `filter`, `project`, `project-away`, `project-keep`, `project-rename`, `project-reorder`, `extend`, `summarize`, `sort` / `order by`, `top`, `take` / `limit`, `count`, `distinct`, `mv-expand`, `search`, `union` (including `union *` and `withsource=`), `let`, `print`, `range`.
- **Scalar & aggregation functions:** string matching (`contains`, `has`, `startswith`, `endswith`, `matches regex`, `in`, `in~`, `between`), `isempty`, `isnotempty`, `isnull`, `isnotnull`, `iff`, `case`, `coalesce`, `strlen`, `tolower`, `toupper`, `substring`, `split`, `strcat`, `replace_string`, `array_length`, `todatetime`, `datetime`, `now`, `ago`, `count`, `countif`, `dcount`, `sum`, `avg`, `min`, `max`, `make_list`, `make_set`, `arg_max`, `arg_min`.
