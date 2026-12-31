//! Automatic reply scoring.
//!
//! `evaluate` turns decoded CQ calls into ranked candidates: each enabled rule in
//! `config.auto_reply.rules` contributes its weight when its condition matches,
//! and the best candidate at or above `min_score` wins. Call `evaluate` once per
//! receive slot when automatic operation is enabled.

use crate::config::AutoReplyConfig;
use crate::dxcc;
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

/// Extracts CQ callers from one slot's decodes, excluding self and duplicates.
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

/// Scores all candidates and picks the best one above `min_score`.
#[cfg(test)]
pub fn evaluate(
    config: &AutoReplyConfig,
    candidates: &[DecodeCandidate],
    worked: &WorkedContext,
) -> AutoReplyOutcome {
    evaluate_with_script(config, candidates, worked, None, "", "")
}

/// Same as [`evaluate`], additionally calling the optional Lua scoring script.
pub fn evaluate_with_script(
    config: &AutoReplyConfig,
    candidates: &[DecodeCandidate],
    worked: &WorkedContext,
    script: Option<&LuaScorer>,
    my_call: &str,
    protocol: &str,
) -> AutoReplyOutcome {
    let script_scores: Vec<Option<f64>> = match script {
        Some(scorer) => scorer
            .score_batch(
                candidates,
                worked,
                &ScriptContext {
                    my_call,
                    my_grid: &worked.my_grid,
                    protocol,
                },
            )
            .into_iter()
            .map(|result| match result {
                Ok(value) if value.is_finite() => Some(value),
                Ok(_) => None,
                Err(error) => {
                    eprintln!("auto-reply Lua script skipped: {error}");
                    None
                }
            })
            .collect(),
        None => vec![None; candidates.len()],
    };
    let mut ranked: Vec<ScoredCandidate> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            score_candidate(
                config,
                candidate,
                worked,
                script_scores.get(index).copied().flatten(),
            )
        })
        .collect();
    ranked.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| right.candidate.snr_db.total_cmp(&left.candidate.snr_db))
            .then_with(|| left.candidate.call.cmp(&right.candidate.call))
    });
    let selected = ranked
        .iter()
        .find(|scored| scored.score >= config.min_score)
        .cloned();
    AutoReplyOutcome { ranked, selected }
}

/// // 汇总内置规则、前缀/条件规则与距离加权得到单个候选分数。
fn score_candidate(
    config: &AutoReplyConfig,
    candidate: &DecodeCandidate,
    worked: &WorkedContext,
    script_delta: Option<f64>,
) -> ScoredCandidate {
    let mut score = 0.0;
    let mut items = Vec::new();
    for rule in &config.rules {
        if !rule.enabled {
            continue;
        }
        if rule_matches(&rule.id, candidate, worked) {
            score += rule.weight;
            items.push(ScoreItem {
                rule_id: rule.id.clone(),
                delta: rule.weight,
            });
        }
    }
    let call_upper = candidate.call.to_ascii_uppercase();
    for rule in &config.prefix_rules {
        if !rule.enabled {
            continue;
        }
        if let Some(prefix) = rule.prefixes.iter().find(|prefix| {
            !prefix.is_empty() && call_upper.starts_with(&prefix.to_ascii_uppercase())
        }) {
            score += rule.delta;
            items.push(ScoreItem {
                rule_id: format!("prefix:{prefix}"),
                delta: rule.delta,
            });
        }
    }
    let distance = grid_distance_km(&worked.my_grid, &candidate.grid);
    if config.distance_weight_enabled
        && let Some(distance_km) = distance
    {
        let delta = (distance_km / 1000.0) as f32 * config.distance_weight_per_1000km;
        score += delta;
        items.push(ScoreItem {
            rule_id: format!("distance:{distance_km:.0}km"),
            delta,
        });
    }
    for rule in &config.script_rules {
        if !rule.enabled {
            continue;
        }
        if script_rule_matches(rule, candidate, distance) {
            score += rule.delta;
            items.push(ScoreItem {
                rule_id: format!("script:{}:{}{}", rule.field, rule.op, rule.value),
                delta: rule.delta,
            });
        }
    }
    if let Some(delta) = script_delta {
        let delta = delta as f32;
        if delta.is_finite() {
            score += delta;
            items.push(ScoreItem {
                rule_id: "lua".into(),
                delta,
            });
        }
    }
    ScoredCandidate {
        candidate: candidate.clone(),
        score,
        items,
    }
}

const FLOAT_EQ_EPS: f64 = 1e-3;

