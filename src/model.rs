use std::path::PathBuf;

use indexmap::IndexMap;

/// A single note item parsed from a Markdown heading and its associated section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteItem {
    /// Unique index within the containing NoteFile's `items` vector.
    pub id: usize,
    /// Heading level (1..=6).
    pub level: u8,
    /// Heading title text (trimmed).
    pub title: String,
    /// 1-based line number of the heading in the source Markdown file.
    pub line: usize,
    /// Path to the source Markdown file.
    pub file: PathBuf,
    /// User-defined string properties extracted immediately after the header.
    pub properties: IndexMap<String, String>,
    /// Markdown body excluding the header and leading property block.
    pub body: String,
    /// Parent item index within `NoteFile.items`, if `level > 1`.
    pub parent: Option<usize>,
    /// Direct child item indices within `NoteFile.items`.
    pub children: Vec<usize>,
}

/// All note items parsed from a single Markdown file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteFile {
    /// Table name derived from the file stem (filename without `.md`).
    pub table_name: String,
    /// Path to the Markdown file.
    pub path: PathBuf,
    /// Flat arena of all note items in document order.
    pub items: Vec<NoteItem>,
    /// Indices of top-level (level 1) note items in document order.
    pub roots: Vec<usize>,
}

/// A collection of loaded Markdown files and their grouped KQL tables.
#[derive(Debug, Clone, Default)]
pub struct Workspace {
    /// All loaded files in deterministic sorted-path order.
    pub files: Vec<NoteFile>,
}

impl Workspace {
    /// Returns all unique table names in deterministic order.
    pub fn table_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for file in &self.files {
            if !names.contains(&file.table_name) {
                names.push(file.table_name.clone());
            }
        }
        names
    }

    /// Returns all files belonging to a given table name.
    pub fn files_for_table(&self, table_name: &str) -> Vec<&NoteFile> {
        self.files
            .iter()
            .filter(|f| f.table_name == table_name)
            .collect()
    }
}
