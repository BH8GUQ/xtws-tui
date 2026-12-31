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
mod check;
mod config;
mod daemon;
mod dxcc;
mod engine;
mod logs;
mod lotw;
mod lua_script;
mod modem;
mod qso;
mod rig;
mod script_tool;
mod ui;

/// Resolves config.toml from XTWS_CONFIG, current directory, executable directory,
/// or the build-time source tree as a last resort.
fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("XTWS_CONFIG") {
        return PathBuf::from(path);
    }
    let cwd = PathBuf::from("config/config.toml");
    if cwd.is_file() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside = dir.join("config/config.toml");
        if beside.is_file() {
            return beside;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("config")
        .join("config.toml")
}

/// Program entry point.
pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--debug-script") {
        unsafe {
            std::env::set_var("XTWS_DEBUG_SCRIPT", "1");
        }
    }
    if args.iter().any(|arg| arg == "--check") {
        let config_file = config::ConfigFile::new(config_path());
        let config = match config_file.load() {
            Ok(config) => config,
            Err(error) => {
                println!("[FAIL] config: {error}");
                std::process::exit(1);
            }
        };
        if !check::run_check(&config) {
            std::process::exit(1);
        }
        return;
    }
    if let Some(position) = args.iter().position(|arg| arg == "--test-script") {
        let Some(path) = args.get(position + 1) else {
            eprintln!("--test-script requires a candidate JSON path");
            std::process::exit(2);
        };
        let config_file = config::ConfigFile::new(config_path());
        let config = match config_file.load() {
            Ok(config) => config,
            Err(error) => {
                eprintln!("config load failed: {error}");
                std::process::exit(1);
            }
        };
        let script_path = config.auto_reply.script_path.trim();
        if script_path.is_empty() {
            eprintln!("auto_reply.script_path is empty");
            std::process::exit(1);
        }
        if let Err(error) = dxcc::init_default() {
            eprintln!("warning: dxcc table not loaded: {error}");
        }
        if let Err(error) = script_tool::run_test_script(path, script_path) {
            eprintln!("test-script failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(position) = args.iter().position(|arg| arg == "--wav") {
        let Some(path) = args.get(position + 1) else {
            eprintln!("--wav requires a WAV file path");
            std::process::exit(2);
        };
        if let Err(error) = run_wav(path) {
            eprintln!("wav decode failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|arg| arg == "--headless") {
        if let Err(error) = run_application(true) {
            eprintln!("fatal: {error}");
            std::process::exit(1);
        }
        return;
    }
    let no_tui = args.iter().any(|arg| arg == "--no-tui")
        || !std::io::IsTerminal::is_terminal(&std::io::stdout());
    let result = if no_tui {
        run_headless()
    } else {
        run_application(false)
    };
    if let Err(e) = result {
        eprintln!("fatal: {e}");
        std::process::exit(1);
    }
}

/// Decodes one 12 kHz audio slot from a PCM WAV file and exits.
fn run_wav(path: &str) -> Result<(), Box<dyn Error>> {
    use std::io::Write;
    let config_file = config::ConfigFile::new(config_path());
    let config = config_file.load()?;
    let _lock =
        daemon::InstanceLock::acquire().map_err(|error| -> Box<dyn Error> { error.into() })?;
    let protocol = config.frequency.protocol.clone();
    let slot = modem::slot_for_protocol(&protocol);
    let target_rate = 12_000u32;
    let expected_len = (slot.as_secs_f64() * target_rate as f64) as usize;
    let (rate, raw) = read_wav(path)?;
    let mut pcm = if rate != target_rate {
        resample_pcm_linear(raw, rate, target_rate)
    } else {
        raw
    };
    if pcm.len() > expected_len {
        pcm.truncate(expected_len);
    }
    if pcm.len() < expected_len * 3 / 4 {
        return Err(format!("WAV is shorter than 3/4 of a {protocol} slot").into());
    }
    condition_pcm(&mut pcm);
    let mut decoder =
        modem::SlotDecoder::for_protocol_with_priority(&protocol, &config.decode.priority);
    let results = decoder.decode(&pcm);
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for row in results {
        writeln!(
            out,
            "{:+.0}\t{:.1}\t{:+.2}\t{}",
            row.snr_db, row.freq_hz, row.dt_sec, row.text
        )?;
    }
    Ok(())
}

/// Reads a 16-bit mono/stereo PCM WAV file; stereo is averaged to mono.
fn read_wav(path: &str) -> Result<(u32, Vec<i16>), Box<dyn Error>> {
    let bytes = std::fs::read(path)?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut rate = 0u32;
    let mut channels = 0u16;
    let mut bits = 0u16;
    let mut data: Option<&[u8]> = None;
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into()?) as usize;
        let start = offset + 8;
        let end = start.saturating_add(size).min(bytes.len());
        if id == b"fmt " && end - start >= 16 {
            let fmt = &bytes[start..end];
            if u16::from_le_bytes([fmt[0], fmt[1]]) != 1 {
                return Err("only PCM WAV is supported".into());
            }
            channels = u16::from_le_bytes([fmt[2], fmt[3]]);
            rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
            bits = u16::from_le_bytes([fmt[14], fmt[15]]);
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        offset = start.saturating_add(size).saturating_add(size % 2);
    }
    if bits != 16 || rate == 0 || !(channels == 1 || channels == 2) {
        return Err("need 16-bit mono/stereo PCM WAV".into());
    }
    let data = data.ok_or("WAV has no data chunk")?;
    let samples: Vec<i16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    let mono = if channels == 2 {
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| ((i32::from(pair[0]) + i32::from(pair[1])) / 2) as i16)
            .collect()
    } else {
        samples
    };
    Ok((rate, mono))
}

/// Reopens the capture stream with linear backoff after a device error.
fn reopen_capture(
    audio_io: &audio::AudioIo,
    rate: u32,
    input: Option<&str>,
) -> Option<audio::CaptureStream> {
    for attempt in 1..=5u32 {
        match audio_io.start_capture(rate, input) {
            Ok(stream) => {
                eprintln!("audio capture reconnected (attempt {attempt})");
                return Some(stream);
            }
            Err(error) => {
                eprintln!("audio reconnect attempt {attempt} failed: {error}");
                thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
            }
        }
    }
    None
}

/// Plain-text decode mode (`--no-tui` or piped stdout): one decoded message per line.
fn run_headless() -> Result<(), Box<dyn Error>> {
    use std::io::Write;
    let config_file = config::ConfigFile::new(config_path());
    let config = config_file.load()?;
    let protocol = config.frequency.protocol.clone();
    let slot = modem::slot_for_protocol(&protocol);
    let target_rate = 12_000u32;
    let expected_len = (slot.as_secs_f64() * target_rate as f64) as usize;
    let audio_io = audio::AudioIo::new(&config.audio.backend).map_err(|e| e.to_string())?;
    eprintln!(
        "headless decode on {} ({protocol})",
        audio_io.backend_name()
    );
    eprintln!("inputs: {:?}", audio_io.input_device_names());
    let input_override = std::env::var("XTWS_INPUT").ok();
    let input_name = input_override
        .as_deref()
        .or(config.audio.soundcard_input.as_deref());
    let mut capture = audio_io
        .start_capture(target_rate, input_name)
        .map_err(|e| e.to_string())?;
    let mut decoder =
        modem::SlotDecoder::for_protocol_with_priority(&protocol, &config.decode.priority);
    let shutdown = Arc::new(AtomicBool::new(false));
    daemon::install_interrupt_bridge(Arc::clone(&shutdown));
    let mut dt_monitor = daemon::DtMonitor::new();
    if !wait_until_next_slot_boundary(slot, &shutdown) {
        return Ok(());
    }
    let _ = capture.take();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    loop {
        if !wait_until_next_slot_boundary(slot, &shutdown) {
            break;
        }
        let now = SystemTime::now();
        let index = modem::slot_index_for_time(now, slot);
        let prev_index = index.saturating_sub(1);
        let raw = capture.take();
        let rate = capture.rate();
        let mut pcm = if rate != target_rate {
            resample_pcm_linear(raw, rate, target_rate)
        } else {
            raw
        };
        if pcm.len() > expected_len {
            pcm.drain(..pcm.len() - expected_len);
        }
        if let Some(error) = capture.take_error() {
            eprintln!("capture error: {error}");
            if let Some(fresh) = reopen_capture(&audio_io, target_rate, input_name) {
                capture = fresh;
            }
        }
        if pcm.len() < expected_len * 3 / 4 {
            eprintln!("slot {prev_index}: short audio ({} samples)", pcm.len());
            continue;
        }
        let filter_mode = std::env::var("XTWS_FILTER").unwrap_or_default();
        condition_with_mode(
            &mut pcm,
            if filter_mode.is_empty() {
                "hp80"
            } else {
                &filter_mode
            },
        );
        let peak = pcm.iter().map(|v| i32::from(*v).abs()).max().unwrap_or(0);
        let rms = (pcm
            .iter()
            .map(|v| f64::from(*v) * f64::from(*v))
            .sum::<f64>()
            / pcm.len().max(1) as f64)
            .sqrt();
        eprintln!(
            "slot {prev_index}: len={} peak={peak} rms={rms:.0}",
            pcm.len()
        );
        let results = decoder.decode(&pcm);
        let dts: Vec<f64> = results.iter().map(|d| f64::from(d.dt_sec)).collect();
        if let (Some(warning), _) = dt_monitor.observe(prev_index, &dts) {
            eprintln!("{warning}");
        }
        eprintln!("slot {prev_index}: {} decodes", results.len());
        for d in results {
            writeln!(
                out,
                "{}	{:+.0}	{:.1}	{:+.2}	{}",
                prev_index, d.snr_db, d.freq_hz, d.dt_sec, d.text
            )?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Runs the FT8 application loop: load config, initialize logs/audio, start the TUI,
/// then keep processing slot-based decode and transmit cycles until shutdown.
fn run_application(headless: bool) -> Result<(), Box<dyn Error>> {
    let config_file = config::ConfigFile::new(config_path());
    let config = config_file.load()?;
    let _lock =
        daemon::InstanceLock::acquire().map_err(|error| -> Box<dyn Error> { error.into() })?;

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

    let protocol = config.frequency.protocol.clone();
    let slot = modem::slot_for_protocol(&protocol);
    let slot_secs = slot.as_secs_f64();
    let mut run_log_store = logs::RunLog::new_with_slot_secs(
        PathBuf::from(&config.logging.run_log_dir),
        config.logging.run_keep_days,
        config.logging.run_memory_lines,
        slot_secs,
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
    let mut freq_mhz = config.frequency.dial_mhz;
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
    let ui_thread = if headless {
        drop(feed);
        None
    } else {
        Some(thread::spawn(move || {
            let _ = ui::run_tui(ui_state, feed, ui_config, ui_config_copy, ui_shutdown);
        }))
    };
    let mut daemon_log = if headless {
        daemon::install_interrupt_bridge(Arc::clone(&shutdown));
        eprintln!(
            "headless daemon starting: callsign={} protocol={} auto_operator={}",
            config.station.callsign, protocol, config.behavior.auto_operator
        );
        match daemon::DaemonLog::new(&config.logging.run_log_dir) {
            Ok(log) => Some(log),
            Err(error) => {
                eprintln!("daemon log unavailable: {error}");
                None
            }
        }
    } else {
        None
    };
    let mut dt_monitor = daemon::DtMonitor::new();

    let poll_rig = rig.clone();
    let poll_state = Arc::clone(&state);
    let poll_shutdown = Arc::clone(&shutdown);
    let poll_interval = Duration::from_millis(config.radio.poll_interval_ms.max(100));
    thread::spawn(move || rig_poll_loop(poll_rig, poll_state, poll_shutdown, poll_interval));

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
        config.behavior.auto_cq,
        config.behavior.idle_slots_before_cq,
        worked_set.clone(),
        worked_grids.clone(),
        worked_dxcc.clone(),
    );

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
    if headless && lua_scorer.is_none() {
        eprintln!(
            "warning: auto-reply is script-only; configure auto_reply.script_path to reply automatically"
        );
    }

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

    let mut capture = audio_io
        .start_capture(
            config.tx.sample_rate,
            config.audio.soundcard_input.as_deref(),
        )
        .map_err(|e| e.to_string())?;

    let mut decoder =
        modem::SlotDecoder::for_protocol_with_priority(&protocol, &config.decode.priority);
    // Decoder defaults in mfsk_core expect 12 kHz audio regardless of TX soundcard rate.
    let target_rate = 12_000u32;
    let expected_len = (slot.as_secs_f64() * target_rate as f64) as usize;
    let mem_lines = config.logging.run_memory_lines;

    let mut left_lines: VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)> =
        VecDeque::new();
    let mut right_lines: VecDeque<(String, Option<ui::feed::DecodeTag>, Option<u64>)> =
        VecDeque::new();
    let mut last_left_slot: Option<u64> = None;
    let mut last_right_slot: Option<u64> = None;
    let mut last_sm_cq = false;
    let mut skip_decode_slot: Option<u64> = None;
    let mut last_qso_state = String::new();
    let min_tx_seconds = tx_min_seconds(&config);
    let (lotw_tx, lotw_rx) = std::sync::mpsc::channel::<Result<String, String>>();

    if !wait_until_next_slot_boundary(slot, &shutdown) {
        if let Some(handle) = ui_thread {
            let _ = handle.join();
        }
        return Ok(());
    }
    let _ = capture.take();

    loop {
        if shutdown.load(Ordering::Relaxed) {
            break;
        }

        match wait_for_slot_or_manual(slot, &state, &shutdown, min_tx_seconds) {
            SlotWake::Boundary => {
                if let Ok(mut guard) = state.lock() {
                    ui::resume_auto_tx_slot(&mut guard);
                }
            }
            SlotWake::Shutdown => break,
            SlotWake::Manual => {
                let now = SystemTime::now();
                let index = modem::slot_index_for_time(now, slot);
                let parity = modem::slot_parity_for_time(now, slot);
                let (tx_enabled, tx_power) = state
                    .lock()
                    .map(|guard| (guard.tx_enabled, guard.tx_power_percent))
                    .unwrap_or((true, 50));
                let remaining = remaining_slot_seconds(slot);
                if let Some(text) = take_state_flag(&state, |guard| guard.pending_tx.take()) {
                    if tx_enabled && remaining >= min_tx_seconds {
                        if let Ok(mut guard) = state.lock() {
                            guard.tx_active = true;
                        }
                        let played = play_transmit_message(
                            &audio_io, &rig, &config, &text, tx_power, &shutdown,
                        );
                        if let Ok(mut guard) = state.lock() {
                            guard.tx_active = false;
                        }
                        match played {
                            Ok(()) => {
                                TxRecorder {
                                    run_log: &mut run_log_store,
                                    right_lines: &mut right_lines,
                                    last_right_slot: &mut last_right_slot,
                                    state: &state,
                                    freq_mhz,
                                    mode: &mode_for_ui,
                                    mem_lines,
                                }
                                .record(
                                    index,
                                    parity,
                                    tx_audio_hz,
                                    &text,
                                );
                                skip_decode_slot = Some(index);
                                let _ = capture.take();
                                if let Ok(mut guard) = state.lock() {
                                    guard.status_message = Some(format!("manual TX: {text}"));
                                }
                            }
                            Err(error) => eprintln!("manual transmit failed: {error}"),
                        }
                    } else if let Ok(mut guard) = state.lock() {
                        guard.status_message = Some(format!("too late to send this slot: {text}"));
                    }
                    if let Ok(mut guard) = state.lock() {
                        ui::resume_auto_tx_slot(&mut guard);
                    }
                    sync_qso_to_ui(&state, &qso, &mut last_qso_state);
                    continue;
                }
                let pending = {
                    match state.lock() {
                        Ok(mut guard) => (
                            guard.pending.take(),
                            guard.pending_cq,
                            guard.dx_grid.clone(),
                        ),
                        Err(_) => break,
                    }
                };
                if let Some((call, rx_slot)) = pending.0 {
                    let rx_parity = rx_slot % 2 == 1;
                    qso.start_manual_qso(call, pending.2, rx_parity, rx_slot);
                    sync_qso_to_ui(&state, &qso, &mut last_qso_state);
                    if tx_enabled
                        && remaining >= min_tx_seconds
                        && let Some(action @ qso::Action::Transmit { .. }) =
                            qso.next_action_if(tx_enabled, parity)
                    {
                        let text = match &action {
                            qso::Action::Transmit { text } => text.clone(),
                            qso::Action::Receive => String::new(),
                        };
                        if let Ok(mut guard) = state.lock() {
                            guard.tx_active = true;
                        }
                        let played = play_transmit_message(
                            &audio_io, &rig, &config, &text, tx_power, &shutdown,
                        );
                        if let Ok(mut guard) = state.lock() {
                            guard.tx_active = false;
                        }
                        match played {
                            Ok(()) => {
                                qso.on_tx_played(&action, parity);
                                TxRecorder {
                                    run_log: &mut run_log_store,
                                    right_lines: &mut right_lines,
                                    last_right_slot: &mut last_right_slot,
                                    state: &state,
                                    freq_mhz,
                                    mode: &mode_for_ui,
                                    mem_lines,
                                }
                                .record(
                                    index,
                                    parity,
                                    tx_audio_hz,
                                    &text,
                                );
                                skip_decode_slot = Some(index);
                                let _ = capture.take();
                            }
                            Err(error) => eprintln!("manual transmit failed: {error}"),
                        }
                    }
                    sync_qso_to_ui(&state, &qso, &mut last_qso_state);
                    continue;
                }
                continue;
            }
        }

        let now = SystemTime::now();
        let index = modem::slot_index_for_time(now, slot);
        let parity = modem::slot_parity_for_time(now, slot);
        let prev_index = index.saturating_sub(1);
        let prev_parity = !parity;

        let raw = capture.take();
        let rate = capture.rate();
        let mut pcm = if rate != target_rate {
            resample_pcm_linear(raw, rate, target_rate)
        } else {
            raw
        };
        if pcm.len() > expected_len {
            pcm.drain(..pcm.len() - expected_len);
        }
        if pcm.len() >= expected_len * 3 / 4 {
            condition_pcm(&mut pcm);
        }
        if let Ok(guard) = state.lock()
            && let Some(hz) = guard.rig.frequency_hz
        {
            freq_mhz = hz as f64 / 1_000_000.0;
        }
        if let Some(error) = capture.take_error() {
            eprintln!("capture error: {error}");
            if let Some(fresh) = reopen_capture(
                &audio_io,
                config.tx.sample_rate,
                config.audio.soundcard_input.as_deref(),
            ) {
                capture = fresh;
            }
        }

        let tx_slot_was_ours = skip_decode_slot == Some(prev_index);
        if tx_slot_was_ours {
            skip_decode_slot = None;
        }
        if !tx_slot_was_ours && pcm.len() >= expected_len * 3 / 4 {
            let priority = match state.lock() {
                Ok(guard) => guard.settings.config.decode.priority.clone(),
                Err(_) => break,
            };
            decoder.set_priority(&priority);
            let target_call = qso.target_call().map(str::to_string);
            let target_grid = qso.target_grid().map(str::to_string);
            decoder.set_qso_ap_hint(&my_call, target_call.as_deref(), target_grid.as_deref());
            let results = decoder.decode(&pcm);
            let decoded_count = results.len();
            if headless {
                use std::io::Write;
                let dts: Vec<f64> = results.iter().map(|d| f64::from(d.dt_sec)).collect();
                let (warning, inhibit) = dt_monitor.observe(prev_index, &dts);
                if let Some(warning) = warning {
                    eprintln!("{warning}");
                    if let Some(log) = daemon_log.as_mut() {
                        log.event(
                            "dt_warning",
                            &[("slot", &prev_index.to_string()), ("message", &warning)],
                        );
                    }
                }
                if inhibit {
                    let disabled = match state.lock() {
                        Ok(mut guard) => {
                            let was_enabled = guard.tx_enabled;
                            guard.tx_enabled = false;
                            was_enabled
                        }
                        Err(_) => false,
                    };
                    if disabled {
                        eprintln!(
                            "TX disabled: decoded DT exceeds 1s; check clock or audio timing"
                        );
                        if let Some(log) = daemon_log.as_mut() {
                            log.event("tx_inhibited", &[("reason", "dt_over_1s")]);
                        }
                    }
                }
                let stdout = std::io::stdout();
                let mut out = stdout.lock();
                for d in &results {
                    let _ = writeln!(
                        out,
                        "{}\t{:+.0}\t{:.1}\t{:+.2}\t{}",
                        prev_index, d.snr_db, d.freq_hz, d.dt_sec, d.text
                    );
                    if let Some(log) = daemon_log.as_mut() {
                        log.event(
                            "decode",
                            &[
                                ("slot", &prev_index.to_string()),
                                ("snr", &format!("{:+.0}", d.snr_db)),
                                ("freq", &format!("{:.1}", d.freq_hz)),
                                ("dt", &format!("{:+.2}", d.dt_sec)),
                                ("text", &d.text),
                            ],
                        );
                    }
                }
                let _ = out.flush();
            }
            qso.on_decode(&results, prev_parity, prev_index);
            if !auto_mode_enabled(&state) && qso.state_name() == "CQ" && !qso.is_manual_cq_active()
            {
                qso.stop_manual_cq();
            }
            let previous_qso_state = last_qso_state.clone();
            sync_qso_to_ui(&state, &qso, &mut last_qso_state);
            if headless {
                if previous_qso_state != last_qso_state {
                    eprintln!("qso state: {} -> {}", previous_qso_state, last_qso_state);
                    if let Some(log) = daemon_log.as_mut() {
                        log.event(
                            "qso_state",
                            &[("from", &previous_qso_state), ("to", &last_qso_state)],
                        );
                    }
                }
                if let Some(log) = daemon_log.as_ref() {
                    log.heartbeat(prev_index, decoded_count, &last_qso_state);
                }
            }
            if auto_mode_enabled(&state) && qso.state_name() == "Idle" && !qso.is_manual_cq_active()
            {
                let candidates = auto_reply::extract_cq_candidates(&results, &my_call);
                if !candidates.is_empty() {
                    let worked_ctx = auto_reply::WorkedContext {
                        calls: worked_set.clone(),
                        grids: worked_grids.clone(),
                        dxcc: worked_dxcc.clone(),
                        my_grid: config.station.grid.clone(),
                    };
                    let outcome = auto_reply::evaluate_with_script(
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
                            ui_guard.dx_grid = Some(selected.candidate.grid.clone());
                        }
                        qso.start_manual_qso(
                            selected.candidate.call.clone(),
                            Some(selected.candidate.grid.clone()),
                            prev_parity,
                            prev_index,
                        );
                        sync_qso_to_ui(&state, &qso, &mut last_qso_state);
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

        while let Ok(result) = lotw_rx.try_recv() {
            if let Ok(mut guard) = state.lock() {
                ui::log_view::apply_lotw_result(&mut guard, result);
            }
        }
        let pending = {
            let mut s = state.lock().unwrap();
            let pending_reply = s.pending.take();
            let desired_cq = s.pending_cq;
            let grid = s.dx_grid.clone();
            (pending_reply, desired_cq, grid)
        };
        let mut cq_intent = pending.1;
        if let Some((call, rx_slot)) = pending.0 {
            let rx_parity = rx_slot % 2 == 1;
            qso.start_manual_qso(call, pending.2, rx_parity, rx_slot);
            cq_intent = false;
        }
        let manual_cq_slot_parity = config.behavior.cq_slot == 1;
        if cq_intent && !qso.is_manual_cq_active() {
            qso.start_manual_cq(manual_cq_slot_parity, index);
        } else if !cq_intent && qso.is_manual_cq_active() {
            qso.stop_manual_cq();
        }
        sync_qso_to_ui(&state, &qso, &mut last_qso_state);
        let lotw_intent = state
            .lock()
            .ok()
            .and_then(|mut guard| guard.pending_lotw.take());
        if let Some(intent) = lotw_intent {
            let lotw_config = config.lotw.clone();
            let adif_dir = PathBuf::from(&config.logging.adif_log_dir);
            let sender = lotw_tx.clone();
            thread::spawn(move || {
                let result = if intent == "download" {
                    lotw::download_confirmed(
                        &lotw_config,
                        "1990-01-01",
                        &adif_dir.join("lotw-qsl.adi"),
                    )
                    .map(|_| "LoTW download complete".to_string())
                } else if let Some(path) = intent.strip_prefix("upload:") {
                    lotw::sign_and_upload(&lotw_config, &PathBuf::from(path))
                } else {
                    Ok("nothing to do".into())
                };
                let _ = sender.send(result);
            });
        }
        sync_cq_to_ui(&state, qso.is_manual_cq_active(), &mut last_sm_cq);

        let (tx_enabled, tx_power) = state
            .lock()
            .map(|guard| (guard.tx_enabled, guard.tx_power_percent))
            .unwrap_or((true, 50));
        let boundary_manual = take_state_flag(&state, |guard| guard.pending_tx.take());
        if let Some(text) = boundary_manual {
            let remaining = remaining_slot_seconds(slot);
            if tx_enabled && remaining >= min_tx_seconds {
                if let Ok(mut guard) = state.lock() {
                    guard.tx_active = true;
                }
                let played =
                    play_transmit_message(&audio_io, &rig, &config, &text, tx_power, &shutdown);
                if let Ok(mut guard) = state.lock() {
                    guard.tx_active = false;
                }
                match played {
                    Ok(()) => {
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
                        skip_decode_slot = Some(index);
                        let _ = capture.take();
                    }
                    Err(error) => eprintln!("manual transmit failed: {error}"),
                }
            } else if let Ok(mut guard) = state.lock() {
                guard.status_message = Some(format!("too late to send this slot: {text}"));
            }
            if let Ok(mut guard) = state.lock() {
                ui::resume_auto_tx_slot(&mut guard);
            }
            sync_qso_to_ui(&state, &qso, &mut last_qso_state);
        } else if let Some(action @ qso::Action::Transmit { .. }) =
            qso.next_action_if(tx_enabled, parity)
        {
            let text = match &action {
                qso::Action::Transmit { text } => text.clone(),
                qso::Action::Receive => String::new(),
            };
            if let Ok(mut guard) = state.lock() {
                guard.tx_active = true;
            }
            let played =
                play_transmit_message(&audio_io, &rig, &config, &text, tx_power, &shutdown);
            if let Ok(mut guard) = state.lock() {
                guard.tx_active = false;
            }
            match played {
                Ok(()) => {
                    qso.on_tx_played(&action, parity);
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
                    skip_decode_slot = Some(index);
                    let _ = capture.take();
                    sync_qso_to_ui(&state, &qso, &mut last_qso_state);
                }
                Err(error) => {
                    eprintln!("transmit failed: {error}");
                }
            }
        }

        while let Some(done) = qso.take_completed() {
            let (date, time) = logs::slot_to_adif_dt(done.start_slot, slot_secs);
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

        sync_qso_to_ui(&state, &qso, &mut last_qso_state);
        sync_cq_to_ui(&state, qso.is_manual_cq_active(), &mut last_sm_cq);
    }

    drop(capture);
    if let Some(handle) = ui_thread {
        let _ = handle.join();
    }
    if headless {
        eprintln!("headless daemon stopped");
    }
    Ok(())
}

fn sync_cq_to_ui(state: &Arc<Mutex<ui::UiState>>, active: bool, last: &mut bool) {
    if active != *last {
        state.lock().unwrap().pending_cq = active;
        *last = active;
    }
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
) -> Result<(), String> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() != 3 {
        return Err(format!("invalid TX message '{text}'"));
    }
    let msg77 = pack77(p[0], p[1], p[2]).ok_or_else(|| format!("pack77 failed for '{text}'"))?;
    let mut tx_config = config.tx.clone();
    tx_config.amplitude = ui::amplitude_for_percent(power_percent);
    let pcm = modem::synthesize_for_protocol(&config.frequency.protocol, &msg77, &tx_config);
    engine::transmit_with_ptt(
        rig,
        audio_io,
        &pcm,
        config.tx.sample_rate,
        config.audio.soundcard_output.as_deref(),
        &config.radio.ptt_method,
        shutdown,
    )
}

/// Uploads a freshly logged QSO to LoTW and/or downloads confirmations when enabled.
static LOTW_LOCK: Mutex<()> = Mutex::new(());

fn spawn_lotw_after_qso(config: &config::Config, rec: &logs::QsoRecord) {
    if !config.lotw.enabled || (!config.lotw.auto_upload && !config.lotw.auto_download) {
        return;
    }
    let lotw_config = config.lotw.clone();
    let adif_dir = PathBuf::from(&config.logging.adif_log_dir);
    let qso_date = rec.qso_date.clone();
    thread::spawn(move || {
        let _guard = LOTW_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    poll_interval: Duration,
) {
    while !shutdown.load(Ordering::Relaxed) {
        let (pending_frequency, pending_mode) = match state.lock() {
            Ok(guard) => (
                guard.rig.pending_frequency_hz,
                guard.rig.pending_mode.clone(),
            ),
            Err(_) => break,
        };
        let mut error: Option<String> = None;
        if let Some(hz) = pending_frequency {
            match rig.set_frequency_hz(hz) {
                Ok(()) => {
                    if let Ok(mut guard) = state.lock()
                        && guard.rig.pending_frequency_hz == Some(hz)
                    {
                        guard.rig.pending_frequency_hz = None;
                    }
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        if let Some(mode_setting) = pending_mode {
            let mode = engine::rig_mode_from_setting(&mode_setting);
            match rig.set_mode(mode) {
                Ok(()) => {
                    if let Ok(mut guard) = state.lock()
                        && guard.rig.pending_mode.as_deref() == Some(mode_setting.as_str())
                    {
                        guard.rig.pending_mode = None;
                    }
                }
                Err(e) => error = Some(e.to_string()),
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
            if error.is_some() {
                guard.rig.last_error = error;
            }
        }
        thread::sleep(poll_interval);
    }
}

enum SlotWake {
    Boundary,
    Manual,
    Shutdown,
}

fn remaining_slot_seconds(slot: Duration) -> f64 {
    let rem = modem::time_until_next_boundary(SystemTime::now(), slot);
    if rem.is_zero() {
        slot.as_secs_f64()
    } else {
        rem.as_secs_f64()
    }
}

/// // 返回发送一帧并预留 PTT 与音频延迟所需的最短时隙时间。
fn tx_min_seconds(config: &config::Config) -> f64 {
    let (frame, delay) = if config.frequency.protocol.eq_ignore_ascii_case("FT4") {
        (5.76, config.tx.ft4_start_delay_seconds as f64)
    } else {
        (12.64, config.tx.ft8_start_delay_seconds as f64)
    };
    frame + delay.max(0.0) + 0.45
}

/// // 等待下一个时隙边界，或在手动消息仍能完整发出时提前唤醒。
fn wait_for_slot_or_manual(
    slot: Duration,
    state: &Arc<Mutex<ui::UiState>>,
    shutdown: &Arc<AtomicBool>,
    min_tx_seconds: f64,
) -> SlotWake {
    let wait = modem::time_until_next_boundary(SystemTime::now(), slot);
    if wait.is_zero() {
        return if shutdown.load(Ordering::Relaxed) {
            SlotWake::Shutdown
        } else {
            SlotWake::Boundary
        };
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if shutdown.load(Ordering::Relaxed) {
            return SlotWake::Shutdown;
        }
        let remaining = remaining_slot_seconds(slot);
        let has_manual = state
            .lock()
            .map(|guard| guard.pending_tx.is_some() || guard.pending.is_some())
            .unwrap_or(false);
        if has_manual && remaining >= min_tx_seconds {
            return SlotWake::Manual;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        thread::sleep(left.min(Duration::from_millis(10)));
    }
    if shutdown.load(Ordering::Relaxed) {
        SlotWake::Shutdown
    } else {
        SlotWake::Boundary
    }
}

/// // 将状态机的当前发射槽、对方呼号网格与信号报告同步到界面状态。
fn sync_qso_to_ui(
    state: &Arc<Mutex<ui::UiState>>,
    qso: &qso::QsoStateMachine,
    last_state: &mut String,
) {
    let name = qso.state_name().to_string();
    let changed = name != *last_state;
    let slot = qso.active_tx_slot();
    let dx = qso.target_call().map(str::to_string);
    let grid = qso.target_grid().map(str::to_string);
    let report = qso.their_snr();
    let rreport = qso.my_snr();
    if let Ok(mut guard) = state.lock() {
        guard.active_tx_slot = slot;
        if changed || !guard.tx_slot_manual {
            guard.tx_slot = slot;
        }
        if changed {
            guard.tx_slot_manual = false;
        }
        if let Some(call) = dx {
            guard.dx_call = Some(call);
        }
        if let Some(grid) = grid {
            guard.dx_grid = Some(grid);
        }
        if let Some(value) = report {
            guard.dx_report = Some(value);
        }
        if let Some(value) = rreport {
            guard.dx_rreport = Some(value);
        }
    }
    *last_state = name;
}

fn take_state_flag(
    state: &Arc<Mutex<ui::UiState>>,
    pick: impl FnOnce(&mut ui::UiState) -> Option<String>,
) -> Option<String> {
    state.lock().ok().and_then(|mut guard| pick(&mut guard))
}

/// Optional input conditioning: DC/low-frequency high-pass and hot-signal gain.
fn highpass_pcm(pcm: &mut [i16], cutoff_hz: f64) {
    let sample_rate = 12_000.0f64;
    let q = 0.707f64;
    let w0 = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate;
    let alpha = w0.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let b0 = (1.0 + w0.cos()) / 2.0 / a0;
    let b1 = -(1.0 + w0.cos()) / a0;
    let b2 = b0;
    let a1 = -2.0 * w0.cos() / a0;
    let a2 = (1.0 - alpha) / a0;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for sample in pcm.iter_mut() {
        let x = f64::from(*sample);
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x;
        y2 = y1;
        y1 = y;
        *sample = y.round().clamp(-32768.0, 32767.0) as i16;
    }
}

fn normalize_pcm(pcm: &mut [i16]) {
    let peak = pcm
        .iter()
        .map(|value| i32::from(*value).abs())
        .max()
        .unwrap_or(0);
    if peak > 12_000 {
        let gain = 12_000.0 / f64::from(peak);
        for sample in pcm.iter_mut() {
            *sample = (f64::from(*sample) * gain).round() as i16;
        }
    }
}

/// // 对输入音频做高通与峰值归一化，降低削波和低频噪声影响。
fn condition_pcm(pcm: &mut [i16]) {
    highpass_pcm(pcm, 80.0);
    normalize_pcm(pcm);
}

fn condition_with_mode(pcm: &mut [i16], mode: &str) {
    match mode {
        "none" => {}
        "agc" => normalize_pcm(pcm),
        "hp220" => {
            highpass_pcm(pcm, 220.0);
            normalize_pcm(pcm);
        }
        _ => condition_pcm(pcm),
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
