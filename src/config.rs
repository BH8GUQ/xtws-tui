//! Configuration schema, legacy-key migration and comment-preserving persistence.
//!
//! Sections group settings by purpose; defaults apply when keys are omitted.

use serde::Deserialize;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, value};

pub type ConfigResult<T> = Result<T, Box<dyn Error>>;

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Config {
    #[serde(default)]
    pub station: StationConfig,
    #[serde(default)]
    pub radio: RadioConfig,
    #[serde(default)]
    pub frequency: FrequencyConfig,
    #[serde(default)]
    pub audio: AudioConfig,
    #[serde(default)]
    pub decode: DecodeConfig,
    #[serde(default)]
    pub tx: TxConfig,
    #[serde(default)]
    pub behavior: BehaviorConfig,
    #[serde(default)]
    pub auto_reply: AutoReplyConfig,
    #[serde(default)]
    pub reporting: ReportingConfig,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub lotw: LotwConfig,
    #[serde(default)]
    pub test: TestConfig,
}

#[derive(Deserialize, Debug, Clone)]
pub struct StationConfig {
    #[serde(default, alias = "call")]
    pub callsign: String,
    #[serde(default)]
    pub grid: String,
    #[serde(default = "default_iaru_region")]
    pub iaru_region: u8,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RadioConfig {
    #[serde(default = "default_rig")]
    pub rig: String,
    #[serde(default = "default_network_host")]
    pub network_host: String,
    #[serde(default = "default_network_port")]
    pub network_port: u16,
    #[serde(default = "default_ptt_method")]
    pub ptt_method: String,
    #[serde(default = "default_radio_mode")]
    pub mode: String,
    #[serde(default = "default_split_operation")]
    pub split_operation: String,
    #[serde(default = "default_poll_interval_ms")]
    pub poll_interval_ms: u64,
    #[serde(default = "default_reconnect_delay_ms")]
    pub reconnect_delay_ms: u64,
    #[serde(default)]
    pub duplex: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct FrequencyConfig {
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default = "default_dial_mhz")]
    pub dial_mhz: f64,
    #[serde(default)]
    pub working: Vec<WorkingFrequency>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct WorkingFrequency {
    pub band: String,
    pub mode: String,
    pub dial_mhz: f64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AudioConfig {
    #[serde(default = "default_audio_backend")]
    pub backend: String,
    #[serde(default, alias = "input")]
    pub soundcard_input: Option<String>,
    #[serde(default, alias = "output")]
    pub soundcard_output: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DecodeConfig {
    #[serde(default = "default_low_freq_hz")]
    pub low_freq_hz: f32,
    #[serde(default = "default_high_freq_hz")]
    pub high_freq_hz: f32,
    #[serde(default = "default_decode_priority")]
    pub priority: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct TxConfig {
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_tx_offset_hz")]
    pub tx_offset_hz: f32,
    #[serde(default = "default_tx_amplitude")]
    pub amplitude: i16,
    #[serde(default = "default_tx_power_percent")]
    pub power_percent: u8,
    #[serde(default = "default_ft8_start_delay_seconds")]
    pub ft8_start_delay_seconds: f32,
    #[serde(default = "default_ft4_start_delay_seconds")]
    pub ft4_start_delay_seconds: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct BehaviorConfig {
    #[serde(default)]
    pub auto_operator: bool,
    #[serde(default = "default_true")]
    pub auto_reply_cq: bool,
    #[serde(default = "default_true")]
    pub auto_reply_new_grid: bool,
    #[serde(default = "default_true")]
    pub auto_reply_new_dxcc: bool,
    #[serde(default)]
    pub reply_to_worked: bool,
    #[serde(default)]
    pub auto_cq: bool,
    #[serde(default = "default_cq_slot")]
    pub cq_slot: u8,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_idle_slots_before_cq")]
    pub idle_slots_before_cq: u32,
    #[serde(default = "default_auto_cq_attempts")]
    pub auto_cq_attempts: u32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AutoReplyConfig {
    #[serde(default = "default_min_reply_score")]
    pub min_score: f32,
    #[serde(default = "default_reply_rules")]
    pub rules: Vec<AutoReplyRule>,
    #[serde(default)]
    pub prefix_rules: Vec<PrefixRule>,
    #[serde(default)]
    pub distance_weight_enabled: bool,
    #[serde(default)]
    pub distance_weight_per_1000km: f32,
    #[serde(default)]
    pub script_rules: Vec<ScriptRule>,
    #[serde(default)]
    pub script_enabled: bool,
    #[serde(default)]
    pub script_path: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ScriptRule {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub op: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub delta: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct PrefixRule {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub prefixes: Vec<String>,
    #[serde(default)]
    pub delta: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AutoReplyRule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub weight: f32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ReportingConfig {
    #[serde(default = "default_worked_calls_path")]
    pub worked_calls_path: String,
    #[serde(default = "default_worked_grids_path")]
    pub worked_grids_path: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct LoggingConfig {
    #[serde(default = "default_run_log_dir")]
    pub run_log_dir: String,
    #[serde(default = "default_run_keep_days")]
    pub run_keep_days: u32,
    #[serde(default = "default_run_memory_lines")]
    pub run_memory_lines: usize,
    #[serde(default = "default_adif_log_dir")]
    pub adif_log_dir: String,
    #[serde(default = "default_adif_keep_days")]
    pub adif_keep_days: u32,
}

#[derive(Deserialize, Debug, Clone)]
pub struct UiConfig {
    #[serde(default = "default_ui_refresh_ms")]
    pub refresh_ms: u32,
    #[serde(default = "default_ui_left_percent")]
    pub left_percent: u16,
    #[serde(default = "default_ui_show_rx")]
    pub show_rx: bool,
    #[serde(default = "default_ui_show_tx")]
    pub show_tx: bool,
    #[serde(default = "default_ui_show_evt")]
    pub show_evt: bool,
    #[serde(default = "default_ui_hide_worked")]
    pub hide_worked: bool,
    #[serde(default = "default_ui_color_new_call")]
    pub color_new_call: String,
    #[serde(default = "default_ui_color_new_grid")]
    pub color_new_grid: String,
    #[serde(default = "default_ui_color_new_dxcc")]
    pub color_new_dxcc: String,
    #[serde(default = "default_ui_color_working")]
    pub color_working: String,
    #[serde(default = "default_ui_color_worked")]
    pub color_worked: String,
    #[serde(default = "default_ui_color_rx_to_me")]
    pub color_rx_to_me: String,
    #[serde(default = "default_ui_language")]
    pub language: String,
}

impl UiConfig {
    pub fn is_chinese(&self) -> bool {
        self.language.eq_ignore_ascii_case("zh")
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct LotwConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub station_location: String,
    #[serde(default = "default_lotw_tqsl_path")]
    pub tqsl_path: String,
    #[serde(default)]
    pub auto_upload: bool,
    #[serde(default)]
    pub auto_download: bool,
}

impl Default for LotwConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            username: String::new(),
            password: String::new(),
            station_location: String::new(),
            tqsl_path: default_lotw_tqsl_path(),
            auto_upload: false,
            auto_download: false,
        }
    }
}

fn default_lotw_tqsl_path() -> String {
    "tqsl".into()
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct TestConfig {
    #[serde(default)]
    pub manual_tx: Option<String>,
}

fn default_iaru_region() -> u8 {
    3
}
fn default_rig() -> String {
    "Hamlib NET rigctl".into()
}
fn default_network_host() -> String {
    "127.0.0.1".into()
}
fn default_network_port() -> u16 {
    4532
}
fn default_ptt_method() -> String {
    "CAT".into()
}
fn default_radio_mode() -> String {
    "Data/Pkt".into()
}
fn default_split_operation() -> String {
    "None".into()
}
fn default_poll_interval_ms() -> u64 {
    1_000
}
fn default_reconnect_delay_ms() -> u64 {
    2_000
}
fn default_protocol() -> String {
    "FT8".into()
}
fn default_dial_mhz() -> f64 {
    14.074
}
fn default_audio_backend() -> String {
    "auto".into()
}
fn default_low_freq_hz() -> f32 {
    100.0
}
fn default_high_freq_hz() -> f32 {
    3_000.0
}
fn default_decode_priority() -> String {
    "accuracy".into()
}
fn default_sample_rate() -> u32 {
    12_000
}
fn default_tx_offset_hz() -> f32 {
    1_500.0
}
fn default_tx_power_percent() -> u8 {
    66
}
fn default_tx_amplitude() -> i16 {
    20_000
}
fn default_ft8_start_delay_seconds() -> f32 {
    0.5
}
fn default_ft4_start_delay_seconds() -> f32 {
    0.5
}
fn default_true() -> bool {
    true
}
fn default_cq_slot() -> u8 {
    0
}
fn default_max_retries() -> u32 {
    5
}
fn default_idle_slots_before_cq() -> u32 {
    0
}
fn default_auto_cq_attempts() -> u32 {
    10
}
fn default_min_reply_score() -> f32 {
    1.0
}
fn default_reply_rules() -> Vec<AutoReplyRule> {
    vec![
        AutoReplyRule {
            id: "new_dxcc".into(),
            enabled: true,
            weight: 100.0,
        },
        AutoReplyRule {
            id: "new_grid".into(),
            enabled: true,
            weight: 30.0,
        },
        AutoReplyRule {
            id: "new_call".into(),
            enabled: true,
            weight: 20.0,
        },
        AutoReplyRule {
            id: "worked_before".into(),
            enabled: true,
            weight: -100.0,
        },
        AutoReplyRule {
            id: "positive_snr".into(),
            enabled: true,
            weight: 5.0,
        },
    ]
}
fn default_worked_calls_path() -> String {
    "logs/worked_calls.txt".into()
}
fn default_worked_grids_path() -> String {
    "logs/worked_grids.txt".into()
}
fn default_run_log_dir() -> String {
    "logs/run".into()
}
fn default_run_keep_days() -> u32 {
    30
}
fn default_run_memory_lines() -> usize {
    1_000
}
fn default_adif_log_dir() -> String {
    "logs/qso".into()
}
fn default_adif_keep_days() -> u32 {
    3_650
}
fn default_ui_refresh_ms() -> u32 {
    100
}
fn default_ui_left_percent() -> u16 {
    66
}
fn default_ui_show_rx() -> bool {
    true
}
fn default_ui_show_tx() -> bool {
    true
}
fn default_ui_show_evt() -> bool {
    false
}
fn default_ui_hide_worked() -> bool {
    false
}
fn default_ui_color_new_call() -> String {
    "green".into()
}
fn default_ui_color_new_grid() -> String {
    "purple".into()
}
fn default_ui_color_new_dxcc() -> String {
    "red".into()
}
fn default_ui_color_working() -> String {
    "orange".into()
}
fn default_ui_color_worked() -> String {
    "gray".into()
}
fn default_ui_color_rx_to_me() -> String {
    "darkgray".into()
}
fn default_ui_language() -> String {
    "en".into()
}

impl Default for StationConfig {
    fn default() -> Self {
        Self {
            callsign: String::new(),
            grid: String::new(),
            iaru_region: default_iaru_region(),
        }
    }
}
impl Default for RadioConfig {
    fn default() -> Self {
        Self {
            rig: default_rig(),
            network_host: default_network_host(),
            network_port: default_network_port(),
            ptt_method: default_ptt_method(),
            mode: default_radio_mode(),
            split_operation: default_split_operation(),
            poll_interval_ms: default_poll_interval_ms(),
            reconnect_delay_ms: default_reconnect_delay_ms(),
            duplex: false,
        }
    }
}
impl Default for FrequencyConfig {
    fn default() -> Self {
        Self {
            protocol: default_protocol(),
            dial_mhz: default_dial_mhz(),
            working: Vec::new(),
        }
    }
}
impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            backend: default_audio_backend(),
            soundcard_input: None,
            soundcard_output: None,
        }
    }
}
impl Default for DecodeConfig {
    fn default() -> Self {
        Self {
            low_freq_hz: default_low_freq_hz(),
            high_freq_hz: default_high_freq_hz(),
            priority: default_decode_priority(),
        }
    }
}
impl Default for TxConfig {
    fn default() -> Self {
        Self {
            sample_rate: default_sample_rate(),
            tx_offset_hz: default_tx_offset_hz(),
            amplitude: default_tx_amplitude(),
            power_percent: default_tx_power_percent(),
            ft8_start_delay_seconds: default_ft8_start_delay_seconds(),
            ft4_start_delay_seconds: default_ft4_start_delay_seconds(),
        }
    }
}
impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            auto_operator: false,
            auto_reply_cq: true,
            auto_reply_new_grid: true,
            auto_reply_new_dxcc: true,
            reply_to_worked: false,
            auto_cq: false,
            cq_slot: default_cq_slot(),
            max_retries: default_max_retries(),
            idle_slots_before_cq: default_idle_slots_before_cq(),
            auto_cq_attempts: default_auto_cq_attempts(),
        }
    }
}
impl Default for AutoReplyConfig {
    fn default() -> Self {
        Self {
            min_score: default_min_reply_score(),
            rules: default_reply_rules(),
            prefix_rules: Vec::new(),
            distance_weight_enabled: false,
            distance_weight_per_1000km: 0.0,
            script_rules: Vec::new(),
            script_enabled: false,
            script_path: String::new(),
        }
    }
}
impl Default for ReportingConfig {
    fn default() -> Self {
        Self {
            worked_calls_path: default_worked_calls_path(),
            worked_grids_path: default_worked_grids_path(),
        }
    }
}
impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            run_log_dir: default_run_log_dir(),
            run_keep_days: default_run_keep_days(),
            run_memory_lines: default_run_memory_lines(),
            adif_log_dir: default_adif_log_dir(),
            adif_keep_days: default_adif_keep_days(),
        }
    }
}
impl Default for UiConfig {
    fn default() -> Self {
        Self {
            refresh_ms: default_ui_refresh_ms(),
            left_percent: default_ui_left_percent(),
            show_rx: default_ui_show_rx(),
            show_tx: default_ui_show_tx(),
            show_evt: default_ui_show_evt(),
            hide_worked: default_ui_hide_worked(),
            color_new_call: default_ui_color_new_call(),
            color_new_grid: default_ui_color_new_grid(),
            color_new_dxcc: default_ui_color_new_dxcc(),
            color_working: default_ui_color_working(),
            color_worked: default_ui_color_worked(),
            color_rx_to_me: default_ui_color_rx_to_me(),
            language: default_ui_language(),
        }
    }
}

