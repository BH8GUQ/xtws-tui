//! Terminal UI: state, keyboard handling and screen dispatch.
//!
//! F1 dashboard, F2 settings editor, F3 log viewer.

pub mod dashboard;
pub mod feed;
pub mod log_view;
pub mod settings;
pub mod theme;

use crate::config::{Config, UiConfig};
use crossterm::cursor::Show;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, KeyCode, KeyEvent, KeyModifiers, MouseButton,
    MouseEvent, MouseEventKind,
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

const MIN_WIDTH: u16 = 60;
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

#[derive(Clone, Copy, PartialEq, Debug)]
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
    pub active_tx_slot: usize,
    pub dx_grid: Option<String>,
    pub dx_report: Option<i32>,
    pub dx_rreport: Option<i32>,
    pub pending_tx: Option<String>,
    pub tx_slot_manual: bool,
    pub tx_slot: usize,
    pub hit_rects: HitRects,
    pub pending: Option<(String, u64)>,
    pub pending_lotw: Option<String>,
    pub mouse_enabled: bool,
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
            active_tx_slot: 5,
            dx_grid: None,
            dx_report: None,
            dx_rreport: None,
            pending_tx: None,
            tx_slot_manual: false,
            tx_slot: 0,
            hit_rects: HitRects::default(),
            pending: None,
            pending_lotw: None,
            mouse_enabled: true,
            pending_cq: false,
            tx_active: false,
            tx_power_percent: config.tx.power_percent.min(100),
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
        let max_scroll = self.right_lines.len().saturating_sub(1);
        self.messages_scroll = self.messages_scroll.min(max_scroll);
        self.render_gen += 1;
    }
}

/// Ends a temporary manual TX-slot selection and returns to the QSO's active slot.
pub fn resume_auto_tx_slot(state: &mut UiState) {
    state.tx_slot_manual = false;
    state.tx_slot = state.active_tx_slot;
}

fn clamp_cursor(lines: &[UiLine], at_bottom: bool, current: usize) -> usize {
    if lines.is_empty() {
        return 0;
    }
    if at_bottom {
        return lines.iter().rposition(|line| line.selectable).unwrap_or(0);
    }
    let current = current.min(lines.len() - 1);
    if lines[current].selectable {
        return current;
    }
    if let Some(next) = (current..lines.len()).find(|&index| lines[index].selectable) {
        return next;
    }
    if let Some(previous) = (0..current).rev().find(|&index| lines[index].selectable) {
        return previous;
    }
    current
}

/// // 终端主循环：初始化界面，按状态变化渲染并分发键盘/鼠标事件。
pub fn run_tui(
    state: Arc<Mutex<UiState>>,
    feed: UiFeed,
    ui_config: UiConfig,
    config: Config,
    shutdown: Arc<AtomicBool>,
) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    if let Err(error) = execute!(stdout, EnterAlternateScreen, EnableMouseCapture) {
        let _ = disable_raw_mode();
        return Err(error);
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
            return Err(error);
        }
    };
    let tick = Duration::from_millis(u64::from(ui_config.refresh_ms.max(30)));
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            Show
        );
        previous_hook(info);
    }));

    let result = (|| -> io::Result<()> {
        let mut force_draw = true;
        let mut last_bucket = u64::MAX;
        loop {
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
            let bucket = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64
                / 250;
            let dirty = force_draw
                || bucket != last_bucket
                || guard.render_gen != guard.rendered_gen
                || guard.screen == Screen::Logs;
            if dirty {
                let frame = terminal.draw(|ui| draw(ui, &mut guard, &feed, &ui_config, &config));
                guard.rendered_gen = guard.render_gen;
                last_bucket = bucket;
                force_draw = false;
                let quit = guard.should_quit;
                drop(guard);
                if let Err(error) = frame {
                    break Err(error);
                }
                if quit {
                    shutdown.store(true, Ordering::Relaxed);
                    break Ok(());
                }
            } else {
                drop(guard);
            }
            if event::poll(tick)? {
                force_draw = true;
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
        }
    })();

    let restore = (|| -> io::Result<()> {
        let _ = disable_raw_mode();
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
        terminal.show_cursor()?;
        Ok(())
    })();
    let restore_result = restore;
    restore_result?;
    result
}

