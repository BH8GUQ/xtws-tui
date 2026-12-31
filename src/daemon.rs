//! 守护模式辅助：单实例锁、DT 漂移监控与 JSONL 事件日志。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 防止多个进程同时操作同一电台/音频设备的锁文件。
pub struct InstanceLock {
    path: PathBuf,
    pid: u32,
}

impl InstanceLock {
    pub fn acquire() -> Result<Self, String> {
        let path = std::env::temp_dir().join("xtws-tui.lock");
        if path.exists() {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let pid = text.trim().parse::<u32>().unwrap_or(0);
            let alive = pid > 0 && Path::new(&format!("/proc/{pid}")).exists();
            if alive {
                return Err(format!("another xtws-tui is running (pid {pid})"));
            }
            let _ = fs::remove_file(&path);
        }
        let pid = std::process::id();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("create lock {}: {error}", path.display()))?;
        writeln!(file, "{pid}").map_err(|error| format!("write lock: {error}"))?;
        Ok(Self { path, pid })
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if let Ok(text) = fs::read_to_string(&self.path)
            && text.trim() == self.pid.to_string()
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// 连续 3 个时隙的 DT 均值偏离超过 0.5 秒时发出告警，每 10 个时隙最多一次。
pub struct DtMonitor {
    hot_slots: u32,
    last_warn_slot: Option<u64>,
}

impl Default for DtMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl DtMonitor {
    pub fn new() -> Self {
        Self {
            hot_slots: 0,
            last_warn_slot: None,
        }
    }

    /// `slot` 为当前时隙编号，`dts` 为该时隙所有解码的 DT（秒）。
    /// 返回需要写到 stderr 的告警文本；同时返回是否应因严重漂移禁止发射。
    pub fn observe(&mut self, slot: u64, dts: &[f64]) -> (Option<String>, bool) {
        if dts.is_empty() {
            return (None, false);
        }
        let mean_abs = dts.iter().map(|dt| dt.abs()).sum::<f64>() / dts.len() as f64;
        let max_abs = dts.iter().map(|dt| dt.abs()).fold(0.0, f64::max);
        if mean_abs > 0.5 {
            self.hot_slots = self.hot_slots.saturating_add(1);
        } else {
            self.hot_slots = 0;
        }
        if self.hot_slots < 3 {
            return (None, false);
        }
        let too_soon = self
            .last_warn_slot
            .is_some_and(|last| slot.saturating_sub(last) < 10);
        let should_inhibit = max_abs > 1.0;
        if too_soon {
            return (None, should_inhibit);
        }
        self.last_warn_slot = Some(slot);
        let warning = format!(
            "clock drift warning: mean |DT| = {mean_abs:.2}s over {} slots (slot {slot})",
            self.hot_slots
        );
        (Some(warning), should_inhibit)
    }
}

/// 挂机模式下的 JSONL 事件日志与状态心跳文件。
pub struct DaemonLog {
    file: File,
    status_path: PathBuf,
}

impl DaemonLog {
    pub fn new(log_dir: &str) -> io::Result<Self> {
        let dir = PathBuf::from(log_dir);
        fs::create_dir_all(&dir)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("daemon.jsonl"))?;
        Ok(Self {
            file,
            status_path: dir.join("daemon.status"),
        })
    }

    pub fn event(&mut self, event: &str, fields: &[(&str, &str)]) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut line = format!("{{\"ts\":{ts},\"event\":\"{}\"", escape(event));
        for (key, value) in fields {
            line.push_str(&format!(",\"{}\":\"{}\"", escape(key), escape(value)));
        }
        line.push_str("}\n");
        let _ = self.file.write_all(line.as_bytes());
        let _ = self.file.flush();
    }

    pub fn heartbeat(&self, slot: u64, decodes: usize, qso_state: &str) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let temp = self.status_path.with_extension("status.tmp");
        let text = format!(
            "ts={ts}\nslot={slot}\ndecodes={decodes}\nqso={qso_state}\npid={}\n",
            std::process::id()
        );
        if fs::write(&temp, text).is_ok() {
            let _ = fs::rename(&temp, &self.status_path);
        }
    }
}

fn escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// 为无 TUI 模式安装 SIGINT/SIGTERM 处理，把信号转成正常关闭流程。
pub fn install_interrupt_bridge(shutdown: Arc<AtomicBool>) {
    let handler: extern "C" fn(libc::c_int) = on_signal;
    unsafe {
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }
    std::thread::spawn(move || {
        while !shutdown.load(Ordering::Relaxed) {
            if INTERRUPTED.load(Ordering::Relaxed) {
                shutdown.store(true, Ordering::Relaxed);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dt_monitor_warns_after_three_shifted_slots() {
        let mut monitor = DtMonitor::new();
        assert!(monitor.observe(1, &[0.7, 0.6]).0.is_none());
        assert!(monitor.observe(2, &[0.8]).0.is_none());
        let (warning, inhibit) = monitor.observe(3, &[0.9]);
        assert!(warning.is_some());
        assert!(!inhibit);
    }

    #[test]
    fn dt_monitor_inhibits_tx_above_one_second() {
        let mut monitor = DtMonitor::new();
        monitor.observe(1, &[1.2]);
        monitor.observe(2, &[1.2]);
        let (_, inhibit) = monitor.observe(3, &[1.2]);
        assert!(inhibit);
    }

    #[test]
    fn dt_monitor_resets_when_slots_recover() {
        let mut monitor = DtMonitor::new();
        monitor.observe(1, &[0.9]);
        monitor.observe(2, &[0.9]);
        monitor.observe(3, &[0.1]);
        assert!(monitor.observe(4, &[0.9]).0.is_none());
    }
}
