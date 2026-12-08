use std::path::Path;
use std::process::Command;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditorError {
    #[error("editor command is empty")]
    EmptyCommand,
    #[error("failed to launch editor '{editor}': {source}")]
    Spawn {
        editor: String,
        source: std::io::Error,
    },
    #[error("editor '{editor}' exited with non-zero status: {code:?}")]
    NonZeroExit { editor: String, code: Option<i32> },
}

/// Builds the command and argument list for opening `file` at `line` in `editor_cmd`.
pub fn build_editor_invocation(
    editor_cmd: &str,
    file: &Path,
    line: usize,
) -> Result<(String, Vec<String>), EditorError> {
    let parts: Vec<&str> = editor_cmd.split_whitespace().collect();
    if parts.is_empty() {
        return Err(EditorError::EmptyCommand);
    }

    let program = parts[0].to_string();
    let mut args: Vec<String> = parts[1..].iter().map(|s| s.to_string()).collect();
    let file_str = file.to_string_lossy().to_string();

    let exe_name = Path::new(&program)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&program)
        .to_ascii_lowercase();

    match exe_name.as_str() {
        "nvim" | "vim" | "vi" | "nano" | "hx" | "helix" | "emacs" => {
            args.push(format!("+{}", line));
            args.push(file_str);
        }
        "code" | "code-insiders" | "cursor" | "codium" => {
            args.push("--goto".to_string());
            args.push(format!("{}:{}", file_str, line));
        }
        "subl" | "sublime_text" | "zed" => {
            args.push(format!("{}:{}", file_str, line));
        }
        "notepad++" => {
            args.push(format!("-n{}", line));
            args.push(file_str);
        }
        _ => {
            args.push(file_str);
        }
    }

    Ok((program, args))
}

/// Launches the configured editor and waits for it to exit.
pub fn open_in_editor(editor_cmd: &str, file: &Path, line: usize) -> Result<(), EditorError> {
    let (program, args) = build_editor_invocation(editor_cmd, file, line)?;
    let status = Command::new(&program)
        .args(&args)
        .status()
        .map_err(|source| EditorError::Spawn {
            editor: program.clone(),
            source,
        })?;

    if !status.success() {
        return Err(EditorError::NonZeroExit {
            editor: program,
            code: status.code(),
        });
    }
    Ok(())
}
