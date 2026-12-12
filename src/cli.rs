use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "notes",
    version,
    about = "Fast CLI/TUI notes manager with domain-specific Markdown and KQL queries"
)]
pub struct Cli {
    /// Path to a Markdown file or directory containing Markdown files (defaults to current directory)
    #[arg(value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// Run a KQL query from a .kql file path or an inline query string
    #[arg(short = 'q', long = "query", value_name = "FILE_OR_QUERY")]
    pub query: Option<String>,

    /// Load notes matching a KQL predicate, including their ancestors
    #[arg(short = 'w', long = "where", value_name = "PREDICATE")]
    pub where_clause: Option<String>,

    /// Output format for KQL query results
    #[arg(short = 'f', long = "format", value_enum, default_value_t = OutputFormat::Json)]
    pub format: OutputFormat,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Json,
    Csv,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// View or update application configuration
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Set the default text editor command (e.g. nvim, code, notepad, nano)
    SetEditor {
        /// Editor executable or command
        editor: String,
    },
    /// Show the currently configured default text editor
    GetEditor,
    /// Show the configuration file path and current settings
    Show,
}
