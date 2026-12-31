//! Terminal UI: state, keyboard handling and screen dispatch.
//!
//! F1 dashboard, F2 settings editor, F3 log viewer.

pub mod dashboard;
pub mod feed;
pub mod log_view;
pub mod settings;

use crate::config::{Config, UiConfig};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, KeyCode, KeyEvent, KeyModifiers, MouseEvent,
    MouseEventKind,
};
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

/// Returns the text for the active UI language.
pub fn t(zh: bool, en: &'static str, zh_text: &'static str) -> &'static str {
    if zh { zh_text } else { en }
}

const MIN_WIDTH: u16 = 100;
const MIN_HEIGHT: u16 = 24;
const RIG_STEPS_HZ: [u64; 3] = [100, 1_000, 5_000];

#[derive(Clone, Copy, PartialEq)]
pub enum Focus {
    Rx,
    Tx,
    Radio,
    Messages,
}

impl Focus {
    pub fn next(self) -> Self {
        match self {
            Focus::Rx => Focus::Tx,
            Focus::Tx => Focus::Radio,
            Focus::Radio => Focus::Messages,
            Focus::Messages => Focus::Rx,
        }
    }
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

#[derive(Clone, Copy, Default)]
pub struct HitRects {
    pub rx_list: Rect,
    pub tx_list: Rect,
    pub rig_freq: Rect,
    pub rig_mode: Rect,
    pub rig_power: Rect,
    pub qso_panel: Rect,
    pub settings_fields: Rect,
    pub settings_fields_start: usize,
    pub settings_categories: Rect,
    pub settings_categories_start: usize,
}

pub struct UiState {
    pub left_lines: Vec<UiLine>,
    pub right_lines: Vec<UiLine>,
    pub left_cursor: usize,
    pub left_scroll: usize,
    pub focus: Focus,
    pub my_call: String,
    pub my_grid: String,
    pub dx_call: Option<String>,
    pub tx_slot: usize,
    pub hit_rects: HitRects,
    pub pending: Option<(String, u64)>,
    pub pending_cq: bool,
    pub tx_active: bool,
    pub tx_power_percent: u8,
    pub tx_enabled: bool,
    pub auto_seq: bool,
    pub call_first: bool,
    pub hold_tx_freq: bool,
    pub tx_even: bool,
    pub auto_cq: bool,
    pub messages_scroll: usize,
    pub render_gen: u64,
    pub rendered_gen: u64,
    pub should_quit: bool,
    pub screen: Screen,
    pub rig: RigView,
    pub auto_enabled: bool,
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
            focus: Focus::Rx,
            my_call,
            my_grid: config.station.grid.clone(),
            dx_call: None,
            tx_slot: 0,
            hit_rects: HitRects::default(),
            pending: None,
            pending_cq: false,
            tx_active: false,
            tx_power_percent: amplitude_to_percent(config.tx.amplitude),
            tx_enabled: true,
            auto_seq: true,
            call_first: false,
            hold_tx_freq: false,
            tx_even: config.behavior.cq_slot == 0,
            auto_cq: config.behavior.auto_cq,
            messages_scroll: 0,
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
            auto_enabled: config.behavior.auto_operator,
            status_message: None,
            settings: settings::SettingsState::new(config.clone(), config_path),
            logs: log_view::LogViewState::new(&config.logging.adif_log_dir),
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
        self.right_lines = raw
            .into_iter()
            .map(|(text, tag, slot_index)| UiLine {
                selectable: !text.starts_with("---"),
                text,
                tag,
                slot_index,
            })
            .collect();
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
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let tick = Duration::from_millis(u64::from(ui_config.refresh_ms.max(30)));