fn handle_mouse(state: &mut UiState, mouse: MouseEvent) {
    if !state.mouse_enabled {
        return;
    }
    match mouse.kind {
        MouseEventKind::ScrollUp => match state.screen {
            Screen::Dashboard => move_selection(state, true),
            Screen::Settings => state.settings.scroll(-1),
            Screen::Logs => state.logs.scroll = state.logs.scroll.saturating_sub(3),
        },
        MouseEventKind::ScrollDown => match state.screen {
            Screen::Dashboard => move_selection(state, false),
            Screen::Settings => state.settings.scroll(1),
            Screen::Logs => state.logs.scroll = state.logs.scroll.saturating_add(3),
        },
        MouseEventKind::Down(MouseButton::Left) => match state.screen {
            Screen::Dashboard => dashboard::handle_mouse(state, mouse.column, mouse.row),
            Screen::Settings => settings::handle_mouse(state, mouse.column, mouse.row),
            Screen::Logs => {}
        },
        _ => {}
    }
}

/// // 全局按键路由：切屏、退出与各页面的按键分发。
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
        KeyCode::F(1) => switch_screen(state, Screen::Dashboard),
        KeyCode::F(2) => switch_screen(state, Screen::Settings),
        KeyCode::F(3) => switch_screen(state, Screen::Logs),
        _ => match state.screen {
            Screen::Dashboard => dashboard_key(state, key),
            Screen::Settings => settings::handle_key(state, terminal, key),
            Screen::Logs => log_view::handle_key(state, terminal, key),
        },
    }
}

fn switch_screen(state: &mut UiState, screen: Screen) {
    state.screen = screen;
    state.settings.editing = None;
    state.rig.input = None;
    state.logs.filter_input = None;
}