const VALID_COLORS: [&str; 19] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "gray",
    "darkgray",
    "lightred",
    "lightgreen",
    "lightyellow",
    "lightblue",
    "lightmagenta",
    "lightcyan",
    "white",
    "reset",
    "orange",
    "purple",
];

impl Config {
    /// Parses a TOML document; old section names are upgraded in memory.
    pub fn from_toml_str(text: &str) -> ConfigResult<Self> {
        let raw: toml::Value = toml::from_str(text)?;
        let upgraded = upgrade_legacy_layout(raw)?;
        let config: Config = upgraded.try_into()?;
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> ConfigResult<Self> {
        let text = fs::read_to_string(path)?;
        Self::from_toml_str(&text)
    }

    pub fn validate(&self) -> ConfigResult<()> {
        validate_station(&self.station)?;
        validate_radio(&self.radio)?;
        validate_frequency(&self.frequency)?;
        validate_audio(&self.audio)?;
        validate_decode(&self.decode)?;
        validate_tx(&self.tx, &self.frequency.protocol)?;
        validate_behavior(&self.behavior)?;
        validate_auto_reply(&self.auto_reply)?;
        validate_paths(&self.reporting, &self.logging)?;
        validate_ui(&self.ui)?;
        validate_test(&self.test)?;
        Ok(())
    }
}

fn validate_station(station: &StationConfig) -> ConfigResult<()> {
    if station.callsign.trim().is_empty() {
        return Err("station.callsign must not be empty".into());
    }
    if station.grid.trim().is_empty() {
        return Err("station.grid must not be empty".into());
    }
    if !(1..=3).contains(&station.iaru_region) {
        return Err("station.iaru_region must be 1, 2 or 3".into());
    }
    Ok(())
}

fn validate_radio(radio: &RadioConfig) -> ConfigResult<()> {
    if radio.rig.trim().is_empty() {
        return Err("radio.rig must not be empty".into());
    }
    if radio.network_host.trim().is_empty() {
        return Err("radio.network_host must not be empty".into());
    }
    if radio.network_port == 0 {
        return Err("radio.network_port must be > 0".into());
    }
    if !matches!(radio.ptt_method.as_str(), "CAT" | "VOX") {
        return Err("radio.ptt_method must be CAT or VOX".into());
    }
    if radio.poll_interval_ms == 0 {
        return Err("radio.poll_interval_ms must be > 0".into());
    }
    Ok(())
}

fn validate_frequency(frequency: &FrequencyConfig) -> ConfigResult<()> {
    let protocol = frequency.protocol.to_ascii_uppercase();
    if !matches!(protocol.as_str(), "FT8" | "FT4") {
        return Err("frequency.protocol must be FT8 or FT4".into());
    }
    if frequency.dial_mhz <= 0.0 {
        return Err("frequency.dial_mhz must be > 0".into());
    }
    for entry in &frequency.working {
        if entry.band.trim().is_empty() || entry.dial_mhz <= 0.0 {
            return Err("frequency.working entries need band and positive dial_mhz".into());
        }
    }
    Ok(())
}

fn validate_audio(audio: &AudioConfig) -> ConfigResult<()> {
    let backend = audio.backend.to_ascii_lowercase();
    if !matches!(backend.as_str(), "auto" | "pulse" | "pulseaudio" | "alsa") {
        return Err("audio.backend must be one of auto, pulse, alsa".into());
    }
    if matches!(audio.soundcard_input.as_deref(), Some("")) {
        return Err("audio.soundcard_input must not be empty when set".into());
    }
    if matches!(audio.soundcard_output.as_deref(), Some("")) {
        return Err("audio.soundcard_output must not be empty when set".into());
    }
    Ok(())
}

fn validate_decode(decode: &DecodeConfig) -> ConfigResult<()> {
    if decode.low_freq_hz < 0.0 || decode.high_freq_hz <= decode.low_freq_hz {
        return Err("decode requires 0 <= low_freq_hz < high_freq_hz".into());
    }
    if !matches!(decode.priority.as_str(), "speed" | "balanced" | "accuracy") {
        return Err("decode.priority must be 'speed', 'balanced' or 'accuracy'".into());
    }
    Ok(())
}

fn validate_tx(tx: &TxConfig, protocol: &str) -> ConfigResult<()> {
    if tx.sample_rate == 0 || tx.tx_offset_hz <= 0.0 || tx.amplitude <= 0 {
        return Err("tx sample_rate, tx_offset_hz and amplitude must be positive".into());
    }
    if tx.power_percent > 100 {
        return Err("tx.power_percent must be 0..100".into());
    }
    let slot_seconds = if protocol.eq_ignore_ascii_case("FT4") {
        7.5
    } else {
        15.0
    };
    let start_delay = if protocol.eq_ignore_ascii_case("FT4") {
        tx.ft4_start_delay_seconds
    } else {
        tx.ft8_start_delay_seconds
    };
    if start_delay < 0.0 || f64::from(start_delay) >= slot_seconds {
        return Err("tx start delay must fall inside one slot".into());
    }
    Ok(())
}

fn validate_behavior(behavior: &BehaviorConfig) -> ConfigResult<()> {
    if behavior.cq_slot > 1 {
        return Err("behavior.cq_slot must be 0 or 1".into());
    }
    if behavior.max_retries == 0 {
        return Err("behavior.max_retries must be > 0".into());
    }
    if behavior.auto_cq_attempts == 0 {
        return Err("behavior.auto_cq_attempts must be > 0".into());
    }
    Ok(())
}

fn validate_auto_reply(auto_reply: &AutoReplyConfig) -> ConfigResult<()> {
    for rule in &auto_reply.rules {
        if rule.id.trim().is_empty() {
            return Err("auto_reply rule id must not be empty".into());
        }
    }
    Ok(())
}

fn validate_paths(reporting: &ReportingConfig, logging: &LoggingConfig) -> ConfigResult<()> {
    if reporting.worked_calls_path.is_empty() || reporting.worked_grids_path.is_empty() {
        return Err("reporting paths must not be empty".into());
    }
    if logging.run_log_dir.is_empty() || logging.adif_log_dir.is_empty() {
        return Err("logging dirs must not be empty".into());
    }
    if logging.run_keep_days == 0 || logging.adif_keep_days == 0 || logging.run_memory_lines == 0 {
        return Err("logging keep days and run_memory_lines must be > 0".into());
    }
    Ok(())
}

fn valid_color(value: &str) -> bool {
    let value = value.trim();
    if VALID_COLORS.contains(&value.to_ascii_lowercase().as_str()) {
        return true;
    }
    let hex = value.strip_prefix('#').unwrap_or(value);
    hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_ui(ui: &UiConfig) -> ConfigResult<()> {
    if ui.refresh_ms == 0 || !(52..=80).contains(&ui.left_percent) {
        return Err("ui.refresh_ms must be > 0 and left_percent in 52..80".into());
    }
    if !matches!(ui.language.as_str(), "en" | "zh") {
        return Err(format!("ui.language must be 'en' or 'zh', got {}", ui.language).into());
    }
    for color in [
        &ui.color_new_call,
        &ui.color_new_grid,
        &ui.color_new_dxcc,
        &ui.color_working,
        &ui.color_worked,
        &ui.color_rx_to_me,
    ] {
        if !valid_color(color) {
            return Err(format!("invalid color name: {color}").into());
        }
    }
    Ok(())
}

fn validate_test(test: &TestConfig) -> ConfigResult<()> {
    if let Some(ref manual) = test.manual_tx {
        let parts: Vec<&str> = manual.split_whitespace().collect();
        if parts.len() != 3 || parts[0] != "CQ" {
            return Err("test.manual_tx must be 'CQ CALL GRID'".into());
        }
    }
    Ok(())
}

/// Moves legacy sections (`[user]`, `[device]`, `[build]`, `[qso]`, `[log]`) into the current sections.
fn upgrade_legacy_layout(mut root: toml::Value) -> ConfigResult<toml::Value> {
    let legacy = root.get("user").is_some()
        || root.get("device").is_some()
        || root.get("build").is_some()
        || root.get("qso").is_some();
    if !legacy {
        return Ok(root);
    }
    let take = |root: &mut toml::Value, path: &[&str]| -> Option<toml::Value> {
        let mut cursor = root.as_table_mut()?;
        let (last, parents) = path.split_last()?;
        for key in parents {
            cursor = cursor.get_mut(*key)?.as_table_mut()?;
        }
        cursor.remove(*last)
    };
    let mut station = toml::map::Map::new();
    if let Some(v) = take(&mut root, &["user", "call"]) {
        station.insert("callsign".into(), v);
    }
    if let Some(v) = take(&mut root, &["user", "grid"]) {
        station.insert("grid".into(), v);
    }
    let dial = take(&mut root, &["user", "freq_mhz"]);
    let mut frequency = toml::map::Map::new();
    if let Some(v) = dial {
        frequency.insert("dial_mhz".into(), v);
    }
    if let Some(v) = take(&mut root, &["device", "radio", "protocol"]) {
        frequency.insert("protocol".into(), v);
    }
    let mut radio = toml::map::Map::new();
    if let Some(v) = take(&mut root, &["device", "radio", "duplex"]) {
        radio.insert("duplex".into(), v);
    }
    let mut audio = toml::map::Map::new();
    for key in ["backend", "input", "output"] {
        if let Some(v) = take(&mut root, &["device", "audio", key]) {
            let new_key = match key {
                "input" => "soundcard_input",
                "output" => "soundcard_output",
                k => k,
            };
            audio.insert(new_key.into(), v);
        }
    }
    let mut tx = toml::map::Map::new();
    for key in ["sample_rate", "tx_freq", "tx_amp", "start_offset"] {
        if let Some(v) = take(&mut root, &["build", "ft8", key]) {
            let new_key = match key {
                "tx_freq" => "tx_offset_hz",
                "tx_amp" => "amplitude",
                "start_offset" => "ft8_start_delay_seconds",
                k => k,
            };
            tx.insert(new_key.into(), v);
        }
    }
    let mut decode = toml::map::Map::new();
    if let Some(v) = take(&mut root, &["decode", "ft8", "freq_min"]) {
        decode.insert("low_freq_hz".into(), v);
    }
    if let Some(v) = take(&mut root, &["decode", "ft8", "freq_max"]) {
        decode.insert("high_freq_hz".into(), v);
    }
    let mut behavior = toml::map::Map::new();
    for (old, new) in [
        ("auto_reply_cq", "auto_reply_cq"),
        ("auto_reply_new_grid", "auto_reply_new_grid"),
        ("auto_reply_new_dxcc", "auto_reply_new_dxcc"),
        ("reply_b4", "reply_to_worked"),
        ("cq_slot", "cq_slot"),
        ("max_retries", "max_retries"),
        ("idle_slots_before_cq", "idle_slots_before_cq"),
        ("auto_cq_attempts", "auto_cq_attempts"),
        ("cq_max_retries", "auto_cq_attempts"),
    ] {
        if let Some(v) = take(&mut root, &["qso", old]) {
            behavior.insert(new.into(), v);
        }
    }
    let mut reporting = toml::map::Map::new();
    if let Some(v) = take(&mut root, &["log", "worked", "calls_path"]) {
        reporting.insert("worked_calls_path".into(), v);
    }
    if let Some(v) = take(&mut root, &["log", "worked", "grids_path"]) {
        reporting.insert("worked_grids_path".into(), v);
    }
    let mut logging = toml::map::Map::new();
    if let Some(v) = take(&mut root, &["log", "run", "dir"]) {
        logging.insert("run_log_dir".into(), v);
    }
    if let Some(v) = take(&mut root, &["log", "run", "keep_days"]) {
        logging.insert("run_keep_days".into(), v);
    }
    if let Some(v) = take(&mut root, &["log", "run", "mem_lines"]) {
        logging.insert("run_memory_lines".into(), v);
    }
    if let Some(v) = take(&mut root, &["log", "qso", "dir"]) {
        logging.insert("adif_log_dir".into(), v);
    }
    if let Some(v) = take(&mut root, &["log", "qso", "keep_days"]) {
        logging.insert("adif_keep_days".into(), v);
    }
    let table = root.as_table_mut().ok_or("config root must be a table")?;
    for (name, map) in [
        ("station", station),
        ("radio", radio),
        ("frequency", frequency),
        ("audio", audio),
        ("decode", decode),
        ("tx", tx),
        ("behavior", behavior),
        ("reporting", reporting),
        ("logging", logging),
    ] {
        if map.is_empty() {
            continue;
        }
        match table.get_mut(name) {
            Some(toml::Value::Table(existing)) => {
                for (key, value) in map {
                    existing.entry(key).or_insert(value);
                }
            }
            _ => {
                table.insert(name.into(), toml::Value::Table(map));
            }
        }
    }
    for legacy_section in ["user", "device", "build", "qso", "log"] {
        table.remove(legacy_section);
    }
    Ok(root)
}

/// Reads and writes `config.toml` while keeping comments and keys the editor did
/// not touch intact (`toml_edit` instead of re-serialising the whole struct).
pub struct ConfigFile {
    path: PathBuf,
}

impl ConfigFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> ConfigResult<Config> {
        Config::load(&self.path)
    }

    pub fn save(&self, config: &Config) -> ConfigResult<()> {
        let mut document = if self.path.exists() {
            let existing = fs::read_to_string(&self.path)?;
            existing.parse::<DocumentMut>().map_err(|error| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("parse existing config: {error}"),
                )
            })?
        } else {
            DocumentMut::new()
        };
        write_station(&mut document, &config.station);
        write_radio(&mut document, &config.radio);
        write_frequency(&mut document, &config.frequency);
        write_audio(&mut document, &config.audio);
        write_decode(&mut document, &config.decode);
        write_tx(&mut document, &config.tx);
        write_behavior(&mut document, &config.behavior);
        write_auto_reply(&mut document, &config.auto_reply);
        write_reporting(&mut document, &config.reporting);
        write_logging(&mut document, &config.logging);
        write_ui(&mut document, &config.ui);
        write_lotw(&mut document, &config.lotw);
        write_test(&mut document, &config.test);
        let rendered = document.to_string();
        let temp_path = sibling_temp_path(&self.path);
        fs::write(&temp_path, rendered)?;
        if let Err(error) = fs::rename(&temp_path, &self.path) {
            let _ = fs::remove_file(&temp_path);
            return Err(error.into());
        }
        Ok(())
    }
}

