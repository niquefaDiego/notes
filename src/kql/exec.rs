use std::cmp::Ordering;
use std::collections::HashSet;

use indexmap::IndexMap;
use thiserror::Error;

use crate::kql::ast::*;
use crate::kql::eval::{eval_expr, EvalContext, EvalError, Row};
use crate::kql::value::Value;
use crate::model::{NoteFile, Workspace};

#[derive(Debug, Error)]
pub enum ExecError {
    #[error(transparent)]
    Eval(#[from] EvalError),
    #[error("table '{0}' not found in loaded workspace")]
    TableNotFound(String),
    #[error("KQL execution error: {0}")]
    Runtime(String),
}

#[derive(Debug, Clone)]
pub struct TableResult {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

impl TableResult {
    fn from_rows(rows: Vec<Row>) -> Self {
        let mut columns = Vec::new();
        for row in &rows {
            for key in row.keys() {
                if !columns.contains(key) {
                    columns.push(key.clone());
                }
            }
        }
        Self { columns, rows }
    }
}

pub fn execute_script(script: &Script, workspace: &Workspace) -> Result<TableResult, ExecError> {
    let mut env = Env {
        workspace,
        scalars: IndexMap::new(),
        tables: IndexMap::new(),
    };

    let mut last_result: Option<TableResult> = None;

    for stmt in &script.statements {
        match stmt {
            Statement::LetScalar { name, expr } => {
                let empty_row = Row::new();
                let ctx = EvalContext {
                    row: &empty_row,
                    scalars: &env.scalars,
                };
                let val = eval_expr(expr, &ctx)?;
                env.scalars.insert(name.clone(), val);
            }
            Statement::LetTabular { name, query } => {
                let res = execute_query(query, &env)?;
                env.tables.insert(name.clone(), res);
            }
            Statement::Query(query) => {
                last_result = Some(execute_query(query, &env)?);
            }
        }
    }

    last_result.ok_or_else(|| ExecError::Runtime("query produced no tabular result".to_string()))
}

struct Env<'a> {
    workspace: &'a Workspace,
    scalars: IndexMap<String, Value>,
    tables: IndexMap<String, TableResult>,
}

impl<'a> Env<'a> {
    fn resolve_table(&self, name: &str) -> Result<TableResult, ExecError> {
        if let Some(tbl) = self.tables.get(name) {
            return Ok(tbl.clone());
        }
        let files = self.workspace.files_for_table(name);
        if files.is_empty() {
            return Err(ExecError::TableNotFound(name.to_string()));
        }
        Ok(build_table_from_files(&files))
    }

