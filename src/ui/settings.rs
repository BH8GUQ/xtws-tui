//! Settings screen: edit all config sections and save back to config.toml.

use super::{Screen, UiState, panel};
use crate::config::{Config, ConfigFile, UiConfig};
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::io;
use std::path::PathBuf;

pub const CATEGORIES: [&str; 11] = [
    "Station",
    "Radio",
    "Audio",
    "Frequency",
    "Decode",
    "TX",
    "Behavior",
    "Auto reply",
    "Reporting",
    "Logging",
    "UI",
];

#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Callsign,
    Grid,
    IaruRegion,
    Rig,
    Host,
    Port,
    PttMethod,
    RadioMode,
    SplitOperation,
    PollIntervalMs,
    ReconnectDelayMs,
    Duplex,
    Backend,
    SoundcardInput,
    SoundcardOutput,
    Protocol,
    DialMhz,
    LowFreqHz,
    HighFreqHz,
    SampleRate,
    TxOffsetHz,
    Amplitude,
    AutoOperator,
    AutoReplyCq,
    AutoReplyNewGrid,
    AutoReplyNewDxcc,
    ReplyToWorked,
    CqSlot,
    MaxRetries,
    IdleBeforeCq,
    AutoCqAttempts,
    MinScore,
    RuleEnabled(usize),
    RuleWeight(usize),
    WorkedCallsPath,
    WorkedGridsPath,
    RunLogDir,
    RunKeepDays,
    RunMemLines,
    AdifLogDir,
    AdifKeepDays,
    RefreshMs,
    LeftPercent,
    ShowRx,
    ShowTx,
    ShowEvt,
    HideWorked,
    ColorNewCall,
    ColorNewGrid,
    ColorNewDxcc,
    ColorWorking,
    ColorWorked,
}

pub struct SettingsState {
    pub config: Config,
    path: PathBuf,
    pub category: usize,
    pub field: usize,
    pub editing: Option<String>,
    pub dirty: bool,
    discard_armed: bool,
}

impl SettingsState {
    pub fn new(config: Config, path: PathBuf) -> Self {
        Self {
            config,
            path,
            category: 0,
            field: 0,
            editing: None,
            dirty: false,
            discard_armed: false,
        }
    }

    pub fn fields(&self) -> Vec<Field> {
        match self.category {
            0 => vec![Field::Callsign, Field::Grid, Field::IaruRegion],
            1 => vec![
                Field::Rig,
                Field::Host,
                Field::Port,
                Field::PttMethod,
                Field::RadioMode,
                Field::SplitOperation,
                Field::PollIntervalMs,
                Field::ReconnectDelayMs,
                Field::Duplex,
            ],
            2 => vec![
                Field::Backend,
                Field::SoundcardInput,
                Field::SoundcardOutput,
            ],
            3 => vec![Field::Protocol, Field::DialMhz],
            4 => vec![Field::LowFreqHz, Field::HighFreqHz],
            5 => vec![Field::SampleRate, Field::TxOffsetHz, Field::Amplitude],
            6 => vec![
                Field::AutoOperator,
                Field::AutoReplyCq,
                Field::AutoReplyNewGrid,
                Field::AutoReplyNewDxcc,
                Field::ReplyToWorked,
                Field::CqSlot,
                Field::MaxRetries,
                Field::IdleBeforeCq,
                Field::AutoCqAttempts,
            ],
            7 => {
                let mut fields = vec![Field::MinScore];
                for index in 0..self.config.auto_reply.rules.len() {
                    fields.push(Field::RuleEnabled(index));
                    fields.push(Field::RuleWeight(index));
                }
                fields
            }
            8 => vec![Field::WorkedCallsPath, Field::WorkedGridsPath],
            9 => vec![
                Field::RunLogDir,
                Field::RunKeepDays,
                Field::RunMemLines,
                Field::AdifLogDir,
                Field::AdifKeepDays,
            ],
            _ => vec![
                Field::RefreshMs,
                Field::LeftPercent,
                Field::ShowRx,
                Field::ShowTx,
                Field::ShowEvt,
                Field::HideWorked,
                Field::ColorNewCall,
                Field::ColorNewGrid,
                Field::ColorNewDxcc,
                Field::ColorWorking,
                Field::ColorWorked,
            ],
        }
    }