fn sibling_temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!(".{}.{}.tmp", name, std::process::id()))
}

fn section<'a>(document: &'a mut DocumentMut, name: &str) -> &'a mut Table {
    if !document.contains_key(name) {
        document[name] = Item::Table(Table::new());
    }
    if !document[name].is_table() {
        document[name] = Item::Table(Table::new());
    }
    document[name]
        .as_table_mut()
        .expect("table was just ensured")
}

fn set_str(table: &mut Table, key: &str, text: &str) {
    table[key] = value(text);
}
fn set_bool(table: &mut Table, key: &str, flag: bool) {
    table[key] = value(flag);
}
fn set_int(table: &mut Table, key: &str, number: i64) {
    table[key] = value(number);
}
fn set_float(table: &mut Table, key: &str, number: f64) {
    table[key] = value(number);
}

fn write_station(document: &mut DocumentMut, station: &StationConfig) {
    let table = section(document, "station");
    table.remove("call");
    set_str(table, "callsign", &station.callsign);
    set_str(table, "grid", &station.grid);
    set_int(table, "iaru_region", i64::from(station.iaru_region));
}

fn write_radio(document: &mut DocumentMut, radio: &RadioConfig) {
    let table = section(document, "radio");
    set_str(table, "rig", &radio.rig);
    set_str(table, "network_host", &radio.network_host);
    set_int(table, "network_port", i64::from(radio.network_port));
    set_str(table, "ptt_method", &radio.ptt_method);
    set_str(table, "mode", &radio.mode);
    set_str(table, "split_operation", &radio.split_operation);
    set_int(table, "poll_interval_ms", radio.poll_interval_ms as i64);
    set_int(table, "reconnect_delay_ms", radio.reconnect_delay_ms as i64);
    set_bool(table, "duplex", radio.duplex);
}

