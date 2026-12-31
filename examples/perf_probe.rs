//! Decode performance and sensitivity probe for XTWS-TUI.
//!
//! Run with:
//!   cargo run --release --example perf_probe
//!
//! Optional environment variables:
//!   PROBE_TRIALS=10      sensitivity trials per SNR point
//!   PROBE_RUNTIME=30     runtime benchmark iterations
//!   PROBE_FT4_RUNTIME=15 FT4 runtime benchmark iterations
//!
//! Prints machine-readable lines prefixed with `PROBE` and a human summary.

use mfsk_core::decoder::{Decoder, Depth, SlotInput};
use mfsk_core::engine::tx::{message_to_tones, synthesize_i16};
use mfsk_core::ft4::Ft4;
use mfsk_core::ft8::Ft8;
use mfsk_core::msg::wsjt77::pack77;
use std::env;
use std::fs;
use std::time::Instant;

const SAMPLE_RATE: u32 = 12_000;
const TX_OFFSET_HZ: f32 = 1_500.0;
const FT8_SAMPLES: usize = 180_000; // 15 s
const FT4_SAMPLES: usize = 90_000; // 7.5 s
const NOISE_SIGMA: f64 = 2_500.0;
const NOISE_BASE_DB: f64 = 3.802; // 10*log10(12000 / (2 * 2500))

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gaussian(&mut self) -> f64 {
        // Box-Muller with two uniforms.
        let u1 = ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        let u2 = ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

fn cpu_ticks() -> u64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    if let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) {
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() > 12 {
            let utime: u64 = fields[11].parse().unwrap_or(0);
            let stime: u64 = fields[12].parse().unwrap_or(0);
            return utime + stime;
        }
    }
    0
}

fn status_kb(key: &str) -> u64 {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let value = rest.trim().trim_start_matches(':').trim();
            if let Some(num) = value.split_whitespace().next() {
                return num.parse().unwrap_or(0);
            }
        }
    }
    0
}

fn signal_rms(frame: &[i16]) -> f64 {
    let active: Vec<f64> = frame
        .iter()
        .filter(|&&x| x != 0)
        .map(|&x| f64::from(x))
        .collect();
    if active.is_empty() {
        return 0.0;
    }
    let sum: f64 = active.iter().map(|x| x * x).sum();
    (sum / active.len() as f64).sqrt()
}

/// Builds a slot containing one FT8 signal at the requested SNR (2500 Hz noise bandwidth).
fn build_ft8_slot(snr_db: f64, noise_rng: &mut Rng) -> Vec<i16> {
    let signal_power = NOISE_SIGMA * NOISE_SIGMA * 10f64.powf((snr_db - NOISE_BASE_DB) / 10.0);
    let amplitude = ((2.0 * signal_power).sqrt().round() as i64).clamp(1, 30_000) as i16;
    let msg = pack77("CQ", "JA1ABC", "PM95").expect("pack message");
    let mut frame = synthesize_i16::<Ft8>(&message_to_tones::<Ft8>(&msg), SAMPLE_RATE, TX_OFFSET_HZ, amplitude);
    frame.truncate(FT8_SAMPLES);
    let mut audio = vec![0i16; FT8_SAMPLES];
    for (i, &sample) in frame.iter().enumerate() {
        let noise = noise_rng.gaussian() * NOISE_SIGMA;
        audio[i] = (f64::from(sample) + noise).round().clamp(-32768.0, 32767.0) as i16;
    }
    for slot in audio.iter_mut().skip(frame.len()) {
        *slot = (noise_rng.gaussian() * NOISE_SIGMA).round().clamp(-32768.0, 32767.0) as i16;
    }
    audio
}

fn clean_ft8_slot() -> Vec<i16> {
    let msg = pack77("CQ", "JA1ABC", "PM95").expect("pack message");
    let mut frame = synthesize_i16::<Ft8>(&message_to_tones::<Ft8>(&msg), SAMPLE_RATE, TX_OFFSET_HZ, 16_000);
    frame.resize(FT8_SAMPLES, 0);
    frame
}

