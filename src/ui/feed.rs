//! Feed formatting and work-state analysis for the TUI.
//!
//! This module turns decoded FT8 text into display strings, call tags, and status
//! metadata such as NewCall, NewGrid, Working, and Worked.

use mfsk_core::msg::decoded::Decoded;
use std::collections::HashSet;

pub struct UiFeed {
    pub freq_mhz: f64,
    pub mode: String,
}

#[derive(Clone, Copy)]
pub enum ColorKey {
    NewCall,
    NewGrid,
    NewDxcc,
    Working,
    Worked,
    RxToMe,
}

#[derive(Clone)]
pub struct DecodeTag {
    pub label: String,
    pub color_key: ColorKey,
}

impl UiFeed {
    pub fn new(freq_mhz: f64, mode: String) -> Self {
        Self { freq_mhz, mode }
    }
}

/// Tag for a message addressed to the local station shown in the right pane.
pub fn to_me_tag() -> DecodeTag {
    DecodeTag {
        label: String::new(),
        color_key: ColorKey::RxToMe,
    }
}

fn slot_duration_ms(protocol: &str) -> u64 {
    if protocol.eq_ignore_ascii_case("FT4") {
        7_500
    } else {
        15_000
    }
}

/// Formats the canonical separator line between decoded slots.
/// The UI re-renders it with the timestamp centered and the slot info on the left.
pub fn format_divider_line(slot_index: u64, freq_mhz: f64, mode: &str) -> String {
    let secs = slot_index.saturating_mul(slot_duration_ms(mode)) / 1000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "--- {:04}-{:02}-{:02} {} {} | {:02}:{:02}:{:02} UTC ---",
        y,
        m,
        d,
        band_from_freq_mhz(freq_mhz),
        mode,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Renders a divider line to exactly `width` columns with the timestamp centered.
pub fn render_divider_line(text: &str, width: usize) -> Option<String> {
    let inner = text.strip_prefix("--- ")?.strip_suffix(" ---")?;
    let (info, timestamp) = inner.split_once(" | ")?;
    let left = format!("--- {info} ");
    let stamp = format!(" {timestamp} ");
    let left_width = left.chars().count();
    let stamp_width = stamp.chars().count();
    if width < left_width + stamp_width + 2 {
        return None;
    }
    let target = width.saturating_sub(stamp_width) / 2;
    let pre = target.saturating_sub(left_width);
    let post = width - left_width - pre - stamp_width;
    Some(format!(
        "{left}{}{stamp}{}",
        "-".repeat(pre),
        "-".repeat(post)
    ))
}

/// Formats a decoded FT8/FT4 message for display in the receive pane.
pub fn format_decode_line(slot_index: u64, d: &Decoded) -> String {
    format!(
        "{} {:.0} {:.1} {:.0} ~ {}",
        format_slot_hms(slot_index),
        d.snr_db,
        d.dt_sec,
        d.freq_hz,
        d.text
    )
}

/// Formats the transmit activity line which appears in the right pane.
pub fn format_tx_line(slot_index: u64, freq_hz: f32, text: &str) -> String {
    format!(
        "{} TX {:.1}Hz ~ {}",
        format_slot_hms(slot_index),
        freq_hz,
        text
    )
}

/// Converts a slot index into the HHMMSS timestamp used by the UI.
///
/// Kept for compatibility; defaults to the 15 second FT8 slot.
pub fn format_slot_hms(slot_index: u64) -> String {
    format_slot_hms_for(slot_index, "FT8")
}

/// Converts a slot index into HHMMSS using the protocol's slot duration.
pub fn format_slot_hms_for(slot_index: u64, protocol: &str) -> String {
    let secs = slot_index.saturating_mul(slot_duration_ms(protocol)) / 1000;
    let rem = secs % 86_400;
    format!("{:02}{:02}{:02}", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Returns true when a decoded transmission is directed at the current station.
///
/// FT8 messages carry `TO FROM CONTENT`, so the addressee is the first field.
pub fn is_message_addressed_to_me(text: &str, my_call: &str) -> bool {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 2 {
        return false;
    }
    if p[0] == "CQ" {
        return false;
    }
    p[0] == my_call
}

/// Extracts the remote call sign from a decoded line so the user can reply to it.
pub fn extract_reply_call_from_line(line: &str, my_call: &str) -> Option<String> {
    let after = line.split('~').nth(1)?;
    let p: Vec<&str> = after.split_whitespace().collect();
    if p.len() < 2 {
        return None;
    }
    let index = if p[0] == "CQ" {
        // Skip CQ modifiers such as "CQ DX CALL GRID" or "CQ NA CALL GRID".
        let mut candidate = 1;
        while candidate < p.len() && is_cq_modifier(p[candidate]) {
            candidate += 1;
        }
        candidate
    } else {
        1
    };
    let call = *p.get(index)?;
    // Skip our own outbound messages, where the sender sits in the second field.
    if call == my_call {
        return None;
    }
    Some(call.to_string())
}

/// Extracts the first Maidenhead grid square from a decoded line, if present.
pub fn extract_grid_from_line(line: &str) -> Option<String> {
    let after = line.split('~').nth(1).unwrap_or(line);
    after
        .split_whitespace()
        .find(|token| is_maidenhead_grid(token))
        .map(|token| token.to_ascii_uppercase())
}

fn is_cq_modifier(token: &str) -> bool {
    matches!(token, "CQ" | "DX" | "NA" | "EU" | "AS" | "AF" | "SA" | "OC")
}

/// Tags a decoded line with work-state metadata (NewCall, NewGrid, Working).
pub fn tag_line_for_work_status(
    line: &str,
    my_call: &str,
    worked: &HashSet<String>,
    worked_grids: &HashSet<String>,
    worked_dxcc: &HashSet<String>,
    working: Option<&str>,
) -> Option<DecodeTag> {
    let after = line.split('~').nth(1)?;
    let p: Vec<&str> = after.split_whitespace().collect();
    if p.len() < 2 {
        return None;
    }
    if p[1] == my_call {
        return None;
    }
    let call = p[1].to_string();
    let is_cq = p[0] == "CQ";
    let grid = p
        .get(2)
        .filter(|s| is_maidenhead_grid(s))
        .map(|s| s.to_string());
    let dxcc = dxcc_prefix_for_call(&call);

    if !is_cq
        && let Some(w) = working
        && w == call
    {
        return Some(DecodeTag {
            label: "Working".into(),
            color_key: ColorKey::Working,
        });
    }

    if let Some(ref d) = dxcc
        && !worked_dxcc.contains(d)
    {
        return Some(DecodeTag {
            label: "NEW dx".into(),
            color_key: ColorKey::NewDxcc,
        });
    }
    if let Some(ref g) = grid
        && !worked_grids.contains(g)
    {
        return Some(DecodeTag {
            label: "NEW grid".into(),
            color_key: ColorKey::NewGrid,
        });
    }
    if !worked.contains(&call) {
        return Some(DecodeTag {
            label: "NEW call".into(),
            color_key: ColorKey::NewCall,
        });
    }
    Some(DecodeTag {
        label: String::new(),
        color_key: ColorKey::Worked,
    })
}

/// Returns whether the token is a valid Maidenhead grid square.
fn is_maidenhead_grid(s: &str) -> bool {
    match s {
        "RR73" | "RRR" | "73" => return false,
        _ => {}
    }
    let b = s.as_bytes();
    if b.len() != 4 && b.len() != 6 {
        return false;
    }
    if !(b'A'..=b'R').contains(&b[0]) || !(b'A'..=b'R').contains(&b[1]) {
        return false;
    }
    if !b[2].is_ascii_digit() || !b[3].is_ascii_digit() {
        return false;
    }
    if b.len() == 6 && (!(b'A'..=b'X').contains(&b[4]) || !(b'A'..=b'X').contains(&b[5])) {
        return false;
    }
    true
}

/// Returns the DXCC entity name for `call` via the loaded prefix table.
///
/// Falls back to `None` when the table is not initialized or no prefix matches.
pub fn dxcc_prefix_for_call(call: &str) -> Option<String> {
    crate::dxcc::entity_for_call(call)
}

/// Maps a frequency in MHz to the corresponding amateur radio band label.
pub fn band_from_freq_mhz(freq_mhz: f64) -> String {
    if (1.8..=2.0).contains(&freq_mhz) {
        "160m".into()
    } else if (3.5..=4.0).contains(&freq_mhz) {
        "80m".into()
    } else if (5.3..=5.4).contains(&freq_mhz) {
        "60m".into()
    } else if (7.0..=7.3).contains(&freq_mhz) {
        "40m".into()
    } else if (10.1..=10.15).contains(&freq_mhz) {
        "30m".into()
    } else if (14.0..=14.35).contains(&freq_mhz) {
        "20m".into()
    } else if (18.068..=18.168).contains(&freq_mhz) {
        "17m".into()
    } else if (21.0..=21.45).contains(&freq_mhz) {
        "15m".into()
    } else if (24.89..=24.99).contains(&freq_mhz) {
        "12m".into()
    } else if (28.0..=29.7).contains(&freq_mhz) {
        "10m".into()
    } else if (50.0..=54.0).contains(&freq_mhz) {
        "6m".into()
    } else if (144.0..=148.0).contains(&freq_mhz) {
        "2m".into()
    } else if (430.0..=440.0).contains(&freq_mhz) {
        "70cm".into()
    } else {
        format!("{:.3} MHz", freq_mhz)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divider_uses_protocol_slot_length() {
        let ft8 = format_divider_line(4, 14.074, "FT8");
        assert!(ft8.contains("20m FT8 | 00:01:00 UTC"));
        let ft4 = format_divider_line(8, 14.080, "FT4");
        assert!(ft4.contains("20m FT4 | 00:01:00 UTC"));
        let rendered = render_divider_line(&ft8, 80).unwrap();
        assert_eq!(rendered.chars().count(), 80);
        let stamp_start = rendered.find(" 00:01:00 UTC ").unwrap();
        let stamp_end = stamp_start + " 00:01:00 UTC ".len();
        let center = 40;
        assert!(stamp_start <= center && center <= stamp_end, "{rendered}");
        assert!(rendered.starts_with("--- 1970-01-01 20m FT8 "));
    }

    #[test]
    fn slot_hms_respects_protocol_and_keeps_compat() {
        assert_eq!(format_slot_hms(4), "000100");
        assert_eq!(format_slot_hms_for(4, "FT8"), "000100");
        assert_eq!(format_slot_hms_for(8, "FT4"), "000100");
        assert_eq!(format_slot_hms_for(8, "ft4"), "000100");
    }

    #[test]
    fn reply_call_skips_cq_modifiers() {
        let line = "081200 -12 0.4 1500 ~ CQ DX JA1ABC PM95";
        assert_eq!(
            extract_reply_call_from_line(line, "BH8GUQ"),
            Some("JA1ABC".into())
        );
        let plain = "081200 -12 0.4 1500 ~ CQ JA1ABC PM95";
        assert_eq!(
            extract_reply_call_from_line(plain, "BH8GUQ"),
            Some("JA1ABC".into())
        );
        let directed = "081200 -12 0.4 1500 ~ BH8GUQ JA1ABC -10";
        assert_eq!(
            extract_reply_call_from_line(directed, "BH8GUQ"),
            Some("JA1ABC".into())
        );
        let own = "081200 -12 0.4 1500 ~ JA1ABC BH8GUQ -10";
        assert_eq!(extract_reply_call_from_line(own, "BH8GUQ"), None);
    }

    #[test]
    fn maidenhead_grid_is_strict_4_or_6_chars() {
        assert!(is_maidenhead_grid("OM89"));
        assert!(is_maidenhead_grid("RO89"));
        assert!(is_maidenhead_grid("OM89ab".to_uppercase().as_str()));
        assert!(!is_maidenhead_grid("OM89abc"));
        assert!(!is_maidenhead_grid("OM8"));
        assert!(!is_maidenhead_grid("OM89a"));
        assert!(!is_maidenhead_grid("RR73"));
        assert!(!is_maidenhead_grid("R1"));
        assert!(!is_maidenhead_grid("ZZ89"));
        assert!(!is_maidenhead_grid("OM89ZZ"));
    }
}
