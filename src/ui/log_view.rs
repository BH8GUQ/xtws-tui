//! QSO log viewer: completed contacts from the ADIF log directory.

use super::{Screen, UiState, panel, t};
use crate::config::Config;
use crate::lotw;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LINES_MEMORY: usize = 5000;

pub struct LogViewState {
    pub directory: String,
    pub files: Vec<PathBuf>,
    pub file_index: usize,
    pub lines: Vec<String>,
    pub scroll: usize,
    pub follow: bool,
    pub paused: bool,
    pub filter: String,
    pub filter_input: Option<String>,
    pub last_refresh: Option<PathBuf>,
}

impl LogViewState {
    pub fn new(directory: &str) -> Self {
        Self {
            directory: directory.to_string(),
            files: Vec::new(),
            file_index: 0,
            lines: Vec::new(),
            scroll: 0,
            follow: true,
            paused: false,
            filter: String::new(),
            filter_input: None,
            last_refresh: None,
        }
    }

    /// Reloads the ADIF file list and parses the current day file.
    pub fn refresh(&mut self, directory: &str) {
        self.directory = directory.to_string();
        if self.paused || self.filter_input.is_some() {
            return;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(directory)
            .into_iter()
            .flatten()
            .map_while(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| {
                            ext.eq_ignore_ascii_case("adi") || ext.eq_ignore_ascii_case("adif")
                        })
                        .unwrap_or(false)
            })
            .collect();
        files.sort();
        self.files = files;
        if self.files.is_empty() {
            self.file_index = 0;
            self.lines.clear();
            return;
        }
        if self.file_index >= self.files.len() {
            self.file_index = self.files.len() - 1;
        }
        let current = self.files[self.file_index].clone();
        if self.last_refresh.as_ref() != Some(&current) {
            self.last_refresh = Some(current.clone());
            if let Ok(content) = fs::read_to_string(&current) {
                let start = content.len().saturating_sub(MAX_LINES_MEMORY * 120);
                let body = &content[start..];
                self.lines = parse_adif_records(body)
                    .iter()
                    .map(|record| format_record(record))
                    .collect();
            }
        }
        if self.follow {
            self.scroll = self.filtered_lines().len().saturating_sub(1);
        }
    }

    pub fn filtered_lines(&self) -> Vec<(usize, &str)> {
        let needle = self.filter.to_lowercase();
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| needle.is_empty() || line.to_lowercase().contains(&needle))
            .map(|(index, line)| (index, line.as_str()))
            .collect()
    }

    fn switch_file(&mut self, delta: i64) {
        if self.files.is_empty() {
            return;
        }
        self.file_index =
            (self.file_index as i64 + delta).rem_euclid(self.files.len() as i64) as usize;
        self.last_refresh = None;
        self.lines.clear();
        self.scroll = 0;
    }

    fn export(&mut self) -> Result<PathBuf, String> {
        let directory = Path::new(&self.directory);
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let target = directory.join(format!("qso-export-{seconds}.txt"));
        let body: String = self
            .filtered_lines()
            .into_iter()
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&target, body).map_err(|error| error.to_string())?;
        Ok(target)
    }
}

/// Parses `<name:len>value` ADIF fields from a single record.
pub fn parse_adif_fields(text: &str) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let Some(close) = text[index..].find('>') else {
            break;
        };
        let tag = &text[index + 1..index + close];
        index += close + 1;
        let lower = tag.to_ascii_lowercase();
        if lower == "eoh" || lower == "eor" {
            continue;
        }
        let Some((name, length_text)) = lower.split_once(':') else {
            continue;
        };
        let Ok(length) = length_text.split(':').next().unwrap_or("").parse::<usize>() else {
            continue;
        };
        let value: String = text[index..].chars().take(length).collect();
        index += value.len();
        fields.push((name.to_string(), value.trim().to_string()));
    }
    fields
}

/// Splits an ADIF file body into records and parses each one.
pub fn parse_adif_records(content: &str) -> Vec<Vec<(String, String)>> {
    let mut records = Vec::new();
    let mut rest = content;
    while let Some(position) = rest.to_ascii_lowercase().find("<eor>") {
        let (record, tail) = rest.split_at(position + 5);
        let fields = parse_adif_fields(record);
        if fields.iter().any(|(name, _)| name == "call") {
            records.push(fields);
        }
        rest = tail;
    }
    records
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> &'a str {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .unwrap_or("")
}

