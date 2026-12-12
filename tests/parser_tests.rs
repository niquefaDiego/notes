use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use notes::config::{AppConfig, DEFAULT_EDITOR};
use notes::editor::build_editor_invocation;
use notes::loader::{load_workspace, load_workspace_filtered};
use notes::parser::parse_markdown;
use notes::tui::state::{AppAction, AppState};

#[test]
fn parses_example_todo_file() {
    let path = Path::new("specs").join("ExampleTodoFile.md");
    let content = fs::read_to_string(&path).expect("ExampleTodoFile.md should exist");
    let parsed = parse_markdown(&path, &content).expect("should parse cleanly");

    assert_eq!(parsed.table_name, "ExampleTodoFile");
    assert_eq!(parsed.roots, vec![0]);
    assert_eq!(parsed.items.len(), 25);

    let root = &parsed.items[0];
    assert_eq!(root.title, "MyProject");
    assert_eq!(root.level, 1);
    assert_eq!(root.line, 1);
    assert!(root.parent.is_none());
    assert_eq!(root.children.len(), 3); // Design, Infrastructure, Feature work
    assert!(root.body.contains("print(\"Hello MyProject!\")"));

    let design = &parsed.items[1];
    assert_eq!(design.title, "Design");
    assert_eq!(design.level, 2);
    assert_eq!(design.parent, Some(0));
    assert_eq!(design.properties.get("priority").map(String::as_str), Some("critical"));
    assert_eq!(design.properties.get("deadline").map(String::as_str), Some("2027-01-10"));
    assert_eq!(design.body, "Make a C4 design diagram for the solution.");

    let bicep = &parsed.items[3];
    assert_eq!(bicep.title, "Bicep files");
    assert_eq!(bicep.level, 3);
    assert_eq!(bicep.parent, Some(2));
    assert_eq!(bicep.properties.get("priority").map(String::as_str), Some("high"));

    let database = &parsed.items[7];
    assert_eq!(database.title, "Database");
    assert_eq!(database.parent, Some(2));
    assert_eq!(database.properties.get("priority").map(String::as_str), Some("medium"));

    let feature_work = &parsed.items[8];
    assert_eq!(feature_work.title, "Feature work");
    assert_eq!(feature_work.children.len(), 9);

    let payments = &parsed.items[12];
    assert_eq!(payments.title, "Payments");
    assert_eq!(payments.parent, Some(8));
    assert_eq!(payments.properties.get("priority").map(String::as_str), Some("medium"));
    assert_eq!(payments.children, vec![13]);

    let integration = &parsed.items[13];
    assert_eq!(integration.title, "Integration with payment processor");
    assert_eq!(integration.level, 4);
    assert_eq!(integration.parent, Some(12));
    assert!(integration.properties.is_empty());
    assert_eq!(
        integration.body,
        "- [ ] Get and configure API keys.\n\
         - [ ] Add payment model to database.\n\
         - [ ] Implement integration.\n\
         - [ ] Unit tests.\n\
         - [ ] Deploy.\n\
         - [ ] Do one payment for validation."
    );
}

#[test]
fn ignores_hashes_inside_fenced_code_blocks_and_allows_multiple_roots() {
    let md = "\
# Root One

```python
# Not a heading
## Also not a heading
```

Body after code.

# Root Two

- owner: alice

Second root body.
";
    let parsed = parse_markdown(Path::new("multi.md"), md).expect("should parse");
    assert_eq!(parsed.roots.len(), 2);
    assert_eq!(parsed.items.len(), 2);
    assert!(parsed.items[0].body.contains("# Not a heading"));
    assert_eq!(parsed.items[1].properties.get("owner").map(String::as_str), Some("alice"));
    assert_eq!(parsed.items[1].body, "Second root body.");
}

#[test]
fn rejects_invalid_hierarchy_with_line_numbers() {
    let skipped = "# Root\n\n### Skipped Level Two\n";
    let err = parse_markdown(Path::new("bad.md"), skipped).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("bad.md:3"), "expected file:line in '{msg}'");

    let non_h1_start = "## Starts at H2\n";
    let err = parse_markdown(Path::new("bad2.md"), non_h1_start).unwrap_err();
    assert!(err.to_string().contains("bad2.md:1"));

    let leading_text = "orphan text\n# Root\n";
    let err = parse_markdown(Path::new("bad3.md"), leading_text).unwrap_err();
    assert!(err.to_string().contains("bad3.md:1"));
}

