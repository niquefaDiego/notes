use std::fs;
use std::process::Command;

use serde_json::json;
use tempfile::TempDir;

#[test]
fn where_flag_filters_before_query_and_includes_ancestors() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("MyNotes.md");
    fs::write(
        &path,
        "# Root\n\n## Parent\n\n### Match\n\n- priority: low\n\n\
         ### Excluded\n\n- priority: high\n",
    )
    .unwrap();

    for predicate in ["priority = 'low'", "priority == 'low'"] {
        let output = Command::new(env!("CARGO_BIN_EXE_notes"))
            .arg(&path)
            .args(["--where", predicate, "--query", "MyNotes | project $title"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(rows, json!([
            {"$title": "Root"},
            {"$title": "Parent"},
            {"$title": "Match"},
        ]));
    }
}

#[test]
fn invalid_where_filters_fail_without_producing_results() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("Notes.md");
    fs::write(&path, "# Root\n").unwrap();
    for predicate in [
        "",
        "priority =",
        "priority == 'low' | take 1",
        "priority == 'low'; print 1",
        "unsupported_function(priority)",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_notes"))
            .arg(&path)
            .args(["--where", predicate, "--query", "Notes | count"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "accepted invalid predicate: {predicate}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid --where filter"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
