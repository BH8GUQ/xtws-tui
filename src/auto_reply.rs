//! Automatic reply scoring.
//!
//! `evaluate` turns decoded CQ calls into ranked candidates: each enabled rule in
//! `config.auto_reply.rules` contributes its weight when its condition matches,
//! and the best candidate at or above `min_score` wins. Call `evaluate` once per
//! receive slot when automatic operation is enabled.

use crate::config::AutoReplyConfig;
use crate::dxcc;
use crate::qso::parse_cq;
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
}

#[derive(Debug, Clone, Default)]
pub struct AutoReplyOutcome {
    pub ranked: Vec<ScoredCandidate>,
    pub selected: Option<ScoredCandidate>,
}

/// Extracts CQ callers from one slot's decodes.
pub fn extract_cq_candidates(decodes: &[Decoded]) -> Vec<DecodeCandidate> {
    decodes
        .iter()
        .filter_map(|decoded| {
            parse_cq(&decoded.text).map(|(call, grid)| DecodeCandidate {
                call,
                grid,
                snr_db: decoded.snr_db,
            })
        })
        .collect()
}

/// Scores all candidates and picks the best one above `min_score`.
pub fn evaluate(
    config: &AutoReplyConfig,
    candidates: &[DecodeCandidate],
    worked: &WorkedContext,
) -> AutoReplyOutcome {
    let mut ranked: Vec<ScoredCandidate> = candidates
        .iter()
        .map(|candidate| score_candidate(config, candidate, worked))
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

fn score_candidate(
    config: &AutoReplyConfig,
    candidate: &DecodeCandidate,
    worked: &WorkedContext,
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
    ScoredCandidate {
        candidate: candidate.clone(),
        score,
        items,
    }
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
}
