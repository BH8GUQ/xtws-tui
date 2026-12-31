//! QSO state machine and message parsing logic.
//!
//! This module tracks the active contact, decides whether to transmit or receive on
//! the next time slot, and turns decoded FT8 text into state transitions.

use mfsk_core::msg::decoded::Decoded;
use std::collections::{HashSet, VecDeque};

const SNR_MIN: i32 = -50;
const SNR_MAX: i32 = 50;

/// A next-step instruction for the runtime loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Wait for the next receive window.
    Receive,
    /// Transmit the provided FT8 message text.
    Transmit { text: String },
}

#[derive(Debug, Clone, PartialEq)]
enum QsoState {
    Idle,
    CqSent,
    ReportSent,
    Rr73Sent,
    ReplySent,
    RReportSent,
    Send73,
}

#[derive(Debug, Clone)]
struct Target {
    call: String,
    grid: Option<String>,
    their_snr: Option<i32>,
    my_snr: Option<i32>,
}

/// Summary record emitted when a QSO reaches a completed state.
#[derive(Debug, Clone)]
pub struct CompletedQso {
    /// Remote callsign.
    pub call: String,
    /// Optional remote Maidenhead square.
    pub grid: Option<String>,
    /// Their received SNR.
    pub their_snr: Option<i32>,
    /// Our reported SNR.
    pub my_snr: Option<i32>,
    /// Slot index where the QSO started.
    pub start_slot: u64,
}

/// Maintains the interaction state for a single QSO and decides what to transmit next.
pub struct QsoStateMachine {
    my_call: String,
    my_grid: String,
    max_retries: u32,
    auto_cq_attempts: u32,
    auto_cq: bool,
    idle_slots_before_cq: u32,

    state: QsoState,
    target: Option<Target>,
    tx_parity: Option<bool>,
    manual_cq_active: bool,
    retries: u32,
    idle_slots: u32,
    worked: HashSet<String>,
    worked_grids: HashSet<String>,
    worked_dxcc: HashSet<String>,
    start_slot: u64,
    completed: VecDeque<CompletedQso>,
}

