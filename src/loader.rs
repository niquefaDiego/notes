use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;
use walkdir::WalkDir;

use crate::kql::eval::{eval_expr, EvalContext};
use crate::kql::exec::{build_table_from_files, ExecError};
use crate::kql::parser::parse_predicate;
use crate::kql::KqlError;
use crate::model::Workspace;
use crate::parser::{parse_markdown, ParseError};

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("path does not exist: {0}")]
    NotFound(PathBuf),
    #[error("failed to read file {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to traverse directory: {0}")]
    Walk(#[from] walkdir::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error("invalid --where filter: {0}")]
    Filter(#[from] KqlError),
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("md"))
        .unwrap_or(false)
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

/// Loads a single Markdown file or recursively loads all `.md` files in a directory.
pub fn load_workspace(path: &Path) -> Result<Workspace, LoadError> {
    if !path.exists() {
        return Err(LoadError::NotFound(path.to_path_buf()));
    }

    let mut md_paths: Vec<PathBuf> = Vec::new();

    if path.is_file() {
        md_paths.push(path.to_path_buf());
    } else {
        for entry in WalkDir::new(path)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 {
                    return true;
                }
                if e.file_type().is_dir() {
                    let name = e.file_name().to_string_lossy();
                    return !should_skip_dir(&name);
                }
                true
            })
        {
            let entry = entry?;
            if entry.file_type().is_file() && is_markdown_file(entry.path()) {
                md_paths.push(entry.into_path());
            }
        }
        md_paths.sort();
    }

    let mut files = Vec::with_capacity(md_paths.len());
    for md_path in md_paths {
        let content = fs::read_to_string(&md_path).map_err(|source| LoadError::Io {
            path: md_path.clone(),
            source,
        })?;
        let parsed = parse_markdown(&md_path, &content)?;
        files.push(parsed);
    }

    Ok(Workspace { files })
}

/// Loads matching notes and their complete ancestor chains in document order.
pub fn load_workspace_filtered(
    path: &Path,
    where_clause: Option<&str>,
) -> Result<Workspace, LoadError> {
    let predicate = where_clause
        .map(parse_predicate)
        .transpose()
        .map_err(KqlError::from)?;
    let mut workspace = load_workspace(path)?;
    let Some(predicate) = predicate else {
        return Ok(workspace);
    };

    let scalars = Default::default();
    for file in &mut workspace.files {
        let table = build_table_from_files(&[file]);
        let mut keep = vec![false; file.items.len()];
        for (item, row) in file.items.iter().zip(&table.rows) {
            let ctx = EvalContext { row, scalars: &scalars };
            if eval_expr(&predicate, &ctx)
                .map_err(ExecError::from)
                .map_err(KqlError::from)?
                .is_truthy()
            {
                let mut ancestor = Some(item.id);
                while let Some(id) = ancestor {
                    if keep[id] {
                        break;
                    }
                    keep[id] = true;
                    ancestor = file.items[id].parent;
                }
            }
        }

        // Rebuild arena indices while preserving source locations and tree shape.
        let mut remap = vec![None; file.items.len()];
        let mut next_id = 0;
        for (id, retained) in keep.iter().enumerate() {
            if *retained {
                remap[id] = Some(next_id);
                next_id += 1;
            }
        }
        file.items.retain(|item| keep[item.id]);
        file.roots = file.roots.iter().filter_map(|&id| remap[id]).collect();
        for (id, item) in file.items.iter_mut().enumerate() {
            item.id = id;
            item.parent = item.parent.and_then(|pid| remap[pid]);
            item.children = item.children.iter().filter_map(|&cid| remap[cid]).collect();
        }
    }
    Ok(workspace)
}
