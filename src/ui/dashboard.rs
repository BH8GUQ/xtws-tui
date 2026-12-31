//! Dashboard: Band Activity, DX/TX message slots, rig control and auto reply.

use super::feed::ColorKey;
use super::{Focus, UiState, begin_frequency_input, cycle_rig_mode, panel, t};
use crate::config::UiConfig;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

const TAG_COLUMN_WIDTH: usize = 10;
const TX_SLOT_COUNT: usize = 6;
const TX_ROWS_HEIGHT: u16 = 6;

pub fn draw(frame: &mut Frame, area: Rect, state: &mut UiState, ui_config: &UiConfig) {
    state.hit_rects = super::HitRects::default();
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
            Constraint::Length(10),
            Constraint::Length(8),
            Constraint::Min(3),
        ])
        .split(columns[1]);
    draw_tx(frame, right_rows[0], state);
    draw_rig(frame, right_rows[1], state);
    draw_qso_messages(frame, right_rows[2], state);
}

fn draw_rx(frame: &mut Frame, area: Rect, state: &mut UiState, ui_config: &UiConfig) {
    let zh = state.settings.config.ui.is_chinese();
    let focused = state.focus == Focus::Left;
    let title = format!(
        "{} {}   {} {}",
        if focused { "▶" } else { " " },
        t(zh, "Band Activity", "频段活动"),
        state.left_lines.len(),
        t(zh, "lines", "条")
    );
    let block = panel(
        &title,
        if focused {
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
            let selected = index == state.left_cursor && focused;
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
            let style = if selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(color)
            };
            let tag_style = if selected {
                style
            } else {
                Style::default().fg(color).add_modifier(Modifier::BOLD)
            };
            Line::from(vec![
                Span::styled(tag_text, tag_style),
                Span::styled(format!(" {}", line.text), style),
            ])
        })
        .collect();
    state.hit_rects.rx_list = inner;
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Builds the six standard FT8 message slots shown in the TX pane.
pub fn tx_slot_messages(state: &UiState) -> Vec<(String, String)> {
    let my_call = &state.my_call;
    let my_grid = &state.my_grid;
    let mut messages = vec![(String::from("TX1"), format!("CQ {my_call} {my_grid}"))];
    match &state.dx_call {
        Some(call) => {
            messages.push((String::from("TX2"), format!("{call} {my_call} {my_grid}")));
            messages.push((String::from("TX3"), format!("{call} {my_call} -10")));
            messages.push((String::from("TX4"), format!("{call} {my_call} R-10")));
            messages.push((String::from("TX5"), format!("{call} {my_call} 73")));
            messages.push((String::from("TX6"), format!("{call} {my_call} RR73")));
        }
        None => {
            for index in 2..=TX_SLOT_COUNT {
                messages.push((format!("TX{index}"), format!("<call> {my_call} ...")));
            }
        }
    }
    messages
}