fn dashboard_key(state: &mut UiState, key: KeyEvent) {
    if state.rig.input.is_some() {
        match key.code {
            KeyCode::Char(character) if character.is_ascii_digit() || character == '.' => {
                if let Some(buffer) = state.rig.input.as_mut() {
                    buffer.push(character);
                }
            }
            KeyCode::Backspace => {
                if let Some(buffer) = state.rig.input.as_mut() {
                    buffer.pop();
                }
            }
            KeyCode::Enter => apply_frequency_input(state),
            KeyCode::Esc => state.rig.input = None,
            _ => {}
        }
        return;
    }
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
                state.dx_grid = feed::extract_grid_from_line(&line.text);
                state.tx_slot = 0;
                state.tx_slot_manual = false;
                state.auto_enabled = false;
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
        KeyCode::Enter if state.focus == Focus::Tx => {
            let messages = dashboard::tx_slot_messages(state);
            if let Some((_, text)) = messages.get(state.tx_slot) {
                let slot_label = format!("TX{}", state.tx_slot + 1);
                state.pending_tx = Some(text.clone());
                state.tx_slot_manual = true;
                state.auto_enabled = false;
                state.status_message = Some(format!(
                    "{} {slot_label}: {text}",
                    t(
                        state.settings.config.ui.is_chinese(),
                        "manual TX queued",
                        "已排队手动发射"
                    )
                ));
            }
        }
        KeyCode::Char('c') => {
            state.pending_cq = !state.pending_cq;
            if state.pending_cq {
                state.auto_enabled = false;
            }
            state.status_message = Some(format!(
                "{} {}",
                t(state.settings.config.ui.is_chinese(), "CQ", "CQ"),
                if state.pending_cq {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
            ));
        }
        KeyCode::Char('a') => {
            state.auto_enabled = !state.auto_enabled;
            state.status_message = Some(format!(
                "{} {}",
                t(
                    state.settings.config.ui.is_chinese(),
                    "auto operator",
                    "自动操作员"
                ),
                if state.auto_enabled {
                    t(state.settings.config.ui.is_chinese(), "on", "开")
                } else {
                    t(state.settings.config.ui.is_chinese(), "off", "关")
                }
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
        KeyCode::Esc => state.rig.input = None,
        _ => {}
    }
}

fn apply_frequency_input(state: &mut UiState) {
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

fn move_selection(state: &mut UiState, upward: bool) {
    if state.focus == Focus::Radio {
        step_rig_frequency(state, if upward { 1 } else { -1 });
        return;
    }
    if state.focus == Focus::Messages {
        let max_scroll = state.right_lines.len().saturating_sub(1);
        if upward {
            state.messages_scroll = (state.messages_scroll + 1).min(max_scroll);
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
        state.tx_slot_manual = true;
        return;
    }
    let len = state.left_lines.len();
    if len == 0 {
        return;
    }
    let current = state.left_cursor.min(len - 1);
    if upward {
        if let Some(index) = (0..current)
            .rev()
            .find(|&index| state.left_lines[index].selectable)
        {
            state.left_cursor = index;
        }
    } else if let Some(index) =
        ((current + 1)..len).find(|&index| state.left_lines[index].selectable)
    {
        state.left_cursor = index;
    } else if !state.left_lines[current].selectable
        && let Some(index) = (0..current)
            .rev()
            .find(|&index| state.left_lines[index].selectable)
    {
        state.left_cursor = index;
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

/// // 绘制顶栏、按键栏、当前页面、进度条与底部状态。
fn draw(
    frame: &mut ratatui::Frame,
    state: &mut UiState,
    feed: &UiFeed,
    ui_config: &UiConfig,
    config: &Config,
) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        state.hit_rects = HitRects::default();
        state.mouse_enabled = false;
        let zh = state.settings.config.ui.is_chinese();
        frame.render_widget(
            Paragraph::new(t(
                zh,
                "terminal too small (need >= 60x24)",
                "终端过小（至少 60x24）",
            )),
            area,
        );
        return;
    }
    state.mouse_enabled = true;
    state.hit_rects = HitRects::default();
    let toolbar = build_toolbar_lines(state, area.width);
    let toolbar_height = toolbar.len().clamp(1, 3) as u16;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(toolbar_height),
            Constraint::Min(3),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area);
    draw_header(frame, chunks[0], state, feed, config);
    draw_toolbar(frame, chunks[1], toolbar);
    match state.screen {
        Screen::Dashboard => dashboard::draw(frame, chunks[2], state, ui_config),
        Screen::Settings => settings::draw(frame, chunks[2], state, ui_config),
        Screen::Logs => log_view::draw(frame, chunks[2], state, config),
    }
    draw_slot_progress(frame, chunks[3], state);
    draw_footer(frame, chunks[4], state);
}

/// // 绘制当前 FT8/FT4 时隙的方块进度条。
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
    let blocks_width = (inner.width as usize).saturating_sub(display_width(&suffix));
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

fn build_toolbar_lines(state: &UiState, width: u16) -> Vec<Line<'static>> {
    let zh = state.settings.config.ui.is_chinese();
    let nav = [
        (t(zh, "F1 Dashboard", "F1 仪表盘"), Screen::Dashboard),
        (t(zh, "F2 Settings", "F2 设置"), Screen::Settings),
        (t(zh, "F3 Logs", "F3 日志"), Screen::Logs),
    ];
    let mut spans = Vec::new();
    for (label, screen) in nav {
        let active = state.screen == screen;
        let theme = theme::global();
        let style = if active {
            Style::default()
                .fg(theme.selection_fg)
                .bg(theme.primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.muted)
        };
        spans.push(Span::styled(format!(" {} ", label), style));
        spans.push(Span::raw(" "));
    }
    let actions: Vec<&'static str> = match state.screen {
        Screen::Dashboard => vec![
            t(zh, "Tab", "Tab 切栏"),
            t(zh, "←→", "←→ 收/发"),
            t(zh, "Enter", "Enter 回复/发射"),
            t(zh, "c CQ", "c CQ"),
            t(zh, "a Auto", "a 自动"),
            t(zh, "e Seq", "e 序列"),
            t(zh, "r 1st", "r 先答"),
            t(zh, "h Hold", "h 锁频"),
            t(zh, "k CQ", "k 自动CQ"),
            t(zh, "o Parity", "o 时隙"),
            t(zh, "+/-", "+/- 调谐"),
            t(zh, "s Step", "s 步进"),
            t(zh, "f Freq", "f 频率"),
            t(zh, "m Mode", "m 模式"),
            t(zh, "PgUp/Dn", "PgUp/Dn 功率"),
            t(zh, "t TX", "t 发射"),
            t(zh, "q Quit", "q 退出"),
        ],
        Screen::Settings => vec![
            t(zh, "Tab", "Tab 切块"),
            t(zh, "↑↓", "↑↓ 选择"),
            t(zh, "←→", "←→ 修改"),
            t(zh, "Enter", "Enter 编辑"),
            t(zh, "q Quit", "q 退出"),
            t(zh, "Esc Back", "Esc 返回"),
        ],
        Screen::Logs => vec![
            t(zh, "↑↓", "↑↓ 滚动"),
            t(zh, "←→ File", "←→ 文件"),
            t(zh, "/ Filter", "/ 过滤"),
            t(zh, "t Follow", "t 跟随"),
            t(zh, "p Pause", "p 暂停"),
            t(zh, "e Export", "e 导出"),
            t(zh, "u Upload", "u 上传"),
            t(zh, "d Download", "d 下载"),
            t(zh, "q Quit", "q 退出"),
            t(zh, "Esc Back", "Esc 返回"),
        ],
    };
    for label in actions {
        spans.push(Span::styled(
            format!(" {} ", label),
            Style::default().fg(theme::global().muted),
        ));
        spans.push(Span::raw(" "));
    }
    let max = usize::from(width.max(1));
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    for span in spans {
        let span_width = display_width(&span.content);
        if used > 0 && used + span_width > max {
            rows.push(Line::from(std::mem::take(&mut current)));
            used = 0;
        }
        used += span_width;
        current.push(span);
    }
    if !current.is_empty() {
        rows.push(Line::from(current));
    }
    if rows.is_empty() {
        rows.push(Line::from(""));
    }
    rows
}

fn draw_toolbar(frame: &mut ratatui::Frame, area: Rect, lines: Vec<Line<'static>>) {
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_header(
    frame: &mut ratatui::Frame,
    area: Rect,
    state: &UiState,
    feed: &UiFeed,
    _config: &Config,
) {
    let zh = state.settings.config.ui.is_chinese();
    let clock = format_utc_clock();
    let right_text = format!("UTC {clock}  [{}]", state.rig.endpoint);
    let mut spans = header_left_spans(state, feed, zh);
    let used = spans
        .iter()
        .map(|span| display_width(&span.content))
        .sum::<usize>();
    let right_width = display_width(&right_text);
    let pad = usize::from(area.width).saturating_sub(used + right_width);
    spans.push(Span::raw(" ".repeat(pad)));
    spans.push(Span::styled(
        right_text,
        Style::default().fg(theme::global().muted),
    ));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn header_left_spans(state: &UiState, feed: &UiFeed, zh: bool) -> Vec<Span<'static>> {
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
    vec![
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
    ]
}

#[cfg(test)]
fn header_left_width(state: &UiState, feed: &UiFeed) -> usize {
    let zh = state.settings.config.ui.is_chinese();
    header_left_spans(state, feed, zh)
        .iter()
        .map(|span| display_width(&span.content))
        .sum()
}

fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// Approximate terminal cell width for a single Unicode scalar.
pub fn char_width(character: char) -> usize {
    let code = character as u32;
    let wide = (0x1100..=0x115F).contains(&code)
        || (0x2E80..=0xA4CF).contains(&code)
        || (0xAC00..=0xD7A3).contains(&code)
        || (0xF900..=0xFAFF).contains(&code)
        || (0xFE30..=0xFE4F).contains(&code)
        || (0xFF00..=0xFF60).contains(&code)
        || (0xFFE0..=0xFFE6).contains(&code)
        || (0x1F300..=0x1FAFF).contains(&code)
        || (0x20000..=0x3FFFD).contains(&code);
    if wide { 2 } else { 1 }
}

fn draw_footer(frame: &mut ratatui::Frame, area: Rect, state: &UiState) {
    let zh = state.settings.config.ui.is_chinese();
    let status = state
        .status_message
        .clone()
        .unwrap_or_else(|| t(zh, "ready", "就绪").to_string());
    let line = Line::from(Span::styled(
        format!(" {status}"),
        Style::default().fg(Color::Yellow),
    ));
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
    use ratatui::backend::TestBackend;

    fn test_state() -> UiState {
        let mut config = Config::default();
        config.station.callsign = "BH8GUQ".into();
        config.station.grid = "OM89".into();
        UiState::new("BH8GUQ".into(), &config, "config.toml".into())
    }

    fn draw_with<F>(terminal: &mut Terminal<F>, state: &mut UiState)
    where
        F: ratatui::backend::Backend,
    {
        let config = state.settings.config.clone();
        let ui_config = config.ui.clone();
        let feed = UiFeed::new(config.frequency.dial_mhz, config.frequency.protocol.clone());
        terminal
            .draw(|frame| draw(frame, state, &feed, &ui_config, &config))
            .unwrap();
    }

    #[test]
    fn parses_frequency_in_mhz() {
        assert_eq!(parse_mhz("21.074"), Some(21_074_000));
        assert_eq!(parse_mhz(" 14.074 "), Some(14_074_000));
        assert_eq!(parse_mhz("abc"), None);
        assert_eq!(parse_mhz("9999"), None);
        assert_eq!(parse_mhz("0"), None);
    }

    #[test]
    fn header_width_is_sum_of_actual_span_widths() {
        let state = test_state();
        let feed = UiFeed::new(14.074, "FT8".into());
        let spans = header_left_spans(&state, &feed, false);
        let expected: usize = spans.iter().map(|span| display_width(&span.content)).sum();
        assert_eq!(header_left_width(&state, &feed), expected);
        assert_eq!(display_width("发射"), 4);
        assert!(expected > 0);
    }

    #[test]
    fn switch_screen_clears_all_editing_state() {
        let mut state = test_state();
        state.settings.editing = Some("14.074".into());
        state.rig.input = Some("21.0".into());
        state.logs.filter_input = Some("ja".into());
        switch_screen(&mut state, Screen::Logs);
        assert_eq!(state.screen, Screen::Logs);
        assert!(state.settings.editing.is_none());
        assert!(state.rig.input.is_none());
        assert!(state.logs.filter_input.is_none());
        state.rig.input = Some("14".into());
        switch_screen(&mut state, Screen::Dashboard);
        assert!(state.rig.input.is_none());
        assert_eq!(state.screen, Screen::Dashboard);
    }

    #[test]
    fn frequency_input_consumes_only_digits_dot_backspace_enter_esc() {
        let mut state = test_state();
        state.focus = Focus::Rx;
        state.rig.input = Some("14.0".into());
        let before_cq = state.pending_cq;
        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
        );
        assert_eq!(state.pending_cq, before_cq);
        assert_eq!(state.rig.input.as_deref(), Some("14.0"));

        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Char('7'), KeyModifiers::NONE),
        );
        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Char('4'), KeyModifiers::NONE),
        );
        assert_eq!(state.rig.input.as_deref(), Some("14.074"));

        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
        );
        assert_eq!(state.rig.input.as_deref(), Some("14.07"));

        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        );
        assert_eq!(state.rig.input.as_deref(), Some("14.07"));

        dashboard_key(
            &mut state,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        assert!(state.rig.input.is_none());
        assert_eq!(state.rig.pending_frequency_hz, Some(14_070_000));

        state.rig.input = Some("21".into());
        dashboard_key(&mut state, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(state.rig.input.is_none());
    }

    #[test]
    fn list_movement_skips_divider_lines() {
        let mut state = test_state();
        state.focus = Focus::Rx;
        state.set_left_lines(vec![
            ("--- divider ---".into(), None, None),
            ("line one".into(), None, None),
            ("line two".into(), None, None),
        ]);
        state.left_cursor = 1;
        move_selection(&mut state, false);
        assert_eq!(state.left_cursor, 2);
        state.set_left_lines(vec![
            ("line one".into(), None, None),
            ("--- divider ---".into(), None, None),
            ("line two".into(), None, None),
        ]);
        state.left_cursor = 0;
        move_selection(&mut state, false);
        assert_eq!(state.left_cursor, 2);
        move_selection(&mut state, true);
        assert_eq!(state.left_cursor, 0);
    }

    #[test]
    fn messages_scroll_clamps_to_list_limit() {
        let mut state = test_state();
        state.focus = Focus::Messages;
        state.set_right_lines(vec![("one".into(), None, None), ("two".into(), None, None)]);
        state.messages_scroll = 0;
        for _ in 0..10 {
            move_selection(&mut state, true);
        }
        assert_eq!(state.messages_scroll, 1);
        state.set_right_lines(vec![("only".into(), None, None)]);
        assert_eq!(state.messages_scroll, 0);
    }

    #[test]
    fn dashboard_layout_100x24_has_valid_non_overlapping_hit_rects() {
        let mut state = test_state();
        state.focus = Focus::Rx;
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        draw_with(&mut terminal, &mut state);
        let hits = state.hit_rects;
        assert!(state.mouse_enabled);
        assert!(hits.rx_list.width > 0 && hits.rx_list.height > 0);
        assert!(hits.tx_list.width > 0 && hits.tx_list.height > 0);
        assert!(hits.rig_freq.width > 0 && hits.rig_freq.height == 1);
        assert!(hits.rig_mode.width > 0 && hits.rig_mode.height == 1);
        assert!(hits.rig_power.width > 0 && hits.rig_power.height > 0);
        assert!(!rects_overlap(hits.rig_freq, hits.rig_power));
        assert!(!rects_overlap(hits.rig_mode, hits.rig_power));
        assert!(!rects_overlap(hits.rig_freq, hits.rig_mode));
        assert!(!rects_overlap(hits.rx_list, hits.tx_list));
        assert!(hits.qso_panel.width > 0);
        assert!(hits.tx_list.y + hits.tx_list.height <= 24);
    }

    #[test]
    fn resume_auto_tx_slot_clears_manual_override() {
        let mut state = test_state();
        state.active_tx_slot = 2;
        state.tx_slot = 5;
        state.tx_slot_manual = true;
        resume_auto_tx_slot(&mut state);
        assert!(!state.tx_slot_manual);
        assert_eq!(state.tx_slot, 2);
    }

    #[test]
    fn compact_layouts_render_at_80_and_60_columns() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        for (width, height) in [(80u16, 24u16), (60, 24)] {
            let config = Config::default();
            let mut state = test_state();
            let feed = UiFeed::new(21.074, "FT8".into());
            let ui_config = config.ui.clone();
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            let rendered = terminal.draw(|frame| {
                draw(frame, &mut state, &feed, &ui_config, &config);
            });
            assert!(rendered.is_ok(), "render failed at {width}x{height}");
            if width >= 100 {
                assert!(state.hit_rects.qso_panel.width > 0);
            } else {
                assert!(state.mouse_enabled);
            }
        }
    }

    #[test]
    fn small_terminal_clears_hit_rects_and_disables_mouse() {
        let mut state = test_state();
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        draw_with(&mut terminal, &mut state);
        let hits = state.hit_rects;
        assert!(!state.mouse_enabled);
        assert_eq!(hits.rx_list.width, 0);
        assert_eq!(hits.rx_list.height, 0);
        assert_eq!(hits.tx_list.width, 0);
        assert_eq!(hits.rig_freq.width, 0);
        assert_eq!(hits.rig_mode.width, 0);
        assert_eq!(hits.rig_power.width, 0);
        assert_eq!(hits.qso_panel.width, 0);
    }

    fn rects_overlap(a: Rect, b: Rect) -> bool {
        a.width > 0
            && a.height > 0
            && b.width > 0
            && b.height > 0
            && a.x < b.x + b.width
            && b.x < a.x + a.width
            && a.y < b.y + b.height
            && b.y < a.y + a.height
    }
}