#[test]
fn config_roundtrip_and_editor_invocations() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    let default_cfg = AppConfig::load_from(&cfg_path).unwrap();
    assert_eq!(default_cfg.editor, DEFAULT_EDITOR);

    let custom = AppConfig {
        editor: "code".to_string(),
    };
    custom.save_to(&cfg_path).unwrap();
    let loaded = AppConfig::load_from(&cfg_path).unwrap();
    assert_eq!(loaded.editor, "code");

    let (prog, args) = build_editor_invocation("nvim", Path::new("a.md"), 42).unwrap();
    assert_eq!(prog, "nvim");
    assert_eq!(args, vec!["+42", "a.md"]);

    let (prog, args) = build_editor_invocation("code", Path::new("a.md"), 42).unwrap();
    assert_eq!(prog, "code");
    assert_eq!(args, vec!["--goto", "a.md:42"]);

    let (prog, args) = build_editor_invocation("notepad", Path::new("a.md"), 42).unwrap();
    assert_eq!(prog, "notepad");
    assert_eq!(args, vec!["a.md"]);
}

#[test]
fn tui_state_expands_all_items_by_default_and_handles_vim_keys() {
    let ws = load_workspace(&Path::new("specs").join("ExampleTodoFile.md")).unwrap();
    let mut state = AppState::new(ws, "nvim".to_string());

    assert_eq!(state.visible.len(), 25);
    assert!(state.visible.iter().filter(|node| node.has_children).all(|node| node.is_expanded));
    assert_eq!(state.selected_item().unwrap().title, "MyProject");

    for _ in 0..state.visible.len() {
        if state.selected_item().unwrap().title == "Infrastructure" {
            break;
        }
        state.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    }
    assert_eq!(state.selected_item().unwrap().title, "Infrastructure");

    state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 20);

    // Expand with `l` -> 5 children reappear
    state.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 25);

    // Move into first child with `l` -> Bicep files
    state.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(state.selected_item().unwrap().title, "Bicep files");

    // Pressing Enter requests opening editor at exact line of Bicep files
    match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
        AppAction::OpenEditor { line, .. } => assert_eq!(line, 20),
        other => panic!("expected OpenEditor, got {other:?}"),
    }

    // `gg` jumps back to top; `O` expands all 25 items; `C` resets to top 2 levels (4 items)
    state.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    state.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    assert_eq!(state.selected, 0);

    state.handle_key(KeyEvent::new(KeyCode::Char('O'), KeyModifiers::SHIFT));
    assert_eq!(state.visible.len(), 25);

    state.handle_key(KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT));
    assert_eq!(state.visible.len(), 4);

    // `c` collapses current item (MyProject), `o` re-opens it
    state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 1);
    state.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 4);
}

#[test]
fn tui_default_expansion_includes_all_levels_and_files_and_reload_fallback() {
    let files = ["First.md", "Second.md"]
        .iter()
        .map(|path| {
            parse_markdown(
                Path::new(path),
                "# Root\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n",
            )
            .unwrap()
        })
        .collect();
    let workspace = notes::model::Workspace { files };
    let mut state = AppState::new(workspace.clone(), "nvim".into());
    assert_eq!(
        state.visible.iter().map(|node| node.depth).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 0, 1, 2, 3, 4, 5]
    );
    state.reload_workspace(workspace.clone());
    assert_eq!(state.visible.len(), 12);
    state.expanded.clear();
    state.rebuild_visible();
    assert_eq!(state.visible.len(), 2);
    state.reload_workspace(workspace);
    assert_eq!(state.visible.len(), 12);
}

#[test]
fn where_filter_keeps_matching_notes_and_all_ancestors_with_valid_tree_indices() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("Notes.md");
    fs::write(
        &path,
        "# Excluded root\n\n## Excluded child\n\n# Root\n\n## Excluded sibling\n\n\
         ## Parent\n\n### Match\n\n- priority: low\n\n#### Excluded descendant\n\n\
         ### Other match\n\n- priority: low\n",
    )
    .unwrap();
    let original = load_workspace(&path).unwrap();
    let ws = load_workspace_filtered(&path, Some("priority == 'low'")).unwrap();
    let file = &ws.files[0];
    let titles: Vec<_> = file.items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Root", "Parent", "Match", "Other match"]);
    assert_eq!(file.roots, [0]);
    assert_eq!(file.items[0].children, [1]);
    assert_eq!(file.items[1].children, [2, 3]);
    for (id, item) in file.items.iter().enumerate() {
        assert_eq!(item.id, id);
        let source = original.files[0].items.iter().find(|i| i.title == item.title).unwrap();
        assert_eq!(item.line, source.line);
        assert_eq!(item.file, source.file);
        if let Some(parent) = item.parent {
            assert!(file.items[parent].children.contains(&id));
        }
    }

    let mut state = AppState::new(ws, "nvim".into());
    assert_eq!(
        state.visible.iter().map(|node| node.depth).collect::<Vec<_>>(),
        [0, 1, 2, 2]
    );
    state.selected = 2;
    match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
        AppAction::OpenEditor { file, line } => {
            assert_eq!(file, path);
            assert_eq!(line, original.files[0].items[5].line);
        }
        other => panic!("expected OpenEditor, got {other:?}"),
    }
}