fn draw_tx(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let zh = state.settings.config.ui.is_chinese();
    let focused = state.focus == Focus::Right;
    let title = if focused {
        t(zh, "▶ DX Call / TX Messages", "▶ DX 呼号 / 发送消息")
    } else {
        t(zh, "  DX Call / TX Messages", "  DX 呼号 / 发送消息")
    };
    let block = panel(
        title,
        if focused {
            Color::Yellow
        } else {
            Color::DarkGray
        },
    );
    let inner = block.inner(area);
    let dx_call = state.dx_call.clone().unwrap_or_else(|| "----".to_string());
    let header = Line::from(vec![
        Span::styled(
            format!(" {}: ", t(zh, "DX Call", "DX 呼号")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            format!("{:<10}", dx_call),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {}: ", t(zh, "My Grid", "本国网格")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            format!("{} {}", state.my_call, state.my_grid),
            Style::default().fg(Color::Cyan),
        ),
    ]);
    let sub_header = Line::from(vec![
        Span::styled(
            format!(" {}: ", t(zh, "Active slot", "当前消息")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(
            format!("TX{}", state.tx_slot + 1),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            t(zh, "   (↑↓ / click to select)", "   (↑↓ / 点击选择)"),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    let mut lines = vec![header, sub_header];
    let messages = tx_slot_messages(state);
    for (index, (label, message)) in messages.iter().enumerate() {
        let selected = index == state.tx_slot;
        let style = if selected {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else if state.dx_call.is_some() || index == 0 {
            Style::default().fg(Color::White)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {label}  "),
                style.fg(if selected { Color::Black } else { Color::Cyan }),
            ),
            Span::styled(format!("{message:<34}"), style),
        ]));
    }
    if inner.height as usize > lines.len()
        && let Some(last_tx) = state
            .right_lines
            .iter()
            .rev()
            .find(|line| line.text.contains(" TX "))
    {
        lines.push(Line::from(Span::styled(
            format!(" {}: {}", t(zh, "last tx", "最近发送"), last_tx.text),
            Style::default().fg(Color::Yellow),
        )));
    }
    let list_y = inner.y + 2;
    state.hit_rects.tx_list = Rect {
        x: inner.x,
        y: list_y,
        width: inner.width,
        height: TX_ROWS_HEIGHT.min(inner.height.saturating_sub(2)),
    };
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_rig(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let connected = state.rig.connected;
    let zh = state.settings.config.ui.is_chinese();
    let block = panel(
        t(zh, "Radio / Frequency", "电台 / 频率"),
        if connected { Color::Green } else { Color::Red },
    );
    let inner = block.inner(area);
    let frequency = match (&state.rig.input, state.rig.frequency_hz) {
        (Some(buffer), _) => format!("{buffer} MHz_"),
        (None, Some(hz)) => format!("{:.4} MHz", hz as f64 / 1e6),
        (None, None) => "--.---- MHz".into(),
    };
    let mode = state.rig.mode.clone().unwrap_or_else(|| "--".into());
    let connection = if connected {
        t(zh, "connected", "已连接")
    } else {
        t(zh, "disconnected", "未连接")
    };
    let error = state.rig.last_error.clone().unwrap_or_default();
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {}: ", t(zh, "Frequency", "频率")),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("{frequency:<14}"),
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {} ", t(zh, "f / click", "f / 点击")),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!(" {}: ", t(zh, "Mode", "模式")),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("{mode:<10}"),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    " {}: {:.3} kHz  (m / {}) ",
                    t(zh, "Step", "步进"),
                    state.rig.step_hz() as f64 / 1000.0,
                    t(zh, "click", "点击")
                ),
                Style::default().fg(Color::Gray),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                format!(" {connection}  {} ", state.rig.endpoint),
                Style::default().fg(if connected { Color::Green } else { Color::Red }),
            ),
            Span::styled(error, Style::default().fg(Color::Red)),
        ]),
        power_line(zh, state.tx_power_percent),
        flags_line(zh, state),
    ];
    state.hit_rects.rig_freq = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: 1,
    };
    state.hit_rects.rig_mode = Rect {
        x: inner.x,
        y: inner.y + 1,
        width: inner.width,
        height: 1,
    };
    state.hit_rects.rig_power = Rect {
        x: inner.x,
        y: inner.y + 3,
        width: inner.width,
        height: 1,
    };
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn power_line(zh: bool, percent: u8) -> Line<'static> {
    const WIDTH: usize = 14;
    let filled = ((usize::from(percent.min(100)) * WIDTH) as f64 / 100.0).round() as usize;
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(WIDTH - filled));
    let color = if percent > 80 {
        Color::Red
    } else if percent > 40 {
        Color::Yellow
    } else {
        Color::Green
    };
    Line::from(vec![
        Span::styled(
            format!(" {}: ", t(zh, "Pwr", "功率")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(bar, Style::default().fg(color)),
        Span::styled(
            format!(" {percent:>3}%  "),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            t(zh, "(PgUp/PgDn, click)", "(PgUp/PgDn，点击)"),
            Style::default().fg(Color::DarkGray),
        ),
    ])
}

fn flags_line(zh: bool, state: &UiState) -> Line<'static> {
    let on = |flag: bool| {
        if flag {
            t(zh, "ON", "开")
        } else {
            t(zh, "OFF", "关")
        }
    };
    Line::from(vec![
        Span::styled(
            format!(" {}:{} ", t(zh, "TxEn", "发射"), on(state.tx_enabled)),
            Style::default().fg(if state.tx_enabled {
                Color::Green
            } else {
                Color::Red
            }),
        ),
        Span::styled(
            format!(" {}:{} ", t(zh, "AutoSeq", "自动序列"), on(state.auto_seq)),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!(" {}:{} ", t(zh, "Call1st", "先答"), on(state.call_first)),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!(" {}:{} ", t(zh, "HoldTx", "锁频"), on(state.hold_tx_freq)),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!(
                " {}:{}",
                t(zh, "Tx", "时隙"),
                if state.tx_even {
                    t(zh, "EVEN", "偶数")
                } else {
                    t(zh, "ODD", "奇数")
                }
            ),
            Style::default().fg(Color::Cyan),
        ),
    ])
}

