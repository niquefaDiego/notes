use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::tui::markdown::render_markdown;
use crate::tui::state::{AppState, FocusPane, PendingKey};

pub fn draw(frame: &mut Frame, state: &AppState) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(frame.area());

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(outer[0]);

    draw_tree(frame, state, panes[0]);
    draw_preview(frame, state, panes[1]);
    draw_status_bar(frame, state, outer[1]);

    if state.show_help {
        draw_help_popup(frame, frame.area());
    }
}

fn draw_tree(frame: &mut Frame, state: &AppState, area: Rect) {
    let border_style = if state.focus == FocusPane::Tree {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let items: Vec<ListItem> = state
        .visible
        .iter()
        .map(|node| {
            let item = &state.workspace.files[node.file_idx].items[node.item_id];
            let indent = "  ".repeat(node.depth);
            let icon = if node.has_children {
                if node.is_expanded {
                    "▾ "
                } else {
                    "▸ "
                }
            } else {
                "• "
            };

            let title_style = match item.level {
                1 => Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                2 => Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                _ => Style::default().fg(Color::Gray),
            };

            let mut spans = vec![
                Span::raw(indent),
                Span::styled(icon, Style::default().fg(Color::Yellow)),
                Span::styled(item.title.clone(), title_style),
            ];

            if let Some(priority) = item.properties.get("priority") {
                let p_style = match priority.to_ascii_lowercase().as_str() {
                    "critical" => Style::default().fg(Color::Red),
                    "high" => Style::default().fg(Color::LightRed),
                    "medium" => Style::default().fg(Color::Yellow),
                    "low" => Style::default().fg(Color::Green),
                    _ => Style::default(),
                };
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    format!("[{priority}]"),
                    p_style,
                ));
            }

            ListItem::new(Line::from(spans))
        })
        .collect();

    let title = format!(" Notes ({}) ", state.visible.len());
    let list = List::new(items)
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(border_style),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▌ ");

    let mut list_state = ListState::default();
    if !state.visible.is_empty() {
        list_state.select(Some(state.selected));
    }

    frame.render_stateful_widget(list, area, &mut list_state);
}

fn draw_preview(frame: &mut Frame, state: &AppState, area: Rect) {
    let border_style = if state.focus == FocusPane::Preview {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let mut lines: Vec<Line<'static>> = Vec::new();
    let title = if let Some(item) = state.selected_item() {
        let hashes = "#".repeat(item.level as usize);
        lines.push(Line::from(vec![
            Span::styled(
                format!("{hashes} "),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                item.title.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(Span::styled(
            format!("{}:{}", item.file.display(), item.line),
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::default());

        if !item.properties.is_empty() {
            for (k, v) in &item.properties {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{k}: "),
                        Style::default()
                            .fg(Color::Magenta)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(v.clone(), Style::default().fg(Color::White)),
                ]));
            }
            lines.push(Line::from(Span::styled(
                "────────────────────────────────────────",
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::default());
        }

        let md_text = render_markdown(&item.body);
        lines.extend(md_text.lines);

        format!(" Preview — {} ", item.title)
    } else {
        lines.push(Line::from(Span::styled(
            "No notes found.",
            Style::default().fg(Color::DarkGray),
        )));
        " Preview ".to_string()
    };

    let paragraph = Paragraph::new(Text::from(lines))
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(border_style),
        )
        .wrap(Wrap { trim: false })
        .scroll((state.preview_scroll, 0));

    frame.render_widget(paragraph, area);
}

fn draw_status_bar(frame: &mut Frame, state: &AppState, area: Rect) {
    let text = if state.search_mode {
        format!("/{}", state.search_input)
    } else if let Some(msg) = &state.status_message {
        msg.clone()
    } else {
        let pending = match state.pending_key {
            PendingKey::None => "",
            PendingKey::G => " [g]",
            PendingKey::CtrlW => " [Ctrl-w]",
        };
        let loc = state
            .selected_item()
            .map(|i| format!("{}:{}", i.file.display(), i.line))
            .unwrap_or_else(|| "empty".to_string());
        format!(
            " NORMAL{pending} | {loc} | editor: {} | Enter: edit | j/k/h/l: nav | o/c/O/C: fold | /: search | ?: help | q: quit",
            state.editor
        )
    };

    let style = if state.search_mode {
        Style::default().bg(Color::Blue).fg(Color::White)
    } else {
        Style::default().bg(Color::DarkGray).fg(Color::White)
    };

    frame.render_widget(Paragraph::new(text).style(style), area);
}

fn draw_help_popup(frame: &mut Frame, area: Rect) {
    let popup_area = centered_rect(64, 70, area);
    frame.render_widget(Clear, popup_area);

    let help_lines = vec![
        Line::from(Span::styled(
            "Neovim-style Keybindings",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from("  j / k, Down / Up      Move selection or scroll preview"),
        Line::from("  h / l, Left / Right   Collapse / Expand (or jump parent/child)"),
        Line::from("  Space                 Toggle expand/collapse"),
        Line::from("  o / c                 Open / Close current fold"),
        Line::from("  O / C                 Open all / Close to top 2 levels"),
        Line::from("  gg / G                Jump to top / bottom"),
        Line::from("  Ctrl-d / Ctrl-u       Half-page down / up"),
        Line::from("  Ctrl-w w/h/l, Tab     Switch focus between Tree and Preview"),
        Line::from("  /  then n / N         Search items; next / previous match"),
        Line::from("  Enter                 Open item in configured editor at line"),
        Line::from("  r                     Reload Markdown files from disk"),
        Line::from("  ?                     Toggle this help"),
        Line::from("  q / Ctrl-c            Quit"),
    ];

    let popup = Paragraph::new(Text::from(help_lines))
        .block(
            Block::default()
                .title(" Help (press Esc or ? to close) ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow)),
        )
        .wrap(Wrap { trim: false });

    frame.render_widget(popup, popup_area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}
