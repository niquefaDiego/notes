use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};

/// Pretty-prints a Markdown string into styled `ratatui::text::Text`.
pub fn render_markdown(input: &str) -> Text<'static> {
    if input.trim().is_empty() {
        return Text::from(Line::from(Span::styled(
            "(no body)",
            Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
        )));
    }

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(input, opts);

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut style_stack: Vec<Style> = vec![Style::default()];
    let mut in_code_block = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut blockquote_depth: usize = 0;

    let current_style = |stack: &[Style]| -> Style {
        stack.iter().copied().fold(Style::default(), |acc, s| acc.patch(s))
    };

    let flush_line = |lines: &mut Vec<Line<'static>>,
                      spans: &mut Vec<Span<'static>>,
                      bq_depth: usize| {
        if !spans.is_empty() {
            let mut prefix = Vec::new();
            for _ in 0..bq_depth {
                prefix.push(Span::styled(
                    "│ ",
                    Style::default().fg(Color::DarkGray),
                ));
            }
            prefix.append(spans);
            lines.push(Line::from(prefix));
        }
    };

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    if !lines.is_empty() {
                        lines.push(Line::default());
                    }
                    let color = match level {
                        HeadingLevel::H1 => Color::Cyan,
                        HeadingLevel::H2 => Color::Blue,
                        HeadingLevel::H3 => Color::Green,
                        _ => Color::Yellow,
                    };
                    style_stack.push(Style::default().fg(color).add_modifier(Modifier::BOLD));
                }
                Tag::Paragraph => {}
                Tag::BlockQuote(_) => {
                    blockquote_depth += 1;
                    style_stack.push(Style::default().fg(Color::Gray).add_modifier(Modifier::ITALIC));
                }
                Tag::CodeBlock(_) => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    in_code_block = true;
                    lines.push(Line::from(Span::styled(
                        "────────────────────────────────",
                        Style::default().fg(Color::DarkGray),
                    )));
                }
                Tag::List(start) => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    list_stack.push(start);
                }
                Tag::Item => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                    let marker = match list_stack.last_mut() {
                        Some(Some(num)) => {
                            let s = format!("{indent}{num}. ");
                            *num += 1;
                            s
                        }
                        _ => format!("{indent}• "),
                    };
                    current_spans.push(Span::styled(marker, Style::default().fg(Color::Cyan)));
                }
                Tag::Emphasis => {
                    style_stack.push(Style::default().add_modifier(Modifier::ITALIC));
                }
                Tag::Strong => {
                    style_stack.push(Style::default().add_modifier(Modifier::BOLD));
                }
                Tag::Strikethrough => {
                    style_stack.push(Style::default().add_modifier(Modifier::CROSSED_OUT));
                }
                Tag::Link { .. } => {
                    style_stack.push(
                        Style::default()
                            .fg(Color::LightBlue)
                            .add_modifier(Modifier::UNDERLINED),
                    );
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    style_stack.pop();
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    lines.push(Line::default());
                }
                TagEnd::Paragraph => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    if list_stack.is_empty() {
                        lines.push(Line::default());
                    }
                }
                TagEnd::BlockQuote(_) => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    blockquote_depth = blockquote_depth.saturating_sub(1);
                    style_stack.pop();
                    lines.push(Line::default());
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    lines.push(Line::from(Span::styled(
                        "────────────────────────────────",
                        Style::default().fg(Color::DarkGray),
                    )));
                    lines.push(Line::default());
                }
                TagEnd::List(_) => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                    list_stack.pop();
                    if list_stack.is_empty() {
                        lines.push(Line::default());
                    }
                }
                TagEnd::Item => {
                    flush_line(&mut lines, &mut current_spans, blockquote_depth);
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                    style_stack.pop();
                }
                _ => {}
            },
            Event::Text(text) => {
                if in_code_block {
                    for code_line in text.lines() {
                        lines.push(Line::from(Span::styled(
                            format!("  {code_line}"),
                            Style::default().fg(Color::LightYellow),
                        )));
                    }
                } else {
                    let style = current_style(&style_stack);
                    current_spans.push(Span::styled(text.into_string(), style));
                }
            }
            Event::Code(code) => {
                current_spans.push(Span::styled(
                    format!("`{code}`"),
                    Style::default()
                        .fg(Color::LightYellow)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            Event::SoftBreak => {
                current_spans.push(Span::raw(" "));
            }
            Event::HardBreak => {
                flush_line(&mut lines, &mut current_spans, blockquote_depth);
            }
            Event::Rule => {
                flush_line(&mut lines, &mut current_spans, blockquote_depth);
                lines.push(Line::from(Span::styled(
                    "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━",
                    Style::default().fg(Color::DarkGray),
                )));
            }
            Event::TaskListMarker(checked) => {
                let icon = if checked { "[x] " } else { "[ ] " };
                let color = if checked { Color::Green } else { Color::Yellow };
                current_spans.push(Span::styled(icon, Style::default().fg(color)));
            }
            _ => {}
        }
    }

    flush_line(&mut lines, &mut current_spans, blockquote_depth);

    while lines.last().is_some_and(|l| l.spans.is_empty()) {
        lines.pop();
    }

    Text::from(lines)
}
