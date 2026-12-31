//! Application entry and main coordinator for the FT8/FT4 terminal monitor.
//!
//! This module wires together configuration loading, audio capture/playback,
//! decoding, QSO flow control, log persistence, and the TUI renderer.

use mfsk_core::msg::wsjt77::pack77;
use std::collections::{HashSet, VecDeque};
use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

mod audio;
mod auto_reply;
mod config;
mod dxcc;
mod engine;
mod logs;
mod lotw;
mod lua_script;
mod modem;
mod qso;
mod rig;
mod ui;

/// Program entry point.
pub fn main() {
    if let Err(e) = run_application() {
        eprintln!("fatal: {e}");
        std::process::exit(1);
    }
}

/// Runs the FT8 application loop: load config, initialize logs/audio, start the TUI,
/// then keep processing slot-based decode and transmit cycles until shutdown.
fn run_application() -> Result<(), Box<dyn Error>> {
    let config_file = config::ConfigFile::new(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("config")
            .join("config.toml"),
    );
    let config = config_file.load()?;

    // Create `config/dxcc.txt` on first run, then load it into the global table.
    if let Err(e) = dxcc::init_default() {
        eprintln!("warning: dxcc table not loaded: {e}");
    }

    let dial_hz = (config.frequency.dial_mhz * 1_000_000.0).round() as u64;
    let rig = engine::RigHandle::spawn(
        &config.radio,
        dial_hz,
        engine::rig_mode_from_setting(&config.radio.mode),
    );

    let audio_io = audio::AudioIo::new(&config.audio.backend).map_err(|e| e.to_string())?;
    eprintln!("audio backend: {}", audio_io.backend_name());

    let mut run_log_store = logs::RunLog::new(
        PathBuf::from(&config.logging.run_log_dir),
        config.logging.run_keep_days,
        config.logging.run_memory_lines,
    )?;
    let mut qso_log_store = logs::QsoLog::new(
        PathBuf::from(&config.logging.adif_log_dir),
        config.logging.adif_keep_days,
    )?;
    let mut worked_calls_log =
        logs::WorkedLog::load(PathBuf::from(&config.reporting.worked_calls_path))?;
    let mut worked_grids_log =
        logs::WorkedLog::load(PathBuf::from(&config.reporting.worked_grids_path))?;

    let mode_upper = config.frequency.protocol.to_uppercase();
    let mode_for_ui = mode_upper.clone();
    let mode_for_adif = mode_upper.clone();
    let freq_mhz = config.frequency.dial_mhz;
    let my_call = config.station.callsign.clone();
    let tx_audio_hz = config.tx.tx_offset_hz;
    let hide_worked = config.ui.hide_worked;
    let feed = ui::feed::UiFeed::new(freq_mhz, mode_upper);
    let state = Arc::new(Mutex::new(ui::UiState::new(
        config.station.callsign.clone(),
        &config,
        config_file.path().to_path_buf(),
    )));
    let shutdown = Arc::new(AtomicBool::new(false));

    let ui_state = Arc::clone(&state);
    let ui_config = config.ui.clone();
    let ui_config_copy = config.clone();
    let ui_shutdown = Arc::clone(&shutdown);
    let ui_thread = thread::spawn(move || {
        let _ = ui::run_tui(ui_state, feed, ui_config, ui_config_copy, ui_shutdown);
    });

    let poll_rig = rig.clone();
    let poll_state = Arc::clone(&state);
    let poll_shutdown = Arc::clone(&shutdown);
    thread::spawn(move || rig_poll_loop(poll_rig, poll_state, poll_shutdown));

    let mut worked_set: HashSet<String> = worked_calls_log.set().clone();
    let mut worked_grids: HashSet<String> = worked_grids_log.set().clone();
    let mut worked_dxcc: HashSet<String> = HashSet::new();
    for call in &worked_set {
        if let Some(d) = ui::feed::dxcc_prefix_for_call(call) {
            worked_dxcc.insert(d);
        }
    }

    let mut qso = qso::QsoStateMachine::new(
        config.station.callsign.clone(),
        config.station.grid.clone(),
        config.behavior.max_retries,
        config.behavior.auto_cq_attempts,
        config.behavior.auto_reply_cq,
        config.behavior.auto_reply_new_grid,
        config.behavior.auto_reply_new_dxcc,
        config.behavior.reply_to_worked,
        config.behavior.idle_slots_before_cq,
        worked_set.clone(),
        worked_grids.clone(),
        worked_dxcc.clone(),
    );

    let protocol = config.frequency.protocol.clone();
    let slot = modem::slot_for_protocol(&protocol);
    let lua_scorer =
        if config.auto_reply.script_enabled && !config.auto_reply.script_path.trim().is_empty() {
            match lua_script::LuaScorer::load(config.auto_reply.script_path.trim()) {
                Ok(scorer) => Some(scorer),
                Err(error) => {
                    eprintln!("auto-reply Lua script disabled: {error}");
                    None
                }
            }
        } else {
            None
        };

    if let Some(ref manual) = config.test.manual_tx {
        let parts: Vec<&str> = manual.split_whitespace().collect();
        let msg77 = pack77(parts[0], parts[1], parts[2])
            .ok_or_else(|| format!("pack77 failed for '{}'", manual))?;
        let pcm = modem::synthesize_for_protocol(&protocol, &msg77, &config.tx);
        let now = SystemTime::now();
        let index = modem::slot_index_for_time(now, slot);
        let parity = modem::slot_parity_for_time(now, slot);
        if let Ok(mut guard) = state.lock() {
            guard.tx_active = true;
        }
        let transmit_result = engine::transmit_with_ptt(
            &rig,
            &audio_io,
            &pcm,
            config.tx.sample_rate,
            config.audio.soundcard_output.as_deref(),
            &config.radio.ptt_method,
            &shutdown,
        );
        if let Ok(mut guard) = state.lock() {
            guard.tx_active = false;
        }
        transmit_result?;
        run_log_store.append_tx(index, parity, tx_audio_hz, manual)?;
    }

    let capture = audio_io
        .start_capture(
            config.tx.sample_rate,
            config.audio.soundcard_input.as_deref(),
        )
        .map_err(|e| e.to_string())?;

    let mut decoder = modem::SlotDecoder::for_protocol(&protocol);
    let target_rate = config.tx.sample_rate;
    let expected_len = (slot.as_secs_f64() * target_rate as f64) as usize;
    let mem_lines = config.logging.run_memory_lines;

    let mut left_lines: VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)> =
        VecDeque::new();
    let mut right_lines: VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)> =
        VecDeque::new();
    let mut last_left_slot: Option<u64> = None;
    let mut last_right_slot: Option<u64> = None;
    let mut last_sm_cq = false;

    if !wait_until_next_slot_boundary(slot, &shutdown) {
        let _ = ui_thread.join();
        return Ok(());
    }
    let _ = capture.take();

    loop {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }

        if !wait_until_next_slot_boundary(slot, &shutdown) {
            break;
        }

        let now = SystemTime::now();
        let index = modem::slot_index_for_time(now, slot);
        let parity = modem::slot_parity_for_time(now, slot);
        let prev_index = index.saturating_sub(1);
        let prev_parity = !parity;

        let raw = capture.take();
        let rate = capture.rate();
        let pcm = if rate != target_rate {
            resample_pcm_linear(raw, rate, target_rate)
        } else {
            raw
        };

        if pcm.len() >= expected_len / 2 {
            let results = decoder.decode(&pcm);
            qso.on_decode(&results, prev_parity, prev_index);
            if auto_mode_enabled(&state) && qso.state_name() == "Idle" && !qso.is_manual_cq_active()
            {
                let candidates = auto_reply::extract_cq_candidates(&results);
                if !candidates.is_empty() {
                    let worked_ctx = auto_reply::WorkedContext {
                        calls: worked_set.clone(),
                        grids: worked_grids.clone(),
                        dxcc: worked_dxcc.clone(),
                        my_grid: config.station.grid.clone(),
                    };
                    let outcome = auto_reply::evaluate_with_script(
                        &config.auto_reply,
                        &candidates,
                        &worked_ctx,
                        lua_scorer.as_ref(),
                        &my_call,
                        &protocol,
                    );
                    for scored in &outcome.ranked {
                        let line = auto_reply::format_decision(scored);
                        if let Err(e) = run_log_store.append_event(prev_index, "AUTO", &line) {
                            eprintln!("run log write failed: {e}");
                        }
                    }
                    if let Some(selected) = &outcome.selected {
                        if let Ok(mut ui_guard) = state.lock() {
                            ui_guard.dx_call = Some(selected.candidate.call.clone());
                        }
                        qso.start_manual_qso(
                            selected.candidate.call.clone(),
                            prev_parity,
                            prev_index,
                        );
                    }
                }
            }
            sync_cq_to_ui(&state, qso.is_manual_cq_active(), &mut last_sm_cq);

            if !results.is_empty() {
                let mut divider_added = false;

                let to_me: Vec<_> = results
                    .iter()
                    .filter(|d| ui::feed::is_message_addressed_to_me(&d.text, &my_call))
                    .collect();
                if !to_me.is_empty() && last_right_slot != Some(prev_index) {
                    right_lines.push_back((
                        ui::feed::format_divider_line(prev_index, freq_mhz, &mode_for_ui),
                        None,
                        None,
                    ));
                    while right_lines.len() > mem_lines {
                        right_lines.pop_front();
                    }
                    last_right_slot = Some(prev_index);
                }

                for d in &results {
                    if let Err(e) = run_log_store.append_decode(prev_index, prev_parity, d) {
                        eprintln!("run log write failed: {e}");
                    }

                    let line_str = ui::feed::format_decode_line(prev_index, d);
                    let tag = ui::feed::tag_line_for_work_status(
                        &line_str,
                        &my_call,
                        &worked_set,
                        &worked_grids,
                        &worked_dxcc,
                        qso.working_target_call(),
                    );

                    let is_worked = tag
                        .as_ref()
                        .map(|t| matches!(t.color_key, ui::feed::ColorKey::Worked))
                        .unwrap_or(false);

                    if !(hide_worked && is_worked) {
                        if !divider_added && last_left_slot != Some(prev_index) {
                            left_lines.push_back((
                                ui::feed::format_divider_line(prev_index, freq_mhz, &mode_for_ui),
                                None,
                                None,
                            ));
                            while left_lines.len() > mem_lines {
                                left_lines.pop_front();
                            }
                            last_left_slot = Some(prev_index);
                            divider_added = true;
                        }
                        left_lines.push_back((line_str, tag, Some(prev_index)));
                        while left_lines.len() > mem_lines {
                            left_lines.pop_front();
                        }
                    }

                    if ui::feed::is_message_addressed_to_me(&d.text, &my_call) {
                        right_lines.push_back((
                            ui::feed::format_decode_line(prev_index, d),
                            Some(ui::feed::to_me_tag()),
                            Some(prev_index),
                        ));
                        while right_lines.len() > mem_lines {
                            right_lines.pop_front();
                        }
                    }
                }

                let mut s = state.lock().unwrap();
                s.set_left_lines(left_lines.iter().cloned().collect());
                s.set_right_lines(right_lines.iter().cloned().collect());
            }
        }

        if shutdown.load(Ordering::Relaxed) {
            break;
        }

        let pending = {
            let mut s = state.lock().unwrap();
            let pending_reply = s.pending.take();
            let desired_cq = s.pending_cq;
            (pending_reply, desired_cq)
        };
        let mut cq_intent = pending.1;
        if let (Some((call, rx_slot)), _) = pending {
            let rx_parity = modem::slot_parity_for_index(rx_slot);
            qso.start_manual_qso(call, rx_parity, rx_slot);
            cq_intent = false;
        }
        let manual_cq_slot_parity = config.behavior.cq_slot == 1;
        if cq_intent && !qso.is_manual_cq_active() {
            qso.start_manual_cq(manual_cq_slot_parity);
        } else if !cq_intent && qso.is_manual_cq_active() {
            qso.stop_manual_cq();
        }
        sync_cq_to_ui(&state, qso.is_manual_cq_active(), &mut last_sm_cq);

        if let qso::Action::Transmit { text } = qso.next_action(parity) {
            let (tx_enabled, tx_power) = state
                .lock()
                .map(|guard| (guard.tx_enabled, guard.tx_power_percent))
                .unwrap_or((true, 50));
            if tx_enabled {
                let _ = capture.take();
                TxRecorder {
                    run_log: &mut run_log_store,
                    right_lines: &mut right_lines,
                    last_right_slot: &mut last_right_slot,
                    state: &state,
                    freq_mhz,
                    mode: &mode_for_ui,
                    mem_lines,
                }
                .record(index, parity, tx_audio_hz, &text);
                if let Ok(mut guard) = state.lock() {
                    guard.tx_active = true;
                }
                wait_for_ui_render(&state, Duration::from_millis(500), &shutdown);
                play_transmit_message(&audio_io, &rig, &config, &text, tx_power, &shutdown);
                if let Ok(mut guard) = state.lock() {
                    guard.tx_active = false;
                }
                let _ = capture.take();
            }
        }

        while let Some(done) = qso.take_completed() {
            let (date, time) = logs::slot_to_adif_dt(done.start_slot);
            let rec = logs::QsoRecord {
                call: done.call.clone(),
                gridsquare: done.grid.clone(),
                mode: mode_for_adif.clone(),
                freq_mhz,
                qso_date: date,
                time_on: time,
                rst_sent: qso::format_snr(done.their_snr.unwrap_or(-10)),
                rst_rcvd: qso::format_snr(done.my_snr.unwrap_or(-10)),
                station_callsign: my_call.clone(),
            };
            if let Err(e) = qso_log_store.append(&rec) {
                eprintln!("qso log write failed: {e}");
            } else {
                spawn_lotw_after_qso(&config, &rec);
            }
            if let Err(e) = worked_calls_log.insert(&done.call) {
                eprintln!("worked calls log write failed: {e}");
            }
            worked_set.insert(done.call.clone());
            if let Some(d) = ui::feed::dxcc_prefix_for_call(&done.call) {
                worked_dxcc.insert(d.clone());
                qso.insert_worked_dxcc(d);
            }
            if let Some(ref g) = done.grid {
                worked_grids.insert(g.clone());
                qso.insert_worked_grid(g.clone());
                if let Err(e) = worked_grids_log.insert(g) {
                    eprintln!("worked grids log write failed: {e}");
                }
            }
        }

        sync_cq_to_ui(&state, qso.is_manual_cq_active(), &mut last_sm_cq);
    }

    drop(capture);
    let _ = ui_thread.join();
    Ok(())
}

