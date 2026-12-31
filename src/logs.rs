//! 运行日志、QSO 日志与已通联记录。
//!
//! 运行日志按日保存解码/发射事件；QSO 日志按日追加 ADIF 记录；
//! WorkedLog 维护已通联呼号或网格集合，并在写入文件后才更新内存。

use mfsk_core::msg::decoded::Decoded;
use std::collections::{HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Runtime log writer for RX/TX events and in-memory trace history.
//
// This module persists each decoded or transmitted slot into a day-based log and
// keeps a bounded in-memory buffer for UI inspection and debugging.

/// // 按日写入并保留最近 N 天的运行日志。
pub struct RunLog {
    dir: PathBuf,
    keep_days: u32,
    mem_lines: usize,
    slot_secs: f64,
    memory: VecDeque<String>,
    current_day: u32,
}

impl RunLog {
    /// // 创建日志目录并清理超过保留天数的旧日志。
    pub fn new_with_slot_secs(
        dir: PathBuf,
        keep_days: u32,
        mem_lines: usize,
        slot_secs: f64,
    ) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let today = day_number(SystemTime::now());
        let log = Self {
            dir,
            keep_days,
            mem_lines,
            slot_secs,
            memory: VecDeque::with_capacity(mem_lines),
            current_day: today,
        };
        log.purge_old()?;
        Ok(log)
    }

    /// // 记录一条接收解码事件。
    pub fn append_decode(
        &mut self,
        slot_index: u64,
        parity: bool,
        d: &Decoded,
    ) -> std::io::Result<()> {
        let body = format!(
            "RX {:7.1}Hz dt={:+.2}s SNR={:+.0}dB {}",
            d.freq_hz, d.dt_sec, d.snr_db, d.text
        );
        self.push(slot_index, parity, &body)
    }

    /// // 记录一次发射事件。
    pub fn append_tx(
        &mut self,
        slot_index: u64,
        parity: bool,
        freq_hz: f32,
        text: &str,
    ) -> std::io::Result<()> {
        self.push(
            slot_index,
            parity,
            &format!("TX {:7.1}Hz {}", freq_hz, text),
        )
    }

    /// // 记录一次自动决策或系统事件。
    pub fn append_event(
        &mut self,
        slot_index: u64,
        kind: &str,
        detail: &str,
    ) -> std::io::Result<()> {
        self.push(slot_index, false, &format!("EVT {} {}", kind, detail))
    }

    fn push(&mut self, slot_index: u64, parity: bool, body: &str) -> std::io::Result<()> {
        let now = SystemTime::now();
        let today = day_number(now);
        if today != self.current_day {
            self.current_day = today;
            let _ = self.purge_old();
        }
        let ts = slot_time_utc(slot_index, self.slot_secs);
        let slot_bit = if parity { 0 } else { 1 };
        let line = format!("{} {} {}", ts, slot_bit, body);
        let path = self.dir.join(format!("run-{}.log", day_str(today)));
        let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
        writeln!(f, "{}", line)?;
        f.flush()?;
        if self.memory.len() >= self.mem_lines {
            self.memory.pop_front();
        }
        self.memory.push_back(line);
        Ok(())
    }

    fn purge_old(&self) -> std::io::Result<()> {
        let today = day_number(SystemTime::now());
        let cutoff = keep_cutoff(today, self.keep_days);
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => return Ok(()),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(day) = parse_day_from_path(&path)
                && day < cutoff
            {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(())
    }
}

fn keep_cutoff(today: u32, keep_days: u32) -> u32 {
    if keep_days == 0 {
        today.saturating_add(1)
    } else {
        today.saturating_sub(keep_days - 1)
    }
}

fn valid_month_day(y: i64, m: u32, d: u32) -> bool {
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            if leap { 29 } else { 28 }
        }
        _ => return false,
    };
    (1..=max).contains(&d)
}

fn parse_day_from_path(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_prefix("run-")?.strip_suffix(".log")?;
    parse_compact_day(stem)
}

fn parse_compact_day(stem: &str) -> Option<u32> {
    let compact = stem.replace('-', "");
    if compact.len() != 8 || !compact.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i64 = compact.get(0..4)?.parse().ok()?;
    let m: u32 = compact.get(4..6)?.parse().ok()?;
    let d: u32 = compact.get(6..8)?.parse().ok()?;
    if !valid_month_day(y, m, d) {
        return None;
    }
    Some(days_from_civil(y, m, d) as u32)
}

fn day_number(now: SystemTime) -> u32 {
    let since = now.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    (since.as_secs() / 86_400) as u32
}