    pub fn selected_field(&self) -> Option<Field> {
        self.fields().get(self.field).copied()
    }

    pub fn move_field(&mut self, delta: i64) {
        let count = self.fields().len() as i64;
        if count == 0 {
            return;
        }
        self.field = ((self.field as i64 + delta).rem_euclid(count)) as usize;
        self.editing = None;
    }

    fn change_category(&mut self, delta: i64) {
        self.category =
            ((self.category as i64 + delta).rem_euclid(CATEGORIES.len() as i64)) as usize;
        self.field = 0;
        self.editing = None;
    }

    pub fn select_category_index(&mut self, index: usize) {
        if index < CATEGORIES.len() {
            self.category = index;
            self.field = 0;
            self.editing = None;
        }
    }

    pub fn select_field_index(&mut self, index: usize) {
        if index < self.fields().len() {
            self.field = index;
            self.editing = None;
        }
    }
}

pub fn handle_key(
    state: &mut UiState,
    _terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    key: KeyEvent,
) {
    let settings = &mut state.settings;
    if settings.editing.is_some() {
        match key.code {
            KeyCode::Esc => settings.editing = None,
            KeyCode::Enter => {
                let text = settings.editing.take().unwrap_or_default();
                if let Some(field) = settings.selected_field() {
                    match set_text(&mut settings.config, field, &text) {
                        Ok(()) => settings.dirty = true,
                        Err(message) => state.status_message = Some(message),
                    }
                }
            }
            KeyCode::Backspace => {
                if let Some(buffer) = settings.editing.as_mut() {
                    buffer.pop();
                }
            }
            KeyCode::Char(character) => {
                if let Some(buffer) = settings.editing.as_mut() {
                    buffer.push(character);
                }
            }
            _ => {}
        }
        return;
    }
    match key.code {
        KeyCode::Up => settings.move_field(-1),
        KeyCode::Down => settings.move_field(1),
        KeyCode::PageUp => settings.change_category(-1),
        KeyCode::PageDown | KeyCode::Tab => settings.change_category(1),
        KeyCode::Left => {
            if let Some(field) = settings.selected_field()
                && adjust(&mut settings.config, field, -1)
            {
                settings.dirty = true;
            }
        }
        KeyCode::Right => {
            if let Some(field) = settings.selected_field()
                && adjust(&mut settings.config, field, 1)
            {
                settings.dirty = true;
            }
        }
        KeyCode::Enter => {
            if let Some(field) = settings.selected_field() {
                if is_bool(field) {
                    if adjust(&mut settings.config, field, 1) {
                        settings.dirty = true;
                    }
                } else {
                    settings.editing = Some(value(&settings.config, field));
                }
            }
        }
        KeyCode::Char('s') => {
            let file = ConfigFile::new(&settings.path);
            let outcome = settings
                .config
                .validate()
                .and_then(|_| file.save(&settings.config));
            let message = match outcome {
                Ok(()) => {
                    settings.dirty = false;
                    "saved to config.toml".to_string()
                }
                Err(error) => format!("save failed: {error}"),
            };
            state.status_message = Some(message);
        }
        KeyCode::Esc => {
            if settings.dirty && !settings.discard_armed {
                settings.discard_armed = true;
                state.status_message =
                    Some("unsaved changes: press s to save, Esc again to discard".into());
            } else {
                settings.discard_armed = false;
                settings.editing = None;
                state.screen = Screen::Dashboard;
            }
        }
        _ => {}
    }
}

fn is_bool(field: Field) -> bool {
    matches!(
        field,
        Field::Duplex
            | Field::AutoOperator
            | Field::AutoReplyCq
            | Field::AutoReplyNewGrid
            | Field::AutoReplyNewDxcc
            | Field::ReplyToWorked
            | Field::RuleEnabled(_)
            | Field::ShowRx
            | Field::ShowTx
            | Field::ShowEvt
            | Field::HideWorked
    )
}