    fn resolve_union_targets(
        &self,
        withsource: Option<&str>,
        targets: &[UnionTarget],
    ) -> Result<TableResult, ExecError> {
        let mut all_rows = Vec::new();
        let mut all_cols = Vec::new();

        let mut push_table = |source_name: &str, tbl: TableResult| {
            if let Some(ws_col) = withsource {
                if !all_cols.contains(&ws_col.to_string()) {
                    all_cols.push(ws_col.to_string());
                }
            }
            for c in &tbl.columns {
                if !all_cols.contains(c) {
                    all_cols.push(c.clone());
                }
            }
            for mut row in tbl.rows {
                if let Some(ws_col) = withsource {
                    row.insert(ws_col.to_string(), Value::String(source_name.to_string()));
                }
                all_rows.push(row);
            }
        };

        for target in targets {
            match target {
                UnionTarget::Table(name) => {
                    let tbl = self.resolve_table(name)?;
                    push_table(name, tbl);
                }
                UnionTarget::Wildcard(pattern) => {
                    let prefix = pattern.strip_suffix('*').unwrap_or(pattern);
                    let mut matched_names: Vec<String> = self
                        .workspace
                        .table_names()
                        .into_iter()
                        .filter(|n| n.starts_with(prefix))
                        .collect();
                    for name in self.tables.keys() {
                        if name.starts_with(prefix) && !matched_names.contains(name) {
                            matched_names.push(name.clone());
                        }
                    }
                    for name in matched_names {
                        let tbl = self.resolve_table(&name)?;
                        push_table(&name, tbl);
                    }
                }
                UnionTarget::Subquery(sub) => {
                    let tbl = execute_query(sub, self)?;
                    push_table("subquery", tbl);
                }
            }
        }

        // Normalize missing columns to empty string for consistency with note properties
        for row in &mut all_rows {
            for col in &all_cols {
                row.entry(col.clone())
                    .or_insert_with(|| Value::String(String::new()));
            }
        }

        Ok(TableResult {
            columns: all_cols,
            rows: all_rows,
        })
    }
}

/// Builds a KQL table from one or more NoteFiles sharing the same table name.
pub(crate) fn build_table_from_files(files: &[&NoteFile]) -> TableResult {
    // Collect all user-defined property keys across all items in these files.
    let mut user_props: Vec<String> = Vec::new();
    for file in files {
        for item in &file.items {
            for key in item.properties.keys() {
                if !user_props.contains(key) {
                    user_props.push(key.clone());
                }
            }
        }
    }

    let mut columns = vec![
        "$title".to_string(),
        "$file".to_string(),
        "$body".to_string(),
        "$parent".to_string(),
        "$children".to_string(),
    ];
    columns.extend(user_props.iter().cloned());

    let mut rows = Vec::new();
    for file in files {
        for item in &file.items {
            let mut row = Row::new();
            row.insert("$title".to_string(), Value::String(item.title.clone()));
            row.insert(
                "$file".to_string(),
                Value::String(item.file.to_string_lossy().to_string()),
            );
            row.insert("$body".to_string(), Value::String(item.body.clone()));
            row.insert(
                "$parent".to_string(),
                item.parent
                    .map(|pid| build_parent_bag(file, pid))
                    .unwrap_or(Value::Null),
            );
            row.insert(
                "$children".to_string(),
                Value::Array(
                    item.children
                        .iter()
                        .map(|&cid| build_child_bag(file, cid))
                        .collect(),
                ),
            );

            for prop in &user_props {
                let val = item
                    .properties
                    .get(prop)
                    .cloned()
                    .unwrap_or_default();
                row.insert(prop.clone(), Value::String(val));
            }
            rows.push(row);
        }
    }

    TableResult { columns, rows }
}

/// Builds a cycle-safe upward `$parent` dynamic object bag.
fn build_parent_bag(file: &NoteFile, item_id: usize) -> Value {
    let item = &file.items[item_id];
    let mut map = IndexMap::new();
    map.insert("$title".to_string(), Value::String(item.title.clone()));
    map.insert(
        "$file".to_string(),
        Value::String(item.file.to_string_lossy().to_string()),
    );
    map.insert("$body".to_string(), Value::String(item.body.clone()));
    for (k, v) in &item.properties {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    map.insert(
        "$parent".to_string(),
        item.parent
            .map(|pid| build_parent_bag(file, pid))
            .unwrap_or(Value::Null),
    );
    Value::Object(map)
}

/// Builds a cycle-safe downward `$children` dynamic object bag.
fn build_child_bag(file: &NoteFile, item_id: usize) -> Value {
    let item = &file.items[item_id];
    let mut map = IndexMap::new();
    map.insert("$title".to_string(), Value::String(item.title.clone()));
    map.insert(
        "$file".to_string(),
        Value::String(item.file.to_string_lossy().to_string()),
    );
    map.insert("$body".to_string(), Value::String(item.body.clone()));
    for (k, v) in &item.properties {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    map.insert(
        "$children".to_string(),
        Value::Array(
            item.children
                .iter()
                .map(|&cid| build_child_bag(file, cid))
                .collect(),
        ),
    );
    Value::Object(map)
}

fn execute_query(query: &TabularQuery, env: &Env<'_>) -> Result<TableResult, ExecError> {
    let mut table = match &query.source {
        TabularSource::Table(name) => env.resolve_table(name)?,
        TabularSource::Union {
            withsource,
            targets,
        } => env.resolve_union_targets(withsource.as_deref(), targets)?,
        TabularSource::Print(items) => {
            let empty_row = Row::new();
            let ctx = EvalContext {
                row: &empty_row,
                scalars: &env.scalars,
            };
            let mut row = Row::new();
            let mut cols = Vec::new();
            for (i, item) in items.iter().enumerate() {
                let col_name = item
                    .alias
                    .clone()
                    .unwrap_or_else(|| format!("print_{i}"));
                let val = eval_expr(&item.expr, &ctx)?;
                cols.push(col_name.clone());
                row.insert(col_name, val);
            }
            TableResult {
                columns: cols,
                rows: vec![row],
            }
        }
        TabularSource::Range {
            column,
            from,
            to,
            step,
        } => {
            let empty_row = Row::new();
            let ctx = EvalContext {
                row: &empty_row,
                scalars: &env.scalars,
            };
            let from_v = eval_expr(from, &ctx)?;
            let to_v = eval_expr(to, &ctx)?;
            let step_v = eval_expr(step, &ctx)?;
            let mut rows = Vec::new();
            if let (Some(mut cur), Some(end), Some(st)) =
                (from_v.as_i64(), to_v.as_i64(), step_v.as_i64())
            {
                if st == 0 {
                    return Err(ExecError::Runtime("range step cannot be 0".to_string()));
                }
                while (st > 0 && cur <= end) || (st < 0 && cur >= end) {
                    let mut r = Row::new();
                    r.insert(column.clone(), Value::Int(cur));
                    rows.push(r);
                    cur += st;
                }
            }
            TableResult {
                columns: vec![column.clone()],
                rows,
            }
        }
    };

    for op in &query.operators {
        table = apply_op(table, op, env)?;
    }

    Ok(table)
}

fn default_col_name(expr: &Expr, fallback_idx: usize) -> String {
    match expr {
        Expr::Ident(name) => name.clone(),
        Expr::FieldAccess { field, .. } => field.clone(),
        Expr::Call { name, args } => {
            let lower = name.to_ascii_lowercase();
            if args.is_empty() {
                format!("{lower}_")
            } else if let Expr::Ident(arg_name) = &args[0] {
                format!("{lower}_{arg_name}")
            } else {
                format!("{lower}_{fallback_idx}")
            }
        }
        _ => format!("Column{fallback_idx}"),
    }
}

fn apply_op(table: TableResult, op: &TabularOp, env: &Env<'_>) -> Result<TableResult, ExecError> {
    match op {
        TabularOp::Where(predicate) => {
            let mut rows = Vec::new();
            for row in table.rows {
                let ctx = EvalContext {
                    row: &row,
                    scalars: &env.scalars,
                };
                if eval_expr(predicate, &ctx)?.is_truthy() {
                    rows.push(row);
                }
            }
            Ok(TableResult {
                columns: table.columns,
                rows,
            })
        }

        TabularOp::Project(items) => {
            let mut columns = Vec::new();
            for (i, item) in items.iter().enumerate() {
                let name = item
                    .alias
                    .clone()
                    .unwrap_or_else(|| default_col_name(&item.expr, i + 1));
                columns.push(name);
            }
            let mut rows = Vec::with_capacity(table.rows.len());
            for row in &table.rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                let mut new_row = Row::new();
                for (item, col_name) in items.iter().zip(columns.iter()) {
                    let val = eval_expr(&item.expr, &ctx)?;
                    new_row.insert(col_name.clone(), val);
                }
                rows.push(new_row);
            }
            Ok(TableResult { columns, rows })
        }

        TabularOp::ProjectAway(away) => {
            let away_set: HashSet<&str> = away.iter().map(|s| s.as_str()).collect();
            let columns: Vec<String> = table
                .columns
                .into_iter()
                .filter(|c| !away_set.contains(c.as_str()))
                .collect();
            let rows = table
                .rows
                .into_iter()
                .map(|mut r| {
                    for k in &away_set {
                        r.shift_remove(*k);
                    }
                    r
                })
                .collect();
            Ok(TableResult { columns, rows })
        }

        TabularOp::ProjectKeep(keep) => {
            let keep_set: HashSet<&str> = keep.iter().map(|s| s.as_str()).collect();
            let columns: Vec<String> = table
                .columns
                .into_iter()
                .filter(|c| keep_set.contains(c.as_str()))
                .collect();
            let rows = table
                .rows
                .into_iter()
                .map(|r| {
                    r.into_iter()
                        .filter(|(k, _)| keep_set.contains(k.as_str()))
                        .collect()
                })
                .collect();
            Ok(TableResult { columns, rows })
        }

        TabularOp::ProjectRename(renames) => {
            let mut columns = table.columns;
            for (new_name, old_name) in renames {
                if let Some(pos) = columns.iter().position(|c| c == old_name) {
                    columns[pos] = new_name.clone();
                }
            }
            let rows = table
                .rows
                .into_iter()
                .map(|row| {
                    let mut new_row = Row::new();
                    for (k, v) in row {
                        let mapped = renames
                            .iter()
                            .find(|(_, old)| old == &k)
                            .map(|(new, _)| new.clone())
                            .unwrap_or(k);
                        new_row.insert(mapped, v);
                    }
                    new_row
                })
                .collect();
            Ok(TableResult { columns, rows })
        }

        TabularOp::ProjectReorder(order) => {
            let mut columns = Vec::new();
            for c in order {
                if table.columns.contains(c) && !columns.contains(c) {
                    columns.push(c.clone());
                }
            }
            for c in &table.columns {
                if !columns.contains(c) {
                    columns.push(c.clone());
                }
            }
            let rows = table
                .rows
                .into_iter()
                .map(|r| {
                    let mut new_row = Row::new();
                    for c in &columns {
                        if let Some(v) = r.get(c) {
                            new_row.insert(c.clone(), v.clone());
                        }
                    }
                    new_row
                })
                .collect();
            Ok(TableResult { columns, rows })
        }

        TabularOp::Extend(items) => {
            let mut columns = table.columns;
            let mut names = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let name = item
                    .alias
                    .clone()
                    .unwrap_or_else(|| default_col_name(&item.expr, i + 1));
                if !columns.contains(&name) {
                    columns.push(name.clone());
                }
                names.push(name);
            }
            let mut rows = Vec::with_capacity(table.rows.len());
            for mut row in table.rows {
                for (item, col_name) in items.iter().zip(names.iter()) {
                    let ctx = EvalContext {
                        row: &row,
                        scalars: &env.scalars,
                    };
                    let val = eval_expr(&item.expr, &ctx)?;
                    row.insert(col_name.clone(), val);
                }
                rows.push(row);
            }
            Ok(TableResult { columns, rows })
        }

        TabularOp::Summarize { aggs, by } => execute_summarize(&table, aggs, by, env),

        TabularOp::Sort(sort_items) => {
            let mut keyed: Vec<(Row, Vec<Value>)> = Vec::with_capacity(table.rows.len());
            for row in table.rows {
                let ctx = EvalContext {
                    row: &row,
                    scalars: &env.scalars,
                };
                let mut keys = Vec::with_capacity(sort_items.len());
                for item in sort_items {
                    keys.push(eval_expr(&item.expr, &ctx)?);
                }
                keyed.push((row, keys));
            }
            keyed.sort_by(|(_, a), (_, b)| compare_sort_keys(a, b, sort_items));
            let rows = keyed.into_iter().map(|(r, _)| r).collect();
            Ok(TableResult {
                columns: table.columns,
                rows,
            })
        }

        TabularOp::Top { count, by } => {
            let empty_row = Row::new();
            let ctx = EvalContext {
                row: &empty_row,
                scalars: &env.scalars,
            };
            let n = eval_expr(count, &ctx)?
                .as_i64()
                .ok_or_else(|| ExecError::Runtime("top count must be an integer".to_string()))?
                .max(0) as usize;
            let sorted = apply_op(table, &TabularOp::Sort(vec![by.clone()]), env)?;
            Ok(TableResult {
                columns: sorted.columns,
                rows: sorted.rows.into_iter().take(n).collect(),
            })
        }

        TabularOp::Take(count) => {
            let empty_row = Row::new();
            let ctx = EvalContext {
                row: &empty_row,
                scalars: &env.scalars,
            };
            let n = eval_expr(count, &ctx)?
                .as_i64()
                .ok_or_else(|| ExecError::Runtime("take count must be an integer".to_string()))?
                .max(0) as usize;
            Ok(TableResult {
                columns: table.columns,
                rows: table.rows.into_iter().take(n).collect(),
            })
        }

        TabularOp::Count => {
            let mut row = Row::new();
            row.insert("Count".to_string(), Value::Int(table.rows.len() as i64));
            Ok(TableResult {
                columns: vec!["Count".to_string()],
                rows: vec![row],
            })
        }

        TabularOp::Distinct(cols) => {
            let mut seen = HashSet::new();
            let mut rows = Vec::new();
            for row in table.rows {
                let mut projected = Row::new();
                let mut key_parts = Vec::with_capacity(cols.len());
                for c in cols {
                    let val = row
                        .get(c)
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new()));
                    key_parts.push(val.group_key());
                    projected.insert(c.clone(), val);
                }
                let composite = key_parts.join("\x1f");
                if seen.insert(composite) {
                    rows.push(projected);
                }
            }
            Ok(TableResult {
                columns: cols.clone(),
                rows,
            })
        }