fn write_frequency(document: &mut DocumentMut, frequency: &FrequencyConfig) {
    let table = section(document, "frequency");
    set_str(table, "protocol", &frequency.protocol);
    set_float(table, "dial_mhz", frequency.dial_mhz);
    let mut array = toml_edit::ArrayOfTables::new();
    for entry in &frequency.working {
        let mut item = Table::new();
        item["band"] = value(entry.band.as_str());
        item["mode"] = value(entry.mode.as_str());
        item["dial_mhz"] = value(entry.dial_mhz);
        array.push(item);
    }
    if frequency.working.is_empty() {
        table.remove("working");
    } else {
        table["working"] = Item::ArrayOfTables(array);
    }
}

fn write_audio(document: &mut DocumentMut, audio: &AudioConfig) {
    let table = section(document, "audio");
    table.remove("input");
    table.remove("output");
    set_str(table, "backend", &audio.backend);
    match &audio.soundcard_input {
        Some(v) => set_str(table, "soundcard_input", v),
        None => {
            table.remove("soundcard_input");
        }
    }
    match &audio.soundcard_output {
        Some(v) => set_str(table, "soundcard_output", v),
        None => {
            table.remove("soundcard_output");
        }
    }
}

fn write_decode(document: &mut DocumentMut, decode: &DecodeConfig) {
    let table = section(document, "decode");
    set_float(table, "low_freq_hz", f64::from(decode.low_freq_hz));
    set_float(table, "high_freq_hz", f64::from(decode.high_freq_hz));
    set_str(table, "priority", &decode.priority);
}

