use crate::config::NetworkCapsSummary;
use serde::{Deserialize, Serialize};
use soroban_env_host::e2e_invoke::InvokeHostFunctionRecordingModeResult;
use stellar_xdr::{ContractEvent, LedgerKey, Limits, ReadXdr, WriteXdr};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LimitCheck {
    pub name: String,
    pub config_key: String,
    pub measured: u64,
    pub limit: u64,
    pub overage: u64,
    pub unit: String,
    pub utilization_pct: f64,
    /// "PASS" | "FAIL" | "INCOMPLETE"
    pub status: String,
    pub passed: bool,
    /// Historical note on whether Stellar RPC 30.0.1 simulateTransaction was observed enforcing this cap.
    /// Does NOT substitute for live comparison against `rpc_sim.verdict` on the current input.
    pub rpc_enforced_historically: bool,
    pub detail: Option<String>,
}

fn make_check(
    name: &str,
    config_key: &str,
    measured: u64,
    limit: u64,
    unit: &str,
    rpc_enforced_historically: bool,
    detail: Option<String>,
) -> LimitCheck {
    if limit == 0 {
        return LimitCheck {
            name: name.to_string(),
            config_key: config_key.to_string(),
            measured,
            limit,
            overage: 0,
            unit: unit.to_string(),
            utilization_pct: 0.0,
            status: "INCOMPLETE".into(),
            passed: false,
            rpc_enforced_historically,
            detail: Some(
                detail.unwrap_or_else(|| "Network config cap is zero or missing".into()),
            ),
        };
    }
    let pct = (measured as f64 / limit as f64) * 100.0;
    let passed = measured <= limit;
    let overage = measured.saturating_sub(limit);
    LimitCheck {
        name: name.to_string(),
        config_key: config_key.to_string(),
        measured,
        limit,
        overage,
        unit: unit.to_string(),
        utilization_pct: (pct * 100.0).round() / 100.0,
        status: if passed { "PASS" } else { "FAIL" }.into(),
        passed,
        rpc_enforced_historically,
        detail,
    }
}

fn make_incomplete(
    name: &str,
    config_key: &str,
    limit: u64,
    unit: &str,
    rpc_enforced_historically: bool,
    reason: String,
) -> LimitCheck {
    LimitCheck {
        name: name.to_string(),
        config_key: config_key.to_string(),
        measured: 0,
        limit,
        overage: 0,
        unit: unit.to_string(),
        utilization_pct: 0.0,
        status: "INCOMPLETE".into(),
        passed: false,
        rpc_enforced_historically,
        detail: Some(reason),
    }
}

/// Exact XDR byte size of all emitted non-diagnostic contract events (matches `encode_contract_events`
/// in `soroban-env-host 30.0.1` and Stellar Core's `tx_max_contract_events_size_bytes` accounting).
/// Fails explicitly on serialization error rather than substituting 0.
pub fn measure_contract_events_xdr_bytes(events: &[ContractEvent]) -> Result<u64, String> {
    let mut total = 0u64;
    for (idx, ev) in events.iter().enumerate() {
        let encoded = ev
            .to_xdr(Limits::none())
            .map_err(|e| format!("failed to XDR-encode contract event #{idx}: {e}"))?;
        total = total
            .checked_add(encoded.len() as u64)
            .ok_or_else(|| "contract events byte size overflow".to_string())?;
    }
    Ok(total)
}

pub fn measure_events_size_bytes(res: &InvokeHostFunctionRecordingModeResult) -> Result<u64, String> {
    measure_contract_events_xdr_bytes(&res.contract_events)
}