fn build_ft4_slot(snr_db: f64, noise_rng: &mut Rng) -> Vec<i16> {
    let signal_power = NOISE_SIGMA * NOISE_SIGMA * 10f64.powf((snr_db - NOISE_BASE_DB) / 10.0);
    let amplitude = ((2.0 * signal_power).sqrt().round() as i64).clamp(1, 30_000) as i16;
    let msg = pack77("CQ", "JA1ABC", "PM95").expect("pack message");
    let mut frame = synthesize_i16::<Ft4>(
        &message_to_tones::<Ft4>(&msg),
        SAMPLE_RATE,
        TX_OFFSET_HZ,
        amplitude,
    );
    frame.truncate(FT4_SAMPLES);
    let mut audio = vec![0i16; FT4_SAMPLES];
    for (i, &sample) in frame.iter().enumerate() {
        let noise = noise_rng.gaussian() * NOISE_SIGMA;
        audio[i] = (f64::from(sample) + noise).round().clamp(-32768.0, 32767.0) as i16;
    }
    for slot in audio.iter_mut().skip(frame.len()) {
        *slot = (noise_rng.gaussian() * NOISE_SIGMA).round().clamp(-32768.0, 32767.0) as i16;
    }
    audio
}

fn clean_ft4_slot() -> Vec<i16> {
    let msg = pack77("CQ", "JA1ABC", "PM95").expect("pack message");
    let mut frame = synthesize_i16::<Ft4>(&message_to_tones::<Ft4>(&msg), SAMPLE_RATE, TX_OFFSET_HZ, 16_000);
    frame.resize(FT4_SAMPLES, 0);
    frame
}

fn crowded_ft8_slot() -> Vec<i16> {
    let signals = [
        ("JA1ABC", "PM95", 700.0),
        ("JA2XYZ", "PM96", 1100.0),
        ("W1AW", "FN31", 1500.0),
        ("DL1ABC", "JO62", 1900.0),
        ("VK2ABC", "QF56", 2300.0),
    ];
    let mut audio = vec![0i32; FT8_SAMPLES];
    for (call, grid, offset) in signals {
        let msg = pack77("CQ", call, grid).expect("pack crowded message");
        let frame = synthesize_i16::<Ft8>(&message_to_tones::<Ft8>(&msg), SAMPLE_RATE, offset, 3_000);
        for (i, &sample) in frame.iter().enumerate().take(FT8_SAMPLES) {
            audio[i] += i32::from(sample);
        }
    }
    let mut rng = Rng(0x1234_5678_9ABC_DEF0);
    audio
        .into_iter()
        .map(|v| {
            let noisy = f64::from(v) + rng.gaussian() * NOISE_SIGMA;
            noisy.round().clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx]
}

fn machine_info() -> String {
    let cpu = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = cpu
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split(':').nth(1))
        .map(str::trim)
        .unwrap_or("unknown");
    let cores = cpu.lines().filter(|l| l.starts_with("processor")).count();
    format!("{model} | logical_cores={cores} | {}-bit", usize::BITS)
}