pub fn label(field: Field) -> String {
    match field {
        Field::Callsign => "Callsign".into(),
        Field::Grid => "Grid".into(),
        Field::IaruRegion => "IARU region".into(),
        Field::Rig => "Rig back-end".into(),
        Field::Host => "rigctld host".into(),
        Field::Port => "rigctld port".into(),
        Field::PttMethod => "PTT method".into(),
        Field::RadioMode => "Rig mode".into(),
        Field::SplitOperation => "Split operation".into(),
        Field::PollIntervalMs => "Poll interval ms".into(),
        Field::ReconnectDelayMs => "Reconnect delay ms".into(),
        Field::Duplex => "Duplex".into(),
        Field::Backend => "Audio backend".into(),
        Field::SoundcardInput => "Input device".into(),
        Field::SoundcardOutput => "Output device".into(),
        Field::Protocol => "Protocol".into(),
        Field::DialMhz => "Dial frequency MHz".into(),
        Field::LowFreqHz => "Decode low Hz".into(),
        Field::HighFreqHz => "Decode high Hz".into(),
        Field::SampleRate => "TX sample rate".into(),
        Field::TxOffsetHz => "TX offset Hz".into(),
        Field::Amplitude => "TX amplitude".into(),
        Field::AutoOperator => "Auto operator".into(),
        Field::AutoReplyCq => "Reply to CQ".into(),
        Field::AutoReplyNewGrid => "Reply new grid".into(),
        Field::AutoReplyNewDxcc => "Reply new DXCC".into(),
        Field::ReplyToWorked => "Reply to worked".into(),
        Field::CqSlot => "CQ slot".into(),
        Field::MaxRetries => "Max retries".into(),
        Field::IdleBeforeCq => "Idle slots before CQ".into(),
        Field::AutoCqAttempts => "Auto CQ attempts".into(),
        Field::MinScore => "Min score".into(),
        Field::RuleEnabled(index) => format!("rule[{index}] enabled"),
        Field::RuleWeight(index) => format!("rule[{index}] weight"),
        Field::WorkedCallsPath => "Worked calls file".into(),
        Field::WorkedGridsPath => "Worked grids file".into(),
        Field::RunLogDir => "Run log dir".into(),
        Field::RunKeepDays => "Run log keep days".into(),
        Field::RunMemLines => "Run log memory lines".into(),
        Field::AdifLogDir => "ADIF dir".into(),
        Field::AdifKeepDays => "ADIF keep days".into(),
        Field::RefreshMs => "Refresh ms".into(),
        Field::LeftPercent => "RX pane percent".into(),
        Field::ShowRx => "Show RX".into(),
        Field::ShowTx => "Show TX".into(),
        Field::ShowEvt => "Show events".into(),
        Field::HideWorked => "Hide worked".into(),
        Field::ColorNewCall => "Color new call".into(),
        Field::ColorNewGrid => "Color new grid".into(),
        Field::ColorNewDxcc => "Color new DXCC".into(),
        Field::ColorWorking => "Color working".into(),
        Field::ColorWorked => "Color worked".into(),
    }
}

