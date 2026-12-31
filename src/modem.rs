use crate::config;
use mfsk_core::decoder::{Decoder, Depth, SlotInput};
use mfsk_core::engine::tx::{message_to_tones, synthesize_i16};
use mfsk_core::ft4::Ft4;
use mfsk_core::ft8::Ft8;
use mfsk_core::msg::decoded::Decoded;
use mfsk_core::msg::{ApHint, ApPassMask};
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

    pub fn for_protocol_with_priority(protocol: &str, priority: &str) -> Self {
        let mut decoder = Self::for_protocol(protocol);
        decoder.set_priority(priority);
        decoder
    }

    /// Applies the configured speed/accuracy trade-off without resetting state.
    pub fn set_priority(&mut self, priority: &str) {
        let depth = match priority {
            "speed" => Depth::Fast,
            "balanced" => Depth::Normal,
            _ => Depth::Deep,
        };
        match self {
            Self::Ft8(decoder) => decoder.params_mut().depth = depth,
            Self::Ft4(decoder) => decoder.params_mut().depth = depth,
        }
    }

    /// 在活动 QSO 中把本台与对方呼号/网格作为 AP 提示交给解码器。
    /// 只允许 QSO 上下文相关的假设（5/6/8/9/10/11），不含盲 CQ。
    pub fn set_qso_ap_hint(
        &mut self,
        my_call: &str,
        target_call: Option<&str>,
        target_grid: Option<&str>,
    ) {
        let hint = target_call
            .map(str::trim)
            .filter(|call| !call.is_empty())
            .map(|call| {
                let mut hint = ApHint::new()
                    .with_call1(my_call.trim())
                    .with_call2(call)
                    .with_allow(ApPassMask::only(&[5, 6, 8, 9, 10, 11]));
                if let Some(grid) = target_grid.map(str::trim).filter(|grid| !grid.is_empty()) {
                    hint = hint.with_his_grid(grid);
                }
                hint
            });
        match self {
            Self::Ft8(decoder) => decoder.set_ap_hint(hint),
            Self::Ft4(decoder) => decoder.set_ap_hint(hint),
        }
    }

    /// // 按当前协议解码一个时隙的 PCM 音频。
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

/// Synthesizes an FT8 transmission frame (fits inside a 15-second slot).
pub fn synthesize_ft8_audio(msg77: &[u8; 77], cfg: &config::TxConfig) -> Vec<i16> {
    let tones = message_to_tones::<Ft8>(msg77);
    let frame = synthesize_i16::<Ft8>(&tones, cfg.sample_rate, cfg.tx_offset_hz, cfg.amplitude);
    place_frame(&frame, cfg.ft8_start_delay_seconds, cfg.sample_rate)
}

/// Synthesizes an FT4 transmission frame (fits inside a 7.5-second slot).
pub fn synthesize_ft4_audio(msg77: &[u8; 77], cfg: &config::TxConfig) -> Vec<i16> {
    let tones = message_to_tones::<Ft4>(msg77);
    let frame = synthesize_i16::<Ft4>(&tones, cfg.sample_rate, cfg.tx_offset_hz, cfg.amplitude);
    place_frame(&frame, cfg.ft4_start_delay_seconds, cfg.sample_rate)
}

fn place_frame(frame: &[i16], delay_seconds: f32, sample_rate: u32) -> Vec<i16> {
    let delay = if delay_seconds.is_finite() {
        delay_seconds.max(0.0)
    } else {
        0.0
    };
    let start = (delay * sample_rate as f32) as usize;
    let mut audio = vec![0i16; start + frame.len()];
    audio[start..start + frame.len()].copy_from_slice(frame);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesized_frames_fit_inside_their_slots() {
        let cfg = config::TxConfig::default();
        let msg = [0u8; 77];
        let ft8 = synthesize_ft8_audio(&msg, &cfg);
        let ft4 = synthesize_ft4_audio(&msg, &cfg);
        assert!(ft8.len() < (FT8_SLOT.as_secs_f64() * cfg.sample_rate as f64) as usize);
        assert!(ft4.len() < (FT4_SLOT.as_secs_f64() * cfg.sample_rate as f64) as usize);
    }

    #[test]
    fn extreme_delay_does_not_panic() {
        let cfg = config::TxConfig {
            ft8_start_delay_seconds: f32::NAN,
            ..Default::default()
        };
        let _ = synthesize_ft8_audio(&[0u8; 77], &cfg);
    }

    #[test]
    fn slot_boundaries_and_parity_are_consistent() {
        let t0 = UNIX_EPOCH + Duration::from_secs(30);
        assert_eq!(time_until_next_boundary(t0, FT8_SLOT), Duration::ZERO);
        assert_eq!(slot_index_for_time(t0, FT8_SLOT), 2);
        assert!(!slot_parity_for_time(t0, FT8_SLOT));
        assert_eq!(
            slot_index_for_time(t0 + Duration::from_millis(7500), FT4_SLOT),
            5
        );
        assert!(slot_parity_for_time(
            t0 + Duration::from_millis(7500),
            FT4_SLOT
        ));
    }

    #[test]
    fn qso_ap_hint_is_set_and_cleared() {
        let mut decoder = SlotDecoder::for_protocol("FT8");
        decoder.set_qso_ap_hint("BH8GUQ", Some("JA1ABC"), Some("PM95"));
        match &decoder {
            SlotDecoder::Ft8(inner) => {
                let hint = inner.extras().ap_hint.as_ref().expect("hint set");
                assert_eq!(hint.call1.as_deref(), Some("BH8GUQ"));
                assert_eq!(hint.call2.as_deref(), Some("JA1ABC"));
                assert_eq!(hint.his_grid.as_deref(), Some("PM95"));
                assert!(hint.allow.allows(8));
                assert!(!hint.allow.allows(12));
            }
            SlotDecoder::Ft4(_) => panic!("expected FT8 decoder"),
        }
        decoder.set_qso_ap_hint("BH8GUQ", None, None);
        match decoder {
            SlotDecoder::Ft8(inner) => assert!(inner.extras().ap_hint.is_none()),
            SlotDecoder::Ft4(_) => panic!("expected FT8 decoder"),
        }
    }

    #[test]
    fn decode_priority_maps_to_decoder_depth() {
        for (priority, expected) in [
            ("speed", Depth::Fast),
            ("balanced", Depth::Normal),
            ("accuracy", Depth::Deep),
        ] {
            let decoder = SlotDecoder::for_protocol_with_priority("FT8", priority);
            match decoder {
                SlotDecoder::Ft8(inner) => assert_eq!(inner.params().depth, expected),
                SlotDecoder::Ft4(_) => panic!("expected FT8 decoder"),
            }
        }
    }
}
