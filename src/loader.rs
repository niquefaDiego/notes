use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;
use walkdir::WalkDir;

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
