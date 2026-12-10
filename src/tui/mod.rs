pub mod markdown;
pub mod state;
pub mod ui;

use std::io;
use std::path::Path;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use thiserror::Error;

use crate::editor::open_in_editor;
use crate::loader::load_workspace_filtered;
use crate::model::Workspace;
use crate::tui::state::{AppAction, AppState};

#[derive(Debug, Error)]
pub enum TuiError {
    #[error("terminal I/O error: {0}")]
    Io(#[from] io::Error),
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>, io::Error> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    Terminal::new(backend)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<(), io::Error> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}

/// Runs the interactive split-pane TUI until the user quits.
pub fn run_tui(
    source_path: &Path,
    workspace: Workspace,
    editor: String,
    where_clause: Option<&str>,
) -> Result<(), TuiError> {
    let mut terminal = setup_terminal()?;
    let mut state = AppState::new(workspace, editor);

    let result = run_loop(&mut terminal, source_path, &mut state, where_clause);
    let _ = restore_terminal(&mut terminal);
    result
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    source_path: &Path,
    state: &mut AppState,
    where_clause: Option<&str>,
) -> Result<(), TuiError> {
    loop {
        terminal.draw(|f| ui::draw(f, state))?;

        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match state.handle_key(key) {
                    AppAction::None => {}
                    AppAction::Quit => break,
                    AppAction::Reload => match load_workspace_filtered(source_path, where_clause) {
                        Ok(ws) => {
                            state.reload_workspace(ws);
                            state.status_message = Some("Reloaded workspace.".to_string());
                        }
                        Err(e) => {
                            state.status_message = Some(format!("Reload error: {e}"));
                        }
                    },
                    AppAction::OpenEditor { file, line } => {
                        restore_terminal(terminal)?;
                        let edit_res = open_in_editor(&state.editor, &file, line);
                        *terminal = setup_terminal()?;
                        terminal.clear()?;

                        if let Err(e) = edit_res {
                            state.status_message = Some(format!("Editor error: {e}"));
                        } else {
                            match load_workspace_filtered(source_path, where_clause) {
                                Ok(ws) => {
                                    state.reload_workspace(ws);
                                    state.status_message =
                                        Some(format!("Reloaded after editing {}", file.display()));
                                }
                                Err(e) => {
                                    state.status_message =
                                        Some(format!("Parse error after edit: {e}"));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