fn sync_cq_to_ui(state: &Arc<Mutex<ui::UiState>>, active: bool, last: &mut bool) {
    if active != *last {
        state.lock().unwrap().pending_cq = active;
        *last = active;
    }
}

/// Waits for the UI render generation to catch up with the newest state update.
fn wait_for_ui_render(
    state: &Arc<Mutex<ui::UiState>>,
    timeout: Duration,
    shutdown: &Arc<AtomicBool>,
) -> bool {
    let target = {
        let s = state.lock().unwrap();
        s.render_gen
    };
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if shutdown.load(Ordering::Relaxed) {
            return false;
        }
        let done = {
            let s = state.lock().unwrap();
            s.rendered_gen >= target
        };
        if done {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Waits until the next UTC slot boundary, while allowing shutdown checks every 20ms.
fn wait_until_next_slot_boundary(slot: Duration, shutdown: &Arc<AtomicBool>) -> bool {
    let wait = modem::time_until_next_boundary(SystemTime::now(), slot);
    if wait.is_zero() {
        return !shutdown.load(Ordering::Relaxed);
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if shutdown.load(Ordering::Relaxed) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        thread::sleep(remaining.min(Duration::from_millis(20)));
    }
    !shutdown.load(Ordering::Relaxed)
}

/// Writes outgoing FT8 messages to the TX pane, the UI state and the run log.
struct TxRecorder<'a> {
    run_log: &'a mut logs::RunLog,
    right_lines: &'a mut VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)>,
    last_right_slot: &'a mut Option<u64>,
    state: &'a Arc<Mutex<ui::UiState>>,
    freq_mhz: f64,
    mode: &'a str,
    mem_lines: usize,
}

impl TxRecorder<'_> {
    fn record(&mut self, index: u64, parity: bool, freq_hz: f32, text: &str) {
        if *self.last_right_slot != Some(index) {
            self.right_lines.push_back((
                ui::feed::format_divider_line(index, self.freq_mhz, self.mode),
                None,
                None,
            ));
            trim_right_lines(self.right_lines, self.mem_lines);
            *self.last_right_slot = Some(index);
        }
        self.right_lines.push_back((
            ui::feed::format_tx_line(index, freq_hz, text),
            None,
            Some(index),
        ));
        trim_right_lines(self.right_lines, self.mem_lines);
        if let Err(e) = self.run_log.append_tx(index, parity, freq_hz, text) {
            eprintln!("run log write failed: {e}");
        }
        let mut guard = self.state.lock().unwrap();
        guard.set_right_lines(self.right_lines.iter().cloned().collect());
    }
}

