use crate::config::NetworkConfig;
use crate::profiler::{format_diagnostic_events, format_scval};
use crate::snapshot::{extract_encoded_entries_for_footprint, OverlaySnapshotSource};
use serde::{Deserialize, Serialize};
use soroban_env_host::e2e_invoke::{
    invoke_host_function, invoke_host_function_in_recording_mode, RecordingInvocationAuthMode,
    RecordingInvocationAuthParams,
};
use soroban_env_host::storage::SnapshotSource;
use soroban_env_host::{Error, LedgerInfo};
use std::collections::BTreeMap;
use std::rc::Rc;
use stellar_xdr::{AccountId, DiagnosticEvent, HostFunction, LedgerKey, Limits, ScErrorCode, ScErrorType, WriteXdr};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConcurrencyReport {
    /// "FOOTPRINT_INVALIDATION_RACE"
    /// | "BUSINESS_LOGIC_REVERT_AFTER_A"
    /// | "WRITE_HOTSPOT_CONTENTION"
    /// | "CONCURRENCY_SAFE"
    /// | "INVALID_INPUT_A"
    /// | "INVALID_INPUT_B"
    /// | "TX_A_FAILED_ON_S0"
    /// | "TX_B_FAILED_ON_S0"
    /// | "CONTROL_FAILED"
    /// | "UNCLASSIFIED_REPLAY_FAILURE"
    /// | "ERROR"
    pub verdict: String,
    pub tx_a_on_s0: String,
    pub tx_b_on_s0: String,
    pub tx_b_enforcing_on_s0: String,
    pub tx_b_on_s1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Recovery>,
    /// One complete local replay per requested direction. Within each trace
    /// tx_a denotes the first caller and tx_b the second in tested_order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_traces: Vec<ConcurrencyReport>,
    pub tested_order: String,
    pub untested_scope: Vec<String>,
    pub shared_write_keys: Vec<String>,
    pub shared_read_write_keys: Vec<String>,
    pub newly_required_keys: Vec<String>,
    pub missing_footprint_key: Option<String>,
    pub trap_message: Option<String>,
    pub recommendation: String,
    pub summary: String,
}

/// Canonical full-identity LedgerKey label (no address truncation) preserving type,
/// durability, contract/account ID, and full ScVal key.
pub fn format_ledger_key(key: &LedgerKey) -> String {
    match key {
        LedgerKey::ContractData(cd) => {
            let addr: String = match &cd.contract {
                stellar_xdr::ScAddress::Contract(c) => stellar_strkey::Contract(c.0 .0)
                    .to_string()
                    .as_str()
                    .to_string(),
                stellar_xdr::ScAddress::Account(a) => {
                    let stellar_xdr::PublicKey::PublicKeyTypeEd25519(k) = &a.0;
                    stellar_strkey::ed25519::PublicKey(k.0)
                        .to_string()
                        .as_str()
                        .to_string()
                }
                other => format!("{other:?}"),
            };
            let dur = match cd.durability {
                stellar_xdr::ContractDataDurability::Persistent => "Persistent",
                stellar_xdr::ContractDataDurability::Temporary => "Temporary",
            };
            format!("ContractData({dur}, {addr}, {})", format_scval(&cd.key))
        }
        LedgerKey::ContractCode(cc) => {
            format!("ContractCode({})", hex::encode(cc.hash.0))
        }
        LedgerKey::Account(acc) => {
            let stellar_xdr::PublicKey::PublicKeyTypeEd25519(k) = &acc.account_id.0;
            let s = stellar_strkey::ed25519::PublicKey(k.0)
                .to_string()
                .as_str()
                .to_string();
            format!("Account({s})")
        }
        other => format!("{other:?}"),
    }
}

fn canonical_key_map(keys: &[LedgerKey]) -> Result<BTreeMap<Vec<u8>, String>, String> {
    let mut map = BTreeMap::new();
    for k in keys {
        let raw = k
            .to_xdr(Limits::none())
            .map_err(|e| format!("failed to XDR-encode LedgerKey: {e}"))?;
        map.insert(raw, format_ledger_key(k));
    }
    Ok(map)
}

fn is_input_argument_error(msg: &str) -> bool {
    msg.contains("MismatchingParameterLen")
        || msg.contains("UnexpectedSize")
        || msg.contains("InvalidInput")
        || msg.contains("MismatchingParameterType")
        || msg.contains("FunctionNotFound")
        || msg.contains("MissingValue")
}

type KeyMap = BTreeMap<Vec<u8>, String>;