/// // 判断一条条件规则是否匹配候选。
fn script_rule_matches(
    rule: &crate::config::ScriptRule,
    candidate: &DecodeCandidate,
    distance_km: Option<f64>,
) -> bool {
    let field = rule.field.trim().to_ascii_lowercase();
    let op = rule.op.trim();
    let value = rule.value.trim();
    if field.is_empty() || op.is_empty() || value.is_empty() {
        return false;
    }
    match field.as_str() {
        "call" => {
            if value.chars().any(char::is_whitespace) {
                return false;
            }
            let call = candidate.call.to_ascii_uppercase();
            let target = value.to_ascii_uppercase();
            match op {
                "prefix" => call.starts_with(&target),
                "contains" => call.contains(&target),
                "==" => call == target,
                "!=" => call != target,
                _ => false,
            }
        }
        "grid" => {
            if value.chars().any(char::is_whitespace) {
                return false;
            }
            let grid = candidate.grid.to_ascii_uppercase();
            let target = value.to_ascii_uppercase();
            match op {
                "prefix" => grid.starts_with(&target),
                "==" => grid == target,
                "contains" => grid.contains(&target),
                "!=" => grid != target,
                _ => false,
            }
        }
        "snr" | "distance" | "distance_km" => {
            let Ok(threshold) = value.parse::<f64>() else {
                return false;
            };
            if !threshold.is_finite() {
                return false;
            }
            let actual = match field.as_str() {
                "snr" => f64::from(candidate.snr_db),
                _ => match distance_km {
                    Some(km) => km,
                    None => return false,
                },
            };
            match op {
                "<" => actual < threshold,
                "<=" => actual <= threshold,
                ">" => actual > threshold,
                ">=" => actual >= threshold,
                "==" => (actual - threshold).abs() < FLOAT_EQ_EPS,
                "!=" => (actual - threshold).abs() >= FLOAT_EQ_EPS,
                _ => false,
            }
        }
        _ => false,
    }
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

fn rule_matches(rule_id: &str, candidate: &DecodeCandidate, worked: &WorkedContext) -> bool {
    match rule_id {
        "new_dxcc" => match dxcc::entity_for_call(&candidate.call) {
            Some(entity) => !worked.dxcc.contains(&entity),
            None => false,
        },
        "new_grid" => !candidate.grid.is_empty() && !worked.grids.contains(&candidate.grid),
        "new_call" => !worked.calls.contains(&candidate.call),
        "worked_before" => worked.calls.contains(&candidate.call),
        "positive_snr" => candidate.snr_db > 0.0,
        _ => false,
    }
}

/// One-line rendering of a scored candidate for the decision log.
pub fn format_decision(scored: &ScoredCandidate) -> String {
    let details: Vec<String> = scored
        .items
        .iter()
        .map(|item| format!("{:+}({})", item.delta, item.rule_id))
        .collect();
    format!(
        "{} {} SNR {:.0}dB => {:.0} [{}]",
        scored.candidate.call,
        scored.candidate.grid,
        scored.candidate.snr_db,
        scored.score,
        details.join(" ")
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::*;

    fn candidate(call: &str, grid: &str, snr_db: f32) -> DecodeCandidate {
        DecodeCandidate {
            call: call.into(),
            grid: grid.into(),
            snr_db,
        }
    }

    #[test]
    fn picks_highest_scored_candidate() {
        let config = AutoReplyConfig::default();
        let worked = WorkedContext {
            calls: HashSet::from(["BH1OLD".to_string()]),
            grids: HashSet::new(),
            dxcc: HashSet::new(),
            my_grid: "OM89".into(),
        };
        let outcome = evaluate(
            &config,
            &[
                candidate("BH1OLD", "OM89", -3.0),
                candidate("JA1NEW", "PM95", 2.0),
            ],
            &worked,
        );
        let selected = outcome.selected.expect("a candidate should win");
        assert_eq!(selected.candidate.call, "JA1NEW");
        assert!(selected.score >= 20.0);
        assert!(outcome.ranked[0].score >= outcome.ranked[1].score);
    }

    #[test]
    fn worked_candidate_falls_below_threshold() {
        let config = AutoReplyConfig::default();
        let worked = WorkedContext {
            calls: HashSet::from(["BH1OLD".to_string()]),
            grids: HashSet::from(["OM89".to_string()]),
            dxcc: HashSet::new(),
            my_grid: "OM89".into(),
        };
        let outcome = evaluate(&config, &[candidate("BH1OLD", "OM89", 0.0)], &worked);
        assert!(outcome.selected.is_none());
    }

    #[test]
    fn disabled_rule_contributes_nothing() {
        let mut config = AutoReplyConfig::default();
        for rule in &mut config.rules {
            if rule.id == "new_call" {
                rule.enabled = false;
            }
        }
        let worked = WorkedContext::default();
        let outcome = evaluate(&config, &[candidate("JA1ABC", "PM95", 0.0)], &worked);
        let scored = &outcome.ranked[0];
        assert!(!scored.items.iter().any(|item| item.rule_id == "new_call"));
    }

    #[test]
    fn tie_prefers_stronger_signal_then_call() {
        let config = AutoReplyConfig {
            min_score: 0.0,
            rules: vec![],
            prefix_rules: vec![],
            distance_weight_enabled: false,
            distance_weight_per_1000km: 0.0,
            script_rules: vec![],
            script_enabled: false,
            script_path: String::new(),
        };
        let worked = WorkedContext::default();
        let outcome = evaluate(
            &config,
            &[
                candidate("AA1AA", "FN31", -5.0),
                candidate("BB1BB", "FN31", 1.0),
            ],
            &worked,
        );
        assert_eq!(outcome.selected.unwrap().candidate.call, "BB1BB");
    }

    #[test]
    fn empty_candidates_select_nothing() {
        let outcome = evaluate(&AutoReplyConfig::default(), &[], &WorkedContext::default());
        assert!(outcome.selected.is_none());
        assert!(outcome.ranked.is_empty());
    }

    #[test]
    fn prefix_rules_add_and_subtract_weight() {
        let mut config = AutoReplyConfig::default();
        config.rules = vec![];
        config.prefix_rules = vec![
            crate::config::PrefixRule {
                enabled: true,
                prefixes: vec!["ja".into(), "by".into()],
                delta: 25.0,
            },
            crate::config::PrefixRule {
                enabled: true,
                prefixes: vec!["ja1".into()],
                delta: -10.0,
            },
            crate::config::PrefixRule {
                enabled: false,
                prefixes: vec!["ja".into()],
                delta: 100.0,
            },
        ];
        let worked = WorkedContext::default();
        let outcome = evaluate(&config, &[candidate("ja1abc", "PM95", 0.0)], &worked);
        let scored = &outcome.ranked[0];
        assert!((scored.score - 15.0).abs() < 0.001);
        assert!(scored.items.iter().any(|item| item.rule_id == "prefix:ja"));
        assert!(scored.items.iter().any(|item| item.rule_id == "prefix:ja1"));
        assert!(!scored.items.iter().any(|item| item.delta == 100.0));
    }

    #[test]
    fn prefix_rules_ignore_non_matching_call() {
        let mut config = AutoReplyConfig::default();
        config.prefix_rules = vec![crate::config::PrefixRule {
            enabled: true,
            prefixes: vec!["JA".into()],
            delta: 50.0,
        }];
        let outcome = evaluate(
            &config,
            &[candidate("W1AW", "FN31", 0.0)],
            &WorkedContext::default(),
        );
        let scored = &outcome.ranked[0];
        assert!(
            scored
                .items
                .iter()
                .all(|item| !item.rule_id.starts_with("prefix:"))
        );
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
    fn script_rules_match_distance_and_snr_thresholds() {
        let mut config = AutoReplyConfig::default();
        config.rules = vec![];
        config.prefix_rules = vec![];
        config.script_rules = vec![
            crate::config::ScriptRule {
                enabled: true,
                field: "distance_km".into(),
                op: "<".into(),
                value: "500".into(),
                delta: 40.0,
            },
            crate::config::ScriptRule {
                enabled: true,
                field: "snr".into(),
                op: ">=".into(),
                value: "0".into(),
                delta: 5.0,
            },
        ];
        let worked = WorkedContext {
            my_grid: "OM89".into(),
            ..Default::default()
        };
        let outcome = evaluate(&config, &[candidate("JA1ABC", "OM89", 3.0)], &worked);
        let scored = &outcome.ranked[0];
        assert!((scored.score - 45.0).abs() < 0.001);
    }

    #[test]
    fn distance_weight_scales_with_distance() {
        let mut config = AutoReplyConfig::default();
        config.min_score = 0.0;
        config.rules = vec![];
        config.prefix_rules = vec![];
        config.distance_weight_enabled = true;
        config.distance_weight_per_1000km = -10.0;
        let worked = WorkedContext {
            my_grid: "OM89".into(),
            ..Default::default()
        };
        let outcome = evaluate(&config, &[candidate("JA1ABC", "FN31", 0.0)], &worked);
        let scored = &outcome.ranked[0];
        assert!(scored.score < -50.0);
        assert!(
            scored
                .items
                .iter()
                .any(|item| item.rule_id.starts_with("distance:"))
        );
    }

    #[test]
    fn decision_line_lists_applied_rules() {
        let scored = ScoredCandidate {
            candidate: candidate("JA1ABC", "PM95", 3.0),
            score: 25.0,
            items: vec![
                ScoreItem {
                    rule_id: "new_call".into(),
                    delta: 20.0,
                },
                ScoreItem {
                    rule_id: "positive_snr".into(),
                    delta: 5.0,
                },
            ],
        };
        let line = format_decision(&scored);
        assert!(line.contains("JA1ABC"));
        assert!(line.contains("+20(new_call)"));
        assert!(line.contains("+5(positive_snr)"));
    }

    #[test]
    fn extracted_cq_candidates_exclude_self_invalid_and_duplicates() {
        let decodes = [
            ("CQ DX BH8GUQ OM89", 1.0),
            ("CQ DX JA1ABC PM95", -2.0),
            ("CQ TEST JA1ABC PM95", -1.0),
            ("CQ DX W1AW BADGRID", 0.0),
            ("CQ BY VK2XYZ QF56", 3.0),
        ];
        let got = collect_cq_candidates(decodes.into_iter(), "BH8GUQ");
        let calls: Vec<&str> = got.iter().map(|c| c.call.as_str()).collect();
        assert_eq!(calls, vec!["JA1ABC", "VK2XYZ"]);
    }

    fn script_rule(field: &str, op: &str, value: &str) -> crate::config::ScriptRule {
        crate::config::ScriptRule {
            enabled: true,
            field: field.into(),
            op: op.into(),
            value: value.into(),
            delta: 10.0,
        }
    }

    #[test]
    fn grid_prefix_and_equality_are_distinct() {
        let candidate = candidate("JA1ABC", "PM95AA", 0.0);
        assert!(script_rule_matches(
            &script_rule("grid", "prefix", "PM95"),
            &candidate,
            None
        ));
        assert!(!script_rule_matches(
            &script_rule("grid", "==", "PM95"),
            &candidate,
            None
        ));
        assert!(script_rule_matches(
            &script_rule("grid", "==", "pm95aa"),
            &candidate,
            None
        ));
    }

    #[test]
    fn empty_or_invalid_rule_values_are_ignored() {
        let candidate = candidate("JA1ABC", "PM95", 0.0);
        assert!(!script_rule_matches(
            &script_rule("grid", "prefix", ""),
            &candidate,
            None
        ));
        assert!(!script_rule_matches(
            &script_rule("call", "prefix", " "),
            &candidate,
            None
        ));
        assert!(!script_rule_matches(
            &script_rule("snr", ">=", "abc"),
            &candidate,
            None
        ));
        assert!(!script_rule_matches(
            &script_rule("unknown", "==", "x"),
            &candidate,
            None
        ));
    }

    #[test]
    fn snr_equality_uses_tolerance() {
        let candidate = candidate("JA1ABC", "PM95", 0.0);
        assert!(script_rule_matches(
            &script_rule("snr", "==", "0.0005"),
            &candidate,
            None
        ));
        assert!(!script_rule_matches(
            &script_rule("snr", "==", "0.01"),
            &candidate,
            None
        ));
        assert!(script_rule_matches(
            &script_rule("snr", "!=", "0.01"),
            &candidate,
            None
        ));
    }

    #[test]
    fn grid_to_latlon_accepts_eight_chars_and_rejects_non_ascii() {
        let locator = grid_to_latlon("OM89AA00").expect("8-char grid");
        assert!(locator.0.is_finite() && locator.1.is_finite());
        assert!(grid_to_latlon("OM89AA0").is_none());
        assert!(grid_to_latlon("OM89ÄA").is_none());
        let far = grid_distance_km("AA00", "RR99").expect("valid grids");
        assert!(far.is_finite());
        assert!(grid_to_latlon("OM89").is_some());
    }

    #[test]
    fn non_finite_lua_delta_after_f32_cast_is_dropped() {
        let config = AutoReplyConfig {
            min_score: 0.0,
            rules: vec![],
            prefix_rules: vec![],
            distance_weight_enabled: false,
            distance_weight_per_1000km: 0.0,
            script_rules: vec![],
            script_enabled: false,
            script_path: String::new(),
        };
        let scored = score_candidate(
            &config,
            &candidate("JA1ABC", "PM95", 0.0),
            &WorkedContext::default(),
            Some(1e300),
        );
        assert_eq!(scored.score, 0.0);
        assert!(scored.items.is_empty());
    }
}