impl QsoStateMachine {
    /// Creates a new machine with the local station identity and tuning parameters.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        my_call: String,
        my_grid: String,
        max_retries: u32,
        auto_cq_attempts: u32,
        auto_cq: bool,
        idle_slots_before_cq: u32,
        worked: HashSet<String>,
        worked_grids: HashSet<String>,
        worked_dxcc: HashSet<String>,
    ) -> Self {
        Self {
            my_call,
            my_grid,
            max_retries,
            auto_cq_attempts,
            auto_cq,
            idle_slots_before_cq,
            state: QsoState::Idle,
            target: None,
            tx_parity: None,
            manual_cq_active: false,
            retries: 0,
            idle_slots: 0,
            worked,
            worked_grids,
            worked_dxcc,
            start_slot: 0,
            completed: VecDeque::new(),
        }
    }

    /// Removes and returns the next completed QSO record, if one exists.
    pub fn take_completed(&mut self) -> Option<CompletedQso> {
        self.completed.pop_front()
    }

    /// Records a grid square as worked so future CQ evaluation sees it as old.
    pub fn insert_worked_grid(&mut self, grid: String) {
        if !grid.is_empty() {
            self.worked_grids.insert(grid);
        }
    }

    /// Records a DXCC entity as worked so future CQ evaluation sees it as old.
    pub fn insert_worked_dxcc(&mut self, dxcc: String) {
        if !dxcc.is_empty() {
            self.worked_dxcc.insert(dxcc);
        }
    }

    /// Returns the active working target only after the station has already sent a reply.
    pub fn working_target_call(&self) -> Option<&str> {
        match self.state {
            QsoState::Idle | QsoState::ReplySent | QsoState::CqSent => None,
            QsoState::ReportSent
            | QsoState::Rr73Sent
            | QsoState::RReportSent
            | QsoState::Send73 => self.target.as_ref().map(|t| t.call.as_str()),
        }
    }

    /// Index of the currently active WSJT-X TX slot (0 = TX1 .. 5 = TX6 CQ).
    pub fn active_tx_slot(&self) -> usize {
        match self.state {
            QsoState::Idle => 5,
            QsoState::CqSent => 5,
            QsoState::ReplySent => 0,
            QsoState::ReportSent => 1,
            QsoState::RReportSent => 2,
            QsoState::Rr73Sent => 3,
            QsoState::Send73 => 4,
        }
    }

    pub fn target_call(&self) -> Option<&str> {
        self.target.as_ref().map(|t| t.call.as_str())
    }

    pub fn target_grid(&self) -> Option<&str> {
        self.target.as_ref().and_then(|t| t.grid.as_deref())
    }

    pub fn their_snr(&self) -> Option<i32> {
        self.target.as_ref().and_then(|t| t.their_snr)
    }

    pub fn my_snr(&self) -> Option<i32> {
        self.target.as_ref().and_then(|t| t.my_snr)
    }

    /// Starts a manual QSO against the provided station on the given receive slot.
    pub fn start_manual_qso(
        &mut self,
        call: String,
        grid: Option<String>,
        rx_parity: bool,
        rx_slot: u64,
    ) {
        let call = call.trim().to_ascii_uppercase();
        if call.is_empty() || call == self.my_call.to_ascii_uppercase() {
            return;
        }
        let grid = grid
            .filter(|g| is_maidenhead_grid(g))
            .map(|g| g.to_ascii_uppercase());
        self.target = Some(Target {
            call,
            grid,
            their_snr: None,
            my_snr: None,
        });
        self.state = QsoState::ReplySent;
        self.tx_parity = Some(!rx_parity);
        self.manual_cq_active = false;
        self.retries = 0;
        self.start_slot = rx_slot;
    }

    /// Starts or resumes a manual CQ burst on the configured TX parity.
    pub fn start_manual_cq(&mut self, tx_slot_parity: bool, start_slot: u64) {
        self.state = QsoState::CqSent;
        self.target = None;
        self.tx_parity = Some(tx_slot_parity);
        self.manual_cq_active = true;
        self.retries = 0;
        self.idle_slots = 0;
        self.start_slot = start_slot;
    }

    pub fn stop_manual_cq(&mut self) {
        self.state = QsoState::Idle;
        self.target = None;
        self.tx_parity = None;
        self.manual_cq_active = false;
        self.retries = 0;
        self.idle_slots = 0;
        self.start_slot = 0;
    }

    pub fn is_manual_cq_active(&self) -> bool {
        self.manual_cq_active
    }

    fn reset(&mut self) {
        self.state = QsoState::Idle;
        self.target = None;
        self.tx_parity = None;
        self.manual_cq_active = false;
        self.retries = 0;
        self.idle_slots = 0;
    }

    fn finish(&mut self) {
        if let Some(t) = self.target.take() {
            self.worked.insert(t.call.clone());
            self.completed.push_back(CompletedQso {
                call: t.call,
                grid: t.grid,
                their_snr: t.their_snr,
                my_snr: t.my_snr,
                start_slot: self.start_slot,
            });
        }
        self.reset();
    }

    fn retry_limit(&self) -> u32 {
        match self.state {
            QsoState::CqSent => self.auto_cq_attempts,
            _ => self.max_retries,
        }
    }

    /// Returns the next action without mutating any state.
    pub fn next_action(&self, slot_parity: bool) -> Action {
        if self.state == QsoState::Idle {
            return Action::Receive;
        }
        let tx_p = match self.tx_parity {
            Some(p) => p,
            None => return Action::Receive,
        };
        if slot_parity != tx_p {
            return Action::Receive;
        }
        if self.retries >= self.retry_limit() {
            return Action::Receive;
        }

        let text = match self.state {
            QsoState::CqSent => format!("CQ {} {}", self.my_call, self.my_grid),
            QsoState::ReplySent => {
                let t = self.target.as_ref().unwrap();
                format!("{} {} {}", t.call, self.my_call, self.my_grid)
            }
            QsoState::ReportSent => {
                let t = self.target.as_ref().unwrap();
                let r = t.their_snr.unwrap_or(-10);
                format!("{} {} {}", t.call, self.my_call, format_snr(r))
            }
            QsoState::RReportSent => {
                let t = self.target.as_ref().unwrap();
                let r = t.their_snr.unwrap_or(-10);
                format!("{} {} R{}", t.call, self.my_call, format_snr(r))
            }
            QsoState::Rr73Sent => {
                let t = self.target.as_ref().unwrap();
                format!("{} {} RR73", t.call, self.my_call)
            }
            QsoState::Send73 => {
                let t = self.target.as_ref().unwrap();
                format!("{} {} 73", t.call, self.my_call)
            }
            QsoState::Idle => return Action::Receive,
        };
        Action::Transmit { text }
    }

    /// Same as [`Self::next_action`], but returns `None` without touching state
    /// when transmission is disabled.
    pub fn next_action_if(&mut self, tx_enabled: bool, slot_parity: bool) -> Option<Action> {
        if !tx_enabled {
            return None;
        }
        let action = self.next_action(slot_parity);
        if action == Action::Receive
            && self.state != QsoState::Idle
            && self.tx_parity == Some(slot_parity)
            && self.retries >= self.retry_limit()
        {
            self.reset();
        }
        Some(action)
    }

    /// Commits state advancement after a transmit action was actually played.
    pub fn on_tx_played(&mut self, action: &Action, slot_parity: bool) {
        if !matches!(action, Action::Transmit { .. }) {
            return;
        }
        if self.tx_parity != Some(slot_parity) || self.state == QsoState::Idle {
            return;
        }
        self.retries = self.retries.saturating_add(1);
        if matches!(self.state, QsoState::Rr73Sent | QsoState::Send73) {
            self.finish();
        }
    }

    /// Consumes decoded FT8 text and updates the internal state machine for the next interaction.
    pub fn on_decode(&mut self, results: &[Decoded], rx_parity: bool, rx_slot: u64) {
        if let Some(tx_p) = self.tx_parity
            && rx_parity == tx_p
        {
            return;
        }

        // next_action early-returns on the non-TX parity, so an exhausted CQ never
        // gets cleared there. Drop it here before matching so a fresh CQ that lands
        // in this frame can still trigger auto-reply on the current slot.
        if self.state == QsoState::CqSent && self.retries >= self.retry_limit() {
            self.reset();
        }

        if self.state == QsoState::Idle {
            if results.is_empty() {
                self.idle_slots = self.idle_slots.saturating_add(1);
            } else {
                self.idle_slots = 0;
            }
        }

        match self.state {
            QsoState::Idle => {
                if self.auto_cq
                    && self.idle_slots_before_cq > 0
                    && self.idle_slots >= self.idle_slots_before_cq
                {
                    self.state = QsoState::CqSent;
                    self.tx_parity = Some(!rx_parity);
                    self.manual_cq_active = true;
                    self.target = None;
                    self.retries = 0;
                    self.idle_slots = 0;
                    self.start_slot = rx_slot;
                }
            }
            QsoState::CqSent => {
                for d in results {
                    if let Some((call, grid)) = parse_me_other_grid(&d.text, &self.my_call) {
                        let their_snr = d.snr_db.round() as i32;
                        self.target = Some(Target {
                            call,
                            grid: Some(grid),
                            their_snr: Some(their_snr),
                            my_snr: None,
                        });
                        self.state = QsoState::ReportSent;
                        self.manual_cq_active = false;
                        self.retries = 0;
                        return;
                    }
                }
            }
            QsoState::ReportSent => {
                for d in results {
                    if let Some((call, snr)) = parse_me_other_rreport(&d.text, &self.my_call)
                        && let Some(ref mut t) = self.target
                        && t.call.eq_ignore_ascii_case(&call)
                    {
                        t.my_snr = Some(snr);
                        self.state = QsoState::Rr73Sent;
                        self.retries = 0;
                        return;
                    }
                }
            }
            QsoState::ReplySent => {
                for d in results {
                    if let Some((call, snr)) = parse_me_other_report(&d.text, &self.my_call)
                        && let Some(ref mut t) = self.target
                        && t.call.eq_ignore_ascii_case(&call)
                    {
                        t.my_snr = Some(snr);
                        t.their_snr = Some(d.snr_db.round() as i32);
                        self.state = QsoState::RReportSent;
                        self.retries = 0;
                        return;
                    }
                }
            }
            QsoState::RReportSent => {
                for d in results {
                    if let Some(call) = parse_me_other_with(&d.text, &self.my_call, "RR73")
                        && self
                            .target
                            .as_ref()
                            .map(|t| t.call.eq_ignore_ascii_case(&call))
                            .unwrap_or(false)
                    {
                        self.state = QsoState::Send73;
                        self.retries = 0;
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn state_name(&self) -> &'static str {
        match self.state {
            QsoState::Idle => "Idle",
            QsoState::CqSent => "CQ",
            QsoState::ReportSent => "Rpt",
            QsoState::Rr73Sent => "RR73",
            QsoState::ReplySent => "Reply",
            QsoState::RReportSent => "R-Rpt",
            QsoState::Send73 => "73",
        }
    }
}

pub fn format_snr(snr: i32) -> String {
    if snr >= 0 {
        format!("+{:02}", snr)
    } else {
        format!("-{:02}", snr.unsigned_abs())
    }
}

/// Returns whether the token is a valid Maidenhead grid square (4 or 6 chars).
pub fn is_maidenhead_grid(s: &str) -> bool {
    if !s.is_ascii() || s.eq_ignore_ascii_case("RR73") {
        return false;
    }
    let b = s.as_bytes();
    if b.len() != 4 && b.len() != 6 {
        return false;
    }
    let upper = |c: u8| c.to_ascii_uppercase();
    if !(b'A'..=b'R').contains(&upper(b[0]))
        || !(b'A'..=b'R').contains(&upper(b[1]))
        || !b[2].is_ascii_digit()
        || !b[3].is_ascii_digit()
    {
        return false;
    }
    if b.len() == 6
        && (!(b'A'..=b'X').contains(&upper(b[4])) || !(b'A'..=b'X').contains(&upper(b[5])))
    {
        return false;
    }
    true
}

/// Callsign check supporting portable/mobile modifiers such as JA1ABC/P,
/// W1AW/QRP, KH0/JA1ABC and JA1ABC/1; rejects malformed or ambiguous slashes.
pub fn is_valid_callsign(call: &str) -> bool {
    let trimmed = call.trim();
    if trimmed.len() < 3 || trimmed.len() > 12 || !trimmed.is_ascii() {
        return false;
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() > 2 || parts.iter().any(|part| part.is_empty()) {
        return false;
    }
    let mut standard_parts = 0;
    for part in &parts {
        if !part.bytes().all(|b| b.is_ascii_alphanumeric()) || part.len() > 8 {
            return false;
        }
        let has_alpha = part.bytes().any(|b| b.is_ascii_alphabetic());
        let has_digit = part.bytes().any(|b| b.is_ascii_digit());
        if has_alpha && has_digit && part.len() >= 3 {
            standard_parts += 1;
        } else if !is_call_modifier(part) {
            return false;
        }
    }
    if parts.len() == 2 {
        standard_parts >= 1 && (is_call_modifier(parts[1]) || standard_parts == 2)
    } else {
        standard_parts == 1
    }
}

fn is_call_modifier(part: &str) -> bool {
    match part.len() {
        1 => part
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()),
        2..=4 => part.bytes().all(|b| b.is_ascii_uppercase()),
        _ => false,
    }
}

/// // 解析 CQ 消息并返回呼号与网格，支持 CQ DX/BY/TEST/POTA 等修饰词。
pub fn parse_cq(text: &str) -> Option<(String, String)> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 3 || !p[0].eq_ignore_ascii_case("CQ") {
        return None;
    }
    for pair in p[1..].windows(2) {
        if is_valid_callsign(pair[0]) && is_maidenhead_grid(pair[1]) {
            return Some((pair[0].to_ascii_uppercase(), pair[1].to_ascii_uppercase()));
        }
    }
    None
}

fn parse_me_other_grid(text: &str, my_call: &str) -> Option<(String, String)> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 3
        || !p[0].eq_ignore_ascii_case(my_call)
        || p[1].eq_ignore_ascii_case(my_call)
        || !is_valid_callsign(p[1])
        || !is_maidenhead_grid(p[2])
    {
        return None;
    }
    Some((p[1].to_ascii_uppercase(), p[2].to_ascii_uppercase()))
}

fn parse_snr_token(token: &str) -> Option<i32> {
    let snr = token.parse::<i32>().ok()?;
    if (SNR_MIN..=SNR_MAX).contains(&snr) {
        Some(snr)
    } else {
        None
    }
}

fn parse_me_other_report(text: &str, my_call: &str) -> Option<(String, i32)> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 3
        || !p[0].eq_ignore_ascii_case(my_call)
        || p[1].eq_ignore_ascii_case(my_call)
        || !is_valid_callsign(p[1])
    {
        return None;
    }
    if p[2].starts_with('R') || p[2].starts_with('r') {
        return None;
    }
    let snr = parse_snr_token(p[2])?;
    Some((p[1].to_ascii_uppercase(), snr))
}

