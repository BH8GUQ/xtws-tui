use crate::config;
use mfsk_core::decoder::{Decoder, SlotInput};
use mfsk_core::engine::tx::{message_to_tones, synthesize_i16};
use mfsk_core::ft4::Ft4;
use mfsk_core::ft8::Ft8;
use mfsk_core::msg::decoded::Decoded;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// FT8/FT4 decoding helpers built on top of mfsk_core.
//
// These functions wrap the decoder API and return a flat list of decoded rows for
// the state machine and UI to consume.

/// Decodes a single FT8 slot from PCM audio and returns the candidate messages.
pub fn decode_ft8_slot(decoder: &mut Decoder<Ft8>, audio: &[i16]) -> Vec<Decoded> {
    let slot = decoder.decode(&SlotInput::i16(audio));
    slot.rows.into_iter().map(|row| row.decoded).collect()
}

// Signal synthesis helpers for FT8 and FT4 transmission audio.
//
// This module turns a packed 77-bit message into PCM samples that the audio layer
// can play over the configured TX device.

/// Decodes a single FT4 slot from PCM audio.
pub fn decode_ft4_slot(decoder: &mut Decoder<Ft4>, audio: &[i16]) -> Vec<Decoded> {
    let slot = decoder.decode(&SlotInput::i16(audio));
    slot.rows.into_iter().map(|row| row.decoded).collect()
}

/// Decoder handle that can run either FT8 or FT4.
pub enum SlotDecoder {
    Ft8(Decoder<Ft8>),
    Ft4(Decoder<Ft4>),
}

impl SlotDecoder {
    pub fn for_protocol(protocol: &str) -> Self {
        if protocol.eq_ignore_ascii_case("FT4") {
            Self::Ft4(Decoder::<Ft4>::with_defaults())
        } else {
            Self::Ft8(Decoder::<Ft8>::with_defaults())
        }
    }

    pub fn decode(&mut self, audio: &[i16]) -> Vec<Decoded> {
        match self {
            Self::Ft8(decoder) => decode_ft8_slot(decoder, audio),
            Self::Ft4(decoder) => decode_ft4_slot(decoder, audio),
        }
    }
}

/// Slot duration for the configured protocol.
pub fn slot_for_protocol(protocol: &str) -> Duration {
    if protocol.eq_ignore_ascii_case("FT4") {
        FT4_SLOT
    } else {
        FT8_SLOT
    }
}

/// Synthesizes a complete FT8 transmission frame with the configured TX offset and silence padding.
pub fn synthesize_ft8_audio(msg77: &[u8; 77], cfg: &config::TxConfig) -> Vec<i16> {
    let tones = message_to_tones::<Ft8>(msg77);
    let frame = synthesize_i16::<Ft8>(&tones, cfg.sample_rate, cfg.tx_offset_hz, cfg.amplitude);

    let mut audio = vec![0i16; (15 * cfg.sample_rate) as usize];
    let start = (cfg.ft8_start_delay_seconds * cfg.sample_rate as f32) as usize;
    let end = (start + frame.len()).min(audio.len());
    audio[start..end].copy_from_slice(&frame[..end - start]);

    audio
}

/// Synthesizes a complete FT4 transmission frame matching the 7.5-second slot.
pub fn synthesize_ft4_audio(msg77: &[u8; 77], cfg: &config::TxConfig) -> Vec<i16> {
    let tones = message_to_tones::<Ft4>(msg77);
    let frame = synthesize_i16::<Ft4>(&tones, cfg.sample_rate, cfg.tx_offset_hz, cfg.amplitude);
    let mut audio = vec![0i16; (7.5 * cfg.sample_rate as f32) as usize];
    let start = (cfg.ft4_start_delay_seconds * cfg.sample_rate as f32) as usize;
    let end = (start + frame.len()).min(audio.len());
    audio[start..end].copy_from_slice(&frame[..end - start]);
    audio
}

/// Synthesizes one frame for the configured protocol.
pub fn synthesize_for_protocol(
    protocol: &str,
    msg77: &[u8; 77],
    cfg: &config::TxConfig,
) -> Vec<i16> {
    if protocol.eq_ignore_ascii_case("FT4") {
        synthesize_ft4_audio(msg77, cfg)
    } else {
        synthesize_ft8_audio(msg77, cfg)
    }
}

// Time-slot arithmetic used to align decode and transmit cycles to FT8/FT4 cadence.
//
// The helpers here convert wall-clock time into numeric slot indices and parity
// values, making the loop scheduler deterministic across every radio frame.

/// FT8 uses 15-second slots.
pub const FT8_SLOT: Duration = Duration::from_secs(15);
/// FT4 uses 7.5-second slots.
pub const FT4_SLOT: Duration = Duration::from_millis(7_500);

/// Returns the wait time until the next UTC slot boundary for a given slot duration.
pub fn time_until_next_boundary(now: SystemTime, slot: Duration) -> Duration {
    let since_epoch = now.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let slot_ns = slot.as_nanos();
    let now_ns = since_epoch.as_nanos();
    let rem = now_ns % slot_ns;
    if rem == 0 {
        Duration::ZERO
    } else {
        Duration::from_nanos((slot_ns - rem) as u64)
    }
}

/// Converts a wall-clock time into the numeric slot index for the given slot length.
pub fn slot_index_for_time(now: SystemTime, slot: Duration) -> u64 {
    let since_epoch = now.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    (since_epoch.as_nanos() / slot.as_nanos()) as u64
}

/// Returns whether a time belongs to an odd-numbered slot.
pub fn slot_parity_for_time(now: SystemTime, slot: Duration) -> bool {
    slot_index_for_time(now, slot) % 2 == 1
}

/// Returns whether a slot index is odd, matching the parity used in FT8 processing.
pub fn slot_parity_for_index(slot_index: u64) -> bool {
    slot_index % 2 == 1
}