fn draw_qso_messages(frame: &mut Frame, area: Rect, state: &UiState) {
    let zh = state.settings.config.ui.is_chinese();
    let block = panel(
        t(zh, "QSO Messages  TX / RX", "通联消息  发 / 收"),
        Color::Cyan,
    );
    let inner = block.inner(area);
    let visible = inner.height as usize;
    let start = state.right_lines.len().saturating_sub(visible);
    let lines: Vec<Line> = state
        .right_lines
        .iter()
        .skip(start)
        .map(|line| {
            let style = if line.text.starts_with("---") {
                Style::default().fg(Color::DarkGray)
            } else if line.tag.is_some() {
                Style::default().fg(Color::Cyan)
            } else if line.text.contains(" TX ") {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::White)
            };
            Line::from(Span::styled(line.text.clone(), style))
        })
        .collect();
    frame.render_widget(block, area);
    if lines.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t(
                    zh,
                    " no QSO messages yet - TX and received replies appear here",
                    " 暂无通联消息，发出的 TX 和收到的回复会显示在这里",
                ),
                Style::default().fg(Color::DarkGray),
            )),
            inner,
        );
    } else {
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

/// Handles a left click on the dashboard using rectangles recorded during drawing.
pub fn handle_mouse(state: &mut UiState, column: u16, row: u16) {
    let hits = state.hit_rects;
    if in_rect(hits.rx_list, column, row) {
        let offset = (row - hits.rx_list.y) as usize;
        let index = (state.left_scroll + offset).min(state.left_lines.len().saturating_sub(1));
        if !state.left_lines.is_empty() {
            state.left_cursor = index;
        }
        state.focus = Focus::Left;
        return;
    }
    if in_rect(hits.tx_list, column, row) {
        let slot = ((row - hits.tx_list.y) as usize).min(TX_SLOT_COUNT - 1);
        state.tx_slot = slot;
        state.focus = Focus::Right;
        state.status_message = Some(format!(
            "{} TX{}",
            t(state.settings.config.ui.is_chinese(), "selected", "已选择"),
            slot + 1
        ));
        return;
    }
    if in_rect(hits.rig_freq, column, row) {
        begin_frequency_input(state);
        return;
    }
    if in_rect(hits.rig_power, column, row) {
        let offset = (column - hits.rig_power.x) as usize;
        let percent = (offset * 100 / usize::from(hits.rig_power.width.max(1))).min(100) as u8;
        state.tx_power_percent = percent;
        state.status_message = Some(format!(
            "{} {percent}%",
            t(
                state.settings.config.ui.is_chinese(),
                "Tx power",
                "发射功率"
            )
        ));
        return;
    }
    if in_rect(hits.rig_mode, column, row) {
        cycle_rig_mode(state);
    }
}

fn in_rect(rect: Rect, column: u16, row: u16) -> bool {
    rect.width > 0
        && rect.height > 0
        && column >= rect.x
        && column < rect.x + rect.width
        && row >= rect.y
        && row < rect.y + rect.height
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
    if trimmed.len() == 6
        && let Ok(value) = u32::from_str_radix(trimmed, 16)
    {
        return Color::Rgb(
            (value >> 16) as u8,
            ((value >> 8) & 0xff) as u8,
            (value & 0xff) as u8,
        );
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
    fn tx_slots_follow_dx_call() {
        let config = crate::config::Config::default();
        let mut state = UiState::new("BH8GUQ".into(), &config, "config.toml".into());
        state.my_grid = "OM89".into();
        let idle = tx_slot_messages(&state);
        assert_eq!(idle.len(), 6);
        assert!(idle[0].1.starts_with("CQ BH8GUQ"));
        state.dx_call = Some("JA1ABC".into());
        let active = tx_slot_messages(&state);
        assert_eq!(active[1].1, "JA1ABC BH8GUQ OM89");
        assert!(active[5].1.ends_with("RR73"));
    }

    #[test]
    fn parses_hex_and_named_colors() {
        assert_eq!(parse_color("#ff8000"), Color::Rgb(255, 128, 0));
        assert_eq!(parse_color("cyan"), Color::Cyan);
        assert_eq!(parse_color("bogus"), Color::White);
    }
}