fn trim_right_lines(
    lines: &mut VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)>,
    limit: usize,
) {
    while lines.len() > limit {
        lines.pop_front();
    }
}

/// Synthesizes and plays a single outgoing FT8 message.
fn play_transmit_message(
    audio_io: &audio::AudioIo,
    rig: &engine::RigHandle,
    config: &config::Config,
    text: &str,
    power_percent: u8,
    shutdown: &Arc<AtomicBool>,
) {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() != 3 {
        return;
    }
    let msg77 = match pack77(p[0], p[1], p[2]) {
        Some(m) => m,
        None => return,
    };
    let mut tx_config = config.tx.clone();
    tx_config.amplitude = ui::amplitude_for_percent(power_percent);
    let pcm = modem::synthesize_for_protocol(&config.frequency.protocol, &msg77, &tx_config);
    if let Err(error) = engine::transmit_with_ptt(
        rig,
        audio_io,
        &pcm,
        config.tx.sample_rate,
        config.audio.soundcard_output.as_deref(),
        &config.radio.ptt_method,
        shutdown,
    ) {
        eprintln!("transmit failed: {error}");
    }
}

/// Uploads a freshly logged QSO to LoTW and/or downloads confirmations when enabled.
fn spawn_lotw_after_qso(config: &config::Config, rec: &logs::QsoRecord) {
    if !config.lotw.enabled || (!config.lotw.auto_upload && !config.lotw.auto_download) {
        return;
    }
    let lotw_config = config.lotw.clone();
    let adif_dir = PathBuf::from(&config.logging.adif_log_dir);
    let qso_date = rec.qso_date.clone();
    thread::spawn(move || {
        if lotw_config.auto_upload {
            let file = adif_dir.join(format!(
                "qso-{}-{}-{}.adi",
                qso_date.get(0..4).unwrap_or("0000"),
                qso_date.get(4..6).unwrap_or("00"),
                qso_date.get(6..8).unwrap_or("00")
            ));
            if let Err(error) = lotw::sign_and_upload(&lotw_config, &file) {
                eprintln!("LoTW upload failed: {error}");
            }
        }
        if lotw_config.auto_download {
            let target = adif_dir.join("lotw-qsl.adi");
            if let Err(error) = lotw::download_confirmed(&lotw_config, "1990-01-01", &target) {
                eprintln!("LoTW download failed: {error}");
            }
        }
    });
}