fn additional_access(
    reads: &KeyMap,
    writes: &KeyMap,
    next_reads: KeyMap,
    next_writes: KeyMap,
) -> Vec<String> {
    let mut changes = Vec::new();
    for (key, label) in next_reads {
        if !reads.contains_key(&key) && !writes.contains_key(&key) {
            changes.push(format!("RO: {label}"));
        }
    }
    for (key, label) in next_writes {
        if !writes.contains_key(&key) {
            let mode = if reads.contains_key(&key) { "RO->RW upgrade" } else { "RW" };
            changes.push(format!("{mode}: {label}"));
        }
    }
    changes.sort();
    changes
}

// A diagnostic string (including contract-provided text) is display evidence only.
// Require the host's storage error AND an independently observed access change.
fn confirmed_race(error: Error, changes: &[String]) -> bool {
    error.is_type(ScErrorType::Storage)
        && error.is_code(ScErrorCode::ExceededLimit)
        && !changes.is_empty()
}

fn matching_contract_failure(frozen: Error, fresh: Error) -> bool {
    frozen == fresh && (fresh.is_type(ScErrorType::Contract)
        || (fresh.is_type(ScErrorType::WasmVm) && fresh.is_code(ScErrorCode::InvalidAction)))
}

fn race_guidance(call: &HostFunction) -> String {
    let mut advice = String::from(
        "Wait for the first transaction to confirm, then re-simulate and prepare the second against the updated state before signing."
    );
    if matches!(call, HostFunction::InvokeContract(args) if args.function_name.to_string() == "grant_role_racy") {
        advice.push_str(" In the Redline role example, this preserves indexed enumeration. A membership-only map drops indexed enumeration and is not a drop-in replacement.");
    }
    advice
}

/// A separate local experiment. The original transaction remains invalid.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recovery {
    pub status: String,
    pub indexed_slots: Option<[u32; 2]>,
}

// Only the indexed-grant example has a known postcondition. Inspect the
// resulting local state, without returning arbitrary contract storage values.
fn grant_slots(
    state: &dyn SnapshotSource,
    first: &HostFunction,
    second: &HostFunction,
    first_result: &stellar_xdr::ScVal,
    second_result: &stellar_xdr::ScVal,
) -> Option<[u32; 2]> {
    use stellar_xdr::{ContractDataDurability, LedgerEntryData, LedgerKeyContractData, ScVal};
    let (HostFunction::InvokeContract(a), HostFunction::InvokeContract(b)) = (first, second) else {
        return None;
    };
    let (ScVal::U32(i), ScVal::U32(j)) = (first_result, second_result) else {
        return None;
    };
    if a.function_name.to_string() != "grant_role_racy"
        || b.function_name != a.function_name
        || a.contract_address != b.contract_address
        || a.args.len() != 2
        || b.args.len() != 2
        || a.args[0] != b.args[0]
        || i.checked_add(1)? != *j
    {
        return None;
    }
    let read = |tag: &str, index: Option<u32>| {
        let mut key = vec![ScVal::Symbol(tag.try_into().ok()?), a.args[0].clone()];
        if let Some(idx) = index {
            key.push(ScVal::U32(idx));
        }
        let k = LedgerKey::ContractData(LedgerKeyContractData {
            contract: a.contract_address.clone(),
            durability: ContractDataDurability::Persistent,
            key: ScVal::Vec(Some(key.try_into().ok()?)),
        });
        let (entry, _) = state.get(&Rc::new(k)).ok()??;
        match &entry.data {
            LedgerEntryData::ContractData(data) => Some(data.val.clone()),
            _ => None,
        }
    };
    (read("RoleAccount", Some(*i))? == a.args[1]
        && read("RoleAccount", Some(*j))? == b.args[1]
        && read("RoleCount", None)? == ScVal::U32(j.checked_add(1)?))
    .then_some([*i, *j])
}

