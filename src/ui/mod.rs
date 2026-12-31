//! Terminal UI: state, keyboard handling and screen dispatch.
//!
//! F1 dashboard, F2 settings editor, F3 log viewer.

pub mod dashboard;
pub mod feed;
pub mod log_view;
pub mod settings;

use crate::config::{Config, UiConfig};
use crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::ui::feed::{DecodeTag, UiFeed};

const MIN_WIDTH: u16 = 100;
const MIN_HEIGHT: u16 = 24;
const RIG_STEPS_HZ: [u64; 3] = [100, 1_000, 5_000];

#[derive(Clone, Copy, PartialEq)]
pub enum Focus {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Dashboard,
    Settings,
    Logs,
}

pub struct UiLine {
    pub text: String,
    pub selectable: bool,
    pub tag: Option<DecodeTag>,
    pub slot_index: Option<u64>,
}

pub struct RigView {
    pub endpoint: String,
    pub frequency_hz: Option<u64>,
    pub mode: Option<String>,
    pub connected: bool,
    pub step_index: usize,
    pub pending_frequency_hz: Option<u64>,
    pub pending_mode: Option<String>,
    pub input: Option<String>,
    pub last_error: Option<String>,
}

impl RigView {
    pub fn step_hz(&self) -> u64 {
        RIG_STEPS_HZ[self.step_index % RIG_STEPS_HZ.len()]
    }
}

pub struct UiState {
    pub left_lines: Vec<UiLine>,
    pub right_lines: Vec<UiLine>,
    pub left_cursor: usize,
    pub left_scroll: usize,
    pub right_cursor: usize,
    pub right_scroll: usize,
    pub focus: Focus,
    pub my_call: String,
    pub pending: Option<(String, u64)>,
    pub pending_cq: bool,
    pub render_gen: u64,
    pub rendered_gen: u64,
    pub should_quit: bool,
    pub screen: Screen,
    pub rig: RigView,
    pub ptt_on: bool,
    pub auto_enabled: bool,
    pub auto_last_decision: Option<String>,
    pub status_message: Option<String>,
    pub settings: settings::SettingsState,
    pub logs: log_view::LogViewState,
}

impl UiState {
    pub fn new(my_call: String, config: &Config, config_path: PathBuf) -> Self {
        Self {
            left_lines: Vec::new(),
            right_lines: Vec::new(),
            left_cursor: 0,
            left_scroll: 0,
            right_cursor: 0,
            right_scroll: 0,
            focus: Focus::Left,
            my_call,
            pending: None,
            pending_cq: false,
            render_gen: 0,
            rendered_gen: 0,
            should_quit: false,
            screen: Screen::Dashboard,
            rig: RigView {
                endpoint: format!(
                    "{}:{}",
                    config.radio.network_host, config.radio.network_port
                ),
                frequency_hz: None,
                mode: None,
                connected: false,
                step_index: 1,
                pending_frequency_hz: None,
                pending_mode: None,
                input: None,
                last_error: None,
            },
            ptt_on: false,
            auto_enabled: config.behavior.auto_operator,
            auto_last_decision: None,
            status_message: None,
            settings: settings::SettingsState::new(config.clone(), config_path),
            logs: log_view::LogViewState::new(&config.logging.run_log_dir),
        }
    }

    pub fn set_left_lines(&mut self, raw: Vec<(String, Option<DecodeTag>, Option<u64>)>) {
        let at_bottom = self.left_cursor + 1 >= self.left_lines.len();
        self.left_lines = raw
            .into_iter()
            .map(|(text, tag, slot_index)| UiLine {
                selectable: !text.starts_with("---"),
                text,
                tag,
                slot_index,
            })
            .collect();
        self.left_cursor = clamp_cursor(&self.left_lines, at_bottom, self.left_cursor);
        self.render_gen += 1;
    }

    pub fn set_right_lines(&mut self, raw: Vec<(String, Option<DecodeTag>, Option<u64>)>) {
        let at_bottom = self.right_cursor + 1 >= self.right_lines.len();
        self.right_lines = raw
            .into_iter()
            .map(|(text, tag, slot_index)| UiLine {
                selectable: !text.starts_with("---"),
                text,
                tag,
                slot_index,
            })
            .collect();
        self.right_cursor = clamp_cursor(&self.right_lines, at_bottom, self.right_cursor);
        self.render_gen += 1;
    }
}

fn clamp_cursor(lines: &[UiLine], at_bottom: bool, current: usize) -> usize {
    if lines.is_empty() {
        return 0;
    }
    if at_bottom {
        return lines.iter().rposition(|line| line.selectable).unwrap_or(0);
    }
    current.min(lines.len() - 1)
}