fn main() {
    let trials: usize = env::var("PROBE_TRIALS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let runtime_iters: usize = env::var("PROBE_RUNTIME").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    let ft4_iters: usize = env::var("PROBE_FT4_RUNTIME").ok().and_then(|v| v.parse().ok()).unwrap_or(15);

    let priority = env::var("PROBE_PRIORITY").unwrap_or_else(|_| "accuracy".into());
    let depth = match priority.as_str() {
        "speed" => Depth::Fast,
        "balanced" => Depth::Normal,
        _ => Depth::Deep,
    };
    println!("PROBE machine={} priority={priority}", machine_info());
    let clean = clean_ft8_slot();
    let rms = signal_rms(&clean);
    println!(
        "PROBE calibration ft8_clean_rms={rms:.1} noise_sigma={NOISE_SIGMA:.1} noise_base_db={NOISE_BASE_DB:.3}"
    );

    // Warm up decoder caches and allocator.
    let mut decoder = Decoder::<Ft8>::with_defaults();
    decoder.params_mut().depth = depth;
    let _ = decoder.decode(&SlotInput::i16(&clean));
    let _ = decoder.decode(&SlotInput::i16(&clean));

    let rss_before = status_kb("VmRSS");
    let hwm_before = status_kb("VmHWM");
    let mut wall_times = Vec::with_capacity(runtime_iters);
    let mut cpu_times = Vec::with_capacity(runtime_iters);
    let mut decoded_counts = Vec::with_capacity(runtime_iters);
    for _ in 0..runtime_iters {
        let ticks_before = cpu_ticks();
        let start = Instant::now();
        let rows = decoder.decode(&SlotInput::i16(&clean));
        let wall = start.elapsed().as_secs_f64();
        let ticks_after = cpu_ticks();
        wall_times.push(wall);
        cpu_times.push((ticks_after.saturating_sub(ticks_before)) as f64 / 100.0);
        decoded_counts.push(rows.rows.len());
    }
    let mut sorted_wall = wall_times.clone();
    sorted_wall.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean_wall = wall_times.iter().sum::<f64>() / wall_times.len() as f64;
    let mean_cpu = cpu_times.iter().sum::<f64>() / cpu_times.len() as f64;
    let p95 = percentile(&sorted_wall, 0.95);
    let median = percentile(&sorted_wall, 0.50);
    let min = sorted_wall.first().copied().unwrap_or(0.0);
    let max = sorted_wall.last().copied().unwrap_or(0.0);
    println!(
        "PROBE ft8_runtime iters={runtime_iters} mean_ms={:.2} median_ms={:.2} p95_ms={:.2} min_ms={:.2} max_ms={:.2}",
        mean_wall * 1000.0,
        median * 1000.0,
        p95 * 1000.0,
        min * 1000.0,
        max * 1000.0
    );
    println!(
        "PROBE ft8_cpu mean_cpu_ms={:.2} cpu_percent={:.1} decoded_rows_avg={:.2}",
        mean_cpu * 1000.0,
        mean_cpu / mean_wall * 100.0,
        decoded_counts.iter().sum::<usize>() as f64 / decoded_counts.len() as f64
    );
    let rss_after = status_kb("VmRSS");
    let hwm_after = status_kb("VmHWM");
    println!(
        "PROBE memory rss_before_kb={rss_before} rss_after_kb={rss_after} hwm_before_kb={hwm_before} hwm_after_kb={hwm_after} rss_delta_kb={}",
        rss_after.saturating_sub(rss_before)
    );

    // FT4 runtime.
    let ft4 = clean_ft4_slot();
    let mut ft4_decoder = Decoder::<Ft4>::with_defaults();
    ft4_decoder.params_mut().depth = depth;
    let _ = ft4_decoder.decode(&SlotInput::i16(&ft4));
    let mut ft4_wall = Vec::with_capacity(ft4_iters);
    let mut ft4_cpu = Vec::with_capacity(ft4_iters);
    for _ in 0..ft4_iters {
        let ticks_before = cpu_ticks();
        let start = Instant::now();
        let _ = ft4_decoder.decode(&SlotInput::i16(&ft4));
        let wall = start.elapsed().as_secs_f64();
        let ticks_after = cpu_ticks();
        ft4_wall.push(wall);
        ft4_cpu.push((ticks_after.saturating_sub(ticks_before)) as f64 / 100.0);
    }
    let mut sorted_ft4 = ft4_wall.clone();
    sorted_ft4.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "PROBE ft4_runtime iters={ft4_iters} mean_ms={:.2} median_ms={:.2} p95_ms={:.2} min_ms={:.2} max_ms={:.2} mean_cpu_ms={:.2}",
        ft4_wall.iter().sum::<f64>() / ft4_iters as f64 * 1000.0,
        percentile(&sorted_ft4, 0.50) * 1000.0,
        percentile(&sorted_ft4, 0.95) * 1000.0,
        sorted_ft4.first().copied().unwrap_or(0.0) * 1000.0,
        sorted_ft4.last().copied().unwrap_or(0.0) * 1000.0,
        ft4_cpu.iter().sum::<f64>() / ft4_iters as f64 * 1000.0
    );

    // Crowded band (5 signals) runtime.
    let crowded = crowded_ft8_slot();
    let mut crowd_decoder = Decoder::<Ft8>::with_defaults();
    crowd_decoder.params_mut().depth = depth;
    let mut crowd_wall = Vec::new();
    let mut crowd_cpu = Vec::new();
    let mut crowd_rows = Vec::new();
    for _ in 0..10 {
        let ticks_before = cpu_ticks();
        let start = Instant::now();
        let rows = crowd_decoder.decode(&SlotInput::i16(&crowded));
        crowd_wall.push(start.elapsed().as_secs_f64());
        let ticks_after = cpu_ticks();
        crowd_cpu.push((ticks_after.saturating_sub(ticks_before)) as f64 / 100.0);
        crowd_rows.push(rows.rows.len());
    }
    crowd_wall.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let crowd_mean_wall = crowd_wall.iter().sum::<f64>() / crowd_wall.len() as f64;
    let crowd_mean_cpu = crowd_cpu.iter().sum::<f64>() / crowd_cpu.len() as f64;
    println!(
        "PROBE crowded_runtime iters=10 mean_ms={:.2} median_ms={:.2} p95_ms={:.2} mean_cpu_ms={:.2} cpu_percent={:.1} decoded_rows_avg={:.2}",
        crowd_mean_wall * 1000.0,
        percentile(&crowd_wall, 0.50) * 1000.0,
        percentile(&crowd_wall, 0.95) * 1000.0,
        crowd_mean_cpu * 1000.0,
        crowd_mean_cpu / crowd_mean_wall * 100.0,
        crowd_rows.iter().sum::<usize>() as f64 / crowd_rows.len() as f64
    );

    // Sensitivity sweep: one signal in noise, count decodes containing JA1ABC.
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut sens_decoder = Decoder::<Ft8>::with_defaults();
    sens_decoder.params_mut().depth = depth;
    let mut threshold_50 = 0.0;
    let mut threshold_80 = 0.0;
    let mut found_50 = false;
    let mut found_80 = false;
    let snr_points: Vec<f64> = (-24..=-8).map(f64::from).collect();
    for &snr in &snr_points {
        let mut hits = 0;
        for _ in 0..trials {
            let audio = build_ft8_slot(snr, &mut rng);
            let rows = sens_decoder.decode(&SlotInput::i16(&audio));
            if rows
                .rows
                .iter()
                .any(|row| row.decoded.text.contains("JA1ABC") && row.decoded.text.contains("PM95"))
            {
                hits += 1;
            }
        }
        let rate = hits as f64 / trials as f64;
        println!("PROBE sensitivity snr_db={snr:.0} hits={hits}/{trials} rate={rate:.2}");
        if !found_50 && rate >= 0.5 {
            threshold_50 = snr;
            found_50 = true;
        }
        if !found_80 && rate >= 0.8 {
            threshold_80 = snr;
            found_80 = true;
        }
    }
    println!(
        "PROBE sensitivity_summary trials={trials} threshold_50_db={threshold_50:.0} threshold_80_db={threshold_80:.0} found_50={found_50} found_80={found_80}"
    );

    // FT4 sensitivity sweep (same noise model, 7.5 s slot).
    let mut ft4_rng = Rng(0xDEAD_BEEF_1234_5678);
    let mut ft4_sens_decoder = Decoder::<Ft4>::with_defaults();
    ft4_sens_decoder.params_mut().depth = depth;
    let mut ft4_threshold_50 = 0.0;
    let mut ft4_found_50 = false;
    let mut ft4_threshold_80 = 0.0;
    let mut ft4_found_80 = false;
    for snr in (-22..=-8).map(f64::from) {
        let mut hits = 0;
        for _ in 0..trials {
            let audio = build_ft4_slot(snr, &mut ft4_rng);
            let rows = ft4_sens_decoder.decode(&SlotInput::i16(&audio));
            if rows
                .rows
                .iter()
                .any(|row| row.decoded.text.contains("JA1ABC") && row.decoded.text.contains("PM95"))
            {
                hits += 1;
            }
        }
        let rate = hits as f64 / trials as f64;
        println!("PROBE ft4_sensitivity snr_db={snr:.0} hits={hits}/{trials} rate={rate:.2}");
        if !ft4_found_50 && rate >= 0.5 {
            ft4_threshold_50 = snr;
            ft4_found_50 = true;
        }
        if !ft4_found_80 && rate >= 0.8 {
            ft4_threshold_80 = snr;
            ft4_found_80 = true;
        }
    }
    println!(
        "PROBE ft4_sensitivity_summary trials={trials} threshold_50_db={ft4_threshold_50:.0} threshold_80_db={ft4_threshold_80:.0} found_50={ft4_found_50} found_80={ft4_found_80}"
    );
    println!(
        "PROBE memory_final rss_kb={} hwm_kb={}",
        status_kb("VmRSS"),
        status_kb("VmHWM")
    );
}
