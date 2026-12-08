use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use notes::config::{AppConfig, DEFAULT_EDITOR};
use notes::editor::build_editor_invocation;
use notes::loader::load_workspace;
use notes::parser::parse_markdown;
use notes::tui::state::{AppAction, AppState};

#[test]
fn parses_example_todo_file() {
    let path = Path::new("Spec/ExampleTodoFile.md");
    let content = fs::read_to_string(path).expect("ExampleTodoFile.md should exist");
    let parsed = parse_markdown(path, &content).expect("should parse cleanly");

    assert_eq!(parsed.table_name, "ExampleTodoFile");
    assert_eq!(parsed.roots, vec![0]);
    assert_eq!(parsed.items.len(), 11);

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
    assert_eq!(design.properties.get("priority").map(String::as_str), Some("highest"));
    assert_eq!(design.properties.get("deadline").map(String::as_str), Some("2027-01-10"));
    assert_eq!(design.body, "Make a C4 design diagram for the solution.");

    let bicep = &parsed.items[3];
    assert_eq!(bicep.title, "Bicep files");
    assert_eq!(bicep.level, 3);
    assert_eq!(bicep.parent, Some(2));
    assert_eq!(bicep.properties.get("priority").map(String::as_str), Some("high"));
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
fn tui_state_expands_top_two_levels_and_handles_vim_keys() {
    let ws = load_workspace(Path::new("Spec/ExampleTodoFile.md")).unwrap();
    let mut state = AppState::new(ws, "nvim".to_string());

    // Top 2 levels visible: MyProject (L1), Design (L2), Infrastructure (L2), Feature work (L2)
    assert_eq!(state.visible.len(), 4);
    assert_eq!(state.selected_item().unwrap().title, "MyProject");

    // Move down twice with `j` to Infrastructure
    state.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    state.handle_key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    assert_eq!(state.selected_item().unwrap().title, "Infrastructure");

    // Expand with `l` -> 4 children appear (total 8 visible)
    state.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 8);

    // Move into first child with `l` -> Bicep files
    state.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(state.selected_item().unwrap().title, "Bicep files");

    // Pressing Enter requests opening editor at exact line of Bicep files
    match state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)) {
        AppAction::OpenEditor { line, .. } => assert_eq!(line, 20),
        other => panic!("expected OpenEditor, got {other:?}"),
    }

    // `gg` jumps back to top; `O` expands all 11 items; `C` resets to top 2 levels (4 items)
    state.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    state.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    assert_eq!(state.selected, 0);

    state.handle_key(KeyEvent::new(KeyCode::Char('O'), KeyModifiers::SHIFT));
    assert_eq!(state.visible.len(), 11);

    state.handle_key(KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT));
    assert_eq!(state.visible.len(), 4);

    // `c` collapses current item (MyProject), `o` re-opens it
    state.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 1);
    state.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
    assert_eq!(state.visible.len(), 4);
}