pub fn value(config: &Config, field: Field) -> String {
    match field {
        Field::Callsign => config.station.callsign.clone(),
        Field::Grid => config.station.grid.clone(),
        Field::IaruRegion => config.station.iaru_region.to_string(),
        Field::Rig => config.radio.rig.clone(),
        Field::Host => config.radio.network_host.clone(),
        Field::Port => config.radio.network_port.to_string(),
        Field::PttMethod => config.radio.ptt_method.clone(),
        Field::RadioMode => config.radio.mode.clone(),
        Field::SplitOperation => config.radio.split_operation.clone(),
        Field::PollIntervalMs => config.radio.poll_interval_ms.to_string(),
        Field::ReconnectDelayMs => config.radio.reconnect_delay_ms.to_string(),
        Field::Duplex => config.radio.duplex.to_string(),
        Field::Backend => config.audio.backend.clone(),
        Field::SoundcardInput => config.audio.soundcard_input.clone().unwrap_or_default(),
        Field::SoundcardOutput => config.audio.soundcard_output.clone().unwrap_or_default(),
        Field::Protocol => config.frequency.protocol.clone(),
        Field::DialMhz => format!("{:.4}", config.frequency.dial_mhz),
        Field::LowFreqHz => format!("{:.0}", config.decode.low_freq_hz),
        Field::HighFreqHz => format!("{:.0}", config.decode.high_freq_hz),
        Field::SampleRate => config.tx.sample_rate.to_string(),
        Field::TxOffsetHz => format!("{:.0}", config.tx.tx_offset_hz),
        Field::Amplitude => config.tx.amplitude.to_string(),
        Field::AutoOperator => config.behavior.auto_operator.to_string(),
        Field::AutoReplyCq => config.behavior.auto_reply_cq.to_string(),
        Field::AutoReplyNewGrid => config.behavior.auto_reply_new_grid.to_string(),
        Field::AutoReplyNewDxcc => config.behavior.auto_reply_new_dxcc.to_string(),
        Field::ReplyToWorked => config.behavior.reply_to_worked.to_string(),
        Field::CqSlot => config.behavior.cq_slot.to_string(),
        Field::MaxRetries => config.behavior.max_retries.to_string(),
        Field::IdleBeforeCq => config.behavior.idle_slots_before_cq.to_string(),
        Field::AutoCqAttempts => config.behavior.auto_cq_attempts.to_string(),
        Field::MinScore => format!("{:.1}", config.auto_reply.min_score),
        Field::RuleEnabled(index) => config.auto_reply.rules[index].enabled.to_string(),
        Field::RuleWeight(index) => format!("{:.1}", config.auto_reply.rules[index].weight),
        Field::WorkedCallsPath => config.reporting.worked_calls_path.clone(),
        Field::WorkedGridsPath => config.reporting.worked_grids_path.clone(),
        Field::RunLogDir => config.logging.run_log_dir.clone(),
        Field::RunKeepDays => config.logging.run_keep_days.to_string(),
        Field::RunMemLines => config.logging.run_memory_lines.to_string(),
        Field::AdifLogDir => config.logging.adif_log_dir.clone(),
        Field::AdifKeepDays => config.logging.adif_keep_days.to_string(),
        Field::RefreshMs => config.ui.refresh_ms.to_string(),
        Field::LeftPercent => config.ui.left_percent.to_string(),
        Field::ShowRx => config.ui.show_rx.to_string(),
        Field::ShowTx => config.ui.show_tx.to_string(),
        Field::ShowEvt => config.ui.show_evt.to_string(),
        Field::HideWorked => config.ui.hide_worked.to_string(),
        Field::ColorNewCall => config.ui.color_new_call.clone(),
        Field::ColorNewGrid => config.ui.color_new_grid.clone(),
        Field::ColorNewDxcc => config.ui.color_new_dxcc.clone(),
        Field::ColorWorking => config.ui.color_working.clone(),
        Field::ColorWorked => config.ui.color_worked.clone(),
    }
}

fn cycle(current: &str, options: &[&str]) -> String {
    let position = options
        .iter()
        .position(|option| *option == current)
        .unwrap_or(0);
    options[(position + 1) % options.len()].to_string()
}