fn run_single_direction(
    config: &NetworkConfig,
    ledger_info: LedgerInfo,
    snapshot_s0: Rc<dyn SnapshotSource>,
    host_fn_a: &HostFunction,
    source_a: &AccountId,
    seed_a: [u8; 32],
    host_fn_b: &HostFunction,
    source_b: &AccountId,
    seed_b: [u8; 32],
    order_label: &str,
    retrieval_error_check: Option<&dyn Fn() -> Option<String>>,
) -> ConcurrencyReport {
    let auth_params = RecordingInvocationAuthParams::new(false, false);

    let (first_input, second_input) = if order_label == "B -> A" {
        ("Caller B (--args-b)", "Caller A (--args)")
    } else {
        ("Caller A (--args)", "Caller B (--args-b)")
    };

    // 1. Simulate Tx A on S0 (recording mode)
    let budget_a = match config.build_budget() {
        Ok(b) => b,
        Err(e) => return err_report("ERROR", order_label, format!("budget A failed: {e}")),
    };
    let mut diag_a = Vec::new();
    let res_a = match invoke_host_function_in_recording_mode(
        &budget_a,
        true,
        host_fn_a,
        source_a,
        RecordingInvocationAuthMode::Recording(auth_params),
        ledger_info.clone(),
        snapshot_s0.clone(),
        seed_a,
        &mut diag_a,
    ) {
        Ok(r) => r,
        Err(e) => {
            if let Some(check) = retrieval_error_check {
                if let Some(re) = check() {
                    return err_report("ERROR", order_label, format!("State retrieval failed during the first caller recording: {re}"));
                }
            }
            let msg = format!("The first caller recording failed on S0: {e:?}");
            let v = if is_input_argument_error(&msg) { "INVALID_INPUT_A" } else { "ERROR" };
            return err_report(v, order_label, msg);
        }
    };
    if let Err(e) = &res_a.invoke_result {
        let raw = format!("{e:?}");
        if let Some(check) = retrieval_error_check {
            if let Some(re) = check() {
                return err_report("ERROR", order_label, format!("State retrieval failed during the first caller execution: {re}"));
            }
        }
        let (verdict, msg) = if is_input_argument_error(&raw) {
            (
                "INVALID_INPUT_A",
                format!("{first_input} arguments do not match contract signature on S0: {raw}"),
            )
        } else {
            ("TX_A_FAILED_ON_S0", format!("The first caller reverted on S0: {raw}"))
        };
        return ConcurrencyReport {
            verdict: verdict.into(),
            tx_a_on_s0: "FAILED".into(),
            tx_b_on_s0: "NOT_RUN".into(),
            tx_b_enforcing_on_s0: "NOT_RUN".into(),
            tx_b_on_s1: "NOT_RUN".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: order_label.into(),
            untested_scope: default_untested_scope(false),
            shared_write_keys: vec![],
            shared_read_write_keys: vec![],
            newly_required_keys: vec![],
            missing_footprint_key: None,
            trap_message: Some(msg.clone()),
            recommendation: "Fix the first caller’s arguments or preconditions before running concurrency analysis.".into(),
            summary: msg,
        };
    }

    // 2. Simulate Tx B on the SAME S0 snapshot (recording mode -> frozen footprint F_B)
    let budget_b0 = match config.build_budget() {
        Ok(b) => b,
        Err(e) => return err_report("ERROR", order_label, format!("budget B0 failed: {e}")),
    };
    let mut diag_b0 = Vec::new();
    let res_b0 = match invoke_host_function_in_recording_mode(
        &budget_b0,
        true,
        host_fn_b,
        source_b,
        RecordingInvocationAuthMode::Recording(auth_params),
        ledger_info.clone(),
        snapshot_s0.clone(),
        seed_b,
        &mut diag_b0,
    ) {
        Ok(r) => r,
        Err(e) => {
            if let Some(check) = retrieval_error_check {
                if let Some(re) = check() {
                    return err_report("ERROR", order_label, format!("State retrieval failed during the second caller recording: {re}"));
                }
            }
            let msg = format!("The second caller recording failed on S0: {e:?}");
            let v = if is_input_argument_error(&msg) { "INVALID_INPUT_B" } else { "ERROR" };
            return err_report(v, order_label, msg);
        }
    };
    if let Err(e) = &res_b0.invoke_result {
        let raw = format!("{e:?}");
        if let Some(check) = retrieval_error_check {
            if let Some(re) = check() {
                return err_report("ERROR", order_label, format!("State retrieval failed during the second caller execution: {re}"));
            }
        }
        let (verdict, msg) = if is_input_argument_error(&raw) {
            (
                "INVALID_INPUT_B",
                format!(
                    "{second_input} arguments do not match the contract function signature on S0: {raw}"
                ),
            )
        } else {
            ("TX_B_FAILED_ON_S0", format!("The second caller reverted on S0: {raw}"))
        };
        return ConcurrencyReport {
            verdict: verdict.into(),
            tx_a_on_s0: "SUCCESS".into(),
            tx_b_on_s0: "FAILED".into(),
            tx_b_enforcing_on_s0: "NOT_RUN".into(),
            tx_b_on_s1: "NOT_RUN".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: order_label.into(),
            untested_scope: default_untested_scope(false),
            shared_write_keys: vec![],
            shared_read_write_keys: vec![],
            newly_required_keys: vec![],
            missing_footprint_key: None,
            trap_message: Some(msg.clone()),
            recommendation: if verdict == "INVALID_INPUT_B" {
                format!("Check the argument count and types for {second_input}, then rerun the analysis.")
            } else {
                "Fix the second caller preconditions on S0 before interpreting concurrency safety.".into()
            },
            summary: msg,
        };
    }

    // Encode the second caller inputs once for both unchanged-S0 control and S1 replay.
    let encoded_host_fn_b = match host_fn_b.to_xdr(Limits::none()) {
        Ok(v) => v,
        Err(e) => return err_report("ERROR", order_label, format!("encode host_fn_b failed: {e}")),
    };
    let encoded_resources_b = match res_b0.resources.to_xdr(Limits::none()) {
        Ok(v) => v,
        Err(e) => return err_report("ERROR", order_label, format!("encode resources_b failed: {e}")),
    };
    let encoded_source_b = match source_b.to_xdr(Limits::none()) {
        Ok(v) => v,
        Err(e) => return err_report("ERROR", order_label, format!("encode source_b failed: {e}")),
    };
    let mut encoded_auth_b = Vec::with_capacity(res_b0.auth.len());
    for a in &res_b0.auth {
        match a.to_xdr(Limits::none()) {
            Ok(b) => encoded_auth_b.push(b),
            Err(e) => return err_report("ERROR", order_label, format!("encode auth_b failed: {e}")),
        }
    }

    // 3. Mandatory unchanged-S0 enforcing control for the second caller.
    let budget_b0_enf = match config.build_budget() {
        Ok(b) => b,
        Err(e) => return err_report("ERROR", order_label, format!("budget B0 control failed: {e}")),
    };
    let entries_s0_for_b = match extract_encoded_entries_for_footprint(
        snapshot_s0.as_ref(),
        &res_b0.resources.footprint,
        &budget_b0_enf,
    ) {
        Ok(v) => v,
        Err(e) => {
            let extra = retrieval_error_check.and_then(|f| f()).unwrap_or_else(|| format!("{e:?}"));
            return err_report(
                "ERROR",
                order_label,
                format!("Failed to extract S0 entries for the second caller control: {extra}"),
            );
        }
    };
    let mut diag_b0_enf: Vec<DiagnosticEvent> = Vec::new();
    let control_res = invoke_host_function(
        &budget_b0_enf,
        true,
        encoded_host_fn_b.as_slice(),
        encoded_resources_b.as_slice(),
        &res_b0.restored_rw_entry_indices,
        encoded_source_b.as_slice(),
        encoded_auth_b.iter().map(|v| v.as_slice()),
        ledger_info.clone(),
        entries_s0_for_b.iter().map(|(e, t)| (e.as_deref(), t.clone())),
        seed_b.as_slice(),
        &mut diag_b0_enf,
        None,
        None,
    );
    let control_failed_msg = match &control_res {
        Err(e) => Some(format!("{e:?}")),
        Ok(r) => r.encoded_invoke_result.as_ref().err().map(|e| format!("{e:?}")),
    };
    if let Some(ctrl_err) = control_failed_msg {
        return ConcurrencyReport {
            verdict: "CONTROL_FAILED".into(),
            tx_a_on_s0: "SUCCESS".into(),
            tx_b_on_s0: "SUCCESS".into(),
            tx_b_enforcing_on_s0: "FAILED".into(),
            tx_b_on_s1: "NOT_RUN".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: order_label.into(),
            untested_scope: default_untested_scope(false),
            shared_write_keys: vec![],
            shared_read_write_keys: vec![],
            newly_required_keys: vec![],
            missing_footprint_key: None,
            trap_message: Some(ctrl_err.clone()),
            recommendation: "Unchanged-S0 enforcing control for the second caller failed; do not attribute failure to the first caller.".into(),
            summary: format!("CONTROL_FAILED: the second caller failed in enforcing mode on unchanged S0: {ctrl_err}"),
        };
    }

    // 4. Canonical XDR LedgerKey overlap analysis (never compares truncated display strings).
    let writes_a = match canonical_key_map(&res_a.resources.footprint.read_write) {
        Ok(m) => m,
        Err(e) => return err_report("ERROR", order_label, e),
    };
    let writes_b = match canonical_key_map(&res_b0.resources.footprint.read_write) {
        Ok(m) => m,
        Err(e) => return err_report("ERROR", order_label, e),
    };
    let reads_b = match canonical_key_map(&res_b0.resources.footprint.read_only) {
        Ok(m) => m,
        Err(e) => return err_report("ERROR", order_label, e),
    };

    let shared_writes: Vec<String> = writes_a
        .iter()
        .filter(|(k, _)| writes_b.contains_key(*k))
        .map(|(_, label)| label.clone())
        .collect();
    let shared_rw: Vec<String> = writes_a
        .iter()
        .filter(|(k, _)| reads_b.contains_key(*k))
        .map(|(_, label)| label.clone())
        .collect();

    // 5. Commit the first caller's mutations into S1 (in-memory overlay over S0).
    let default_live_until = ledger_info
        .min_live_until_ledger_checked(stellar_xdr::ContractDataDurability::Persistent)
        .unwrap_or(ledger_info.sequence_number.saturating_add(1000));
    let s1 = match OverlaySnapshotSource::apply_changes(
        snapshot_s0.clone(),
        &res_a.ledger_changes,
        default_live_until,
    ) {
        Ok(o) => Rc::new(o),
        Err(e) => return err_report("ERROR", order_label, format!("failed to construct S1 overlay: {e}")),
    };

    // 6. Replay the second caller with frozen footprint F_B against post-A state S1 (enforcing mode).
    let budget_b1 = match config.build_budget() {
        Ok(b) => b,
        Err(e) => return err_report("ERROR", order_label, format!("budget B1 failed: {e}")),
    };
    let encoded_entries_s1 = match extract_encoded_entries_for_footprint(
        s1.as_ref(),
        &res_b0.resources.footprint,
        &budget_b1,
    ) {
        Ok(v) => v,
        Err(e) => {
            let extra = retrieval_error_check.and_then(|f| f()).unwrap_or_else(|| format!("{e:?}"));
            return err_report(
                "ERROR",
                order_label,
                format!("Failed to extract S1 entries for the second caller replay: {extra}"),
            );
        }
    };

    let mut diag_b1: Vec<DiagnosticEvent> = Vec::new();
    let replay_res = invoke_host_function(
        &budget_b1,
        true,
        encoded_host_fn_b.as_slice(),
        encoded_resources_b.as_slice(),
        &res_b0.restored_rw_entry_indices,
        encoded_source_b.as_slice(),
        encoded_auth_b.iter().map(|v| v.as_slice()),
        ledger_info.clone(),
        encoded_entries_s1
            .iter()
            .map(|(e, t)| (e.as_deref(), t.clone())),
        seed_b.as_slice(),
        &mut diag_b1,
        None,
        None,
    );

    let replay_error = match &replay_res {
        Err(e) => Some(e),
        Ok(r) => r.encoded_invoke_result.as_ref().err(),
    };

    if let Some(failure) = replay_error {
        let err_dbg = format!("{failure:?}");
        if let Some(check) = retrieval_error_check {
            if let Some(re) = check() {
                return err_report("ERROR", order_label, format!("State retrieval failed during the second caller replay on S1: {re}"));
            }
        }
        if !failure.error.is_type(ScErrorType::Contract) && failure.error.is_code(ScErrorCode::InternalError) {
            return err_report(
                "ERROR",
                order_label,
                format!("Internal/context error during the second caller replay on S1: {err_dbg}"),
            );
        }

        let diag_lines = format_diagnostic_events(&diag_b1);
        let trap_msg = diag_lines
            .iter()
            .find(|l| l.contains("outside of the footprint") || l.contains("HostError") || l.contains("error"))
            .cloned()
            .or_else(|| Some(err_dbg.clone()));
        let missing_key = diag_lines
            .iter()
            .find(|l| l.contains("outside of the footprint"))
            .cloned();

        // Record B's footprint on S1 to compare canonical keys & access modes against frozen F_B.
        let mut diag_rec_b1 = Vec::new();
        let rec = config.build_budget().ok().and_then(|budget| {
            invoke_host_function_in_recording_mode(
                &budget, true, host_fn_b, source_b,
                RecordingInvocationAuthMode::Recording(auth_params),
                ledger_info.clone(), s1.clone(), seed_b, &mut diag_rec_b1,
            ).ok()
        });
        if let Some(reason) = retrieval_error_check.and_then(|check| check()) {
            return err_report("ERROR", order_label, format!("State retrieval failed during fresh S1 recording: {reason}"));
        }
        let newly_required_keys = match &rec {
            Some(r) => {
                let fp = &r.resources.footprint;
                match (canonical_key_map(&fp.read_only), canonical_key_map(&fp.read_write)) {
                    (Ok(ro), Ok(rw)) => additional_access(&reads_b, &writes_b, ro, rw),
                    (Err(e), _) | (_, Err(e)) => return err_report("ERROR", order_label, e),
                }
            }
            None => Vec::new(),
        };
        let fresh_error = rec.as_ref().and_then(|r| r.invoke_result.as_ref().err());
        // A failed independent recording cannot establish the complete replacement footprint.
        if fresh_error.is_none() && confirmed_race(failure.error, &newly_required_keys) {
            // Prepare again on exactly the same S1, then enforce its fresh resources.
            // A failed recovery must never turn the original race into a pass.
            let recover = || -> Option<Recovery> {
                use stellar_xdr::{ReadXdr, ScVal};
                let prepared = rec.as_ref()?;
                let budget = config.build_budget().ok()?;
                let resources = prepared.resources.to_xdr(Limits::none()).ok()?;
                let auth = prepared
                    .auth
                    .iter()
                    .map(|a| a.to_xdr(Limits::none()))
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                let entries = extract_encoded_entries_for_footprint(
                    s1.as_ref(),
                    &prepared.resources.footprint,
                    &budget,
                )
                .ok()?;
                let enforced = invoke_host_function(
                    &budget,
                    true,
                    encoded_host_fn_b.as_slice(),
                    resources.as_slice(),
                    &prepared.restored_rw_entry_indices,
                    encoded_source_b.as_slice(),
                    auth.iter().map(Vec::as_slice),
                    ledger_info.clone(),
                    entries.iter().map(|(e, t)| (e.as_deref(), t.clone())),
                    seed_b.as_slice(),
                    &mut Vec::new(),
                    None,
                    None,
                )
                .ok()?;
                let Ok(bytes) = enforced.encoded_invoke_result else {
                    return Some(Recovery {
                        status: "TRAPPED".into(),
                        indexed_slots: None,
                    });
                };
                let actual = ScVal::from_xdr(bytes, Limits::none()).ok()?;
                if &actual != prepared.invoke_result.as_ref().ok()? {
                    return None;
                }
                let final_state = OverlaySnapshotSource::apply_changes(
                    s1.clone(),
                    &enforced.ledger_changes,
                    default_live_until,
                )
                .ok()?;
                let slots = grant_slots(
                    &final_state,
                    host_fn_a,
                    host_fn_b,
                    res_a.invoke_result.as_ref().ok()?,
                    &actual,
                );
                Some(Recovery {
                    status: "SUCCESS".into(),
                    indexed_slots: slots,
                })
            };
            let recovery = recover()
                .filter(|_| retrieval_error_check.and_then(|check| check()).is_none())
                .unwrap_or(Recovery {
                    status: "UNAVAILABLE".into(),
                    indexed_slots: None,
                });
            return ConcurrencyReport {
                verdict: "FOOTPRINT_INVALIDATION_RACE".into(),
                tx_a_on_s0: "SUCCESS".into(),
                tx_b_on_s0: "SUCCESS".into(),
                tx_b_enforcing_on_s0: "SUCCESS".into(),
                tx_b_on_s1: "TRAPPED".into(),
                recovery: Some(recovery),
                order_traces: Vec::new(),
                tested_order: order_label.into(),
                untested_scope: default_untested_scope(false),
                shared_write_keys: shared_writes.clone(),
                shared_read_write_keys: shared_rw,
                newly_required_keys,
                missing_footprint_key: missing_key,
                trap_message: trap_msg,
                recommendation: race_guidance(host_fn_b),
                summary: format!(
                    "The first caller and the second caller both succeeded on unchanged S0 (including enforcing control for the second caller), but after the first caller committed ({} shared write key(s)), the second caller's frozen footprint trapped on S1 with out-of-footprint access (order: {order_label}).",
                    shared_writes.len()
                ),
            };
        }

        if newly_required_keys.is_empty() && fresh_error.is_some_and(|e| matching_contract_failure(failure.error, e.error)) {
            return ConcurrencyReport {
                verdict: "BUSINESS_LOGIC_REVERT_AFTER_A".into(),
                tx_a_on_s0: "SUCCESS".into(),
                tx_b_on_s0: "SUCCESS".into(),
                tx_b_enforcing_on_s0: "SUCCESS".into(),
                tx_b_on_s1: "REVERTED_CONTRACT_LOGIC".into(),
                recovery: None,
                order_traces: Vec::new(),
                tested_order: order_label.into(),
                untested_scope: default_untested_scope(false),
                shared_write_keys: shared_writes,
                shared_read_write_keys: shared_rw,
                newly_required_keys: vec![],
                missing_footprint_key: None,
                trap_message: trap_msg,
                recommendation: "The second caller reverted due to contract logic or state preconditions after the first caller (no missing footprint key detected). Handle the contract revert or serialize conflicting calls.".into(),
                summary: format!(
                    "The second caller succeeded on unchanged S0 (including enforcing control) but reverted on S1 due to contract logic after the first caller committed — not a footprint invalidation race (order: {order_label})."
                ),
            };
        }

        return ConcurrencyReport {
            verdict: "UNCLASSIFIED_REPLAY_FAILURE".into(),
            tx_a_on_s0: "SUCCESS".into(),
            tx_b_on_s0: "SUCCESS".into(),
            tx_b_enforcing_on_s0: "SUCCESS".into(),
            tx_b_on_s1: "FAILED_UNCLASSIFIED".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: order_label.into(),
            untested_scope: default_untested_scope(false),
            shared_write_keys: shared_writes,
            shared_read_write_keys: shared_rw,
            newly_required_keys,
            missing_footprint_key: None,
            trap_message: trap_msg,
            recommendation: "Inspect the diagnostic trap output manually; neither an out-of-footprint key nor a business-logic revert could be confirmed.".into(),
            summary: format!("Unclassified failure replaying the second caller on S1 (order: {order_label})."),
        };
    }

    if !shared_writes.is_empty() {
        return ConcurrencyReport {
            verdict: "WRITE_HOTSPOT_CONTENTION".into(),
            tx_a_on_s0: "SUCCESS".into(),
            tx_b_on_s0: "SUCCESS".into(),
            tx_b_enforcing_on_s0: "SUCCESS".into(),
            tx_b_on_s1: "SUCCESS".into(),
            recovery: None,
            order_traces: Vec::new(),
            tested_order: order_label.into(),
            untested_scope: default_untested_scope(false),
            shared_write_keys: shared_writes.clone(),
            shared_read_write_keys: shared_rw,
            newly_required_keys: vec![],
            missing_footprint_key: None,
            trap_message: None,
            recommendation: "Both calls succeeded on S1, but overlapping write keys can serialize concurrent transactions within the same ledger. Consider sharding or sequential submission under load.".into(),
            summary: format!(
                "The second caller succeeded on S1 (order: {order_label}), but {} shared write key(s) overlap and may serialize concurrent transactions inside a ledger.",
                shared_writes.len()
            ),
        };
    }

    ConcurrencyReport {
        verdict: "CONCURRENCY_SAFE".into(),
        tx_a_on_s0: "SUCCESS".into(),
        tx_b_on_s0: "SUCCESS".into(),
        tx_b_enforcing_on_s0: "SUCCESS".into(),
        tx_b_on_s1: "SUCCESS".into(),
        recovery: None,
        order_traces: Vec::new(),
        tested_order: order_label.into(),
        untested_scope: default_untested_scope(false),
        shared_write_keys: vec![],
        shared_read_write_keys: shared_rw,
        newly_required_keys: vec![],
        missing_footprint_key: None,
        trap_message: None,
        recommendation: format!(
            "No footprint race or write-key overlap found for {order_label}. This does not guarantee arbitrary multi-transaction interleavings."
        ),
        summary: format!(
            "No write-key overlap or footprint trap found in tested order {order_label}."
        ),
    }
}