fn write_tx(document: &mut DocumentMut, tx: &TxConfig) {
    let table = section(document, "tx");
    set_int(table, "sample_rate", i64::from(tx.sample_rate));
    set_float(table, "tx_offset_hz", f64::from(tx.tx_offset_hz));
    set_int(table, "amplitude", i64::from(tx.amplitude));
    set_int(table, "power_percent", i64::from(tx.power_percent));
    set_float(
        table,
        "ft8_start_delay_seconds",
        f64::from(tx.ft8_start_delay_seconds),
    );
    set_float(
        table,
        "ft4_start_delay_seconds",
        f64::from(tx.ft4_start_delay_seconds),
    );
}

fn write_behavior(document: &mut DocumentMut, behavior: &BehaviorConfig) {
    let table = section(document, "behavior");
    set_bool(table, "auto_operator", behavior.auto_operator);
    set_bool(table, "auto_cq", behavior.auto_cq);
    set_bool(table, "auto_reply_cq", behavior.auto_reply_cq);
    set_bool(table, "auto_reply_new_grid", behavior.auto_reply_new_grid);
    set_bool(table, "auto_reply_new_dxcc", behavior.auto_reply_new_dxcc);
    set_bool(table, "reply_to_worked", behavior.reply_to_worked);
    set_int(table, "cq_slot", i64::from(behavior.cq_slot));
    set_int(table, "max_retries", i64::from(behavior.max_retries));
    set_int(
        table,
        "idle_slots_before_cq",
        i64::from(behavior.idle_slots_before_cq),
    );
    set_int(
        table,
        "auto_cq_attempts",
        i64::from(behavior.auto_cq_attempts),
    );
}