fn adjust(config: &mut Config, field: Field, direction: i64) -> bool {
    match field {
        Field::IaruRegion => {
            config.station.iaru_region =
                ((config.station.iaru_region as i64 - 1 + direction).rem_euclid(3) + 1) as u8;
        }
        Field::Rig => config.radio.rig = cycle(&config.radio.rig, &["NET rigctl", "Hamlib"]),
        Field::PttMethod => {
            config.radio.ptt_method = cycle(&config.radio.ptt_method, &["CAT", "VOX", "DTR", "RTS"])
        }
        Field::RadioMode => {
            config.radio.mode = cycle(&config.radio.mode, &["Data/Pkt", "USB", "LSB", "None"])
        }
        Field::SplitOperation => {
            config.radio.split_operation = cycle(
                &config.radio.split_operation,
                &["none", "Rig", "Fake It", "Old"],
            )
        }
        Field::Backend => config.audio.backend = cycle(&config.audio.backend, &["pulse", "alsa"]),
        Field::Protocol => {
            config.frequency.protocol = cycle(&config.frequency.protocol, &["FT8", "FT4"])
        }
        Field::DialMhz => {
            config.frequency.dial_mhz =
                (config.frequency.dial_mhz + direction as f64 * 0.001).max(0.0)
        }
        Field::LowFreqHz => {
            config.decode.low_freq_hz =
                (config.decode.low_freq_hz + direction as f32 * 10.0).max(0.0)
        }
        Field::HighFreqHz => {
            config.decode.high_freq_hz =
                (config.decode.high_freq_hz + direction as f32 * 10.0).max(0.0)
        }
        Field::SampleRate => {
            config.tx.sample_rate =
                (config.tx.sample_rate as i64 + direction * 1000).max(8000) as u32
        }
        Field::TxOffsetHz => {
            config.tx.tx_offset_hz = (config.tx.tx_offset_hz + direction as f32 * 10.0).max(0.0)
        }
        Field::Amplitude => {
            config.tx.amplitude =
                (config.tx.amplitude as i64 + direction * 500).clamp(100, 30000) as i16
        }
        Field::PollIntervalMs => {
            config.radio.poll_interval_ms =
                (config.radio.poll_interval_ms as i64 + direction * 50).max(100) as u64
        }
        Field::ReconnectDelayMs => {
            config.radio.reconnect_delay_ms =
                (config.radio.reconnect_delay_ms as i64 + direction * 100).max(100) as u64
        }
        Field::Port => {
            config.radio.network_port =
                (config.radio.network_port as i64 + direction).clamp(1, 65535) as u16
        }
        Field::CqSlot => {
            config.behavior.cq_slot =
                (config.behavior.cq_slot as i64 + direction).rem_euclid(2) as u8
        }
        Field::MaxRetries => {
            config.behavior.max_retries =
                (config.behavior.max_retries as i64 + direction).max(0) as u32
        }
        Field::IdleBeforeCq => {
            config.behavior.idle_slots_before_cq =
                (config.behavior.idle_slots_before_cq as i64 + direction).max(0) as u32
        }
        Field::AutoCqAttempts => {
            config.behavior.auto_cq_attempts =
                (config.behavior.auto_cq_attempts as i64 + direction).max(0) as u32
        }
        Field::MinScore => config.auto_reply.min_score += direction as f32,
        Field::RuleEnabled(index) => {
            if let Some(rule) = config.auto_reply.rules.get_mut(index) {
                rule.enabled = !rule.enabled;
            }
        }
        Field::RuleWeight(index) => {
            if let Some(rule) = config.auto_reply.rules.get_mut(index) {
                rule.weight += direction as f32;
            }
        }
        Field::RunKeepDays => {
            config.logging.run_keep_days =
                (config.logging.run_keep_days as i64 + direction).max(1) as u32
        }
        Field::AdifKeepDays => {
            config.logging.adif_keep_days =
                (config.logging.adif_keep_days as i64 + direction).max(1) as u32
        }
        Field::RunMemLines => {
            config.logging.run_memory_lines =
                (config.logging.run_memory_lines as i64 + direction * 100).max(100) as usize
        }
        Field::RefreshMs => {
            config.ui.refresh_ms =
                (config.ui.refresh_ms as i64 + direction * 10).clamp(30, 5000) as u32
        }
        Field::LeftPercent => {
            config.ui.left_percent =
                (config.ui.left_percent as i64 + direction * 5).clamp(30, 75) as u16
        }
        Field::Duplex => config.radio.duplex = !config.radio.duplex,
        Field::AutoOperator => config.behavior.auto_operator = !config.behavior.auto_operator,
        Field::AutoReplyCq => config.behavior.auto_reply_cq = !config.behavior.auto_reply_cq,
        Field::AutoReplyNewGrid => {
            config.behavior.auto_reply_new_grid = !config.behavior.auto_reply_new_grid
        }
        Field::AutoReplyNewDxcc => {
            config.behavior.auto_reply_new_dxcc = !config.behavior.auto_reply_new_dxcc
        }
        Field::ReplyToWorked => config.behavior.reply_to_worked = !config.behavior.reply_to_worked,
        Field::ShowRx => config.ui.show_rx = !config.ui.show_rx,
        Field::ShowTx => config.ui.show_tx = !config.ui.show_tx,
        Field::ShowEvt => config.ui.show_evt = !config.ui.show_evt,
        Field::HideWorked => config.ui.hide_worked = !config.ui.hide_worked,
        _ => return false,
    }
    true
}