    let result = loop {
        if shutdown.load(Ordering::Relaxed) {
            break Ok(());
        }
        let mut guard = state.lock().unwrap();
        if guard.should_quit {
            shutdown.store(true, Ordering::Relaxed);
            break Ok(());
        }
        if guard.screen == Screen::Logs {
            guard.logs.refresh(&config.logging.adif_log_dir);
        }
        let frame = terminal.draw(|ui| draw(ui, &mut guard, &feed, &ui_config, &config));
        guard.rendered_gen = guard.render_gen;
        let quit = guard.should_quit;
        drop(guard);
        if let Err(error) = frame {
            break Err(error);
        }
        if quit {
            shutdown.store(true, Ordering::Relaxed);
            break Ok(());
        }
        if event::poll(tick)? {
            match event::read()? {
                event::Event::Key(key) => {
                    let mut guard = state.lock().unwrap();
                    handle_key(&mut guard, &mut terminal, key);
                    if guard.should_quit {
                        shutdown.store(true, Ordering::Relaxed);
                    }
                }
                event::Event::Mouse(mouse) => {
                    let mut guard = state.lock().unwrap();
                    handle_mouse(&mut guard, mouse);
                }
                _ => {}
            }
        }
    };

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    result
}

fn handle_mouse(state: &mut UiState, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollUp => match state.screen {
            Screen::Dashboard => move_selection(state, true),
            Screen::Settings => state.settings.move_field(-1),
            Screen::Logs => state.logs.scroll = state.logs.scroll.saturating_sub(3),
        },
        MouseEventKind::ScrollDown => match state.screen {
            Screen::Dashboard => move_selection(state, false),
            Screen::Settings => state.settings.move_field(1),
            Screen::Logs => state.logs.scroll = state.logs.scroll.saturating_add(3),
        },
        MouseEventKind::Down(_) => match state.screen {
            Screen::Dashboard => dashboard::handle_mouse(state, mouse.column, mouse.row),
            Screen::Settings => settings::handle_mouse(state, mouse.column, mouse.row),
            Screen::Logs => {}
        },
        _ => {}
    }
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
    let typing = (state.screen == Screen::Dashboard && state.rig.input.is_some())
        || (state.screen == Screen::Settings && state.settings.editing.is_some())
        || (state.screen == Screen::Logs && state.logs.filter_input.is_some());
    if key.code == KeyCode::Char('q') && !typing && !key.modifiers.contains(KeyModifiers::CONTROL) {
        state.should_quit = true;
        return;
    }
    match key.code {
        KeyCode::F(1) => state.screen = Screen::Dashboard,
        KeyCode::F(2) => state.screen = Screen::Settings,
        KeyCode::F(3) => state.screen = Screen::Logs,
        _ => match state.screen {
            Screen::Dashboard => dashboard_key(state, key),
            Screen::Settings => settings::handle_key(state, terminal, key),
            Screen::Logs => log_view::handle_key(state, terminal, key),
        },
    }
}