pub fn run_tui(
    state: Arc<Mutex<UiState>>,
    feed: UiFeed,
    ui_config: UiConfig,
    config: Config,
    shutdown: Arc<AtomicBool>,
) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let tick = Duration::from_millis(u64::from(ui_config.refresh_ms.max(30)));

    let result = loop {
        if shutdown.load(Ordering::Relaxed) {
            break Ok(());
        }
        let mut guard = state.lock().unwrap();
        if guard.screen == Screen::Logs {
            guard.logs.refresh(&config.logging.run_log_dir);
        }
        let frame = terminal.draw(|ui| draw(ui, &mut guard, &feed, &ui_config, &config));
        guard.rendered_gen = guard.render_gen;
        let quit = guard.should_quit;
        drop(guard);
        if let Err(error) = frame {
            break Err(error);
        }
        if quit {
            break Ok(());
        }
        if event::poll(tick)? {
            if let event::Event::Key(key) = event::read()? {
                let mut guard = state.lock().unwrap();
                handle_key(&mut guard, &mut terminal, key);
            }
        }
    };

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn handle_key(
    state: &mut UiState,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    key: KeyEvent,
) {
    state.status_message = None;
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return;
    }
    match key.code {
        KeyCode::F(1) => state.screen = Screen::Dashboard,
        KeyCode::F(2) => state.screen = Screen::Settings,
        KeyCode::F(3) => state.screen = Screen::Logs,
        KeyCode::Char('q') if state.screen == Screen::Dashboard => state.should_quit = true,
        _ => match state.screen {
            Screen::Dashboard => dashboard_key(state, key),
            Screen::Settings => settings::handle_key(state, terminal, key),
            Screen::Logs => log_view::handle_key(state, terminal, key),
        },
    }
}

fn dashboard_key(state: &mut UiState, key: KeyEvent) {
    match key.code {
        KeyCode::Tab => {
            state.focus = if state.focus == Focus::Left {
                Focus::Right
            } else {
                Focus::Left
            }
        }
        KeyCode::Up => move_selection(state, true),
        KeyCode::Down => move_selection(state, false),
        KeyCode::Enter if state.focus == Focus::Left => {
            if let Some(line) = state.left_lines.get(state.left_cursor) {
                if let (Some(call), Some(slot)) = (
                    feed::extract_reply_call_from_line(&line.text, &state.my_call),
                    line.slot_index,
                ) {
                    state.pending = Some((call.clone(), slot));
                    state.status_message = Some(format!("queued reply to {call}"));
                }
            }
        }
        KeyCode::Char('c') => {
            state.pending_cq = !state.pending_cq;
            state.status_message = Some(format!(
                "CQ {}",
                if state.pending_cq { "on" } else { "off" }
            ));
        }
        KeyCode::Char('a') => {
            state.auto_enabled = !state.auto_enabled;
            state.status_message = Some(format!(
                "auto operator {}",
                if state.auto_enabled { "on" } else { "off" }
            ));
        }
        KeyCode::Char('+') | KeyCode::Char('=') => step_rig_frequency(state, 1),
        KeyCode::Char('-') | KeyCode::Char('_') => step_rig_frequency(state, -1),
        KeyCode::Char('s') => {
            state.rig.step_index = (state.rig.step_index + 1) % RIG_STEPS_HZ.len();
            state.status_message = Some(format!("tuning step {} Hz", state.rig.step_hz()));
        }
        KeyCode::Char('f') => {
            state.rig.input = Some(String::new());
            state.status_message = Some("enter frequency in kHz, Enter to apply".into());
        }
        KeyCode::Char('m') => cycle_rig_mode(state),
        KeyCode::Char(digit)
            if state.rig.input.is_some() && (digit.is_ascii_digit() || digit == '.') =>
        {
            if let Some(buffer) = state.rig.input.as_mut() {
                buffer.push(digit);
            }
        }
        KeyCode::Backspace if state.rig.input.is_some() => {
            if let Some(buffer) = state.rig.input.as_mut() {
                buffer.pop();
            }
        }
        KeyCode::Enter if state.rig.input.is_some() => {
            let text = state.rig.input.take().unwrap_or_default();
            match text.parse::<f64>() {
                Ok(khz) if khz > 0.0 => {
                    state.rig.pending_frequency_hz = Some((khz * 1000.0).round() as u64);
                    state.status_message = Some(format!("set rig to {:.1} kHz", khz));
                }
                _ => state.status_message = Some(format!("invalid frequency '{text}'")),
            }
        }
        KeyCode::Esc => state.rig.input = None,
        _ => {}
    }
}

