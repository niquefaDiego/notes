use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;
use thiserror::Error;

use crate::model::{NoteFile, NoteItem};

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("{path}:{line}: {message}")]
    Syntax {
        path: PathBuf,
        line: usize,
        message: String,
    },
}

fn property_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\-\s([A-Za-z_][A-Za-z0-9_]+):\s(.+)$").expect("valid property regex")
    })
}

struct RawSection {
    level: u8,
    title: String,
    line: usize,
    raw_lines: Vec<String>,
}

/// Detects an ATX Markdown heading (`#`..`######` followed by whitespace or EOL).
fn parse_heading(line: &str) -> Option<(u8, String)> {
    let bytes = line.as_bytes();
    let hashes = bytes.iter().take_while(|&&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    if bytes.len() > hashes && !bytes[hashes].is_ascii_whitespace() {
        return None;
    }
    let title = line[hashes..].trim().to_string();
    Some((hashes as u8, title))
}

/// Detects the opening or closing of a Markdown fenced code block (``` or ~~~).
fn detect_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = 1 + chars.take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

/// Parses a single Markdown file into a validated tree of note items.
pub fn parse_markdown(path: &Path, content: &str) -> Result<NoteFile, ParseError> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut sections: Vec<RawSection> = Vec::new();
    let mut active_fence: Option<(char, usize)> = None;

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;

        if let Some((fence_char, fence_len)) = active_fence {
            if let Some((c, len)) = detect_fence(line) {
                if c == fence_char && len >= fence_len && line.trim().chars().all(|ch| ch == c) {
                    active_fence = None;
                }
            }
            if let Some(sec) = sections.last_mut() {
                sec.raw_lines.push(line.to_string());
            }
            continue;
        }

        if let Some((c, len)) = detect_fence(line) {
            if sections.is_empty() {
                return Err(ParseError::Syntax {
                    path: path.to_path_buf(),
                    line: line_no,
                    message: "file must start with a level-1 header ('# ...') before any content"
                        .to_string(),
                });
            }
            active_fence = Some((c, len));
            if let Some(sec) = sections.last_mut() {
                sec.raw_lines.push(line.to_string());
            }
            continue;
        }

        if let Some((level, title)) = parse_heading(line) {
            if title.is_empty() {
                return Err(ParseError::Syntax {
                    path: path.to_path_buf(),
                    line: line_no,
                    message: "header title cannot be empty".to_string(),
                });
            }
            sections.push(RawSection {
                level,
                title,
                line: line_no,
                raw_lines: Vec::new(),
            });
        } else if let Some(sec) = sections.last_mut() {
            sec.raw_lines.push(line.to_string());
        } else if !line.trim().is_empty() {
            return Err(ParseError::Syntax {
                path: path.to_path_buf(),
                line: line_no,
                message: "file must start with a level-1 header ('# ...') before any content"
                    .to_string(),
            });
        }
    }

    if sections.is_empty() {
        return Err(ParseError::Syntax {
            path: path.to_path_buf(),
            line: 1,
            message: "file contains no note headers; expected at least one level-1 header"
                .to_string(),
        });
    }

    if sections[0].level != 1 {
        return Err(ParseError::Syntax {
            path: path.to_path_buf(),
            line: sections[0].line,
            message: format!(
                "file must start with a level-1 header ('#'), found level-{} header",
                sections[0].level
            ),
        });
    }

    let prop_re = property_regex();
    let mut items: Vec<NoteItem> = Vec::with_capacity(sections.len());
    let mut roots: Vec<usize> = Vec::new();
    // Stack of (level, item_id) representing the current ancestor chain.
    let mut stack: Vec<(u8, usize)> = Vec::new();

    for sec in sections {
        let id = items.len();

        let parent = if sec.level == 1 {
            stack.clear();
            roots.push(id);
            None
        } else {
            while let Some(&(top_level, _)) = stack.last() {
                if top_level >= sec.level {
                    stack.pop();
                } else {
                    break;
                }
            }
            match stack.last() {
                Some(&(top_level, parent_id)) if top_level + 1 == sec.level => Some(parent_id),
                Some(&(top_level, _)) => {
                    return Err(ParseError::Syntax {
                        path: path.to_path_buf(),
                        line: sec.line,
                        message: format!(
                            "invalid heading level jump from level {} to level {} (cannot skip levels)",
                            top_level, sec.level
                        ),
                    });
                }
                None => {
                    return Err(ParseError::Syntax {
                        path: path.to_path_buf(),
                        line: sec.line,
                        message: format!(
                            "level-{} header has no valid parent level-{} header",
                            sec.level,
                            sec.level - 1
                        ),
                    });
                }
            }
        };

        let (properties, body) = extract_properties_and_body(&sec.raw_lines, prop_re);

        items.push(NoteItem {
            id,
            level: sec.level,
            title: sec.title,
            line: sec.line,
            file: path.to_path_buf(),
            properties,
            body,
            parent,
            children: Vec::new(),
        });

        if let Some(parent_id) = parent {
            items[parent_id].children.push(id);
        }

        stack.push((sec.level, id));
    }

    let table_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("notes")
        .to_string();

    Ok(NoteFile {
        table_name,
        path: path.to_path_buf(),
        items,
        roots,
    })
}

fn extract_properties_and_body(
    raw_lines: &[String],
    prop_re: &Regex,
) -> (IndexMap<String, String>, String) {
    let mut properties = IndexMap::new();
    let mut idx = 0;

    // Skip 0 or more blank lines immediately after the header.
    while idx < raw_lines.len() && raw_lines[idx].trim().is_empty() {
        idx += 1;
    }

    // Consume consecutive property lines.
    while idx < raw_lines.len() {
        if let Some(caps) = prop_re.captures(&raw_lines[idx]) {
            let key = caps[1].to_string();
            let val = caps[2].trim_end().to_string();
            properties.insert(key, val);
            idx += 1;
        } else {
            break;
        }
    }

    // Trim leading and trailing blank lines from the remaining markdown body.
    let mut start = idx;
    while start < raw_lines.len() && raw_lines[start].trim().is_empty() {
        start += 1;
    }
    let mut end = raw_lines.len();
    while end > start && raw_lines[end - 1].trim().is_empty() {
        end -= 1;
    }

    let body = raw_lines[start..end].join("\n");
    (properties, body)
}