/// Formats one QSO record as a single display line.
pub fn format_record(fields: &[(String, String)]) -> String {
    let date = field(fields, "qso_date");
    let time = field(fields, "time_on");
    let call = field(fields, "call");
    let grid = field(fields, "gridsquare");
    let mode = field(fields, "mode");
    let freq = field(fields, "freq");
    let rst_sent = field(fields, "rst_sent");
    let rst_rcvd = field(fields, "rst_rcvd");
    let freq_mhz: f64 = freq.parse().unwrap_or(0.0);
    format!(
        "{}-{}-{} {}:{}:{}  {:<12} {:<8} {:<5} {:>9.4} MHz  RST {}/{}",
        date.get(0..4).unwrap_or("----"),
        date.get(4..6).unwrap_or("--"),
        date.get(6..8).unwrap_or("--"),
        time.get(0..2).unwrap_or("--"),
        time.get(2..4).unwrap_or("--"),
        time.get(4..6).unwrap_or("--"),
        call,
        grid,
        mode,
        freq_mhz,
        rst_sent,
        rst_rcvd
    )
}

pub fn handle_key(
    state: &mut UiState,
    _terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    key: KeyEvent,
) {
    let zh = state.settings.config.ui.is_chinese();
    let logs = &mut state.logs;
    if logs.filter_input.is_some() {
        match key.code {
            KeyCode::Esc => logs.filter_input = None,
            KeyCode::Enter => {
                logs.filter = logs.filter_input.take().unwrap_or_default();
                logs.last_refresh = None;
                logs.scroll = 0;
            }
            KeyCode::Backspace => {
                if let Some(buffer) = logs.filter_input.as_mut() {
                    buffer.pop();
                }
            }
            KeyCode::Char(character) => {
                if let Some(buffer) = logs.filter_input.as_mut() {
                    buffer.push(character);
                }
            }
            _ => {}
        }
        return;
    }
    match key.code {
        KeyCode::Up => logs.scroll = logs.scroll.saturating_sub(1),
        KeyCode::Down => logs.scroll = logs.scroll.saturating_add(1),
        KeyCode::PageUp => logs.scroll = logs.scroll.saturating_sub(15),
        KeyCode::PageDown => logs.scroll = logs.scroll.saturating_add(15),
        KeyCode::Left => logs.switch_file(-1),
        KeyCode::Right => logs.switch_file(1),
        KeyCode::Char('/') => logs.filter_input = Some(logs.filter.clone()),
        KeyCode::Char('t') => {
            logs.follow = !logs.follow;
            state.status_message = Some(if logs.follow {
                t(zh, "follow on", "跟随日志").to_string()
            } else {
                t(zh, "follow off", "停止跟随").to_string()
            });
        }
        KeyCode::Char('p') => {
            logs.paused = !logs.paused;
            state.status_message = Some(if logs.paused {
                t(zh, "paused", "已暂停").to_string()
            } else {
                t(zh, "resumed", "已恢复").to_string()
            });
        }
        KeyCode::Char('u') => {
            let zh = state.settings.config.ui.is_chinese();
            let lotw_config = state.settings.config.lotw.clone();
            let file = state.logs.files.get(state.logs.file_index).cloned();
            let message = match file {
                Some(path) => match lotw::sign_and_upload(&lotw_config, &path) {
                    Ok(reply) => format!("{} {reply}", t(zh, "LoTW upload:", "LoTW 上传:")),
                    Err(error) => {
                        format!("{} {error}", t(zh, "LoTW upload failed:", "LoTW 上传失败:"))
                    }
                },
                None => t(zh, "no QSO file selected", "未选择通联日志文件").to_string(),
            };
            state.status_message = Some(message);
        }
        KeyCode::Char('d') => {
            let zh = state.settings.config.ui.is_chinese();
            let lotw_config = state.settings.config.lotw.clone();
            let target =
                PathBuf::from(&state.settings.config.logging.adif_log_dir).join("lotw-qsl.adi");
            let message = match lotw::download_confirmed(&lotw_config, "1990-01-01", &target) {
                Ok(()) => {
                    state.logs.last_refresh = None;
                    format!(
                        "{} {}",
                        t(zh, "LoTW downloaded to", "LoTW 已下载到"),
                        target.display()
                    )
                }
                Err(error) => format!(
                    "{} {error}",
                    t(zh, "LoTW download failed:", "LoTW 下载失败:")
                ),
            };
            state.status_message = Some(message);
        }
        KeyCode::Char('e') => {
            let message = match logs.export() {
                Ok(target) => format!("{} {}", t(zh, "exported to", "已导出到"), target.display()),
                Err(error) => format!("{} {error}", t(zh, "export failed:", "导出失败:")),
            };
            state.status_message = Some(message);
        }
        KeyCode::Esc => state.screen = Screen::Dashboard,
        _ => {}
    }
}

pub fn draw(frame: &mut Frame, area: Rect, state: &mut UiState, _config: &Config) {
    let zh = state.settings.config.ui.is_chinese();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);
    draw_toolbar(frame, rows[0], state, zh);
    draw_log_lines(frame, rows[1], state, zh);
}