pub fn set_text(config: &mut Config, field: Field, text: &str) -> Result<(), String> {
    let trimmed = text.trim();
    let parse_u32 = |value: &str| {
        value
            .parse::<u32>()
            .map_err(|_| format!("invalid number: {value}"))
    };
    let parse_f32 = |value: &str| {
        value
            .parse::<f32>()
            .map_err(|_| format!("invalid number: {value}"))
    };
    match field {
        Field::Callsign => config.station.callsign = trimmed.to_ascii_uppercase(),
        Field::Grid => config.station.grid = trimmed.to_ascii_uppercase(),
        Field::Host => config.radio.network_host = trimmed.to_string(),
        Field::SoundcardInput => config.audio.soundcard_input = none_if_empty(trimmed),
        Field::SoundcardOutput => config.audio.soundcard_output = none_if_empty(trimmed),
        Field::WorkedCallsPath => config.reporting.worked_calls_path = trimmed.to_string(),
        Field::WorkedGridsPath => config.reporting.worked_grids_path = trimmed.to_string(),
        Field::RunLogDir => config.logging.run_log_dir = trimmed.to_string(),
        Field::AdifLogDir => config.logging.adif_log_dir = trimmed.to_string(),
        Field::ColorNewCall => config.ui.color_new_call = trimmed.to_string(),
        Field::ColorNewGrid => config.ui.color_new_grid = trimmed.to_string(),
        Field::ColorNewDxcc => config.ui.color_new_dxcc = trimmed.to_string(),
        Field::ColorWorking => config.ui.color_working = trimmed.to_string(),
        Field::ColorWorked => config.ui.color_worked = trimmed.to_string(),
        Field::IaruRegion => {
            config.station.iaru_region =
                trimmed.parse().map_err(|_| "invalid region".to_string())?
        }
        Field::Port => {
            config.radio.network_port = trimmed.parse().map_err(|_| "invalid port".to_string())?
        }
        Field::PollIntervalMs => {
            config.radio.poll_interval_ms =
                trimmed.parse().map_err(|_| "invalid number".to_string())?
        }
        Field::ReconnectDelayMs => {
            config.radio.reconnect_delay_ms =
                trimmed.parse().map_err(|_| "invalid number".to_string())?
        }
        Field::DialMhz => {
            config.frequency.dial_mhz = trimmed
                .parse()
                .map_err(|_| "invalid frequency".to_string())?
        }
        Field::LowFreqHz => config.decode.low_freq_hz = parse_f32(trimmed)?,
        Field::HighFreqHz => config.decode.high_freq_hz = parse_f32(trimmed)?,
        Field::SampleRate => {
            config.tx.sample_rate = trimmed.parse().map_err(|_| "invalid rate".to_string())?
        }
        Field::TxOffsetHz => config.tx.tx_offset_hz = parse_f32(trimmed)?,
        Field::Amplitude => {
            config.tx.amplitude = trimmed
                .parse()
                .map_err(|_| "invalid amplitude".to_string())?
        }
        Field::CqSlot => {
            config.behavior.cq_slot = trimmed.parse().map_err(|_| "invalid slot".to_string())?
        }
        Field::MaxRetries => config.behavior.max_retries = parse_u32(trimmed)?,
        Field::IdleBeforeCq => config.behavior.idle_slots_before_cq = parse_u32(trimmed)?,
        Field::AutoCqAttempts => config.behavior.auto_cq_attempts = parse_u32(trimmed)?,
        Field::MinScore => config.auto_reply.min_score = parse_f32(trimmed)?,
        Field::RuleWeight(index) => {
            if let Some(rule) = config.auto_reply.rules.get_mut(index) {
                rule.weight = parse_f32(trimmed)?;
            }
        }
        Field::RunKeepDays => config.logging.run_keep_days = parse_u32(trimmed)?,
        Field::RunMemLines => {
            config.logging.run_memory_lines =
                trimmed.parse().map_err(|_| "invalid number".to_string())?
        }
        Field::AdifKeepDays => config.logging.adif_keep_days = parse_u32(trimmed)?,
        Field::RefreshMs => config.ui.refresh_ms = parse_u32(trimmed)?,
        Field::LeftPercent => {
            config.ui.left_percent = trimmed.parse().map_err(|_| "invalid percent".to_string())?
        }
        _ => return Err("use arrow keys to change this field".into()),
    }
    Ok(())
}