/// Measure maximum ContractData key and entry XDR sizes from recorded ledger changes.
/// Fails explicitly if any `encoded_key` cannot be decoded as a `LedgerKey`.
pub fn measure_max_key_and_entry_bytes(
    changes: &[(Vec<u8>, Option<Vec<u8>>)],
) -> Result<(u64, u64), String> {
    let mut max_key_bytes: u64 = 0;
    let mut max_entry_bytes: u64 = 0;
    for (idx, (enc_key, enc_val)) in changes.iter().enumerate() {
        let key = LedgerKey::from_xdr(enc_key, Limits::none())
            .map_err(|e| format!("failed to decode LedgerKey for change #{idx}: {e}"))?;
        if matches!(key, LedgerKey::ContractData(_)) {
            max_key_bytes = max_key_bytes.max(enc_key.len() as u64);
            if let Some(val) = enc_val {
                max_entry_bytes = max_entry_bytes.max(val.len() as u64);
            }
        }
    }
    Ok((max_key_bytes, max_entry_bytes))
}

#[derive(Debug, Clone)]
pub struct MeasuredMetrics {
    pub cpu_insns: Result<u64, String>,
    pub mem_bytes: Result<u64, String>,
    pub events_bytes: Result<u64, String>,
    pub return_value_xdr_bytes: Option<u64>,
    pub events_and_return_value_bytes: Option<u64>,
    pub max_key_bytes: Result<u64, String>,
    pub max_entry_bytes: Result<u64, String>,
    pub read_only_entries: u64,
    pub write_entries: u64,
    pub disk_read_bytes: u64,
    pub write_bytes: u64,
    pub raw_tx_size_bytes: Option<u64>,
}