fn default_untested_scope(reverse_checked: bool) -> Vec<String> {
    let mut items = Vec::new();
    if !reverse_checked {
        items.push("Reverse order (B -> A) was not tested".into());
    }
    items.push("Multi-transaction (>2) mempool reorderings were not tested".into());
    items.push("Cross-ledger TTL expiration and unrelated concurrent transactions were not tested".into());
    items
}

/// Simulates two callers (A and B) against snapshot S0, verifies B in enforcing mode on unchanged S0,
/// commits A's state writes into S1, and replays B's FROZEN pre-A footprint against S1 in enforcing mode.
/// When `check_reverse_order` is true, also runs `B -> A` and merges findings conservatively.
#[allow(clippy::too_many_arguments)]
pub fn run_concurrency_check_with_options(
    config: &NetworkConfig,
    ledger_info: LedgerInfo,
    snapshot_s0: Rc<dyn SnapshotSource>,
    host_fn_a: &HostFunction,
    source_a: &AccountId,
    host_fn_b: &HostFunction,
    source_b: &AccountId,
    check_reverse_order: bool,
    retrieval_error_check: Option<&dyn Fn() -> Option<String>>,
) -> ConcurrencyReport {
    let mut fwd = run_single_direction(
        config,
        ledger_info.clone(),
        snapshot_s0.clone(),
        host_fn_a,
        source_a,
        [0x11; 32],
        host_fn_b,
        source_b,
        [0x22; 32],
        "A -> B",
        retrieval_error_check,
    );
    if !check_reverse_order {
        return fwd;
    }

    let mut rev = run_single_direction(
        config,
        ledger_info,
        snapshot_s0,
        host_fn_b,
        source_b,
        [0x22; 32],
        host_fn_a,
        source_a,
        [0x11; 32],
        "B -> A",
        retrieval_error_check,
    );

    fwd.untested_scope = default_untested_scope(true);
    rev.untested_scope = default_untested_scope(true);
    let traces = vec![fwd.clone(), rev.clone()];
    fwd.tested_order = "A -> B and B -> A".into();
    fwd.untested_scope = default_untested_scope(true);

    let rank = |v: &str| match v {
        "INVALID_INPUT_A" | "INVALID_INPUT_B" | "CONTROL_FAILED" | "UNCLASSIFIED_REPLAY_FAILURE" | "ERROR" => 5,
        "TX_A_FAILED_ON_S0" | "TX_B_FAILED_ON_S0" => 4,
        "FOOTPRINT_INVALIDATION_RACE" => 3,
        "BUSINESS_LOGIC_REVERT_AFTER_A" => 2,
        "WRITE_HOTSPOT_CONTENTION" => 1,
        _ => 0,
    };

    if rank(&rev.verdict) > rank(&fwd.verdict) {
        let mut combined = rev;
        combined.order_traces = traces;
        combined.tested_order = "A -> B and B -> A".into();
        combined.untested_scope = default_untested_scope(true);
        combined.summary = format!(
            "Both orders tested (A -> B: {}, B -> A: {}). {}",
            fwd.verdict, combined.verdict, combined.summary
        );
        return combined;
    }

    fwd.order_traces = traces;
    fwd.summary = format!(
        "Both orders tested (A -> B: {}, B -> A: {}). {}",
        fwd.verdict, rev.verdict, fwd.summary
    );
    fwd
}

