//! Generates synthetic 12 kHz 16-bit mono FT8 test WAV files.
//!
//! Usage: wav_gen <out.wav> <signals> <snr_db>

use mfsk_core::engine::tx::{message_to_tones, synthesize_i16};
use mfsk_core::ft8::Ft8;
use mfsk_core::msg::wsjt77::pack77;
use std::fs::File;
use std::io::Write;

const FS: u32 = 12_000;
const LEN: usize = 180_000;
const SIGMA: f64 = 2_500.0;
const NOISE_BASE_DB: f64 = 3.802;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn gaussian(&mut self) -> f64 {
        let u1 = ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        let u2 = ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

fn write_wav(path: &str, samples: &[i16]) -> std::io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut file = File::create(path)?;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_len).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?;
    file.write_all(&FS.to_le_bytes())?;
    file.write_all(&(FS * 2).to_le_bytes())?;
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&data_len.to_le_bytes())?;
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    file.write_all(&bytes)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: wav_gen <out.wav> <signals> <snr_db>");
        std::process::exit(2);
    }
    let path = &args[1];
    let signals: usize = args[2].parse().expect("signal count");
    let snr_db: f64 = args[3].parse().expect("snr_db");
    let mut rng = Rng(0x51A7_1234_5678_9ABC);
    let mut mix = vec![0i32; LEN];
    let single_power = SIGMA * SIGMA * 10f64.powf((snr_db - NOISE_BASE_DB) / 10.0);
    let amplitude = if signals <= 1 {
        ((2.0 * single_power).sqrt().round() as i64).clamp(1, 20_000) as i16
    } else {
        (20_000 / signals as i64).clamp(150, 4_000) as i16
    };
    for index in 0..signals.max(1) {
        let call = format!("K1{}", (b'A' + index as u8) as char);
        let msg = pack77("CQ", &call, "FN31").expect("pack message");
        let offset = if signals <= 1 {
            1_500.0
        } else {
            300.0 + 2_400.0 * index as f32 / (signals - 1) as f32
        };
        let frame = synthesize_i16::<Ft8>(&message_to_tones::<Ft8>(&msg), FS, offset, amplitude);
        for (slot, &sample) in frame.iter().enumerate().take(LEN) {
            mix[slot] += i32::from(sample);
        }
    }
    let mut audio: Vec<i16> = mix
        .into_iter()
        .map(|value| value.clamp(-32768, 32767) as i16)
        .collect();
    for sample in &mut audio {
        let noise = rng.gaussian() * SIGMA;
        *sample = (f64::from(*sample) + noise)
            .round()
            .clamp(-32768.0, 32767.0) as i16;
    }
    write_wav(path, &audio).expect("write wav");
    println!("wrote {path}: signals={signals} snr_db={snr_db:.0} samples={LEN}");
}