/// Pure threshold evaluator over measured metrics so every cap can be unit-tested
/// below (`cap - 1`), at (`cap`), and above (`cap + 1`) threshold without RPC or VM overhead.
pub fn evaluate_limits(caps: &NetworkCapsSummary, m: &MeasuredMetrics) -> Vec<LimitCheck> {
    let footprint_entries = m.read_only_entries.saturating_add(m.write_entries);

    let mut checks = Vec::with_capacity(11);

    checks.push(match &m.cpu_insns {
        Ok(v) => make_check(
            "CPU Instructions",
            "tx_max_instructions",
            *v,
            caps.tx_max_instructions,
            "insns",
            true,
            Some("Metered via embedded soroban-env-host 30.0.1 budget".into()),
        ),
        Err(e) => make_incomplete(
            "CPU Instructions",
            "tx_max_instructions",
            caps.tx_max_instructions,
            "insns",
            true,
            e.clone(),
        ),
    });

    checks.push(match &m.mem_bytes {
        Ok(v) => make_check(
            "Linear Memory",
            "tx_memory_limit",
            *v,
            caps.tx_memory_limit as u64,
            "bytes",
            true,
            Some("Metered via embedded soroban-env-host 30.0.1 budget (omitted from standard RPC response per stellar-rpc#477)".into()),
        ),
        Err(e) => make_incomplete(
            "Linear Memory",
            "tx_memory_limit",
            caps.tx_memory_limit as u64,
            "bytes",
            true,
            e.clone(),
        ),
    });

    checks.push(match &m.events_bytes {
        Ok(v) => {
            let mut detail = format!(
                "Sum of XDR-encoded non-diagnostic contract events ({} B)",
                v
            );
            if let Some(rv) = m.return_value_xdr_bytes {
                detail.push_str(&format!(
                    "; return value XDR is {} B (excluded from Core event-size cap check, included in host contract_events_and_return_value_size={} B)",
                    rv,
                    m.events_and_return_value_bytes.unwrap_or(v.saturating_add(rv))
                ));
            }
            if *v > caps.tx_max_contract_events_size_bytes as u64 {
                detail.push_str(&format!(
                    "; exceeds cap by {} B",
                    v.saturating_sub(caps.tx_max_contract_events_size_bytes as u64)
                ));
            }
            make_check(
                "Contract Events Size",
                "tx_max_contract_events_size_bytes",
                *v,
                caps.tx_max_contract_events_size_bytes as u64,
                "bytes",
                false,
                Some(detail),
            )
        }
        Err(e) => make_incomplete(
            "Contract Events Size",
            "tx_max_contract_events_size_bytes",
            caps.tx_max_contract_events_size_bytes as u64,
            "bytes",
            false,
            e.clone(),
        ),
    });

    checks.push(match &m.max_key_bytes {
        Ok(v) => make_check(
            "Max Contract Data Key Size",
            "contract_data_key_size_bytes",
            *v,
            caps.contract_data_key_size_bytes as u64,
            "bytes",
            false,
            Some(if *v > caps.contract_data_key_size_bytes as u64 {
                format!(
                    "Largest modified ContractData LedgerKey XDR exceeds cap by {} B; historically rejected pre-inclusion as txSorobanInvalid",
                    v.saturating_sub(caps.contract_data_key_size_bytes as u64)
                )
            } else {
                "Largest modified ContractData LedgerKey XDR length".into()
            }),
        ),
        Err(e) => make_incomplete(
            "Max Contract Data Key Size",
            "contract_data_key_size_bytes",
            caps.contract_data_key_size_bytes as u64,
            "bytes",
            false,
            e.clone(),
        ),
    });

    checks.push(match &m.max_entry_bytes {
        Ok(v) => make_check(
            "Max Contract Data Entry Size",
            "contract_data_entry_size_bytes",
            *v,
            caps.contract_data_entry_size_bytes as u64,
            "bytes",
            true,
            Some("Largest modified ContractData LedgerEntry XDR length".into()),
        ),
        Err(e) => make_incomplete(
            "Max Contract Data Entry Size",
            "contract_data_entry_size_bytes",
            caps.contract_data_entry_size_bytes as u64,
            "bytes",
            true,
            e.clone(),
        ),
    });

    checks.push(make_check(
        "Write Ledger Entries",
        "tx_max_write_ledger_entries",
        m.write_entries,
        caps.tx_max_write_ledger_entries as u64,
        "entries",
        false,
        Some(if m.write_entries > caps.tx_max_write_ledger_entries as u64 {
            format!(
                "Read-write footprint entry count exceeds cap by {} entries; historically rejected pre-inclusion as txSorobanInvalid",
                m.write_entries.saturating_sub(caps.tx_max_write_ledger_entries as u64)
            )
        } else {
            "Count of read_write footprint entries".into()
        }),
    ));

    checks.push(make_check(
        "Write Bytes",
        "tx_max_write_bytes",
        m.write_bytes,
        caps.tx_max_write_bytes as u64,
        "bytes",
        true,
        Some("Total XDR bytes written across read_write entries".into()),
    ));

    checks.push(make_check(
        "Disk Read Entries (Footprint)",
        "tx_max_disk_read_entries",
        footprint_entries,
        caps.tx_max_disk_read_entries as u64,
        "entries",
        false,
        Some("Conservative upper-bound check using total footprint entries (read_only + read_write)".into()),
    ));

    checks.push(make_check(
        "Disk Read Bytes",
        "tx_max_disk_read_bytes",
        m.disk_read_bytes,
        caps.tx_max_disk_read_bytes as u64,
        "bytes",
        false,
        Some("Measured resources.disk_read_bytes".into()),
    ));

    checks.push(make_check(
        "Total Footprint Entries",
        "tx_max_footprint_entries",
        footprint_entries,
        caps.tx_max_footprint_entries as u64,
        "entries",
        false,
        Some("read_only + read_write footprint entries".into()),
    ));

    if let Some(tx_bytes) = m.raw_tx_size_bytes {
        checks.push(make_check(
            "Transaction Envelope Size",
            "tx_max_size_bytes",
            tx_bytes,
            caps.tx_max_size_bytes as u64,
            "bytes",
            false,
            Some("Raw base64-decoded TransactionEnvelope XDR byte length".into()),
        ));
    }

    checks
}