fn move_selection(state: &mut UiState, upward: bool) {
    let lines = match state.focus {
        Focus::Left => &state.left_lines,
        Focus::Right => &state.right_lines,
    };
    let cursor = match state.focus {
        Focus::Left => &mut state.left_cursor,
        Focus::Right => &mut state.right_cursor,
    };
    if lines.is_empty() {
        return;
    }
    if upward {
        *cursor = cursor.saturating_sub(1);
    } else {
        *cursor = (*cursor + 1).min(lines.len() - 1);
    }
}

fn step_rig_frequency(state: &mut UiState, direction: i64) {
    let Some(current) = state.rig.frequency_hz else {
        state.status_message = Some("rig frequency unknown".into());
        return;
    };
    let next = (current as i64 + direction * state.rig.step_hz() as i64).max(0) as u64;
    state.rig.pending_frequency_hz = Some(next);
}

fn cycle_rig_mode(state: &mut UiState) {
    const MODES: [&str; 4] = ["Data/Pkt", "USB", "LSB", "None"];
    let current = state.rig.mode.clone().unwrap_or_default();
    let index = match current.as_str() {
        "PKTUSB" | "Data/Pkt" => 0,
        "USB" => 1,
        "LSB" => 2,
        _ => 3,
    };
    let next = MODES[(index + 1) % MODES.len()];
    state.rig.pending_mode = Some(next.into());
    state.status_message = Some(format!("rig mode -> {next}"));
}

fn draw(
    frame: &mut ratatui::Frame,
    state: &mut UiState,
    feed: &UiFeed,
    ui_config: &UiConfig,
    config: &Config,
) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        frame.render_widget(Paragraph::new("terminal too small (need >= 100x24)"), area);
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area);
    draw_header(frame, chunks[0], state, feed, config);
    match state.screen {
        Screen::Dashboard => dashboard::draw(frame, chunks[1], state, ui_config),
        Screen::Settings => settings::draw(frame, chunks[1], state, ui_config),
        Screen::Logs => log_view::draw(frame, chunks[1], state, config),
    }
    draw_footer(frame, chunks[2], state);
}

fn draw_header(
    frame: &mut ratatui::Frame,
    area: Rect,
    state: &UiState,
    feed: &UiFeed,
    config: &Config,
) {
    let frequency = match &state.rig.input {
        Some(buffer) => format!("{} kHz_", buffer),
        None => match state.rig.frequency_hz {
            Some(hz) => format!("{:.3} MHz", hz as f64 / 1e6),
            None => format!("{:.3} MHz", feed.freq_mhz),
        },
    };
    let rig_state = if state.rig.connected {
        "RIG OK"
    } else {
        "RIG --"
    };
    let mode = state.rig.mode.clone().unwrap_or_else(|| feed.mode.clone());
    let auto = if state.auto_enabled { "AUTO" } else { "MANUAL" };
    let line = Line::from(vec![
        Span::styled(
            " XTWS ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(" {} {}  ", state.my_call, config.station.grid)),
        Span::styled(
            format!(" {frequency} "),
            Style::default().fg(Color::Black).bg(Color::Green),
        ),
        Span::raw(format!(
            " {}  {}  {}  {}",
            mode,
            rig_state,
            auto,
            format_utc_clock()
        )),
        Span::styled(
            format!("  [{}]", state.rig.endpoint),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_footer(frame: &mut ratatui::Frame, area: Rect, state: &UiState) {
    let hints = match state.screen {
        Screen::Dashboard => {
            " F1 Dash  F2 Config  F3 Logs  Enter Reply  c CQ  a Auto  +/- Freq  s Step  f Set  m Mode  q Quit"
        }
        Screen::Settings => {
            " F1 Dash  F2 Config  F3 Logs  ↑↓ Field  ←→ Change  Enter Edit  s Save  Esc Back"
        }
        Screen::Logs => {
            " F1 Dash  F2 Config  F3 Logs  ↑↓ Scroll  ←→ File  / Filter  t Follow  p Pause  e Export  Esc Back"
        }
    };
    let status = state.status_message.clone().unwrap_or_default();
    let line = Line::from(vec![
        Span::styled(hints, Style::default().fg(Color::Black).bg(Color::DarkGray)),
        Span::raw(" "),
        Span::styled(status, Style::default().fg(Color::Yellow)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn format_utc_clock() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = now.as_secs() % 86_400;
    format!(
        "{:02}:{:02}:{:02}Z",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

/// Bordered panel used by all screens.
pub fn panel(title: &str, color: Color) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(color))
}