        TabularOp::DistinctAll => {
            let mut seen = HashSet::new();
            let mut rows = Vec::new();
            for row in table.rows {
                let composite: String = table
                    .columns
                    .iter()
                    .map(|c| row.get(c).map(|v| v.group_key()).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\x1f");
                if seen.insert(composite) {
                    rows.push(row);
                }
            }
            Ok(TableResult {
                columns: table.columns,
                rows,
            })
        }

        TabularOp::MvExpand { alias, expr } => {
            let col_name = alias
                .clone()
                .unwrap_or_else(|| default_col_name(expr, 1));
            let mut columns = table.columns;
            if !columns.contains(&col_name) {
                columns.push(col_name.clone());
            }
            let mut rows = Vec::new();
            for row in table.rows {
                let ctx = EvalContext {
                    row: &row,
                    scalars: &env.scalars,
                };
                let val = eval_expr(expr, &ctx)?;
                match val {
                    Value::Array(items) if !items.is_empty() => {
                        for item in items {
                            let mut expanded = row.clone();
                            expanded.insert(col_name.clone(), item);
                            rows.push(expanded);
                        }
                    }
                    Value::Array(_) => {
                        let mut expanded = row.clone();
                        expanded.insert(col_name.clone(), Value::Null);
                        rows.push(expanded);
                    }
                    other => {
                        let mut expanded = row.clone();
                        expanded.insert(col_name.clone(), other);
                        rows.push(expanded);
                    }
                }
            }
            Ok(TableResult { columns, rows })
        }

        TabularOp::Union {
            withsource,
            targets,
        } => {
            let right = env.resolve_union_targets(withsource.as_deref(), targets)?;
            let mut all_cols = table.columns;
            if let Some(ws) = withsource {
                if !all_cols.contains(ws) {
                    all_cols.push(ws.clone());
                }
            }
            for c in &right.columns {
                if !all_cols.contains(c) {
                    all_cols.push(c.clone());
                }
            }
            let mut rows = table.rows;
            rows.extend(right.rows);
            for row in &mut rows {
                for c in &all_cols {
                    row.entry(c.clone())
                        .or_insert_with(|| Value::String(String::new()));
                }
            }
            Ok(TableResult {
                columns: all_cols,
                rows,
            })
        }

        TabularOp::Search {
            case_sensitive,
            term,
        } => {
            let empty_row = Row::new();
            let ctx = EvalContext {
                row: &empty_row,
                scalars: &env.scalars,
            };
            let needle = eval_expr(term, &ctx)?.to_string_value();
            let needle_lower = needle.to_lowercase();
            let mut rows = Vec::new();
            for row in table.rows {
                let matched = row.values().any(|v| {
                    let s = v.to_string_value();
                    if *case_sensitive {
                        s.contains(&needle)
                    } else {
                        s.to_lowercase().contains(&needle_lower)
                    }
                });
                if matched {
                    rows.push(row);
                }
            }
            Ok(TableResult {
                columns: table.columns,
                rows,
            })
        }
    }
}