fn none_if_empty(trimmed: &str) -> Option<String> {
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn draw(frame: &mut Frame, area: Rect, state: &mut UiState, _ui_config: &UiConfig) {
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(18), Constraint::Min(40)])
        .split(area);
    draw_categories(frame, columns[0], state);
    draw_fields(frame, columns[1], state);
}

fn draw_categories(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let block = panel("SECTIONS", Color::Cyan);
    let inner = block.inner(area);
    let start = state
        .settings
        .category
        .saturating_sub((inner.height as usize).saturating_sub(1) / 2);
    state.hit_rects.settings_categories = inner;
    state.hit_rects.settings_categories_start = start;
    let lines: Vec<Line> = CATEGORIES
        .iter()
        .enumerate()
        .skip(start)
        .take(inner.height as usize)
        .map(|(index, name)| {
            if index == state.settings.category {
                Line::from(Span::styled(
                    format!(" > {}", name),
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(format!("   {}", name))
            }
        })
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_fields(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let title = format!(
        "{}  (dirty: {})",
        CATEGORIES[state.settings.category], state.settings.dirty
    );
    let block = panel(&title, Color::Yellow);
    let inner = block.inner(area);
    let fields = state.settings.fields();
    let visible = inner.height as usize;
    let start = state.settings.field.saturating_sub(visible / 2);
    state.hit_rects.settings_fields = inner;
    state.hit_rects.settings_fields_start = start;
    let lines: Vec<Line> = fields
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
        .map(|(index, field)| {
            let selected = index == state.settings.field;
            let shown = match (&state.settings.editing, selected) {
                (Some(buffer), true) => format!("{}_", buffer),
                _ => value(&state.settings.config, *field),
            };
            let text = format!(" {:<24} {}", label(*field), shown);
            if selected {
                Line::from(Span::styled(
                    text,
                    Style::default().fg(Color::Black).bg(Color::Yellow),
                ))
            } else {
                Line::from(text)
            }
        })
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Handles a left click on the settings screen.
pub fn handle_mouse(state: &mut UiState, column: u16, row: u16) {
    let hits = state.hit_rects;
    if hits.settings_categories.width > 0
        && column >= hits.settings_categories.x
        && column < hits.settings_categories.x + hits.settings_categories.width
        && row >= hits.settings_categories.y
        && row < hits.settings_categories.y + hits.settings_categories.height
    {
        let clicked = hits.settings_categories_start + (row - hits.settings_categories.y) as usize;
        state.settings.select_category_index(clicked);
        return;
    }
    if hits.settings_fields.width > 0
        && column >= hits.settings_fields.x
        && column < hits.settings_fields.x + hits.settings_fields.width
        && row >= hits.settings_fields.y
        && row < hits.settings_fields.y + hits.settings_fields.height
    {
        let clicked = hits.settings_fields_start + (row - hits.settings_fields.y) as usize;
        state.settings.select_field_index(clicked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn adjust_cycles_radio_mode_and_ptt() {
        let mut config = Config::default();
        assert_eq!(config.radio.ptt_method, "CAT");
        assert!(adjust(&mut config, Field::PttMethod, 1));
        assert_eq!(config.radio.ptt_method, "VOX");
        let before = config.radio.mode.clone();
        assert!(adjust(&mut config, Field::RadioMode, 1));
        assert_ne!(config.radio.mode, before);
    }

    #[test]
    fn set_text_rejects_garbage_and_accepts_valid() {
        let mut config = Config::default();
        assert!(set_text(&mut config, Field::Port, "notaport").is_err());
        assert!(set_text(&mut config, Field::Callsign, "bh8guq").is_ok());
        assert_eq!(config.station.callsign, "BH8GUQ");
    }

    #[test]
    fn rules_are_listed_with_their_weights() {
        let mut config = Config::default();
        assert!(adjust(&mut config, Field::RuleWeight(0), 1));
        assert_eq!(
            value(&config, Field::RuleWeight(0)),
            format!("{:.1}", config.auto_reply.rules[0].weight)
        );
    }
}