pub fn run_concurrency_check(
    config: &NetworkConfig,
    ledger_info: LedgerInfo,
    snapshot_s0: Rc<dyn SnapshotSource>,
    host_fn_a: &HostFunction,
    source_a: &AccountId,
    host_fn_b: &HostFunction,
    source_b: &AccountId,
) -> ConcurrencyReport {
    run_concurrency_check_with_options(
        config,
        ledger_info,
        snapshot_s0,
        host_fn_a,
        source_a,
        host_fn_b,
        source_b,
        false,
        None,
    )
}

fn err_report(verdict: &str, order_label: &str, msg: String) -> ConcurrencyReport {
    ConcurrencyReport {
        verdict: verdict.into(),
        tx_a_on_s0: "UNKNOWN".into(),
        tx_b_on_s0: "UNKNOWN".into(),
        tx_b_enforcing_on_s0: "UNKNOWN".into(),
        tx_b_on_s1: "UNKNOWN".into(),
        recovery: None,
        order_traces: Vec::new(),
        tested_order: order_label.into(),
        untested_scope: default_untested_scope(false),
        shared_write_keys: vec![],
        shared_read_write_keys: vec![],
        newly_required_keys: vec![],
        missing_footprint_key: None,
        trap_message: Some(msg.clone()),
        recommendation: "Resolve the incomplete concurrency check before making a release decision.".into(),
        summary: msg,
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn require_both_typed_storage_error_and_new_access() {
        let storage = Error::from_type_and_code(ScErrorType::Storage, ScErrorCode::ExceededLimit);
        let budget = Error::from_type_and_code(ScErrorType::Budget, ScErrorCode::ExceededLimit);
        let changes = vec!["RW: Balance".to_string()];
        assert!(confirmed_race(storage, &changes));
        assert!(!confirmed_race(storage, &[]));
        assert!(!confirmed_race(budget, &changes));
        assert!(!matching_contract_failure(budget, budget));
        let custom = Error::from_contract_error(ScErrorCode::ExceededLimit as u32);
        assert!(!confirmed_race(custom, &changes));
        assert!(matching_contract_failure(custom, custom));
        assert!(!matching_contract_failure(custom, storage));
    }

    #[test]
    fn detect_access_upgrades_by_encoded_key_even_when_labels_match() {
        let key = |n| (vec![n], "same label".to_string());
        let delta = additional_access(
            &KeyMap::from([key(1)]), &KeyMap::from([key(2)]),
            KeyMap::from([key(2), key(3)]), KeyMap::from([key(1), key(4)]),
        );
        assert_eq!(delta, ["RO->RW upgrade: same label", "RO: same label", "RW: same label"]);
    }

    #[test]
    fn unrelated_methods_do_not_get_role_map_advice() {
        let advice = race_guidance(&HostFunction::UploadContractWasm(Default::default()));
        assert!(advice.contains("re-simulate"));
        assert!(!advice.contains("membership"));
        assert!(!advice.contains("enumeration"));
    }
}
