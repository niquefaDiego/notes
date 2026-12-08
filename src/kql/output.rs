use thiserror::Error;

use crate::cli::OutputFormat;
use crate::kql::exec::TableResult;

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("failed to format JSON output: {0}")]
    Json(#[from] serde_json::Error),
    #[error("failed to format CSV output: {0}")]
    Csv(#[from] csv::Error),
    #[error("I/O error while formatting output: {0}")]
    Io(#[from] std::io::Error),
    #[error("UTF-8 encoding error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
}

pub fn format_result(result: &TableResult, format: OutputFormat) -> Result<String, FormatError> {
    match format {
        OutputFormat::Json => format_json(result),
        OutputFormat::Csv => format_csv(result),
    }
}

pub fn format_json(result: &TableResult) -> Result<String, FormatError> {
    let mut json_rows = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        let mut obj = serde_json::Map::new();
        for col in &result.columns {
            if let Some(val) = row.get(col) {
                obj.insert(col.clone(), val.to_json());
            } else {
                obj.insert(col.clone(), serde_json::Value::Null);
            }
        }
        json_rows.push(serde_json::Value::Object(obj));
    }
    Ok(serde_json::to_string_pretty(&json_rows)?)
}

pub fn format_csv(result: &TableResult) -> Result<String, FormatError> {
    let mut wtr = csv::Writer::from_writer(Vec::new());
    if !result.columns.is_empty() {
        wtr.write_record(&result.columns)?;
        for row in &result.rows {
            let record: Vec<String> = result
                .columns
                .iter()
                .map(|c| row.get(c).map(|v| v.to_string_value()).unwrap_or_default())
                .collect();
            wtr.write_record(&record)?;
        }
    }
    let bytes = wtr.into_inner().map_err(|e| e.into_error())?;
    Ok(String::from_utf8(bytes)?)
}
