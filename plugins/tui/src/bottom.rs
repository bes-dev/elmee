//! Everything the terminal user types into, and the panels that replace it.
//!
//! The input box, the command menu, reverse search, the question dialog and
//! the model picker all occupy the same place on screen and are mutually
//! exclusive, so they belong together: which one is showing is one decision,
//! made here.

use super::text::{Line, Span};
use super::text::{Modifier, Style};
use elmee_core::InteractionRequest;

use super::input::Editor;
use super::render::{cursor_in, wrap_chars, wrap_line};
use super::theme::t;

pub(super) fn dialog_view(
    dialog: &super::dialog::Dialog,
    width: usize,
    max_rows: usize,
) -> (Vec<Line>, (u16, u16)) {
    let accent = Style::default().fg(t().accent).add_modifier(Modifier::BOLD);
    let muted = Style::default().fg(t().muted);
    let header = match &dialog.request {
        InteractionRequest::Questions { questions, .. } => {
            let question = &questions[dialog.question];
            vec![
                Line::from(vec![
                    Span::styled(question.header.clone(), accent),
                    Span::styled(format!("  {}/{}", dialog.question + 1, questions.len()), muted),
                ]),
                Line::raw(question.question.clone()),
            ]
        }
    };
    let mut lines = Vec::new();
    if let Some(origin) = &dialog.origin {
        lines.push(Line::from(Span::styled(
            format!("@{origin} requests input"),
            Style::default().fg(t().keyword).add_modifier(Modifier::BOLD),
        )));
    }
    lines.extend(header.into_iter().flat_map(|line| wrap_line(line, width)));
    lines.push(Line::default());
    let mut selected_row = 0;
    for index in 0..dialog.option_count() {
        let (label, description) = match &dialog.request {
            InteractionRequest::Questions { questions, .. } => {
                questions[dialog.question].options.get(index).map_or_else(
                    || ("Other…".into(), "Type a different answer".into()),
                    |option| (option.label.clone(), option.description.clone()),
                )
            }
        };
        let active = index == dialog.cursor;
        if active {
            selected_row = lines.len();
        }
        let checked = dialog.marked.get(index).copied().unwrap_or(false);
        lines.extend(wrap_line(
            Line::from(vec![
                Span::styled(if active { "▸ " } else { "  " }, if active { accent } else { muted }),
                Span::styled(if checked { "[x] " } else { "" }, Style::default().fg(t().success)),
                Span::styled(label, if active { accent } else { Style::default() }),
                Span::styled(
                    if description.is_empty() { String::new() } else { format!(" — {description}") },
                    muted,
                ),
            ]),
            width,
        ));
    }

    if max_rows == 0 {
        return (Vec::new(), (0, 0));
    }
    let rules = max_rows >= 8;
    let hint = max_rows >= 4;
    let room = max_rows - 2 * usize::from(rules) - usize::from(hint);
    let (focus, column) = if dialog.typing {
        lines.push(Line::default());
        let (input, (row, column)) =
            input_rows(&dialog.editor, width, room.min(6), |_, text| Line::raw(text.to_owned()));
        let focus = lines.len() + row;
        lines.extend(input);
        (focus, column)
    } else {
        (selected_row, 0)
    };
    let top = window_start(lines.len(), focus, room);
    let mut rows: Vec<_> = lines.into_iter().skip(top).take(room).collect();
    if hint {
        let text = if dialog.typing {
            "Enter confirm · Esc cancel"
        } else if dialog.current_question().is_some_and(|question| question.multi_select) {
            "↑↓ move · Space toggle · Enter submit · Esc cancel"
        } else {
            "↑↓ move · Enter select · Esc cancel"
        };
        rows.push(Line::from(Span::styled(text, muted)));
    }
    if rules {
        rows = edged(rows, width, false);
    }
    (rows, ((focus - top + usize::from(rules)) as u16, column as u16))
}

/// Character wrapping and caret placement must use the same geometry in both editors.
pub(super) fn input_rows(
    editor: &Editor,
    width: usize,
    room: usize,
    mut style: impl FnMut(usize, &str) -> Line,
) -> (Vec<Line>, (usize, usize)) {
    let prefix_width = if width >= 4 { 2 } else { 0 };
    let text_width = width.saturating_sub(prefix_width).max(1);
    let (logical_row, characters) = editor.cursor_position();
    let mut rows = Vec::new();
    let mut cursor = (0, 0);
    for (index, text) in editor.text().split('\n').enumerate() {
        let mut wrapped = wrap_chars(style(index, text), text_width);
        if index == logical_row {
            let (mut row, mut column) = cursor_in(text, characters, text_width);
            if column >= text_width && text_width > 1 {
                row += 1;
                column = 0;
            }
            if row == wrapped.len() {
                wrapped.push(Line::default());
            }
            cursor = (rows.len() + row, (prefix_width + column).min(width.saturating_sub(1)));
        }
        for (wrapped_index, mut line) in wrapped.into_iter().enumerate() {
            if prefix_width != 0 {
                let prefix = if index == 0 && wrapped_index == 0 {
                    Span::styled("❯ ", Style::default().fg(t().accent).add_modifier(Modifier::BOLD))
                } else {
                    Span::raw("  ")
                };
                line.spans.insert(0, prefix);
            }
            rows.push(line);
        }
    }
    let top = window_start(rows.len(), cursor.0, room);
    (rows.into_iter().skip(top).take(room).collect(), (cursor.0 - top, cursor.1))
}

fn window_start(total: usize, focus: usize, room: usize) -> usize {
    focus.saturating_sub(room / 2).min(total.saturating_sub(room))
}
/// The input area without side walls: a rule above and below say where it
/// starts and ends, and each row is only what was typed — a terminal selection
/// over it copies text, not box art and padding to the terminal's width.
pub(super) fn edged(interior: Vec<Line>, width: usize, busy: bool) -> Vec<Line> {
    let style = Style::default().fg(if busy { t().accent } else { t().border });
    let rule = || Line::from(Span::styled("─".repeat(width), style));
    let mut rows = vec![rule()];
    rows.extend(interior);
    rows.push(rule());
    rows
}