fn auto_mode_enabled(state: &Arc<Mutex<ui::UiState>>) -> bool {
    state
        .lock()
        .map(|guard| guard.auto_enabled)
        .unwrap_or(false)
}

/// Keeps the dashboard rig panel in sync and applies tuning requests from the UI.
fn rig_poll_loop(
    rig: engine::RigHandle,
    state: Arc<Mutex<ui::UiState>>,
    shutdown: Arc<AtomicBool>,
) {
    const POLL_INTERVAL: Duration = Duration::from_millis(400);
    while !shutdown.load(Ordering::Relaxed) {
        let (pending_frequency, pending_mode) = {
            match state.lock() {
                Ok(mut guard) => (
                    guard.rig.pending_frequency_hz.take(),
                    guard.rig.pending_mode.take(),
                ),
                Err(_) => break,
            }
        };
        let mut error: Option<String> = None;
        if let Some(hz) = pending_frequency
            && let Err(e) = rig.set_frequency_hz(hz)
        {
            error = Some(e.to_string());
        }
        if let Some(mode_setting) = pending_mode {
            let mode = engine::rig_mode_from_setting(&mode_setting);
            if let Err(e) = rig.set_mode(mode) {
                error = Some(e.to_string());
            }
        }
        let frequency = rig.frequency_hz();
        let mode = rig.mode();
        let connected = frequency.is_ok() && mode.is_ok();
        if let Ok(mut guard) = state.lock() {
            guard.rig.connected = connected;
            if let Ok(hz) = frequency {
                guard.rig.frequency_hz = Some(hz);
            }
            if let Ok(current_mode) = mode {
                guard.rig.mode = Some(match current_mode {
                    rig::RigMode::Usb => "USB".to_string(),
                    rig::RigMode::Lsb => "LSB".to_string(),
                    rig::RigMode::DataUpper => "Data/Pkt".to_string(),
                    rig::RigMode::DataLower => "Data-L".to_string(),
                    rig::RigMode::None => "None".to_string(),
                });
            }
            guard.rig.last_error = error;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Resamples PCM samples from one sample rate to another using linear interpolation.
fn resample_pcm_linear(input: Vec<i16>, from: u32, to: u32) -> Vec<i16> {
    if from == to || input.is_empty() {
        return input;
    }
    let ratio = from as f64 / to as f64;
    let out_len = (input.len() as f64 / ratio).round() as usize;
    (0..out_len)
        .map(|i| {
            let src = i as f64 * ratio;
            let idx = src.floor() as usize;
            let frac = src - idx as f64;
            let a = input.get(idx).copied().unwrap_or(0) as f64;
            let b = input.get(idx + 1).copied().unwrap_or(a as i16) as f64;
            (a + (b - a) * frac).round() as i16
        })
        .collect()
}