fn write_auto_reply(document: &mut DocumentMut, auto_reply: &AutoReplyConfig) {
    let table = section(document, "auto_reply");
    set_float(table, "min_score", f64::from(auto_reply.min_score));
    let mut array = toml_edit::ArrayOfTables::new();
    for rule in &auto_reply.rules {
        let mut item = Table::new();
        item["id"] = value(rule.id.as_str());
        item["enabled"] = value(rule.enabled);
        item["weight"] = value(f64::from(rule.weight));
        array.push(item);
    }
    if auto_reply.rules.is_empty() {
        table["rules"] = value(toml_edit::Array::new());
    } else {
        table["rules"] = Item::ArrayOfTables(array);
    }
    let mut prefix_array = toml_edit::ArrayOfTables::new();
    for rule in &auto_reply.prefix_rules {
        let mut item = Table::new();
        item["enabled"] = value(rule.enabled);
        let mut prefixes = toml_edit::Array::new();
        for prefix in &rule.prefixes {
            prefixes.push(prefix.as_str());
        }
        item["prefixes"] = value(prefixes);
        item["delta"] = value(f64::from(rule.delta));
        prefix_array.push(item);
    }
    if auto_reply.prefix_rules.is_empty() {
        table["prefix_rules"] = value(toml_edit::Array::new());
    } else {
        table["prefix_rules"] = Item::ArrayOfTables(prefix_array);
    }
    set_bool(
        table,
        "distance_weight_enabled",
        auto_reply.distance_weight_enabled,
    );
    set_float(
        table,
        "distance_weight_per_1000km",
        f64::from(auto_reply.distance_weight_per_1000km),
    );
    let mut script_array = toml_edit::ArrayOfTables::new();
    for rule in &auto_reply.script_rules {
        let mut item = Table::new();
        item["enabled"] = value(rule.enabled);
        item["field"] = value(rule.field.as_str());
        item["op"] = value(rule.op.as_str());
        item["value"] = value(rule.value.as_str());
        item["delta"] = value(f64::from(rule.delta));
        script_array.push(item);
    }
    if auto_reply.script_rules.is_empty() {
        table["script_rules"] = value(toml_edit::Array::new());
    } else {
        table["script_rules"] = Item::ArrayOfTables(script_array);
    }
    set_bool(table, "script_enabled", auto_reply.script_enabled);
    set_str(table, "script_path", &auto_reply.script_path);
}

