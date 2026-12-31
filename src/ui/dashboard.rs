//! Dashboard screen: RX feed, QSO/TX, rig control and auto-reply panels.

use super::feed::ColorKey;
use super::{Focus, UiState, panel};
use crate::config::UiConfig;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

const TAG_COLUMN_WIDTH: usize = 10;

pub fn draw(frame: &mut Frame, area: Rect, state: &mut UiState, ui_config: &UiConfig) {
    let left_percent = ui_config.left_percent.clamp(30, 75);
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(left_percent),
            Constraint::Percentage(100 - left_percent),
        ])
        .split(area);
    draw_rx(frame, columns[0], state, ui_config);
    let right_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Length(8),
            Constraint::Min(4),
        ])
        .split(columns[1]);
    draw_tx(frame, right_rows[0], state);
    draw_rig(frame, right_rows[1], state);
    draw_auto(frame, right_rows[2], state);
}

fn draw_rx(frame: &mut Frame, area: Rect, state: &mut UiState, ui_config: &UiConfig) {
    let block = panel(
        &format!("RX FEED  {} lines", state.left_lines.len()),
        if state.focus == Focus::Left {
            Color::Cyan
        } else {
            Color::DarkGray
        },
    );
    let inner = block.inner(area);
    let visible = inner.height as usize;
    if state.left_cursor < state.left_scroll {
        state.left_scroll = state.left_cursor;
    }
    if state.left_cursor >= state.left_scroll + visible {
        state.left_scroll = state.left_cursor + 1 - visible;
    }
    let lines: Vec<Line> = state
        .left_lines
        .iter()
        .enumerate()
        .skip(state.left_scroll)
        .take(visible)
        .map(|(index, line)| {
            let selected = index == state.left_cursor && state.focus == Focus::Left;
            let color = line
                .tag
                .as_ref()
                .map(|tag| color_from_key(tag.color_key, ui_config))
                .unwrap_or(Color::Gray);
            let tag_text = line
                .tag
                .as_ref()
                .map(|tag| format!(" {:^width$} ", tag.label, width = TAG_COLUMN_WIDTH - 2))
                .unwrap_or_else(|| " ".repeat(TAG_COLUMN_WIDTH));
            let mut style = Style::default().fg(color);
            if selected {
                style = style.bg(Color::DarkGray).add_modifier(Modifier::BOLD);
            }
            Line::from(vec![
                Span::styled(
                    tag_text,
                    style.fg(color).bg(if selected {
                        Color::DarkGray
                    } else {
                        Color::Reset
                    }),
                ),
                Span::styled(format!(" {}", line.text), style),
            ])
        })
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_tx(frame: &mut Frame, area: Rect, state: &UiState) {
    let block = panel("TX / QSO", Color::Yellow);
    let inner = block.inner(area);
    let visible = inner.height as usize;
    let start = state.right_lines.len().saturating_sub(visible);
    let mut lines: Vec<Line> = state
        .right_lines
        .iter()
        .skip(start)
        .map(|line| {
            let color = line
                .tag
                .as_ref()
                .map(|tag| match tag.color_key {
                    ColorKey::RxToMe => Color::Cyan,
                    ColorKey::Working => Color::Yellow,
                    _ => Color::White,
                })
                .unwrap_or(Color::White);
            Line::from(Span::styled(line.text.clone(), Style::default().fg(color)))
        })
        .collect();
    if state.pending_cq {
        lines.push(Line::from(Span::styled(
            "CQ transmit enabled",
            Style::default().fg(Color::Green),
        )));
    }
    if let Some((call, _)) = &state.pending {
        lines.push(Line::from(Span::styled(
            format!("queued reply: {call}"),
            Style::default().fg(Color::Magenta),
        )));
    }
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_rig(frame: &mut Frame, area: Rect, state: &UiState) {
    let color = if state.rig.connected {
        Color::Green
    } else {
        Color::Red
    };
    let block = panel("RIG CONTROL", color);
    let inner = block.inner(area);
    let frequency = match (&state.rig.input, state.rig.frequency_hz) {
        (Some(buffer), _) => format!("{} kHz", buffer),
        (None, Some(hz)) => format!("{:.3} kHz / {:.6} MHz", hz as f64 / 1000.0, hz as f64 / 1e6),
        (None, None) => "-- idle --".into(),
    };
    let mode = state.rig.mode.clone().unwrap_or_else(|| "--".into());
    let connection = if state.rig.connected {
        "connected"
    } else {
        "disconnected"
    };
    let error = state.rig.last_error.clone().unwrap_or_default();
    let lines = vec![
        Line::from(Span::styled(
            format!(" {frequency}"),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            " mode {:<8} step {:<5}Hz  {}",
            mode,
            state.rig.step_hz(),
            state.rig.endpoint
        )),
        Line::from(vec![
            Span::styled(format!(" {connection}"), Style::default().fg(color)),
            Span::raw(if error.is_empty() {
                String::new()
            } else {
                format!("  {}", error)
            }),
        ]),
        Line::from(Span::styled(
            " +/- tune  s step  f input kHz  m mode",
            Style::default().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_auto(frame: &mut Frame, area: Rect, state: &UiState) {
    let block = panel(
        &format!(
            "AUTO REPLY  {}",
            if state.auto_enabled { "ACTIVE" } else { "IDLE" }
        ),
        if state.auto_enabled {
            Color::Magenta
        } else {
            Color::DarkGray
        },
    );
    let inner = block.inner(area);
    let mut lines = vec![Line::from(Span::styled(
        if state.auto_enabled {
            " scoring candidates & replying"
        } else {
            " manual mode (press a to enable)"
        },
        Style::default().fg(if state.auto_enabled {
            Color::Magenta
        } else {
            Color::Gray
        }),
    ))];
    if let Some(decision) = &state.auto_last_decision {
        lines.push(Line::from(Span::styled(
            format!(" last: {decision}"),
            Style::default().fg(Color::White),
        )));
    }
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

pub fn color_from_key(key: ColorKey, ui_config: &UiConfig) -> Color {
    let text = match key {
        ColorKey::NewCall => &ui_config.color_new_call,
        ColorKey::NewGrid => &ui_config.color_new_grid,
        ColorKey::NewDxcc => &ui_config.color_new_dxcc,
        ColorKey::Working => &ui_config.color_working,
        ColorKey::Worked => &ui_config.color_worked,
        ColorKey::RxToMe => &ui_config.color_rx_to_me,
    };
    parse_color(text)
}

fn parse_color(text: &str) -> Color {
    let trimmed = text.trim().trim_start_matches('#');
    if trimmed.len() == 6 {
        if let Ok(value) = u32::from_str_radix(trimmed, 16) {
            return Color::Rgb(
                (value >> 16) as u8,
                ((value >> 8) & 0xff) as u8,
                (value & 0xff) as u8,
            );
        }
    }
    match text.to_ascii_lowercase().as_str() {
        "cyan" => Color::Cyan,
        "yellow" => Color::Yellow,
        "green" => Color::Green,
        "red" => Color::Red,
        "magenta" => Color::Magenta,
        _ => Color::White,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_named_colors() {
        assert_eq!(parse_color("#ff8000"), Color::Rgb(255, 128, 0));
        assert_eq!(parse_color("cyan"), Color::Cyan);
        assert_eq!(parse_color("bogus"), Color::White);
    }
}
