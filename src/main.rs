use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use notes::cli::{Cli, Commands, ConfigAction};
use notes::config::AppConfig;
use notes::kql::output::format_result;
use notes::kql::run_query;
use notes::loader::load_workspace_filtered;
use notes::tui::run_tui;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();

    if let Some(Commands::Config { action }) = cli.command {
        return handle_config(action);
    }

    let target_path = cli.path.unwrap_or_else(|| PathBuf::from("."));
    let workspace = load_workspace_filtered(&target_path, cli.where_clause.as_deref())
        .map_err(|e| e.to_string())?;

    if let Some(query_arg) = cli.query {
        let query_text = resolve_query_text(&query_arg)?;
        let result = run_query(&query_text, &workspace).map_err(|e| e.to_string())?;
        let formatted = format_result(&result, cli.format).map_err(|e| e.to_string())?;
        print!("{formatted}");
        if !formatted.ends_with('\n') {
            println!();
        }
        return Ok(());
    }

    let config = AppConfig::load().map_err(|e| e.to_string())?;
    run_tui(&target_path, workspace, config.editor, cli.where_clause.as_deref())
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn handle_config(action: ConfigAction) -> Result<(), String> {
    match action {
        ConfigAction::SetEditor { editor } => {
            let trimmed = editor.trim();
            if trimmed.is_empty() {
                return Err("editor command cannot be empty".to_string());
            }
            let mut cfg = AppConfig::load().map_err(|e| e.to_string())?;
            cfg.editor = trimmed.to_string();
            let path = cfg.save().map_err(|e| e.to_string())?;
            println!("Default editor set to '{}' (saved to {})", cfg.editor, path.display());
            Ok(())
        }
        ConfigAction::GetEditor => {
            let cfg = AppConfig::load().map_err(|e| e.to_string())?;
            println!("{}", cfg.editor);
            Ok(())
        }
        ConfigAction::Show => {
            let path = AppConfig::default_path().map_err(|e| e.to_string())?;
            let cfg = AppConfig::load().map_err(|e| e.to_string())?;
            println!("config_path = {}", path.display());
            println!("editor = {}", cfg.editor);
            Ok(())
        }
    }
}

fn resolve_query_text(query_arg: &str) -> Result<String, String> {
    let p = Path::new(query_arg);
    if p.is_file() {
        fs::read_to_string(p)
            .map_err(|e| format!("failed to read KQL file '{}': {e}", p.display()))
    } else if query_arg.ends_with(".kql") {
        Err(format!("KQL file not found: '{query_arg}'"))
    } else {
        Ok(query_arg.to_string())
    }
}