fn write_reporting(document: &mut DocumentMut, reporting: &ReportingConfig) {
    let table = section(document, "reporting");
    set_str(table, "worked_calls_path", &reporting.worked_calls_path);
    set_str(table, "worked_grids_path", &reporting.worked_grids_path);
}

fn write_logging(document: &mut DocumentMut, logging: &LoggingConfig) {
    let table = section(document, "logging");
    set_str(table, "run_log_dir", &logging.run_log_dir);
    set_int(table, "run_keep_days", i64::from(logging.run_keep_days));
    set_int(table, "run_memory_lines", logging.run_memory_lines as i64);
    set_str(table, "adif_log_dir", &logging.adif_log_dir);
    set_int(table, "adif_keep_days", i64::from(logging.adif_keep_days));
}

fn write_ui(document: &mut DocumentMut, ui: &UiConfig) {
    let table = section(document, "ui");
    set_int(table, "refresh_ms", i64::from(ui.refresh_ms));
    set_int(table, "left_percent", i64::from(ui.left_percent));
    set_bool(table, "show_rx", ui.show_rx);
    set_bool(table, "show_tx", ui.show_tx);
    set_bool(table, "show_evt", ui.show_evt);
    set_bool(table, "hide_worked", ui.hide_worked);
    set_str(table, "color_new_call", &ui.color_new_call);
    set_str(table, "color_new_grid", &ui.color_new_grid);
    set_str(table, "color_new_dxcc", &ui.color_new_dxcc);
    set_str(table, "color_working", &ui.color_working);
    set_str(table, "color_worked", &ui.color_worked);
    set_str(table, "color_rx_to_me", &ui.color_rx_to_me);
    set_str(table, "language", &ui.language);
}

fn write_lotw(document: &mut DocumentMut, lotw: &LotwConfig) {
    let table = section(document, "lotw");
    set_bool(table, "enabled", lotw.enabled);
    set_str(table, "username", &lotw.username);
    set_str(table, "password", &lotw.password);
    set_str(table, "station_location", &lotw.station_location);
    set_str(table, "tqsl_path", &lotw.tqsl_path);
    set_bool(table, "auto_upload", lotw.auto_upload);
    set_bool(table, "auto_download", lotw.auto_download);
}

