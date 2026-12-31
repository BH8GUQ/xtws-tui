//! Log viewer screen: browse run-log files, filter, follow and export.

use super::{Screen, UiState, panel};
use crate::config::Config;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Style};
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

    /// Reloads file list and current file content from disk.
    pub fn refresh(&mut self, directory: &str) {
        self.directory = directory.to_string();
        if self.paused || self.filter_input.is_some() {
            return;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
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
                let start = content.lines().count().saturating_sub(MAX_LINES_MEMORY);
                self.lines = content.lines().skip(start).map(str::to_string).collect();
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
        self.scroll = 0;
    }

    fn export(&mut self) -> Result<PathBuf, String> {
        let directory = Path::new(&self.directory);
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let target = directory.join(format!("export-{seconds}.txt"));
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

pub fn handle_key(
    state: &mut UiState,
    _terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    key: KeyEvent,
) {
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
            state.status_message =
                Some(format!("follow {}", if logs.follow { "on" } else { "off" }));
        }
        KeyCode::Char('p') => {
            logs.paused = !logs.paused;
            state.status_message = Some(format!(
                "{}",
                if logs.paused { "paused" } else { "resumed" }
            ));
        }
        KeyCode::Char('e') => {
            let message = match logs.export() {
                Ok(target) => format!("exported to {}", target.display()),
                Err(error) => format!("export failed: {error}"),
            };
            state.status_message = Some(message);
        }
        KeyCode::Esc => state.screen = Screen::Dashboard,
        _ => {}
    }
}

pub fn draw(frame: &mut Frame, area: Rect, state: &mut UiState, _config: &Config) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(5)])
        .split(area);
    draw_toolbar(frame, rows[0], state);
    draw_log_lines(frame, rows[1], state);
}

fn draw_toolbar(frame: &mut Frame, area: Rect, state: &UiState) {
    let logs = &state.logs;
    let file_name = logs
        .files
        .get(logs.file_index)
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("(no log files)");
    let filter = match &logs.filter_input {
        Some(buffer) => format!("filter: {}_", buffer),
        None if logs.filter.is_empty() => "filter: (none)".into(),
        None => format!("filter: {}", logs.filter),
    };
    let block = panel(
        &format!(
            "LOGS  {}/{}  {}",
            logs.file_index + 1,
            logs.files.len().max(1),
            file_name
        ),
        Color::Green,
    );
    let inner = block.inner(area);
    let summary = format!(
        " {} lines   {}   {}   {}",
        logs.filtered_lines().len(),
        filter,
        if logs.follow {
            "follow"
        } else {
            "manual scroll"
        },
        if logs.paused { "PAUSED" } else { "live" }
    );
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(summary), inner);
}

fn draw_log_lines(frame: &mut Frame, area: Rect, state: &mut UiState) {
    let block = panel(&format!("dir: {}", state.logs.directory), Color::DarkGray);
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
        .map(|line| {
            let style = if line.contains("AUTO") || line.contains("EVT") {
                Style::default().fg(Color::Magenta)
            } else if line.contains("TX") {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::White)
            };
            Line::from(ratatui::text::Span::styled(line.clone(), style))
        })
        .collect();
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_matches_case_insensitive_substring() {
        let mut view = LogViewState::new(".");
        view.lines = vec![
            "2026-12-31 RX CQ JA1ABC PM95".into(),
            "2026-12-31 AUTO JA1ABC +20(new_call)".into(),
        ];
        view.filter = "ja1abc".into();
        assert_eq!(view.filtered_lines().len(), 2);
        view.filter = "auto".into();
        assert_eq!(view.filtered_lines().len(), 1);
    }

    #[test]
    fn empty_filter_returns_every_line() {
        let mut view = LogViewState::new(".");
        view.lines = vec!["a".into(), "b".into()];
        assert_eq!(view.filtered_lines().len(), 2);
    }
}