fn day_str(day: u32) -> String {
    let (y, m, d) = civil_from_days(day as i64);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

#[cfg(test)]
fn slot_secs_for_protocol(protocol: &str) -> f64 {
    if protocol.eq_ignore_ascii_case("FT4") {
        7.5
    } else {
        15.0
    }
}

fn slot_time_parts(slot_index: u64, slot_secs: f64) -> (String, u64) {
    let secs = (slot_index as f64 * slot_secs) as u64;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    (
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            y, m, d, hh, mm, ss
        ),
        rem,
    )
}

pub fn slot_time_utc(slot_index: u64, slot_secs: f64) -> String {
    slot_time_parts(slot_index, slot_secs).0
}

#[cfg(test)]
pub fn slot_time_utc_with_protocol(slot_index: u64, protocol: &str) -> String {
    slot_time_utc(slot_index, slot_secs_for_protocol(protocol))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

// Writes completed contacts to an ADIF log.
//
// Contacts are stored per day in .adi files, with timestamp conversion and cleanup
// logic provided here so higher-level code can focus on QSO flow.

/// // 写入 ADIF 的单条通联记录。
pub struct QsoRecord {
    pub call: String,
    pub gridsquare: Option<String>,
    pub mode: String,
    pub freq_mhz: f64,
    pub qso_date: String,
    pub time_on: String,
    pub rst_sent: String,
    pub rst_rcvd: String,
    pub station_callsign: String,
}

/// // 管理按日生成的 ADIF QSO 日志文件。
pub struct QsoLog {
    dir: PathBuf,
    keep_days: u32,
    last_purge_day: u32,
}

impl QsoLog {
    pub fn new(dir: PathBuf, keep_days: u32) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let today = day_number(SystemTime::now());
        let mut log = Self {
            dir,
            keep_days,
            last_purge_day: 0,
        };
        log.purge_old(today)?;
        log.last_purge_day = today;
        Ok(log)
    }

    /// // 追加一条 ADIF 记录并清理过期日志。
    pub fn append(&mut self, rec: &QsoRecord) -> std::io::Result<()> {
        let today = day_number(SystemTime::now());
        if today != self.last_purge_day {
            self.purge_old(today)?;
            self.last_purge_day = today;
        }
        let file_date = if rec.qso_date.len() == 8 {
            format!(
                "{}-{}-{}",
                &rec.qso_date[0..4],
                &rec.qso_date[4..6],
                &rec.qso_date[6..8]
            )
        } else {
            day_str(today)
        };
        let path = self.dir.join(format!("qso-{}.adi", file_date));
        let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
        if f.metadata()?.len() == 0 {
            writeln!(f, "<adif_ver:5>3.1.4 <programid:8>xtws-tui <eoh>")?;
        }
        let mut line = String::new();
        push_field(&mut line, "call", &rec.call);
        if let Some(ref g) = rec.gridsquare {
            push_field(&mut line, "gridsquare", g);
        }
        push_field(&mut line, "mode", &rec.mode);
        push_field(&mut line, "freq", &format!("{:.6}", rec.freq_mhz));
        push_field(&mut line, "qso_date", &rec.qso_date);
        push_field(&mut line, "time_on", &rec.time_on);
        push_field(&mut line, "rst_sent", &rec.rst_sent);
        push_field(&mut line, "rst_rcvd", &rec.rst_rcvd);
        push_field(&mut line, "station_callsign", &rec.station_callsign);
        line.push_str("<eor>");
        writeln!(f, "{}", line)?;
        Ok(())
    }

    fn purge_old(&self, today: u32) -> std::io::Result<()> {
        let cutoff = keep_cutoff(today, self.keep_days);
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => return Ok(()),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(day) = parse_qso_day_from_path(&path)
                && day < cutoff
            {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(())
    }
}

/// // 将时隙序号换算为 ADIF 的日期与 UTC 时间。
pub fn slot_to_adif_dt(slot: u64, slot_secs: f64) -> (String, String) {
    let secs = (slot as f64 * slot_secs) as u64;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    let date = format!("{:04}{:02}{:02}", y, m, d);
    let time = format!("{:02}{:02}{:02}", rem / 3600, (rem % 3600) / 60, rem % 60);
    (date, time)
}

#[cfg(test)]
pub fn slot_to_adif_dt_with_protocol(slot: u64, protocol: &str) -> (String, String) {
    slot_to_adif_dt(slot, slot_secs_for_protocol(protocol))
}

fn push_field(out: &mut String, name: &str, value: &str) {
    out.push_str(&format!("<{}:{}>{} ", name, value.len(), value));
}

fn parse_qso_day_from_path(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_prefix("qso-")?.strip_suffix(".adi")?;
    parse_compact_day(stem)
}

// Persistent tracking of worked callsigns and Maidenhead grids.
//
// The set is stored in text files so it survives restarts while still being fast to
// query during QSO state evaluation and UI labeling.

/// // 已通联呼号或网格的集合及其持久化文件。
pub struct WorkedLog {
    path: PathBuf,
    set: HashSet<String>,
}

impl WorkedLog {
    /// // 读取已通联记录，统一为大写并忽略空行。
    pub fn load(path: PathBuf) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut set = HashSet::new();
        if path.exists() {
            let f = fs::File::open(&path)?;
            for line in BufReader::new(f).lines().map_while(Result::ok) {
                let t = line.trim();
                if !t.is_empty() && !t.starts_with('#') {
                    set.insert(t.to_uppercase());
                }
            }
        }
        Ok(Self { path, set })
    }

    /// // 归一化后写入集合与文件，文件成功后才更新内存。
    pub fn insert(&mut self, call: &str) -> std::io::Result<()> {
        let normalized = call.trim().to_uppercase();
        if normalized.is_empty() {
            return Ok(());
        }
        if normalized.contains('\n') || normalized.contains('\r') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "worked entry must not contain newlines",
            ));
        }
        if self.set.contains(&normalized) {
            return Ok(());
        }
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "{}", normalized)?;
        f.flush()?;
        self.set.insert(normalized);
        Ok(())
    }

    pub fn set(&self) -> &HashSet<String> {
        &self.set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xtws-logs-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn slot_times_support_ft4_seven_point_five_seconds() {
        assert_eq!(slot_secs_for_protocol("FT4"), 7.5);
        assert_eq!(slot_secs_for_protocol("FT8"), 15.0);
        let (date8, time15) = slot_to_adif_dt(4, 15.0);
        let (date4, time4) = slot_to_adif_dt_with_protocol(4, "ft4");
        assert_eq!(date8, date4);
        assert_eq!(time15, "000100");
        assert_eq!(time4, "000030");
        assert!(slot_time_utc_with_protocol(2, "FT4").ends_with("00:00:15 UTC"));
        assert!(slot_time_utc_with_protocol(2, "FT8").ends_with("00:00:30 UTC"));
    }

    #[test]
    fn parse_day_rejects_invalid_month_and_day() {
        assert!(parse_day_from_path(Path::new("run-2024-02-29.log")).is_some());
        assert!(parse_day_from_path(Path::new("run-2023-02-29.log")).is_none());
        assert!(parse_day_from_path(Path::new("run-2024-13-01.log")).is_none());
        assert!(parse_day_from_path(Path::new("run-2024-04-31.log")).is_none());
        assert!(parse_qso_day_from_path(Path::new("qso-2024-00-10.adi")).is_none());
    }

    #[test]
    fn keep_days_keeps_today_and_previous_days() {
        assert_eq!(keep_cutoff(100, 1), 100);
        assert_eq!(keep_cutoff(100, 3), 98);
        assert_eq!(keep_cutoff(100, 0), 101);
    }

    #[test]
    fn qso_log_writes_xtws_program_id() {
        let dir = temp_dir("adif");
        let mut log = QsoLog::new(dir.clone(), 3).unwrap();
        let rec = QsoRecord {
            call: "JA1ABC".into(),
            gridsquare: Some("PM95".into()),
            mode: "FT8".into(),
            freq_mhz: 14.074,
            qso_date: "20240102".into(),
            time_on: "030405".into(),
            rst_sent: "-10".into(),
            rst_rcvd: "+05".into(),
            station_callsign: "BH8GUQ".into(),
        };
        log.append(&rec).unwrap();
        let text = fs::read_to_string(dir.join("qso-2024-01-02.adi")).unwrap();
        assert!(text.contains("<programid:8>xtws-tui"));
        assert!(text.contains("JA1ABC"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn worked_log_normalizes_and_rejects_newlines() {
        let dir = temp_dir("worked");
        let path = dir.join("worked_calls.txt");
        fs::write(&path, "# comment\n ja1abc \n").unwrap();
        let mut log = WorkedLog::load(path.clone()).unwrap();
        assert!(log.set().contains("JA1ABC"));
        log.insert("  w1aw \n").unwrap();
        assert!(log.set().contains("W1AW"));
        assert!(log.insert("bad\ncall").is_err());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("W1AW"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn worked_log_does_not_update_memory_when_write_fails() {
        let dir = temp_dir("worked-fail");
        let mut log = WorkedLog {
            path: dir.clone(),
            set: HashSet::new(),
        };
        assert!(log.insert("W1AW").is_err());
        assert!(log.set().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
