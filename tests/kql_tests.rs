use std::fs;
use std::path::Path;

use tempfile::TempDir;

use notes::cli::OutputFormat;
use notes::kql::output::format_result;
use notes::kql::run_query;
use notes::kql::value::Value;
use notes::loader::load_workspace;

#[test]
fn queries_example_todo_file_operators_and_builtins() {
    let ws = load_workspace(&Path::new("specs").join("ExampleTodoFile.md")).unwrap();

    // Basic take
    let res = run_query("ExampleTodoFile | take 3", &ws).unwrap();
    assert_eq!(res.rows.len(), 3);

    // Filter by user property & sort ascending
    let res = run_query(
        r#"ExampleTodoFile | where priority == "high" | project $title, deadline | sort by deadline asc"#,
        &ws,
    )
    .unwrap();
    assert_eq!(res.rows.len(), 5);
    assert_eq!(res.rows[0].get("$title"), Some(&Value::String("RBAC".into())));
    assert_eq!(res.rows[0].get("deadline"), Some(&Value::String(String::new())));
    assert_eq!(res.rows[1].get("$title"), Some(&Value::String("Ev2 configuration".into())));
    assert_eq!(res.rows[4].get("$title"), Some(&Value::String("Bicep files".into())));

    // Missing properties default to empty string
    let res = run_query(
        r#"ExampleTodoFile | where isempty(priority) | count"#,
        &ws,
    )
    .unwrap();
    assert_eq!(res.rows[0].get("Count"), Some(&Value::Int(13)));

    // $parent and $children dynamic access
    let res = run_query(
        r#"ExampleTodoFile | where isnotnull($parent) and $parent.$title == "Feature work" | project $title"#,
        &ws,
    )
    .unwrap();
    assert_eq!(res.rows.len(), 9);

    let res = run_query(
        r#"ExampleTodoFile | where array_length($children) > 0 | project $title, child_count = array_length($children) | sort by child_count desc"#,
        &ws,
    )
    .unwrap();
    assert_eq!(res.rows.len(), 7); // Root, Infrastructure, Feature work, Payments, Inventory, Orders, Shopping cart
    assert_eq!(res.rows[0].get("$title"), Some(&Value::String("Feature work".into())));
    assert_eq!(res.rows[0].get("child_count"), Some(&Value::Int(9)));
    assert_eq!(res.rows[1].get("$title"), Some(&Value::String("Infrastructure".into())));
    assert_eq!(res.rows[1].get("child_count"), Some(&Value::Int(5)));
}

#[test]
fn summarize_let_datetime_mv_expand_and_formats() {
    let ws = load_workspace(&Path::new("specs").join("ExampleTodoFile.md")).unwrap();

    // Summarize + let
    let q = r#"
        let target = "high";
        ExampleTodoFile
        | where priority == target or priority == "critical"
        | summarize total = count(), titles = make_list($title) by priority
        | sort by total desc
    "#;
    let res = run_query(q, &ws).unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0].get("priority"), Some(&Value::String("high".into())));
    assert_eq!(res.rows[0].get("total"), Some(&Value::Int(5)));

    // Datetime comparison
    let q = r#"
        ExampleTodoFile
        | where isnotempty(deadline) and todatetime(deadline) < datetime("2026-03-01")
        | project $title, deadline
    "#;
    let res = run_query(q, &ws).unwrap();
    assert_eq!(res.rows.len(), 3); // Ev2 (2026-01-30), ADO build (2026-02-10), ADO release (2026-02-20)

    // mv-expand on $children
    let q = r#"
        ExampleTodoFile
        | where $title == "Infrastructure"
        | mv-expand child = $children
        | project child_title = child.$title
    "#;
    let res = run_query(q, &ws).unwrap();
    assert_eq!(res.rows.len(), 5);
    assert_eq!(res.rows[4].get("child_title"), Some(&Value::String("Database".into())));

    // JSON and CSV formatting
    let json = format_result(&res, OutputFormat::Json).unwrap();
    assert!(json.contains("Bicep files"));
    let csv = format_result(&res, OutputFormat::Csv).unwrap();
    assert!(csv.starts_with("child_title\n"));
    assert!(csv.contains("Ev2 configuration"));
}

#[test]
fn union_escaped_names_and_same_filename_merging() {
    let dir = TempDir::new().unwrap();
    let sub_a = dir.path().join("team_a");
    let sub_b = dir.path().join("team_b");
    fs::create_dir_all(&sub_a).unwrap();
    fs::create_dir_all(&sub_b).unwrap();

    // Two files with the same name -> merged into one table `Tasks`
    fs::write(sub_a.join("Tasks.md"), "# Alpha\n\n- status: open\n\nTask A\n").unwrap();
    fs::write(sub_b.join("Tasks.md"), "# Beta\n\n- status: done\n\nTask B\n").unwrap();

    // File with spaces and hyphens -> escaped identifier `['My Special-File']`
    fs::write(
        dir.path().join("My Special-File.md"),
        "# Gamma\n\n- status: open\n\nSpecial task\n",
    )
    .unwrap();

    let ws = load_workspace(dir.path()).unwrap();

    // Merged table
    let res = run_query("Tasks | count", &ws).unwrap();
    assert_eq!(res.rows[0].get("Count"), Some(&Value::Int(2)));

    // Escaped table name
    let res = run_query("['My Special-File'] | project $title, status", &ws).unwrap();
    assert_eq!(res.rows.len(), 1);
    assert_eq!(res.rows[0].get("$title"), Some(&Value::String("Gamma".into())));

    // Explicit union
    let res = run_query("Tasks | union ['My Special-File'] | count", &ws).unwrap();
    assert_eq!(res.rows[0].get("Count"), Some(&Value::Int(3)));

    // union * with withsource
    let res = run_query("union withsource=TableName * | where status == 'open' | count", &ws).unwrap();
    assert_eq!(res.rows[0].get("Count"), Some(&Value::Int(2)));
}
