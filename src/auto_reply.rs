//! 自动应答候选提取与 Lua 评分调度。
//!
//! 候选是否回复、回复谁完全由 Lua 脚本的 `score(candidate, context)` 决定：
//! 返回有限正数表示接受，数值最高者被选中；0、负数或脚本出错均不回复。

use crate::lua_script::{LuaScorer, ScriptContext};
use crate::qso::{is_maidenhead_grid, is_valid_callsign, parse_cq};
use mfsk_core::msg::decoded::Decoded;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq)]
pub struct DecodeCandidate {
    pub call: String,
    pub grid: String,
    pub snr_db: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoreItem {
    pub rule_id: String,
    pub delta: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredCandidate {
    pub candidate: DecodeCandidate,
    pub score: f32,
    pub items: Vec<ScoreItem>,
}

#[derive(Debug, Clone, Default)]
pub struct WorkedContext {
    pub calls: HashSet<String>,
    pub grids: HashSet<String>,
    pub dxcc: HashSet<String>,
    pub my_grid: String,
}

#[derive(Debug, Clone, Default)]
pub struct AutoReplyOutcome {
    pub ranked: Vec<ScoredCandidate>,
    pub selected: Option<ScoredCandidate>,
}

/// 从单个时隙的解码结果中提取 CQ 候选，排除本台和重复呼号。
pub fn extract_cq_candidates(decodes: &[Decoded], my_call: &str) -> Vec<DecodeCandidate> {
    collect_cq_candidates(
        decodes
            .iter()
            .map(|decoded| (decoded.text.as_str(), decoded.snr_db)),
        my_call,
    )
}

fn collect_cq_candidates<'a>(
    decodes: impl Iterator<Item = (&'a str, f32)>,
    my_call: &str,
) -> Vec<DecodeCandidate> {
    let my_call = my_call.trim().to_ascii_uppercase();
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for (text, snr_db) in decodes {
        let Some((call, grid)) = parse_cq(text) else {
            continue;
        };
        if call == my_call || !is_valid_callsign(&call) || !is_maidenhead_grid(&grid) {
            continue;
        }
        if !seen.insert(call.clone()) {
            continue;
        }
        candidates.push(DecodeCandidate { call, grid, snr_db });
    }
    candidates
}

/// 用 Lua 脚本给候选打分并选出最高分；没有脚本或全部拒绝时不回复。
pub fn evaluate_with_script(
    candidates: &[DecodeCandidate],
    worked: &WorkedContext,
    script: Option<&LuaScorer>,
    my_call: &str,
    protocol: &str,
) -> AutoReplyOutcome {
    let Some(scorer) = script else {
        return AutoReplyOutcome::default();
    };
    let scores = scorer.score_batch(
        candidates,
        worked,
        &ScriptContext {
            my_call,
            my_grid: &worked.my_grid,
            protocol,
        },
    );
    let mut ranked: Vec<ScoredCandidate> = candidates
        .iter()
        .zip(scores)
        .filter_map(|(candidate, result)| match result {
            Ok(value) if value.is_finite() && value > 0.0 => Some(ScoredCandidate {
                candidate: candidate.clone(),
                score: value as f32,
                items: vec![ScoreItem {
                    rule_id: "lua".into(),
                    delta: value as f32,
                }],
            }),
            Ok(_) => None,
            Err(error) => {
                eprintln!("auto-reply Lua script skipped: {error}");
                None
            }
        })
        .collect();
    ranked.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| right.candidate.snr_db.total_cmp(&left.candidate.snr_db))
            .then_with(|| left.candidate.call.cmp(&right.candidate.call))
    });
    let selected = ranked.first().cloned();
    AutoReplyOutcome { ranked, selected }
}