#[test]
fn where_filter_uses_kql_builtins_and_reapplies_after_file_changes() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("Notes.md");
    let content = "# Root\n\n## Parent\n\n### Match\n\n- priority: low\n\nText\n";
    fs::write(&path, content).unwrap();
    let predicate = "$parent.$title == 'Parent' and $body contains 'Text' and priority in ('low', 'medium')";
    let ws = load_workspace_filtered(&path, Some(predicate)).unwrap();
    assert_eq!(ws.files[0].items.len(), 3);

    let mut state = AppState::new(ws, "nvim".into());
    fs::write(&path, content.replace("priority: low", "priority: high")).unwrap();
    state.reload_workspace(load_workspace_filtered(&path, Some(predicate)).unwrap());
    assert!(state.workspace.files[0].items.is_empty());
    assert!(state.workspace.files[0].roots.is_empty());
    assert!(state.visible.is_empty());
    assert!(state.selected_item().is_none());
}

#[test]
fn where_filter_handles_multiple_files_and_preserves_unfiltered_behavior() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("nested")).unwrap();
    for path in [dir.path().join("Notes.md"), dir.path().join("nested").join("Notes.md")] {
        fs::write(path, "# Same title\n\n## Same child\n\n- priority: low\n").unwrap();
    }
    fs::write(dir.path().join("Other.md"), "# Unmatched\n\n- priority: high\n").unwrap();
    let original = load_workspace(dir.path()).unwrap();
    let unfiltered = load_workspace_filtered(dir.path(), None).unwrap();
    assert_eq!(unfiltered.files, original.files);
    let ws = load_workspace_filtered(dir.path(), Some("priority == 'low'")).unwrap();
    assert_eq!(ws.files.iter().map(|file| file.items.len()).collect::<Vec<_>>(), [2, 0, 2]);

    let roots_only = load_workspace_filtered(dir.path(), Some("isnull($parent)")).unwrap();
    for file in roots_only.files {
        assert_eq!(file.items.len(), 1);
        assert!(file.items[0].children.is_empty());
    }
}

#[test]
fn priority_coloring_applies_only_to_supported_values() {
    use ratatui::{backend::TestBackend, style::Color, Terminal};

    let markdown = "# Low\n- priority: low\n\n# Medium\n- priority: medium\n\n\
        # High\n- priority: high\n\n# Critical\n- priority: critical\n\n\
        # Legacy\n- priority: highest\n\n# Custom\n- priority: custom\n";
    let file = parse_markdown(Path::new("Priorities.md"), markdown).unwrap();
    let state = AppState::new(notes::model::Workspace { files: vec![file] }, "nvim".into());
    let mut terminal = Terminal::new(TestBackend::new(120, 25)).unwrap();
    terminal.draw(|frame| notes::tui::ui::draw(frame, &state)).unwrap();
    let buffer = terminal.backend().buffer();
    for (label, color) in [
        ("[low]", Color::Green),
        ("[medium]", Color::Yellow),
        ("[high]", Color::LightRed),
        ("[critical]", Color::Red),
        ("[highest]", Color::Reset),
        ("[custom]", Color::Reset),
    ] {
        let label: Vec<_> = label.chars().collect();
        let position = (0..25).find_map(|y| {
            let line: Vec<_> = (0..50)
                .map(|x| buffer[(x, y)].symbol().chars().next().unwrap())
                .collect();
            line.windows(label.len())
                .position(|window| window == label)
                .map(|x| (x as u16, y))
        });
        let (x, y) = position.expect("priority label should be rendered");
        for offset in 0..label.len() {
            assert_eq!(buffer[(x + offset as u16, y)].fg, color);
        }
    }
}