fn parse_me_other_rreport(text: &str, my_call: &str) -> Option<(String, i32)> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 3
        || !p[0].eq_ignore_ascii_case(my_call)
        || p[1].eq_ignore_ascii_case(my_call)
        || !is_valid_callsign(p[1])
    {
        return None;
    }
    let r = p[2].strip_prefix('R').or_else(|| p[2].strip_prefix('r'))?;
    let snr = parse_snr_token(r)?;
    Some((p[1].to_ascii_uppercase(), snr))
}

fn parse_me_other_with(text: &str, my_call: &str, token: &str) -> Option<String> {
    let p: Vec<&str> = text.split_whitespace().collect();
    if p.len() < 3
        || !p[0].eq_ignore_ascii_case(my_call)
        || p[1].eq_ignore_ascii_case(my_call)
        || !is_valid_callsign(p[1])
        || p[2] != token
    {
        return None;
    }
    Some(p[1].to_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(_cq: bool, _new_grid: bool, _new_dxcc: bool) -> QsoStateMachine {
        make_with_auto_cq(false, 0)
    }

    fn make_with_auto_cq(auto_cq: bool, idle_slots_before_cq: u32) -> QsoStateMachine {
        QsoStateMachine::new(
            "JA1ABC".to_string(),
            "PM95".to_string(),
            3,
            1,
            auto_cq,
            idle_slots_before_cq,
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        )
    }

    #[test]
    fn manual_cq_schedules_tx_for_configured_slot_parity() {
        let mut qso = make(false, false, false);
        qso.start_manual_cq(true, 7);
        assert_eq!(qso.state_name(), "CQ");
        assert!(
            matches!(qso.next_action(true), Action::Transmit { text } if text == "CQ JA1ABC PM95")
        );
        assert_eq!(qso.next_action(false), Action::Receive);
        assert_eq!(qso.start_slot, 7);
    }

    #[test]
    fn manual_reply_to_odd_slot_transmits_on_even_slot() {
        let mut qso = make(false, false, false);
        qso.start_manual_qso("JA2XYZ".into(), Some("PM95".into()), true, 7);
        assert_eq!(qso.next_action(true), Action::Receive);
        assert!(
            matches!(qso.next_action(false), Action::Transmit { text } if text == "JA2XYZ JA1ABC PM95")
        );
    }

    #[test]
    fn manual_cq_ignores_opposite_parity() {
        let mut qso = make(false, false, false);
        qso.start_manual_cq(false, 0);
        assert_eq!(
            qso.next_action(false),
            Action::Transmit {
                text: "CQ JA1ABC PM95".to_string()
            }
        );
        assert_eq!(qso.next_action(true), Action::Receive);
    }

    #[test]
    fn working_tag_starts_only_after_reply_has_been_sent() {
        let mut qso = make(false, false, false);
        qso.target = Some(Target {
            call: "ID1OHJ".to_string(),
            grid: Some("OL39".to_string()),
            their_snr: None,
            my_snr: None,
        });
        qso.state = QsoState::ReplySent;
        assert_eq!(qso.working_target_call(), None);
        qso.state = QsoState::ReportSent;
        assert_eq!(qso.working_target_call(), Some("ID1OHJ"));
    }

    #[test]
    fn callsign_accepts_portable_and_rejects_malformed_slashes() {
        for call in [
            "JA1ABC",
            "JA1ABC/P",
            "W1AW/QRP",
            "KH0/JA1ABC",
            "JA1ABC/1",
            "3Y0Z",
        ] {
            assert!(is_valid_callsign(call), "{call} should be valid");
        }
        for call in [
            "JA1ABC/",
            "/P",
            "JA1ABC//P",
            "JA1ABC/TOOLONG",
            "123/456",
            "A/B",
        ] {
            assert!(!is_valid_callsign(call), "{call} should be rejected");
        }
    }

    #[test]
    fn parse_cq_and_qso_accept_portable_callsigns() {
        assert_eq!(
            parse_cq("CQ POTA JA1ABC/P PM95"),
            Some(("JA1ABC/P".into(), "PM95".into()))
        );
        assert_eq!(
            parse_me_other_grid("BH8GUQ W1AW/QRP FN31", "BH8GUQ"),
            Some(("W1AW/QRP".into(), "FN31".into()))
        );
    }

    #[test]
    fn parse_cq_accepts_modifiers() {
        assert_eq!(
            parse_cq("CQ DX JA1ABC PM95"),
            Some(("JA1ABC".into(), "PM95".into()))
        );
        assert_eq!(
            parse_cq("CQ TEST JA1ABC PM95"),
            Some(("JA1ABC".into(), "PM95".into()))
        );
        assert_eq!(
            parse_cq("CQ POTA JA1ABC RO89"),
            Some(("JA1ABC".into(), "RO89".into()))
        );
        assert_eq!(
            parse_cq("CQ ZONE 3 JA1ABC PM95"),
            Some(("JA1ABC".into(), "PM95".into()))
        );
        assert_eq!(
            parse_cq("CQ BY BH8GUQ OM89"),
            Some(("BH8GUQ".into(), "OM89".into()))
        );
        assert_eq!(parse_cq("CQ DX JA1ABC"), None);
        assert_eq!(parse_cq("CQ DX JA1ABC XXX"), None);
    }

    #[test]
    fn maidenhead_validation_is_strict() {
        assert!(is_maidenhead_grid("PM95"));
        assert!(is_maidenhead_grid("RO89"));
        assert!(is_maidenhead_grid("OM89AA"));
        assert!(!is_maidenhead_grid("PM95A"));
        assert!(!is_maidenhead_grid("PM95AAAA"));
        assert!(!is_maidenhead_grid("SM95"));
        assert!(!is_maidenhead_grid("RR73"));
        assert!(!is_maidenhead_grid("PM9"));
    }

    #[test]
    fn report_parsers_validate_sender_and_range() {
        assert_eq!(
            parse_me_other_report("JA1ABC W1AW -10", "JA1ABC"),
            Some(("W1AW".into(), -10))
        );
        assert_eq!(parse_me_other_report("JA1ABC JA1ABC -10", "JA1ABC"), None);
        assert_eq!(parse_me_other_report("JA1ABC W1AW -51", "JA1ABC"), None);
        assert_eq!(parse_me_other_report("JA1ABC W1AW 51", "JA1ABC"), None);
        assert_eq!(
            parse_me_other_rreport("JA1ABC W1AW R-05", "JA1ABC"),
            Some(("W1AW".into(), -5))
        );
        assert_eq!(parse_me_other_rreport("JA1ABC W1AW -5", "JA1ABC"), None);
        assert_eq!(
            parse_me_other_grid("JA1ABC W1AW PM95", "JA1ABC"),
            Some(("W1AW".into(), "PM95".into()))
        );
        assert_eq!(parse_me_other_grid("JA1ABC W1AW PM9", "JA1ABC"), None);
    }

    #[test]
    fn snr_format_handles_min_value() {
        assert_eq!(format_snr(-10), "-10");
        assert_eq!(format_snr(5), "+05");
        assert_eq!(
            format_snr(i32::MIN),
            format!("-{}", i32::MIN.unsigned_abs())
        );
    }

    #[test]
    fn start_manual_qso_uses_grid_and_rejects_self() {
        let mut qso = make(false, false, false);
        qso.start_manual_qso("W1AW".into(), Some("fn31".into()), false, 3);
        assert_eq!(qso.target.as_ref().unwrap().grid.as_deref(), Some("FN31"));
        assert_eq!(qso.start_slot, 3);
        qso.start_manual_qso("ja1abc".into(), Some("PM95".into()), false, 4);
        assert_eq!(qso.target.as_ref().unwrap().call, "W1AW");
    }

    #[test]
    fn tx_gate_and_commit_are_separate() {
        let mut qso = make(false, false, false);
        qso.start_manual_cq(true, 1);
        assert_eq!(qso.next_action_if(false, true), None);
        assert_eq!(qso.retries, 0);
        assert_eq!(qso.state_name(), "CQ");
        let action = qso.next_action_if(true, true).unwrap();
        assert!(matches!(action, Action::Transmit { .. }));
        assert_eq!(qso.retries, 0);
        qso.on_tx_played(&action, true);
        assert_eq!(qso.retries, 1);
        // Wrong parity does not advance.
        qso.on_tx_played(&action, false);
        assert_eq!(qso.retries, 1);
    }

    #[test]
    fn rr73_completion_waits_for_played_transmission() {
        let mut qso = make(false, false, false);
        qso.target = Some(Target {
            call: "W1AW".into(),
            grid: Some("FN31".into()),
            their_snr: Some(-5),
            my_snr: Some(-7),
        });
        qso.state = QsoState::Rr73Sent;
        qso.tx_parity = Some(true);
        let action = qso.next_action(true);
        assert!(matches!(action, Action::Transmit { ref text } if text == "W1AW JA1ABC RR73"));
        assert!(qso.take_completed().is_none());
        qso.on_tx_played(&action, true);
        let done = qso.take_completed().expect("completed after TX");
        assert_eq!(done.call, "W1AW");
        assert_eq!(qso.state_name(), "Idle");
    }

    #[test]
    fn idle_slots_only_increment_when_idle_and_auto_cq_is_gated() {
        let mut qso = make_with_auto_cq(true, 2);
        qso.on_decode(&[], false, 1);
        assert_eq!(qso.idle_slots, 1);
        qso.on_decode(&[], false, 2);
        assert_eq!(qso.state_name(), "CQ");
        qso.reset();
        assert_eq!(qso.idle_slots, 0);

        let mut disabled = make_with_auto_cq(false, 1);
        disabled.on_decode(&[], false, 1);
        assert_eq!(disabled.state_name(), "Idle");
        assert_eq!(disabled.idle_slots, 1);
    }
}
