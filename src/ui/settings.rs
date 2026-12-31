//! Settings screen: edit all config sections and save back to config.toml.

use super::{Screen, UiState, panel, t};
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
use std::path::{Path, PathBuf};

pub const CATEGORIES: [&str; 12] = [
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
    "LoTW",
    "UI",
];

#[derive(Clone, Copy, PartialEq)]
pub enum SettingsPane {
    Categories,
    Fields,
}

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
    PrefixEnabled(usize),
    PrefixList(usize),
    PrefixDelta(usize),
    ScriptEnabled,
    ScriptPath,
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
    Language,
    LotwEnabled,
    LotwUsername,
    LotwPassword,
    LotwStationLocation,
    LotwTqslPath,
    LotwAutoUpload,
    LotwAutoDownload,
    AutoCq,
}

pub struct SettingsState {
    pub config: Config,
    path: PathBuf,
    pub pane: SettingsPane,
    pub category: usize,
    pub field: usize,
    pub editing: Option<String>,
}

impl SettingsState {
    pub fn new(config: Config, path: PathBuf) -> Self {
        Self {
            config,
            path,
            pane: SettingsPane::Categories,
            category: 0,
            field: 0,
            editing: None,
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
                Field::AutoCq,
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
                for index in 0..self.config.auto_reply.prefix_rules.len() {
                    fields.push(Field::PrefixEnabled(index));
                    fields.push(Field::PrefixList(index));
                    fields.push(Field::PrefixDelta(index));
                }
                fields.push(Field::ScriptEnabled);
                fields.push(Field::ScriptPath);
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
            10 => vec![
                Field::LotwEnabled,
                Field::LotwUsername,
                Field::LotwPassword,
                Field::LotwStationLocation,
                Field::LotwTqslPath,
                Field::LotwAutoUpload,
                Field::LotwAutoDownload,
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
                Field::Language,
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
                        Ok(()) => persist_settings(
                            &settings.config,
                            &settings.path,
                            &mut state.status_message,
                        ),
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
        KeyCode::Tab | KeyCode::BackTab => {
            settings.pane = match settings.pane {
                SettingsPane::Categories => SettingsPane::Fields,
                SettingsPane::Fields => SettingsPane::Categories,
            };
        }
        KeyCode::Up => match settings.pane {
            SettingsPane::Categories => settings.change_category(-1),
            SettingsPane::Fields => settings.move_field(-1),
        },
        KeyCode::Down => match settings.pane {
            SettingsPane::Categories => settings.change_category(1),
            SettingsPane::Fields => settings.move_field(1),
        },
        KeyCode::Left if settings.pane == SettingsPane::Fields => {
            if let Some(field) = settings.selected_field()
                && adjust(&mut settings.config, field, -1)
            {
                persist_settings(&settings.config, &settings.path, &mut state.status_message);
            }
        }
        KeyCode::Right if settings.pane == SettingsPane::Fields => {
            if let Some(field) = settings.selected_field()
                && adjust(&mut settings.config, field, 1)
            {
                persist_settings(&settings.config, &settings.path, &mut state.status_message);
            }
        }
        KeyCode::Enter if settings.pane == SettingsPane::Fields => {
            if let Some(field) = settings.selected_field() {
                if is_bool(field) {
                    if adjust(&mut settings.config, field, 1) {
                        persist_settings(
                            &settings.config,
                            &settings.path,
                            &mut state.status_message,
                        );
                    }
                } else if field == Field::LotwPassword {
                    settings.editing = Some(settings.config.lotw.password.clone());
                } else {
                    settings.editing = Some(value(&settings.config, field));
                }
            }
        }
        KeyCode::Esc => {
            settings.editing = None;
            state.screen = Screen::Dashboard;
        }
        _ => {}
    }
}

fn persist_settings(config: &Config, path: &Path, status: &mut Option<String>) {
    let file = ConfigFile::new(path);
    match config.validate().and_then(|_| file.save(config)) {
        Ok(()) => *status = Some("saved to config.toml".into()),
        Err(error) => *status = Some(format!("save failed: {error}")),
    }
}

fn is_bool(field: Field) -> bool {
    matches!(
        field,
        Field::Duplex
            | Field::AutoOperator
            | Field::AutoCq
            | Field::AutoReplyCq
            | Field::AutoReplyNewGrid
            | Field::AutoReplyNewDxcc
            | Field::ReplyToWorked
            | Field::RuleEnabled(_)
            | Field::PrefixEnabled(_)
            | Field::ShowRx
            | Field::ShowTx
            | Field::ShowEvt
            | Field::HideWorked
            | Field::ScriptEnabled
            | Field::LotwEnabled
            | Field::LotwAutoUpload
            | Field::LotwAutoDownload
    )
}

fn display_width(text: &str) -> usize {
    text.chars()
        .map(|character| if (character as u32) >= 0x1100 { 2 } else { 1 })
        .sum()
}

pub fn category_label(index: usize, zh: bool) -> &'static str {
    match index {
        0 => t(zh, "Station", "台站"),
        1 => t(zh, "Radio", "电台"),
        2 => t(zh, "Audio", "音频"),
        3 => t(zh, "Frequency", "频率"),
        4 => t(zh, "Decode", "解码"),
        5 => t(zh, "TX", "发射"),
        6 => t(zh, "Behavior", "行为"),
        7 => t(zh, "Auto reply", "自动应答"),
        8 => t(zh, "Reporting", "上报"),
        9 => t(zh, "Logging", "日志"),
        10 => t(zh, "LoTW", "LoTW"),
        _ => t(zh, "UI", "界面"),
    }
}

pub fn label(field: Field, zh: bool) -> String {
    match field {
        Field::Callsign => t(zh, "Callsign", "呼号").into(),
        Field::Grid => t(zh, "Grid", "网格").into(),
        Field::IaruRegion => t(zh, "IARU region", "IARU 区域").into(),
        Field::Rig => t(zh, "Rig back-end", "电台后端").into(),
        Field::Host => t(zh, "rigctld host", "rigctld 地址").into(),
        Field::Port => t(zh, "rigctld port", "rigctld 端口").into(),
        Field::PttMethod => t(zh, "PTT method", "PTT 方式").into(),
        Field::RadioMode => t(zh, "Rig mode", "电台模式").into(),
        Field::SplitOperation => t(zh, "Split operation", "分频方式").into(),
        Field::PollIntervalMs => t(zh, "Poll interval ms", "轮询间隔 ms").into(),
        Field::ReconnectDelayMs => t(zh, "Reconnect delay ms", "重连间隔 ms").into(),
        Field::Duplex => t(zh, "Duplex", "双工").into(),
        Field::Backend => t(zh, "Audio backend", "音频后端").into(),
        Field::SoundcardInput => t(zh, "Input device", "输入设备").into(),
        Field::SoundcardOutput => t(zh, "Output device", "输出设备").into(),
        Field::Protocol => t(zh, "Protocol", "数字模式").into(),
        Field::DialMhz => t(zh, "Dial frequency MHz", "表盘频率 MHz").into(),
        Field::LowFreqHz => t(zh, "Decode low Hz", "解码低端 Hz").into(),
        Field::HighFreqHz => t(zh, "Decode high Hz", "解码高端 Hz").into(),
        Field::SampleRate => t(zh, "TX sample rate", "发射采样率").into(),
        Field::TxOffsetHz => t(zh, "TX offset Hz", "发射偏移 Hz").into(),
        Field::Amplitude => t(zh, "TX amplitude", "发射幅度").into(),
        Field::AutoOperator => t(zh, "Auto operator", "自动操作员").into(),
        Field::AutoCq => t(zh, "Auto CQ", "自动 CQ").into(),
        Field::AutoReplyCq => t(zh, "Reply to CQ", "回复 CQ").into(),
        Field::AutoReplyNewGrid => t(zh, "Reply new grid", "回复新网格").into(),
        Field::AutoReplyNewDxcc => t(zh, "Reply new DXCC", "回复新 DXCC").into(),
        Field::ReplyToWorked => t(zh, "Reply to worked", "回复已通联").into(),
        Field::CqSlot => t(zh, "CQ slot", "CQ 时隙").into(),
        Field::MaxRetries => t(zh, "Max retries", "最大重试").into(),
        Field::IdleBeforeCq => t(zh, "Idle slots before CQ", "空闲时隙后发 CQ").into(),
        Field::AutoCqAttempts => t(zh, "Auto CQ attempts", "自动 CQ 次数").into(),
        Field::MinScore => t(zh, "Min score", "最低得分").into(),
        Field::RuleEnabled(index) => format!(
            "{}[{index}] {}",
            t(zh, "rule", "规则"),
            t(zh, "enabled", "启用")
        ),
        Field::RuleWeight(index) => format!(
            "{}[{index}] {}",
            t(zh, "rule", "规则"),
            t(zh, "weight", "权重")
        ),
        Field::PrefixEnabled(index) => format!(
            "{}[{index}] {}",
            t(zh, "prefix", "前缀"),
            t(zh, "enabled", "启用")
        ),
        Field::PrefixList(index) => format!(
            "{}[{index}] {}",
            t(zh, "prefix", "前缀"),
            t(zh, "list", "前缀列表")
        ),
        Field::PrefixDelta(index) => format!(
            "{}[{index}] {}",
            t(zh, "prefix", "前缀"),
            t(zh, "delta", "加减分")
        ),
        Field::ScriptEnabled => t(zh, "Lua script", "Lua 脚本").into(),
        Field::ScriptPath => t(zh, "Lua script file", "Lua 脚本文件").into(),
        Field::WorkedCallsPath => t(zh, "Worked calls file", "已通联呼号文件").into(),
        Field::WorkedGridsPath => t(zh, "Worked grids file", "已通联网格文件").into(),
        Field::RunLogDir => t(zh, "Run log dir", "运行日志目录").into(),
        Field::RunKeepDays => t(zh, "Run log keep days", "运行日志保留天数").into(),
        Field::RunMemLines => t(zh, "Run log memory lines", "运行日志内存行数").into(),
        Field::AdifLogDir => t(zh, "ADIF dir", "ADIF 目录").into(),
        Field::AdifKeepDays => t(zh, "ADIF keep days", "ADIF 保留天数").into(),
        Field::RefreshMs => t(zh, "Refresh ms", "刷新间隔 ms").into(),
        Field::LeftPercent => t(zh, "RX pane percent", "收信面板宽度 %").into(),
        Field::ShowRx => t(zh, "Show RX", "显示收信").into(),
        Field::ShowTx => t(zh, "Show TX", "显示发信").into(),
        Field::ShowEvt => t(zh, "Show events", "显示事件").into(),
        Field::HideWorked => t(zh, "Hide worked", "隐藏已通联").into(),
        Field::ColorNewCall => t(zh, "Color new call", "新呼号颜色").into(),
        Field::ColorNewGrid => t(zh, "Color new grid", "新网格颜色").into(),
        Field::ColorNewDxcc => t(zh, "Color new DXCC", "新 DXCC 颜色").into(),
        Field::ColorWorking => t(zh, "Color working", "通联中颜色").into(),
        Field::ColorWorked => t(zh, "Color worked", "已通联颜色").into(),
        Field::Language => t(zh, "Language", "语言").into(),
        Field::LotwEnabled => t(zh, "LoTW enabled", "启用 LoTW").into(),
        Field::LotwUsername => t(zh, "LoTW username", "LoTW 用户名").into(),
        Field::LotwPassword => t(zh, "LoTW password", "LoTW 密码").into(),
        Field::LotwStationLocation => t(zh, "TQSL location", "TQSL 站点位置").into(),
        Field::LotwTqslPath => t(zh, "TQSL path", "TQSL 路径").into(),
        Field::LotwAutoUpload => t(zh, "Auto upload", "自动上传").into(),
        Field::LotwAutoDownload => t(zh, "Auto download", "自动下载").into(),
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
        Field::AutoCq => config.behavior.auto_cq.to_string(),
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
        Field::PrefixEnabled(index) => config.auto_reply.prefix_rules[index].enabled.to_string(),
        Field::PrefixList(index) => config.auto_reply.prefix_rules[index].prefixes.join(","),
        Field::PrefixDelta(index) => format!("{:.1}", config.auto_reply.prefix_rules[index].delta),
        Field::ScriptEnabled => config.auto_reply.script_enabled.to_string(),
        Field::ScriptPath => config.auto_reply.script_path.clone(),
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
        Field::Language => config.ui.language.clone(),
        Field::LotwEnabled => config.lotw.enabled.to_string(),
        Field::LotwUsername => config.lotw.username.clone(),
        Field::LotwPassword => "******".to_string(),
        Field::LotwStationLocation => config.lotw.station_location.clone(),
        Field::LotwTqslPath => config.lotw.tqsl_path.clone(),
        Field::LotwAutoUpload => config.lotw.auto_upload.to_string(),
        Field::LotwAutoDownload => config.lotw.auto_download.to_string(),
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
        Field::PrefixEnabled(index) => {
            if let Some(rule) = config.auto_reply.prefix_rules.get_mut(index) {
                rule.enabled = !rule.enabled;
            }
        }
        Field::PrefixDelta(index) => {
            if let Some(rule) = config.auto_reply.prefix_rules.get_mut(index) {
                rule.delta += direction as f32;
            }
        }
        Field::ScriptEnabled => {
            config.auto_reply.script_enabled = !config.auto_reply.script_enabled;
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
        Field::AutoCq => config.behavior.auto_cq = !config.behavior.auto_cq,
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
        Field::Language => config.ui.language = cycle(&config.ui.language, &["en", "zh"]),
        Field::LotwEnabled => config.lotw.enabled = !config.lotw.enabled,
        Field::LotwAutoUpload => config.lotw.auto_upload = !config.lotw.auto_upload,
        Field::LotwAutoDownload => config.lotw.auto_download = !config.lotw.auto_download,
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
        Field::Language => {
            let next = trimmed.to_ascii_lowercase();
            if next != "en" && next != "zh" {
                return Err("language must be en or zh".into());
            }
            config.ui.language = next;
        }
        Field::LotwUsername => config.lotw.username = trimmed.to_string(),
        Field::LotwPassword => config.lotw.password = trimmed.to_string(),
        Field::LotwStationLocation => config.lotw.station_location = trimmed.to_string(),
        Field::LotwTqslPath => config.lotw.tqsl_path = trimmed.to_string(),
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
        Field::PrefixList(index) => {
            if let Some(rule) = config.auto_reply.prefix_rules.get_mut(index) {
                rule.prefixes = trimmed
                    .split(',')
                    .map(|prefix| prefix.trim().to_ascii_uppercase())
                    .filter(|prefix| !prefix.is_empty())
                    .collect();
            }
        }
        Field::PrefixDelta(index) => {
            if let Some(rule) = config.auto_reply.prefix_rules.get_mut(index) {
                rule.delta = parse_f32(trimmed)?;
            }
        }
        Field::ScriptPath => config.auto_reply.script_path = trimmed.to_string(),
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
    let zh = state.settings.config.ui.is_chinese();
    let focused = state.settings.pane == SettingsPane::Categories;
    let title = if focused {
        t(zh, "▶ Sections", "▶ 配置分类")
    } else {
        t(zh, "  Sections", "  配置分类")
    };
    let block = panel(title, if focused { Color::Yellow } else { Color::Cyan });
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
        .map(|(index, _)| {
            let name = category_label(index, zh);
            if index == state.settings.category {
                Line::from(Span::styled(
                    format!(" > {name}"),
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(format!("   {name}"))
            }
        })
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_fields(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let zh = state.settings.config.ui.is_chinese();
    let focused = state.settings.pane == SettingsPane::Fields;
    let title = format!(
        "{} {}",
        if focused { "▶" } else { " " },
        category_label(state.settings.category, zh)
    );
    let block = panel(&title, if focused { Color::Yellow } else { Color::Gray });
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
            let label_text = label(*field, zh);
            let pad = 24usize.saturating_sub(display_width(&label_text));
            let text = format!(" {label_text}{} {}", " ".repeat(pad), shown);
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
        state.settings.pane = SettingsPane::Categories;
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
        state.settings.pane = SettingsPane::Fields;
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
    fn language_defaults_to_en_and_cycles() {
        let mut config = Config::default();
        assert_eq!(value(&config, Field::Language), "en");
        assert!(!config.ui.is_chinese());
        assert!(adjust(&mut config, Field::Language, 1));
        assert_eq!(value(&config, Field::Language), "zh");
        assert!(config.ui.is_chinese());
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