fn draw_toolbar(frame: &mut Frame, area: Rect, state: &UiState, zh: bool) {
    let logs = &state.logs;
    let file_name = logs
        .files
        .get(logs.file_index)
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or(t(zh, "(no QSO files)", "(无通联日志文件)"));
    let filter = match &logs.filter_input {
        Some(buffer) => format!("{}: {}_", t(zh, "filter", "过滤"), buffer),
        None if logs.filter.is_empty() => format!("{}: --", t(zh, "filter", "过滤")),
        None => format!("{}: {}", t(zh, "filter", "过滤"), logs.filter),
    };
    let title = format!(
        "{}  {}/{}  {}",
        t(zh, "QSO LOG", "通联日志"),
        logs.file_index + 1,
        logs.files.len().max(1),
        file_name
    );
    let block = panel(&title, Color::Green);
    let inner = block.inner(area);
    let lotw_status = lotw::status(&state.settings.config.lotw);
    let lotw_label = if state.settings.config.lotw.enabled
        && lotw_status.configured
        && lotw_status.tqsl_available
    {
        t(zh, "LoTW ready", "LoTW 就绪").to_string()
    } else if !state.settings.config.lotw.enabled {
        t(zh, "LoTW off", "LoTW 关闭").to_string()
    } else {
        format!(
            "{} ({})",
            t(zh, "LoTW not ready", "LoTW 未就绪"),
            lotw_status.tqsl_path
        )
    };
    let summary = format!(
        " {} {}   {}   {}   {}   {}",
        logs.filtered_lines().len(),
        t(zh, "QSOs", "条通联"),
        filter,
        if logs.follow {
            t(zh, "follow", "跟随")
        } else {
            t(zh, "manual", "手动")
        },
        if logs.paused {
            t(zh, "PAUSED", "已暂停")
        } else {
            t(zh, "live", "实时")
        },
        lotw_label
    );
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(summary), inner);
}

fn draw_log_lines(frame: &mut Frame, area: Rect, state: &mut UiState, zh: bool) {
    let block = panel(
        &format!("{}: {}", t(zh, "dir", "目录"), state.logs.directory),
        Color::DarkGray,
    );
    let inner = block.inner(area);
    let visible = inner.height as usize;
    let filtered: Vec<String> = state
        .logs
        .filtered_lines()
        .into_iter()
        .map(|(_, line)| line.to_string())
        .collect();
    if state.logs.follow {
        state.logs.scroll = filtered.len().saturating_sub(1);
    }
    let max_scroll = filtered.len().saturating_sub(1);
    state.logs.scroll = state.logs.scroll.min(max_scroll);
    let start = state.logs.scroll.saturating_sub(visible.saturating_sub(1));
    let lines: Vec<Line> = filtered
        .iter()
        .skip(start)
        .take(visible)
        .map(|line| Line::from(line.clone()))
        .collect();
    frame.render_widget(block, area);
    if lines.is_empty() {
        frame.render_widget(
            Paragraph::new(t(zh, " no completed QSOs yet", " 暂无已完成的通联")),
            inner,
        );
    } else {
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adif_record_fields() {
        let line = "<call:6>BG7ABC <gridsquare:4>OM89 <mode:3>FT8 <freq:8>21.07400 <qso_date:8>20261231 <time_on:6>081200 <rst_sent:3>-10 <rst_rcvd:3>-12 <eor>";
        let records = parse_adif_records(line);
        assert_eq!(records.len(), 1);
        let fields = &records[0];
        assert_eq!(field(fields, "call"), "BG7ABC");
        assert_eq!(field(fields, "gridsquare"), "OM89");
        let formatted = format_record(fields);
        assert!(formatted.contains("2026-12-31 08:12:00"));
        assert!(formatted.contains("BG7ABC"));
        assert!(formatted.contains("21.0740 MHz"));
        assert!(formatted.contains("RST -10/-12"));
    }

    #[test]
    fn ignores_header_and_non_records() {
        let content = "<adif_ver:5>3.1.4 <programid:8>xtws-tui <eoh>\n";
        assert!(parse_adif_records(content).is_empty());
    }

    #[test]
    fn filter_matches_call_or_grid() {
        let mut view = LogViewState::new(".");
        view.lines = vec![
            "2026-12-31 08:12:00  BG7ABC OM89 FT8".into(),
            "2026-12-31 08:14:00  JA1ABC PM95 FT8".into(),
        ];
        view.filter = "ja1".into();
        assert_eq!(view.filtered_lines().len(), 1);
        view.filter = "om89".into();
        assert_eq!(view.filtered_lines().len(), 1);
    }
}
