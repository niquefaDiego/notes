pub mod ast;
pub mod eval;
pub mod exec;
pub mod lexer;
pub mod output;
pub mod parser;
pub mod value;

use thiserror::Error;

use crate::kql::exec::{execute_script, ExecError, TableResult};
use crate::kql::parser::{parse_script, KqlParseError};
use crate::model::Workspace;

#[derive(Debug, Error)]
pub enum KqlError {
    #[error(transparent)]
    Parse(#[from] KqlParseError),
    #[error(transparent)]
    Exec(#[from] ExecError),
}

/// Parses and executes a KQL query string against the loaded workspace.
pub fn run_query(query: &str, workspace: &Workspace) -> Result<TableResult, KqlError> {
    let script = parse_script(query)?;
    let result = execute_script(&script, workspace)?;
    Ok(result)
}