fn dashboard_key(state: &mut UiState, key: KeyEvent) {
    match key.code {
        KeyCode::Left => state.focus = Focus::Rx,
        KeyCode::Right => state.focus = Focus::Tx,
        KeyCode::Tab | KeyCode::BackTab => state.focus = state.focus.next(),
        KeyCode::Up => move_selection(state, true),
        KeyCode::Down => move_selection(state, false),
        KeyCode::Enter if state.focus == Focus::Rx => {
            if let Some(line) = state.left_lines.get(state.left_cursor)
                && let (Some(call), Some(slot)) = (
                    feed::extract_reply_call_from_line(&line.text, &state.my_call),
                    line.slot_index,
                )
            {
                state.pending = Some((call.clone(), slot));
                state.dx_call = Some(call.clone());
                state.status_message = Some(format!(
                    "{} {call}",
                    t(
                        state.settings.config.ui.is_chinese(),
                        "queued reply to",
                        "已排队回复"
                    )
                ));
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
            state.status_message = Some(format!(
                "{} {} Hz",
                t(
                    state.settings.config.ui.is_chinese(),
                    "tuning step",
                    "调谐步进"
                ),
                state.rig.step_hz()
            ));
        }
        KeyCode::Char('f') => begin_frequency_input(state),
        KeyCode::Char('m') => cycle_rig_mode(state),
        KeyCode::PageUp => adjust_tx_power(state, 5),
        KeyCode::PageDown => adjust_tx_power(state, -5),
        KeyCode::Char('t') => {
            state.tx_enabled = !state.tx_enabled;
            state.status_message = Some(
                if state.tx_enabled {
                    t(
                        state.settings.config.ui.is_chinese(),
                        "Tx enabled",
                        "允许发射",
                    )
                } else {
                    t(
                        state.settings.config.ui.is_chinese(),
                        "Tx halted",
                        "发射已暂停",
                    )
                }
                .to_string(),
            );
        }
        KeyCode::Char('e') => {
            state.auto_seq = !state.auto_seq;
            state.status_message = Some(format!(
                "{} {}",
                t(
                    state.settings.config.ui.is_chinese(),
                    "Auto Seq",
                    "自动序列"
                ),
                if state.auto_seq {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
            ));
        }
        KeyCode::Char('r') => {
            state.call_first = !state.call_first;
            state.status_message = Some(format!(
                "{} {}",
                t(state.settings.config.ui.is_chinese(), "Call 1st", "先答"),
                if state.call_first {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
            ));
        }
        KeyCode::Char('h') => {
            state.hold_tx_freq = !state.hold_tx_freq;
            state.status_message = Some(format!(
                "{} {}",
                t(
                    state.settings.config.ui.is_chinese(),
                    "Hold Tx Freq",
                    "锁定发射频率"
                ),
                if state.hold_tx_freq {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
            ));
        }
        KeyCode::Char('k') => {
            state.auto_cq = !state.auto_cq;
            state.status_message = Some(format!(
                "{} {}",
                t(state.settings.config.ui.is_chinese(), "Auto CQ", "自动 CQ"),
                if state.auto_cq {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
            ));
        }
        KeyCode::Char('o') => {
            state.tx_even = !state.tx_even;
            state.status_message = Some(format!(
                "{} {}",
                t(
                    state.settings.config.ui.is_chinese(),
                    "Tx parity",
                    "发射时隙"
                ),
                if state.tx_even {
                    t(state.settings.config.ui.is_chinese(), "even", "偶数")
                } else {
                    t(state.settings.config.ui.is_chinese(), "odd", "奇数")
                }
            ));
        }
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
            match parse_mhz(&text) {
                Some(hz) => {
                    state.rig.pending_frequency_hz = Some(hz);
                    state.status_message = Some(format!(
                        "{} {:.4} MHz",
                        t(
                            state.settings.config.ui.is_chinese(),
                            "set rig to",
                            "电台已切到"
                        ),
                        hz as f64 / 1e6
                    ));
                }
                None => {
                    state.status_message = Some(format!(
                        "{} '{text}'",
                        t(
                            state.settings.config.ui.is_chinese(),
                            "invalid frequency",
                            "无效频率"
                        )
                    ))
                }
            }
        }
        KeyCode::Esc => state.rig.input = None,
        _ => {}
    }
}

fn move_selection(state: &mut UiState, upward: bool) {
    if state.focus == Focus::Radio {
        step_rig_frequency(state, if upward { 1 } else { -1 });
        return;
    }
    if state.focus == Focus::Messages {
        if upward {
            state.messages_scroll = state.messages_scroll.saturating_add(1);
        } else {
            state.messages_scroll = state.messages_scroll.saturating_sub(1);
        }
        return;
    }
    if state.focus == Focus::Tx {
        const TX_SLOTS: usize = 6;
        state.tx_slot = if upward {
            state.tx_slot.saturating_sub(1)
        } else {
            (state.tx_slot + 1).min(TX_SLOTS - 1)
        };
        return;
    }
    if state.left_lines.is_empty() {
        return;
    }
    if upward {
        state.left_cursor = state.left_cursor.saturating_sub(1);
    } else {
        state.left_cursor = (state.left_cursor + 1).min(state.left_lines.len() - 1);
    }
}

pub fn begin_frequency_input(state: &mut UiState) {
    let current = state
        .rig
        .frequency_hz
        .map(|hz| format!("{:.4}", hz as f64 / 1e6))
        .unwrap_or_default();
    state.rig.input = Some(current);
    let zh = state.settings.config.ui.is_chinese();
    state.status_message = Some(
        t(
            zh,
            "frequency in MHz (e.g. 21.074), Enter applies",
            "输入频率 MHz（例如 21.074），回车确认",
        )
        .to_string(),
    );
}

pub fn amplitude_for_percent(percent: u8) -> i16 {
    (100 + i32::from(percent.min(100)) * 299) as i16
}

pub fn amplitude_to_percent(amplitude: i16) -> u8 {
    ((i32::from(amplitude).saturating_sub(100) / 299).clamp(0, 100)) as u8
}

pub fn parse_mhz(text: &str) -> Option<u64> {
    let value: f64 = text.trim().parse().ok()?;
    if !(0.1..=500.0).contains(&value) {
        return None;
    }
    Some((value * 1_000_000.0).round() as u64)
}

fn adjust_tx_power(state: &mut UiState, delta: i16) {
    let next = (i16::from(state.tx_power_percent) + delta).clamp(0, 100) as u8;
    state.tx_power_percent = next;
    state.status_message = Some(format!(
        "{} {}%",
        t(
            state.settings.config.ui.is_chinese(),
            "Tx power",
            "发射功率"
        ),
        next
    ));
}

fn step_rig_frequency(state: &mut UiState, direction: i64) {
    let Some(current) = state.rig.frequency_hz else {
        state.status_message = Some(
            t(
                state.settings.config.ui.is_chinese(),
                "rig frequency unknown",
                "未知电台频率",
            )
            .to_string(),
        );
        return;
    };
    let next = (current as i64 + direction * state.rig.step_hz() as i64).max(0) as u64;
    state.rig.pending_frequency_hz = Some(next);
}

pub fn cycle_rig_mode(state: &mut UiState) {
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
    state.status_message = Some(format!(
        "{} {next}",
        t(
            state.settings.config.ui.is_chinese(),
            "rig mode",
            "电台模式"
        )
    ));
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
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area);
    draw_header(frame, chunks[0], state, feed, config);
    draw_toolbar(frame, chunks[1], state);
    match state.screen {
        Screen::Dashboard => dashboard::draw(frame, chunks[2], state, ui_config),
        Screen::Settings => settings::draw(frame, chunks[2], state, ui_config),
        Screen::Logs => log_view::draw(frame, chunks[2], state, config),
    }
    draw_slot_progress(frame, chunks[3], state);
    draw_footer(frame, chunks[4], state);
}

fn draw_slot_progress(frame: &mut ratatui::Frame, area: Rect, state: &UiState) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let slot_seconds = if state
        .settings
        .config
        .frequency
        .protocol
        .eq_ignore_ascii_case("FT4")
    {
        7.5
    } else {
        15.0
    };
    let slot_ms = (slot_seconds * 1000.0) as u64;
    let elapsed_ms = (now.as_millis() as u64) % slot_ms;
    let ratio = (elapsed_ms as f64 / slot_ms as f64).clamp(0.0, 1.0);
    let zh = state.settings.config.ui.is_chinese();
    let (label, color) = if state.tx_active {
        (t(zh, "TX", "发射"), Color::Yellow)
    } else {
        (t(zh, "RX", "接收"), Color::Cyan)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(color));
    let inner = block.inner(area);
    let suffix = format!(
        " {label} {:>4.1}s/{slot_seconds:.1}s ",
        elapsed_ms as f64 / 1000.0
    );
    let blocks_width = (inner.width as usize).saturating_sub(suffix.chars().count());
    let filled = ((blocks_width as f64) * ratio).round() as usize;
    let filled = filled.min(blocks_width);
    let bar = format!(
        "{}{}",
        "█".repeat(filled),
        "░".repeat(blocks_width - filled)
    );
    let line = Line::from(vec![
        Span::styled(bar, Style::default().fg(color).bg(Color::DarkGray)),
        Span::styled(
            suffix,
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(line), inner);
}

fn draw_toolbar(frame: &mut ratatui::Frame, area: Rect, state: &UiState) {
    let zh = state.settings.config.ui.is_chinese();
    let nav = [
        (t(zh, "F1 Dashboard", "F1 仪表盘"), Screen::Dashboard),
        (t(zh, "F2 Settings", "F2 设置"), Screen::Settings),
        (t(zh, "F3 Logs", "F3 日志"), Screen::Logs),
    ];
    let mut spans = Vec::new();
    for (label, screen) in nav {
        let active = state.screen == screen;
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Black).bg(Color::Gray)
        };
        spans.push(Span::styled(format!(" {} ", label), style));
        spans.push(Span::raw(" "));
    }
    let actions: Vec<&'static str> = match state.screen {
        Screen::Dashboard => vec![
            t(zh, "Tab Pane", "Tab 切栏"),
            t(zh, "←→ RX/TX", "←→ 收/发"),
            t(zh, "Enter Reply", "Enter 回复"),
            t(zh, "c CQ", "c 呼叫 CQ"),
            t(zh, "a Auto", "a 自动"),
            t(zh, "+/- Tune", "+/- 调谐"),
            t(zh, "s Step", "s 步进"),
            t(zh, "f MHz", "f 频率"),
            t(zh, "m Mode", "m 模式"),
            t(zh, "t TxEn", "t 发射开关"),
            t(zh, "PgUp/Dn Pwr", "PgUp/Dn 功率"),
            t(zh, "q Quit", "q 退出"),
        ],
        Screen::Settings => vec![
            t(zh, "Tab Pane", "Tab 切块"),
            t(zh, "↑↓ Select", "↑↓ 选择"),
            t(zh, "←→ Change", "←→ 修改"),
            t(zh, "Enter Edit", "Enter 编辑"),
            t(zh, "q Quit", "q 退出"),
            t(zh, "Esc Back", "Esc 返回"),
        ],
        Screen::Logs => vec![
            t(zh, "↑↓ Scroll", "↑↓ 滚动"),
            t(zh, "←→ File", "←→ 文件"),
            t(zh, "/ Filter", "/ 过滤"),
            t(zh, "t Follow", "t 跟随"),
            t(zh, "p Pause", "p 暂停"),
            t(zh, "e Export", "e 导出"),
            t(zh, "Esc Back", "Esc 返回"),
        ],
    };
    for label in actions {
        spans.push(Span::styled(
            format!(" {} ", label),
            Style::default().fg(Color::White).bg(Color::Blue),
        ));
        spans.push(Span::raw(" "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_header(
    frame: &mut ratatui::Frame,
    area: Rect,
    state: &UiState,
    feed: &UiFeed,
    _config: &Config,
) {
    let zh = state.settings.config.ui.is_chinese();
    let frequency = match &state.rig.input {
        Some(buffer) => format!("{} MHz_", buffer),
        None => match state.rig.frequency_hz {
            Some(hz) => format!("{:.4} MHz", hz as f64 / 1e6),
            None => format!("{:.3} MHz", feed.freq_mhz),
        },
    };
    let rig_state = if state.rig.connected {
        t(zh, "RIG OK", "电台正常")
    } else {
        t(zh, "RIG --", "电台断开")
    };
    let rig_color = if state.rig.connected {
        Color::Black
    } else {
        Color::Red
    };
    let rig_bg = if state.rig.connected {
        Color::Green
    } else {
        Color::LightRed
    };
    let mode = feed.mode.clone();
    let auto = if state.auto_enabled {
        t(zh, "AUTO", "自动")
    } else {
        t(zh, "MANUAL", "手动")
    };
    let focus = match state.focus {
        Focus::Rx => t(zh, "< RX", "< 收信"),
        Focus::Tx => t(zh, "TX >", "发信 >"),
        Focus::Radio => t(zh, "RADIO", "电台"),
        Focus::Messages => t(zh, "MSG", "消息"),
    };
    let clock = format_utc_clock();
    let right_text = format!("UTC {clock}  [{}]", state.rig.endpoint);
    let left_plain = format!(
        " XTWS  {} {}  {}  {}  {}  {}  {} ",
        state.my_call, state.my_grid, frequency, mode, rig_state, auto, focus
    );
    let used = display_width(&left_plain) + display_width(&right_text) + 1;
    let pad = usize::from(area.width).saturating_sub(used);
    let line = Line::from(vec![
        Span::styled(
            " XTWS ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("{} {}", state.my_call, state.my_grid),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {frequency} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {mode} "),
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {rig_state} "),
            Style::default()
                .fg(rig_color)
                .bg(rig_bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {auto} "),
            Style::default().fg(Color::Black).bg(if state.auto_enabled {
                Color::Magenta
            } else {
                Color::DarkGray
            }),
        ),
        Span::raw("  "),
        Span::styled(
            format!(" {focus} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(pad + 1)),
        Span::styled(right_text, Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn display_width(text: &str) -> usize {
    text.chars()
        .map(|character| if (character as u32) >= 0x1100 { 2 } else { 1 })
        .sum()
}

fn draw_footer(frame: &mut ratatui::Frame, area: Rect, state: &UiState) {
    let status = state
        .status_message
        .clone()
        .unwrap_or_else(|| "ready".to_string());
    let line = Line::from(vec![
        Span::styled(
            " status ",
            Style::default().fg(Color::Black).bg(Color::DarkGray),
        ),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frequency_in_mhz() {
        assert_eq!(parse_mhz("21.074"), Some(21_074_000));
        assert_eq!(parse_mhz(" 14.074 "), Some(14_074_000));
        assert_eq!(parse_mhz("abc"), None);
        assert_eq!(parse_mhz("9999"), None);
        assert_eq!(parse_mhz("0"), None);
    }
}