pub fn audit_all_limits(
    caps: &NetworkCapsSummary,
    cpu_insns: Result<u64, String>,
    mem_bytes: Result<u64, String>,
    res: &InvokeHostFunctionRecordingModeResult,
    raw_tx_size_bytes: Option<u64>,
) -> Vec<LimitCheck> {
    let events_bytes = measure_events_size_bytes(res);
    let return_value_xdr_bytes = match &res.invoke_result {
        Ok(val) => val.to_xdr(Limits::none()).ok().map(|b| b.len() as u64),
        Err(_) => None,
    };
    let raw_pairs: Vec<(Vec<u8>, Option<Vec<u8>>)> = res
        .ledger_changes
        .iter()
        .map(|ch| (ch.encoded_key.clone(), ch.encoded_new_value.clone()))
        .collect();
    let (max_key_bytes, max_entry_bytes) = match measure_max_key_and_entry_bytes(&raw_pairs) {
        Ok((k, e)) => (Ok(k), Ok(e)),
        Err(e) => (Err(e.clone()), Err(e)),
    };

    let metrics = MeasuredMetrics {
        cpu_insns,
        mem_bytes,
        events_bytes,
        return_value_xdr_bytes,
        events_and_return_value_bytes: Some(res.contract_events_and_return_value_size as u64),
        max_key_bytes,
        max_entry_bytes,
        read_only_entries: res.resources.footprint.read_only.len() as u64,
        write_entries: res.resources.footprint.read_write.len() as u64,
        disk_read_bytes: res.resources.disk_read_bytes as u64,
        write_bytes: res.resources.write_bytes as u64,
        raw_tx_size_bytes,
    };
    evaluate_limits(caps, &metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_caps() -> NetworkCapsSummary {
        NetworkCapsSummary {
            latest_ledger: 6444003,
            protocol_version: 30,
            contract_max_size_bytes: 131072,
            tx_max_instructions: 400_000_000,
            tx_memory_limit: 41_943_040,
            tx_max_disk_read_entries: 200,
            tx_max_disk_read_bytes: 200_000,
            tx_max_write_ledger_entries: 200,
            tx_max_write_bytes: 132_096,
            tx_max_contract_events_size_bytes: 16_384,
            tx_max_size_bytes: 132_096,
            contract_data_key_size_bytes: 250,
            contract_data_entry_size_bytes: 65_536,
            tx_max_footprint_entries: 400,
            min_persistent_entry_ttl: 120_960,
            min_temp_entry_ttl: 16,
            max_entry_ttl: 6_312_000,
        }
    }

    fn base_metrics() -> MeasuredMetrics {
        MeasuredMetrics {
            cpu_insns: Ok(100),
            mem_bytes: Ok(100),
            events_bytes: Ok(100),
            return_value_xdr_bytes: Some(8),
            events_and_return_value_bytes: Some(108),
            max_key_bytes: Ok(32),
            max_entry_bytes: Ok(64),
            read_only_entries: 2,
            write_entries: 1,
            disk_read_bytes: 100,
            write_bytes: 100,
            raw_tx_size_bytes: Some(400),
        }
    }

    fn assert_threshold(
        caps: &NetworkCapsSummary,
        config_key: &str,
        cap: u64,
        mut make_m: impl FnMut(u64) -> MeasuredMetrics,
    ) {
        let below = evaluate_limits(caps, &make_m(cap - 1));
        let at = evaluate_limits(caps, &make_m(cap));
        let above = evaluate_limits(caps, &make_m(cap + 1));

        let c_below = below.iter().find(|c| c.config_key == config_key).expect(config_key);
        let c_at = at.iter().find(|c| c.config_key == config_key).expect(config_key);
        let c_above = above.iter().find(|c| c.config_key == config_key).expect(config_key);

        assert_eq!(c_below.status, "PASS", "{config_key} below");
        assert!(c_below.passed);
        assert_eq!(c_below.overage, 0);

        assert_eq!(c_at.status, "PASS", "{config_key} at cap");
        assert!(c_at.passed);
        assert_eq!(c_at.overage, 0);

        assert_eq!(c_above.status, "FAIL", "{config_key} above cap");
        assert!(!c_above.passed);
        assert_eq!(c_above.overage, 1);
    }

    #[test]
    fn test_every_supported_cap_below_at_above() {
        let caps = sample_caps();
        assert_threshold(&caps, "tx_max_instructions", caps.tx_max_instructions, |v| {
            let mut m = base_metrics(); m.cpu_insns = Ok(v); m
        });
        assert_threshold(&caps, "tx_memory_limit", caps.tx_memory_limit as u64, |v| {
            let mut m = base_metrics(); m.mem_bytes = Ok(v); m
        });
        assert_threshold(&caps, "tx_max_contract_events_size_bytes", caps.tx_max_contract_events_size_bytes as u64, |v| {
            let mut m = base_metrics(); m.events_bytes = Ok(v); m
        });
        assert_threshold(&caps, "contract_data_key_size_bytes", caps.contract_data_key_size_bytes as u64, |v| {
            let mut m = base_metrics(); m.max_key_bytes = Ok(v); m
        });
        assert_threshold(&caps, "contract_data_entry_size_bytes", caps.contract_data_entry_size_bytes as u64, |v| {
            let mut m = base_metrics(); m.max_entry_bytes = Ok(v); m
        });
        assert_threshold(&caps, "tx_max_write_ledger_entries", caps.tx_max_write_ledger_entries as u64, |v| {
            let mut m = base_metrics(); m.read_only_entries = 0; m.write_entries = v; m
        });
        assert_threshold(&caps, "tx_max_write_bytes", caps.tx_max_write_bytes as u64, |v| {
            let mut m = base_metrics(); m.write_bytes = v; m
        });
        assert_threshold(&caps, "tx_max_disk_read_entries", caps.tx_max_disk_read_entries as u64, |v| {
            let mut m = base_metrics(); m.read_only_entries = v; m.write_entries = 0; m
        });
        assert_threshold(&caps, "tx_max_disk_read_bytes", caps.tx_max_disk_read_bytes as u64, |v| {
            let mut m = base_metrics(); m.disk_read_bytes = v; m
        });
        assert_threshold(&caps, "tx_max_footprint_entries", caps.tx_max_footprint_entries as u64, |v| {
            let mut m = base_metrics(); m.read_only_entries = v; m.write_entries = 0; m
        });
        assert_threshold(&caps, "tx_max_size_bytes", caps.tx_max_size_bytes as u64, |v| {
            let mut m = base_metrics(); m.raw_tx_size_bytes = Some(v); m
        });
    }

    #[test]
    fn test_corrupt_key_and_meter_errors_mark_incomplete_not_zero() {
        let err = measure_max_key_and_entry_bytes(&[(vec![0xff, 0xfe, 0xfd], None)])
            .expect_err("corrupt XDR must fail");
        assert!(err.contains("failed to decode LedgerKey"));

        let caps = sample_caps();
        let mut m = base_metrics();
        m.events_bytes = Err("event encode failed".into());
        m.cpu_insns = Err("cpu meter failed".into());
        let checks = evaluate_limits(&caps, &m);
        let ev = checks.iter().find(|c| c.config_key == "tx_max_contract_events_size_bytes").unwrap();
        let cpu = checks.iter().find(|c| c.config_key == "tx_max_instructions").unwrap();
        assert_eq!(ev.status, "INCOMPLETE");
        assert!(!ev.passed);
        assert_eq!(cpu.status, "INCOMPLETE");
        assert!(!cpu.passed);
    }

    #[test]
    fn test_no_unconditional_false_green_text_in_limits() {
        let caps = sample_caps();
        let mut m = base_metrics();
        m.events_bytes = Ok(16_620);
        m.max_key_bytes = Ok(352);
        m.write_entries = 205;
        let checks = evaluate_limits(&caps, &m);
        for c in checks {
            if let Some(d) = c.detail {
                assert!(!d.contains("FALSE-GREEN"), "unexpected hardcoded FALSE-GREEN in {d}");
            }
        }
    }
}
