use crate::concurrency::ConcurrencyReport;
use crate::limits::LimitCheck;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: &str = "2.0.0";
pub const HOST_VERSION: &str = "soroban-env-host 30.0.1";
pub const XDR_VERSION: &str = "stellar-xdr 30.0.0";
pub const PASS_SUMMARY: &str = "No violation found in these checks";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OverallVerdict {
    Pass,
    Fail,
    Inconclusive,
}

impl OverallVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            OverallVerdict::Pass => "PASS",
            OverallVerdict::Fail => "FAIL",
            OverallVerdict::Inconclusive => "INCONCLUSIVE",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            OverallVerdict::Pass => 0,
            OverallVerdict::Fail => 1,
            OverallVerdict::Inconclusive => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisCompleteness {
    /// "COMPLETE" | "INCOMPLETE"
    pub status: String,
    pub checks_requested: Vec<String>,
    pub checks_completed: Vec<String>,
    pub incomplete_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvocationOutcome {
    /// "SUCCEEDED" | "REVERTED" | "INVALID_INPUT" | "NOT_EXECUTED"
    pub status: String,
    /// "raw_signed_envelope" | "raw_unsigned_envelope" | "fee_bump_envelope" | "constructed_estimate"
    pub input_kind: String,
    pub return_value: Option<String>,
    pub error: Option<String>,
    pub scope_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub code: String,
    /// "limit" | "execution" | "concurrency" | "rpc" | "completeness" | "input" | "scope"
    pub category: String,
    /// "blocker" | "error" | "warning"
    pub severity: String,
    pub message: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcComparison {
    /// "MISMATCH_RPC_GREEN_REDLINE_FAIL" | "BOTH_PASS" | "BOTH_FAIL" | "SKIPPED" | "UNRESOLVED"
    pub status: String,
    /// "GREEN" | "ERROR" | "SKIPPED"
    pub rpc_verdict: String,
    pub rpc_error: Option<String>,
    /// True ONLY when RPC simulation returned GREEN for the same input and a complete Redline
    /// check demonstrated a hard-limit breach.
    pub observed_mismatch: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provenance {
    pub schema_version: String,
    pub network: String,
    pub network_passphrase: String,
    pub rpc_endpoint: String,
    pub rpc_version: Option<String>,
    pub protocol_version: u32,
    pub host_version: String,
    pub xdr_version: String,
    pub latest_ledger: u32,
    pub state_read_ledger_min: Option<u32>,
    pub state_read_ledger_max: Option<u32>,
    pub input_digest: String,
    pub analyzed_at_utc: String,
}

#[derive(Debug, Clone)]
pub struct ReducedVerdict {
    pub overall_verdict: OverallVerdict,
    pub exit_code: u8,
    pub verdict_summary: String,
    pub completeness: AnalysisCompleteness,
    pub violations: Vec<Finding>,
    pub warnings: Vec<Finding>,
    pub rpc_comparison: RpcComparison,
}

pub fn compute_input_digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for p in parts {
        hasher.update((p.len() as u64).to_be_bytes());
        hasher.update(p.as_bytes());
    }
    hex::encode(hasher.finalize())
}

pub fn now_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hour = sod / 3_600;
    let minute = (sod % 3_600) / 60;
    let second = sod % 60;

    // Howard Hinnant civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn is_inconclusive_concurrency_verdict(v: &str) -> bool {
    matches!(
        v,
        "INVALID_INPUT_A"
            | "INVALID_INPUT_B"
            | "TX_A_FAILED_ON_S0"
            | "TX_B_FAILED_ON_S0"
            | "CONTROL_FAILED"
            | "UNCLASSIFIED_REPLAY_FAILURE"
            | "ERROR"
    )
}

#[allow(clippy::too_many_arguments)]
pub fn reduce_verdict(
    checks_requested: Vec<String>,
    checks_completed: Vec<String>,
    mut incomplete_reasons: Vec<String>,
    invocation: &InvocationOutcome,
    limits: &[LimitCheck],
    concurrency: Option<&ConcurrencyReport>,
    rpc_verdict: &str,
    rpc_error: Option<&str>,
    extra_warnings: Vec<Finding>,
    measurement_errors: Vec<String>,
) -> ReducedVerdict {
    let mut violations = Vec::new();
    let mut warnings = extra_warnings;

    for me in &measurement_errors {
        incomplete_reasons.push(me.clone());
    }

    // Limit checks
    let mut limit_failures = Vec::new();
    let mut limit_incomplete = false;
    for c in limits {
        match c.status.as_str() {
            "FAIL" => {
                limit_failures.push(c.config_key.clone());
                violations.push(Finding {
                    code: format!("LIMIT_EXCEEDED:{}", c.config_key),
                    category: "limit".into(),
                    severity: "blocker".into(),
                    message: format!(
                        "{} exceeded ({} / {} {}, +{} over cap)",
                        c.name, c.measured, c.limit, c.unit, c.overage
                    ),
                    detail: c.detail.clone(),
                });
            }
            "INCOMPLETE" => {
                limit_incomplete = true;
                let reason = format!(
                    "Limit check incomplete for {}: {}",
                    c.config_key,
                    c.detail.as_deref().unwrap_or("measurement error")
                );
                incomplete_reasons.push(reason.clone());
                violations.push(Finding {
                    code: format!("LIMIT_INCOMPLETE:{}", c.config_key),
                    category: "completeness".into(),
                    severity: "error".into(),
                    message: reason,
                    detail: c.detail.clone(),
                });
            }
            _ => {
                if c.utilization_pct >= 75.0 {
                    warnings.push(Finding {
                        code: format!("LIMIT_HEADROOM_LOW:{}", c.config_key),
                        category: "limit".into(),
                        severity: "warning".into(),
                        message: format!(
                            "{} at {:.2}% of cap ({} / {} {})",
                            c.name, c.utilization_pct, c.measured, c.limit, c.unit
                        ),
                        detail: c.detail.clone(),
                    });
                }
            }
        }
    }

    // Host execution outcome
    let invocation_reverted = invocation.status == "REVERTED";
    if invocation_reverted {
        violations.push(Finding {
            code: "EXECUTION_REVERTED".into(),
            category: "execution".into(),
            severity: "blocker".into(),
            message: "Contract invocation reverted in soroban-env-host".into(),
            detail: invocation.error.clone(),
        });
    } else if invocation.status == "INVALID_INPUT" {
        let msg = invocation
            .error
            .clone()
            .unwrap_or_else(|| "Invalid invocation input".into());
        incomplete_reasons.push(msg.clone());
        violations.push(Finding {
            code: "INVALID_INPUT".into(),
            category: "input".into(),
            severity: "error".into(),
            message: msg,
            detail: None,
        });
    }

    // Concurrency analysis outcome
    let mut concurrency_inconclusive = false;
    let mut concurrency_failed = false;
    if let Some(conc) = concurrency {
        match conc.verdict.as_str() {
            "FOOTPRINT_INVALIDATION_RACE" => {
                concurrency_failed = true;
                violations.push(Finding {
                    code: "FOOTPRINT_INVALIDATION_RACE".into(),
                    category: "concurrency".into(),
                    severity: "blocker".into(),
                    message: format!(
                        "Caller B's frozen footprint failed on post-A state S1 (order: {})",
                        conc.tested_order
                    ),
                    detail: conc
                        .missing_footprint_key
                        .clone()
                        .or_else(|| conc.trap_message.clone()),
                });
            }
            "BUSINESS_LOGIC_REVERT_AFTER_A" => {
                concurrency_failed = true;
                violations.push(Finding {
                    code: "BUSINESS_LOGIC_REVERT_AFTER_A".into(),
                    category: "concurrency".into(),
                    severity: "blocker".into(),
                    message: format!(
                        "Caller B reverted on post-A state S1 due to contract logic, not a footprint race (order: {})",
                        conc.tested_order
                    ),
                    detail: conc.trap_message.clone(),
                });
            }
            "WRITE_HOTSPOT_CONTENTION" => {
                warnings.push(Finding {
                    code: "WRITE_HOTSPOT_CONTENTION".into(),
                    category: "concurrency".into(),
                    severity: "warning".into(),
                    message: format!(
                        "{} shared write key(s) overlap; concurrent transactions will serialize within the ledger (order: {})",
                        conc.shared_write_keys.len(),
                        conc.tested_order
                    ),
                    detail: Some(conc.recommendation.clone()),
                });
            }
            "CONCURRENCY_SAFE" => {}
            other => {
                concurrency_inconclusive = true;
                let msg = format!("Concurrency analysis incomplete ({other}): {}", conc.summary);
                incomplete_reasons.push(msg.clone());
                violations.push(Finding {
                    code: format!("CONCURRENCY_{other}"),
                    category: "concurrency".into(),
                    severity: "error".into(),
                    message: msg,
                    detail: conc.trap_message.clone(),
                });
            }
        }
    }

    // RPC comparison
    let has_measured_breach = !limit_failures.is_empty();
    let rpc_comparison = match rpc_verdict {
        "SKIPPED" => {
            warnings.push(Finding {
                code: "RPC_COMPARISON_SKIPPED".into(),
                category: "rpc".into(),
                severity: "warning".into(),
                message: "RPC simulateTransaction comparison was skipped; cannot substantiate an RPC mismatch".into(),
                detail: None,
            });
            RpcComparison {
                status: "SKIPPED".into(),
                rpc_verdict: "SKIPPED".into(),
                rpc_error: None,
                observed_mismatch: false,
                summary: "RPC simulateTransaction comparison skipped.".into(),
            }
        }
        "GREEN" => {
            if has_measured_breach {
                RpcComparison {
                    status: "MISMATCH_RPC_GREEN_REDLINE_FAIL".into(),
                    rpc_verdict: "GREEN".into(),
                    rpc_error: None,
                    observed_mismatch: true,
                    summary: format!(
                        "Observed mismatch: RPC simulateTransaction returned GREEN on this input, while Redline measured breach(es) in: {}.",
                        limit_failures.join(", ")
                    ),
                }
            } else if invocation_reverted || concurrency_failed {
                RpcComparison {
                    status: "MISMATCH_RPC_GREEN_REDLINE_FAIL".into(),
                    rpc_verdict: "GREEN".into(),
                    rpc_error: None,
                    observed_mismatch: false,
                    summary: "RPC simulateTransaction returned GREEN on the initial state, while Redline detected a replay or execution failure.".into(),
                }
            } else if limit_incomplete || concurrency_inconclusive || !incomplete_reasons.is_empty() {
                RpcComparison {
                    status: "UNRESOLVED".into(),
                    rpc_verdict: "GREEN".into(),
                    rpc_error: None,
                    observed_mismatch: false,
                    summary: "RPC simulateTransaction returned GREEN, but Redline analysis is incomplete; cannot classify agreement.".into(),
                }
            } else {
                RpcComparison {
                    status: "BOTH_PASS".into(),
                    rpc_verdict: "GREEN".into(),
                    rpc_error: None,
                    observed_mismatch: false,
                    summary: "RPC simulateTransaction returned GREEN and no violation was found in Redline checks.".into(),
                }
            }
        }
        "ERROR" => {
            if has_measured_breach || invocation_reverted {
                RpcComparison {
                    status: "BOTH_FAIL".into(),
                    rpc_verdict: "ERROR".into(),
                    rpc_error: rpc_error.map(|s| s.to_string()),
                    observed_mismatch: false,
                    summary: "Both RPC simulateTransaction and Redline reported a failure on this input.".into(),
                }
            } else {
                let err_txt = rpc_error.unwrap_or("unspecified RPC simulation error");
                incomplete_reasons.push(format!(
                    "Unresolved RPC simulation error while local host reported no breach: {err_txt}"
                ));
                violations.push(Finding {
                    code: "RPC_SIMULATION_UNRESOLVED".into(),
                    category: "rpc".into(),
                    severity: "error".into(),
                    message: "RPC simulateTransaction returned an error not explained by local host checks".into(),
                    detail: Some(err_txt.to_string()),
                });
                RpcComparison {
                    status: "UNRESOLVED".into(),
                    rpc_verdict: "ERROR".into(),
                    rpc_error: Some(err_txt.to_string()),
                    observed_mismatch: false,
                    summary: format!(
                        "Unresolved: RPC simulateTransaction returned ERROR ({err_txt}), while local checks did not reproduce a breach."
                    ),
                }
            }
        }
        other => {
            incomplete_reasons.push(format!("Unknown RPC verdict state: {other}"));
            RpcComparison {
                status: "UNRESOLVED".into(),
                rpc_verdict: other.to_string(),
                rpc_error: rpc_error.map(|s| s.to_string()),
                observed_mismatch: false,
                summary: format!("Unknown RPC verdict state: {other}"),
            }
        }
    };

    // Deduplicate incomplete reasons preserving order
    let mut dedup_reasons = Vec::new();
    for r in incomplete_reasons {
        if !dedup_reasons.contains(&r) {
            dedup_reasons.push(r);
        }
    }

    let missing_required_check = checks_requested
        .iter()
        .any(|req| !checks_completed.iter().any(|done| done == req));
    let is_incomplete = !dedup_reasons.is_empty()
        || missing_required_check
        || limit_incomplete
        || concurrency_inconclusive
        || rpc_comparison.status == "UNRESOLVED";

    let completeness = AnalysisCompleteness {
        status: if is_incomplete { "INCOMPLETE" } else { "COMPLETE" }.into(),
        checks_requested,
        checks_completed,
        incomplete_reasons: dedup_reasons,
    };

    // Strict priority order:
    // 1. INCONCLUSIVE (exit 2)
    // 2. FAIL (exit 1)
    // 3. PASS (exit 0)
    let (overall_verdict, verdict_summary) = if is_incomplete {
        let mut parts = Vec::new();
        if !completeness.incomplete_reasons.is_empty() {
            parts.push(completeness.incomplete_reasons[0].clone());
        } else {
            parts.push("Required analysis checks did not complete".into());
        }
        if has_measured_breach || invocation_reverted || concurrency_failed {
            parts.push("Additional proven blocker(s) retained in violations.".into());
        }
        (
            OverallVerdict::Inconclusive,
            format!("INCONCLUSIVE (do not treat as pass): {}", parts.join(" ")),
        )
    } else if has_measured_breach || invocation_reverted || concurrency_failed {
        let mut reasons = Vec::new();
        if !limit_failures.is_empty() {
            reasons.push(format!("limit breach(es): {}", limit_failures.join(", ")));
        }
        if invocation_reverted {
            reasons.push("host execution reverted".into());
        }
        if let Some(conc) = concurrency {
            if conc.verdict == "FOOTPRINT_INVALIDATION_RACE" {
                reasons.push(format!("footprint invalidation race ({})", conc.tested_order));
            } else if conc.verdict == "BUSINESS_LOGIC_REVERT_AFTER_A" {
                reasons.push(format!(
                    "business-logic revert after Caller A ({})",
                    conc.tested_order
                ));
            }
        }
        (OverallVerdict::Fail, format!("FAIL: {}", reasons.join("; ")))
    } else {
        let summary = if warnings.is_empty() {
            PASS_SUMMARY.to_string()
        } else {
            format!("{PASS_SUMMARY} ({} warning(s))", warnings.len())
        };
        (OverallVerdict::Pass, summary)
    };

    ReducedVerdict {
        overall_verdict,
        exit_code: overall_verdict.exit_code(),
        verdict_summary,
        completeness,
        violations,
        warnings,
        rpc_comparison,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_invocation() -> InvocationOutcome {
        InvocationOutcome {
            status: "SUCCEEDED".into(),
            input_kind: "constructed_estimate".into(),
            return_value: Some("1".into()),
            error: None,
            scope_notes: vec![],
        }
    }

    fn passing_limit() -> LimitCheck {
        LimitCheck {
            name: "Events".into(),
            config_key: "tx_max_contract_events_size_bytes".into(),
            measured: 100,
            limit: 16384,
            overage: 0,
            unit: "bytes".into(),
            utilization_pct: 0.61,
            status: "PASS".into(),
            passed: true,
            rpc_enforced_historically: false,
            detail: None,
        }
    }

    fn failing_limit() -> LimitCheck {
        LimitCheck {
            name: "Events".into(),
            config_key: "tx_max_contract_events_size_bytes".into(),
            measured: 16620,
            limit: 16384,
            overage: 236,
            unit: "bytes".into(),
            utilization_pct: 101.44,
            status: "FAIL".into(),
            passed: false,
            rpc_enforced_historically: false,
            detail: None,
        }
    }

    fn mock_conc(verdict: &str) -> ConcurrencyReport {
        ConcurrencyReport {
            verdict: verdict.into(),
            tx_a_on_s0: "SUCCESS".into(),
            tx_b_on_s0: "SUCCESS".into(),
            tx_b_enforcing_on_s0: "SUCCESS".into(),
            tx_b_on_s1: "UNKNOWN".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: "A -> B".into(),
            untested_scope: vec![],
            shared_write_keys: vec![],
            shared_read_write_keys: vec![],
            newly_required_keys: vec![],
            missing_footprint_key: None,
            trap_message: Some("mock".into()),
            recommendation: "rec".into(),
            summary: format!("mock {verdict}"),
        }
    }

    #[test]
    fn test_inconclusive_beats_pass_and_fail() {
        let r = reduce_verdict(
            vec!["limits".into(), "concurrency".into()],
            vec!["limits".into()],
            vec![],
            &ok_invocation(),
            &[failing_limit()],
            Some(&mock_conc("INVALID_INPUT_B")),
            "GREEN",
            None,
            vec![],
            vec![],
        );
        assert_eq!(r.overall_verdict, OverallVerdict::Inconclusive);
        assert_eq!(r.exit_code, 2);
        // Proven limit blocker is retained alongside incomplete concurrency finding.
        assert!(r.violations.iter().any(|v| v.code == "LIMIT_EXCEEDED:tx_max_contract_events_size_bytes"));
        assert!(r.violations.iter().any(|v| v.code == "CONCURRENCY_INVALID_INPUT_B"));
    }

    #[test]
    fn test_fail_on_complete_limit_breach_and_rpc_mismatch() {
        let r = reduce_verdict(
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec![],
            &ok_invocation(),
            &[failing_limit()],
            None,
            "GREEN",
            None,
            vec![],
            vec![],
        );
        assert_eq!(r.overall_verdict, OverallVerdict::Fail);
        assert_eq!(r.exit_code, 1);
        assert!(r.rpc_comparison.observed_mismatch);
    }

    #[test]
    fn test_skipped_rpc_cannot_substantiate_mismatch() {
        let r = reduce_verdict(
            vec!["limits".into(), "host_execution".into()],
            vec!["limits".into(), "host_execution".into()],
            vec![],
            &ok_invocation(),
            &[failing_limit()],
            None,
            "SKIPPED",
            None,
            vec![],
            vec![],
        );
        assert_eq!(r.overall_verdict, OverallVerdict::Fail);
        assert_eq!(r.rpc_comparison.status, "SKIPPED");
        assert!(!r.rpc_comparison.observed_mismatch);
    }

    #[test]
    fn test_unresolved_rpc_error_is_inconclusive() {
        let r = reduce_verdict(
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec![],
            &ok_invocation(),
            &[passing_limit()],
            None,
            "ERROR",
            Some("mystery error"),
            vec![],
            vec![],
        );
        assert_eq!(r.overall_verdict, OverallVerdict::Inconclusive);
        assert_eq!(r.exit_code, 2);
        assert_eq!(r.rpc_comparison.status, "UNRESOLVED");
    }

    #[test]
    fn test_pass_uses_qualified_wording() {
        let r = reduce_verdict(
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec!["limits".into(), "host_execution".into(), "rpc_comparison".into()],
            vec![],
            &ok_invocation(),
            &[passing_limit()],
            None,
            "GREEN",
            None,
            vec![],
            vec![],
        );
        assert_eq!(r.overall_verdict, OverallVerdict::Pass);
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.verdict_summary, PASS_SUMMARY);
    }
}