/// // 将 4/6/8 位 Maidenhead 网格转换为纬度与经度。
fn grid_to_latlon(grid: &str) -> Option<(f64, f64)> {
    if !grid.is_ascii() {
        return None;
    }
    let chars: Vec<char> = grid.trim().to_ascii_uppercase().chars().collect();
    if !matches!(chars.len(), 4 | 6 | 8) {
        return None;
    }
    let field_lon = (chars[0] as u8).checked_sub(b'A')? as f64;
    let field_lat = (chars[1] as u8).checked_sub(b'A')? as f64;
    if field_lon > 17.0 || field_lat > 17.0 {
        return None;
    }
    let digit_lon = chars[2].to_digit(10)? as f64;
    let digit_lat = chars[3].to_digit(10)? as f64;
    let base_lon = -180.0 + field_lon * 20.0 + digit_lon * 2.0;
    let base_lat = -90.0 + field_lat * 10.0 + digit_lat * 1.0;
    if chars.len() == 4 {
        return Some((base_lat, base_lon));
    }
    let sub_lon = (chars[4] as u8).checked_sub(b'A')? as f64;
    let sub_lat = (chars[5] as u8).checked_sub(b'A')? as f64;
    if sub_lon > 23.0 || sub_lat > 23.0 {
        return None;
    }
    if chars.len() == 6 {
        let lon = base_lon + (sub_lon + 0.5) * (2.0 / 24.0);
        let lat = base_lat + (sub_lat + 0.5) * (1.0 / 24.0);
        return Some((lat, lon));
    }
    let ext_lon = chars[6].to_digit(10)? as f64;
    let ext_lat = chars[7].to_digit(10)? as f64;
    let lon = base_lon + sub_lon * (2.0 / 24.0) + (ext_lon + 0.5) * (2.0 / 240.0);
    let lat = base_lat + sub_lat * (1.0 / 24.0) + (ext_lat + 0.5) * (1.0 / 240.0);
    Some((lat, lon))
}

/// Great-circle distance in km between two Maidenhead locators.
pub fn grid_distance_km(from_grid: &str, to_grid: &str) -> Option<f64> {
    let (lat1, lon1) = grid_to_latlon(from_grid)?;
    let (lat2, lon2) = grid_to_latlon(to_grid)?;
    let lat1 = lat1.to_radians();
    let lat2 = lat2.to_radians();
    let dlat = lat2 - lat1;
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    let c = 2.0 * a.clamp(0.0, 1.0).sqrt().asin();
    Some(6371.0 * c)
}

/// One-line rendering of a scored candidate for the decision log.
pub fn format_decision(scored: &ScoredCandidate) -> String {
    format!(
        "{} {} SNR {:.0}dB => {:.0} (Lua)",
        scored.candidate.call, scored.candidate.grid, scored.candidate.snr_db, scored.score
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(call: &str, grid: &str, snr_db: f32) -> DecodeCandidate {
        DecodeCandidate {
            call: call.into(),
            grid: grid.into(),
            snr_db,
        }
    }

    #[test]
    fn extracts_valid_cq_candidates_once() {
        let candidates = collect_cq_candidates(
            [
                ("CQ JA1ABC PM95", -3.0),
                ("CQ JA1ABC PM95", -4.0),
                ("CQ BH8GUQ OM89", 1.0),
                ("JA2XYZ BH8GUQ -05", 0.0),
            ]
            .into_iter(),
            "BH8GUQ",
        );
        assert_eq!(candidates, vec![candidate("JA1ABC", "PM95", -3.0)]);
    }

    #[test]
    fn no_script_selects_nothing() {
        let outcome = evaluate_with_script(
            &[candidate("JA1ABC", "PM95", 0.0)],
            &WorkedContext::default(),
            None,
            "BH8GUQ",
            "FT8",
        );
        assert!(outcome.selected.is_none());
        assert!(outcome.ranked.is_empty());
    }

    #[test]
    fn grid_distance_same_and_far() {
        let same = grid_distance_km("OM89", "OM89").expect("valid grids");
        assert!(same < 1.0);
        let far = grid_distance_km("OM89", "FN31").expect("valid grids");
        assert!(far > 8000.0);
        assert!(grid_distance_km("OM89", "bad").is_none());
    }

    #[test]
    fn decision_format_includes_lua_score() {
        let scored = ScoredCandidate {
            candidate: candidate("JA1ABC", "PM95", -3.0),
            score: 42.0,
            items: vec![],
        };
        assert!(format_decision(&scored).contains("JA1ABC"));
        assert!(format_decision(&scored).contains("Lua"));
    }
}