fn write_test(document: &mut DocumentMut, test: &TestConfig) {
    let table = section(document, "test");
    match &test.manual_tx {
        Some(v) => set_str(table, "manual_tx", v),
        None => {
            table.remove("manual_tx");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
[station]
callsign = "BH8GUQ"
grid = "OM89"
"#;

    #[test]
    fn defaults_fill_missing_sections() {
        let cfg = Config::from_toml_str(MINIMAL).expect("minimal config parses");
        assert_eq!(cfg.station.callsign, "BH8GUQ");
        assert_eq!(cfg.radio.network_port, 4532);
        assert_eq!(cfg.radio.rig, "Hamlib NET rigctl");
        assert_eq!(cfg.frequency.protocol, "FT8");
        assert_eq!(cfg.audio.backend, "auto");
        assert_eq!(cfg.logging.run_memory_lines, 1000);
    }

    #[test]
    fn legacy_layout_is_upgraded() {
        let legacy = r#"
[user]
call = "BH8GUQ"
grid = "OM89"
freq_mhz = 21.074

[device.radio]
protocol = "ft4"
duplex = true

[device.audio]
backend = "pulse"
input = "usb-mic"

[build.ft8]
sample_rate = 12000
tx_freq = 1400.0
tx_amp = 10000
start_offset = 0.7

[decode.ft8]
freq_min = 200.0
freq_max = 2800.0

[qso]
auto_reply_cq = false
reply_b4 = true
max_retries = 7
cq_max_retries = 4

[log.run]
dir = "runlogs"
keep_days = 14
mem_lines = 500

[log.qso]
dir = "adif"
keep_days = 100

[log.worked]
calls_path = "calls.txt"
grids_path = "grids.txt"
"#;
        let cfg = Config::from_toml_str(legacy).expect("legacy config upgrades");
        assert_eq!(cfg.station.callsign, "BH8GUQ");
        assert_eq!(cfg.frequency.dial_mhz, 21.074);
        assert_eq!(cfg.frequency.protocol, "ft4");
        assert!(cfg.radio.duplex);
        assert_eq!(cfg.audio.soundcard_input.as_deref(), Some("usb-mic"));
        assert_eq!(cfg.tx.tx_offset_hz, 1400.0);
        assert_eq!(cfg.tx.amplitude, 10000);
        assert_eq!(cfg.decode.low_freq_hz, 200.0);
        assert!(!cfg.behavior.auto_reply_cq);
        assert!(cfg.behavior.reply_to_worked);
        assert_eq!(cfg.behavior.max_retries, 7);
        assert_eq!(cfg.behavior.auto_cq_attempts, 4);
        assert_eq!(cfg.logging.run_log_dir, "runlogs");
        assert_eq!(cfg.reporting.worked_calls_path, "calls.txt");
        assert_eq!(cfg.logging.adif_keep_days, 100);
    }

    #[test]
    fn validation_rejects_bad_values() {
        let bad = r#"
[station]
callsign = "BH8GUQ"
grid = "OM89"

[radio]
network_port = 0
"#;
        assert!(Config::from_toml_str(bad).is_err());

        let bad_color = format!("{MINIMAL}\n[ui]\ncolor_working = \"chartreuse\"\n");
        assert!(Config::from_toml_str(&bad_color).is_err());

        let bad_protocol =
            format!("{MINIMAL}\n[frequency]\nprotocol = \"JS8\"\ndial_mhz = 14.074\n");
        assert!(Config::from_toml_str(&bad_protocol).is_err());
    }

    #[test]
    fn save_preserves_comments_and_untouched_keys() {
        let dir = std::env::temp_dir().join(format!("xtws-config-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let original = "# top comment\n[station]\n# callsign comment\ncallsign = \"OLD\"\ngrid = \"OM89\"\n\n[custom]\nkeep_me = 42\n";
        fs::write(&path, original).unwrap();

        let file = ConfigFile::new(&path);
        let mut cfg = file.load().expect("config loads");
        cfg.station.callsign = "NEW1AB".into();
        cfg.radio.network_port = 4540;
        file.save(&cfg).expect("config saves");

        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# top comment"));
        assert!(saved.contains("# callsign comment"));
        assert!(saved.contains("keep_me = 42"));
        let reloaded = file.load().expect("saved config reloads");
        assert_eq!(reloaded.station.callsign, "NEW1AB");
        assert_eq!(reloaded.radio.network_port, 4540);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accepts_hex_ui_colors() {
        let mut ui = UiConfig {
            color_new_call: "#12ABEF".into(),
            color_working: "FF8800".into(),
            ..UiConfig::default()
        };
        assert!(validate_ui(&ui).is_ok());
        ui.color_new_call = "notacolor".into();
        assert!(validate_ui(&ui).is_err());
    }

    #[test]
    fn decode_priority_validation() {
        let mut decode = DecodeConfig::default();
        assert_eq!(decode.priority, "accuracy");
        for valid in ["speed", "balanced", "accuracy"] {
            decode.priority = valid.into();
            assert!(validate_decode(&decode).is_ok());
        }
        decode.priority = "fastest".into();
        assert!(validate_decode(&decode).is_err());
    }

    #[test]
    fn decode_priority_roundtrip() {
        let dir = std::env::temp_dir().join(format!("xtws-priority-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let file = ConfigFile::new(&path);
        let mut cfg = file.load().unwrap_or_default();
        cfg.station.callsign = "BH8GUQ".into();
        cfg.station.grid = "OM89".into();
        cfg.decode.priority = "speed".into();
        file.save(&cfg).expect("save priority");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("priority = \"speed\""));
        let loaded = file.load().expect("reload priority");
        assert_eq!(loaded.decode.priority, "speed");
        let _ = fs::remove_dir_all(&dir);
    }
}