fn compare_sort_keys(a: &[Value], b: &[Value], items: &[SortItem]) -> Ordering {
    for ((va, vb), item) in a.iter().zip(b.iter()).zip(items.iter()) {
        if va.is_null() && vb.is_null() {
            continue;
        }
        if va.is_null() || vb.is_null() {
            // Default in KQL: nulls first when asc, nulls last when desc
            let nulls_first = item.nulls_first.unwrap_or(item.asc);
            let ord = if va.is_null() {
                if nulls_first {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            } else if nulls_first {
                Ordering::Greater
            } else {
                Ordering::Less
            };
            return ord;
        }
        let ord = va.cmp_values(vb);
        if ord != Ordering::Equal {
            return if item.asc { ord } else { ord.reverse() };
        }
    }
    Ordering::Equal
}

fn execute_summarize(
    table: &TableResult,
    aggs: &[NamedExpr],
    by: &[NamedExpr],
    env: &Env<'_>,
) -> Result<TableResult, ExecError> {
    let mut by_names = Vec::with_capacity(by.len());
    for (i, item) in by.iter().enumerate() {
        by_names.push(
            item.alias
                .clone()
                .unwrap_or_else(|| default_col_name(&item.expr, i + 1)),
        );
    }

    let mut agg_names = Vec::with_capacity(aggs.len());
    for (i, item) in aggs.iter().enumerate() {
        agg_names.push(
            item.alias
                .clone()
                .unwrap_or_else(|| default_col_name(&item.expr, i + 1)),
        );
    }

    let mut groups: IndexMap<String, (Vec<Value>, Vec<&Row>)> = IndexMap::new();

    if by.is_empty() {
        let all_refs: Vec<&Row> = table.rows.iter().collect();
        groups.insert(String::new(), (Vec::new(), all_refs));
    } else {
        for row in &table.rows {
            let ctx = EvalContext {
                row,
                scalars: &env.scalars,
            };
            let mut key_vals = Vec::with_capacity(by.len());
            let mut key_strs = Vec::with_capacity(by.len());
            for item in by {
                let v = eval_expr(&item.expr, &ctx)?;
                key_strs.push(v.group_key());
                key_vals.push(v);
            }
            let composite = key_strs.join("\x1f");
            groups
                .entry(composite)
                .or_insert_with(|| (key_vals, Vec::new()))
                .1
                .push(row);
        }
    }

    let mut out_rows = Vec::with_capacity(groups.len());
    for (_, (by_vals, group_rows)) in groups {
        let mut out = Row::new();
        for (name, val) in by_names.iter().zip(by_vals.into_iter()) {
            out.insert(name.clone(), val);
        }
        for (agg_item, agg_name) in aggs.iter().zip(agg_names.iter()) {
            let val = eval_aggregation(&agg_item.expr, &group_rows, env)?;
            out.insert(agg_name.clone(), val);
        }
        out_rows.push(out);
    }

    let mut columns = by_names;
    columns.extend(agg_names);
    if out_rows.is_empty() {
        Ok(TableResult {
            columns,
            rows: out_rows,
        })
    } else {
        Ok(TableResult::from_rows(out_rows))
    }
}

fn eval_aggregation(expr: &Expr, rows: &[&Row], env: &Env<'_>) -> Result<Value, ExecError> {
    let Expr::Call { name, args } = expr else {
        return Err(ExecError::Runtime(
            "summarize expressions must be aggregation function calls".to_string(),
        ));
    };

    match name.to_ascii_lowercase().as_str() {
        "count" => Ok(Value::Int(rows.len() as i64)),
        "countif" => {
            if args.len() != 1 {
                return Err(ExecError::Runtime(
                    "countif() expects 1 predicate argument".to_string(),
                ));
            }
            let mut count = 0i64;
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                if eval_expr(&args[0], &ctx)?.is_truthy() {
                    count += 1;
                }
            }
            Ok(Value::Int(count))
        }
        "dcount" => {
            if args.is_empty() {
                return Err(ExecError::Runtime("dcount() expects an expression".to_string()));
            }
            let mut set = HashSet::new();
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                let v = eval_expr(&args[0], &ctx)?;
                if !v.is_null() {
                    set.insert(v.group_key());
                }
            }
            Ok(Value::Int(set.len() as i64))
        }
        "sum" => {
            if args.len() != 1 {
                return Err(ExecError::Runtime("sum() expects 1 argument".to_string()));
            }
            let mut sum_f = 0.0f64;
            let mut all_int = true;
            let mut sum_i = 0i64;
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                match eval_expr(&args[0], &ctx)? {
                    Value::Int(i) => {
                        sum_i += i;
                        sum_f += i as f64;
                    }
                    Value::Real(f) => {
                        all_int = false;
                        sum_f += f;
                    }
                    v => {
                        if let Some(f) = v.as_f64() {
                            all_int = false;
                            sum_f += f;
                        }
                    }
                }
            }
            Ok(if all_int {
                Value::Int(sum_i)
            } else {
                Value::Real(sum_f)
            })
        }
        "avg" => {
            if args.len() != 1 {
                return Err(ExecError::Runtime("avg() expects 1 argument".to_string()));
            }
            let mut total = 0.0f64;
            let mut n = 0usize;
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                if let Some(f) = eval_expr(&args[0], &ctx)?.as_f64() {
                    total += f;
                    n += 1;
                }
            }
            Ok(if n == 0 {
                Value::Null
            } else {
                Value::Real(total / n as f64)
            })
        }
        "min" | "max" => {
            if args.len() != 1 {
                return Err(ExecError::Runtime(format!("{name}() expects 1 argument")));
            }
            let is_min = name.eq_ignore_ascii_case("min");
            let mut best: Option<Value> = None;
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                let v = eval_expr(&args[0], &ctx)?;
                if v.is_null() {
                    continue;
                }
                best = match best {
                    None => Some(v),
                    Some(cur) => {
                        let ord = v.cmp_values(&cur);
                        if (is_min && ord == Ordering::Less) || (!is_min && ord == Ordering::Greater)
                        {
                            Some(v)
                        } else {
                            Some(cur)
                        }
                    }
                };
            }
            Ok(best.unwrap_or(Value::Null))
        }
        "make_list" => {
            if args.is_empty() {
                return Err(ExecError::Runtime("make_list() expects an expression".to_string()));
            }
            let mut list = Vec::with_capacity(rows.len());
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                list.push(eval_expr(&args[0], &ctx)?);
            }
            Ok(Value::Array(list))
        }
        "make_set" => {
            if args.is_empty() {
                return Err(ExecError::Runtime("make_set() expects an expression".to_string()));
            }
            let mut seen = HashSet::new();
            let mut set = Vec::new();
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                let v = eval_expr(&args[0], &ctx)?;
                if seen.insert(v.group_key()) {
                    set.push(v);
                }
            }
            Ok(Value::Array(set))
        }
        "any" | "take_any" => {
            if args.is_empty() {
                return Err(ExecError::Runtime(format!("{name}() expects an expression")));
            }
            if let Some(first) = rows.first() {
                let ctx = EvalContext {
                    row: first,
                    scalars: &env.scalars,
                };
                Ok(eval_expr(&args[0], &ctx)?)
            } else {
                Ok(Value::Null)
            }
        }
        "arg_max" | "arg_min" => {
            if args.len() != 2 {
                return Err(ExecError::Runtime(format!(
                    "{name}() expects (maximizeExpr, returnExpr)"
                )));
            }
            let is_max = name.eq_ignore_ascii_case("arg_max");
            let mut best_key: Option<Value> = None;
            let mut best_val = Value::Null;
            for row in rows {
                let ctx = EvalContext {
                    row,
                    scalars: &env.scalars,
                };
                let k = eval_expr(&args[0], &ctx)?;
                if k.is_null() {
                    continue;
                }
                let replace = match &best_key {
                    None => true,
                    Some(cur) => {
                        let ord = k.cmp_values(cur);
                        (is_max && ord == Ordering::Greater) || (!is_max && ord == Ordering::Less)
                    }
                };
                if replace {
                    best_key = Some(k);
                    best_val = eval_expr(&args[1], &ctx)?;
                }
            }
            Ok(best_val)
        }
        other => Err(ExecError::Runtime(format!(
            "unsupported aggregation function '{other}'"
        ))),
    }
}
