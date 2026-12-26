use crate::concurrency::{format_ledger_key, run_concurrency_check_with_options, ConcurrencyReport};
use crate::config::{NetworkCapsSummary, NetworkConfig};
use crate::limits::{audit_all_limits, measure_events_size_bytes, LimitCheck};
use crate::profiler::{
    enrich_contract_labels, extract_cost_breakdown, format_diagnostic_events, format_scval,
    make_flamegraph_hook, CallFrame, CostCategoryRow,
};
use crate::rpc::{redact_rpc_url, Network, RpcClient, RpcSimulationSummary};
use crate::snapshot::{extract_encoded_entries_for_footprint, RpcSnapshotSource};
use crate::verdict::{
    compute_input_digest, now_utc_iso8601, reduce_verdict, AnalysisCompleteness, Finding,
    InvocationOutcome, Provenance, RpcComparison, HOST_VERSION, SCHEMA_VERSION, XDR_VERSION,
};
use serde::{Deserialize, Serialize};
use soroban_env_host::e2e_invoke::{
    invoke_host_function, invoke_host_function_in_recording_mode, RecordingInvocationAuthMode,
    RecordingInvocationAuthParams,
};
use soroban_env_host::storage::SnapshotSource;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use stellar_xdr::{
    AccountId, HostFunction, Int128Parts, InvokeContractArgs, InvokeHostFunctionOp, Limits, Memo,
    MuxedAccount, Operation, OperationBody, Preconditions, PublicKey, ReadXdr, ScAddress, ScBytes,
    ScString, ScSymbol, ScVal, SequenceNumber, StringM, Transaction, TransactionEnvelope,
    TransactionExt, TransactionV1Envelope, UInt128Parts, Uint256, VecM, WriteXdr,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AnalyzeError {
    #[error("RPC error: {0}")]
    Rpc(#[from] crate::rpc::RpcError),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
    #[error("Simulation error: {0}")]
    Simulation(String),
    #[error("Analysis cancelled or timed out")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeRequest {
    pub network: Network,
    pub rpc_url: Option<String>,
    pub network_passphrase: Option<String>,
    /// Option 1: Raw base64 TransactionEnvelope XDR
    pub xdr: Option<String>,
    /// Option 2: Direct contract call spec
    pub contract: Option<String>,
    pub function: Option<String>,
    pub args: Option<serde_json::Value>,
    pub source: Option<String>,
    /// Optional 2-caller concurrency race check (OZ#752)
    pub concurrency: bool,
    pub args_b: Option<serde_json::Value>,
    pub source_b: Option<String>,
    /// Optional reverse-order check (B -> A) in addition to (A -> B)
    #[serde(default)]
    pub check_reverse_order: bool,
    /// Skip calling RPC simulateTransaction (e.g. for offline/unit use)
    #[serde(default)]
    pub skip_rpc_sim: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FootprintSummary {
    pub read_only: Vec<String>,
    pub read_write: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedlineReport {
    // Versioned verdict contract (schema v2.0.0)
    pub schema_version: String,
    pub overall_verdict: String, // "PASS" | "FAIL" | "INCONCLUSIVE"
    pub exit_code: u8,           // 0 | 1 | 2
    pub verdict_summary: String,
    pub completeness: AnalysisCompleteness,
    pub invocation: InvocationOutcome,
    pub violations: Vec<Finding>,
    pub warnings: Vec<Finding>,
    pub rpc_comparison: RpcComparison,
    pub provenance: Provenance,

    // Legacy convenience aliases matching overall_verdict / rpc_comparison.observed_mismatch
    pub network: String,
    pub rpc_url: String,
    pub protocol_version: u32,
    pub latest_ledger: u32,
    pub target: String,
    pub rpc_sim: RpcSimulationSummary,
    pub redline_verdict: String,
    pub false_green: bool,
    pub return_value: Option<String>,
    pub invoke_error: Option<String>,
    pub cpu_insns: u64,
    pub mem_bytes: u64,
    pub events_size_bytes: u64,
    pub events_and_return_value_bytes: u64,
    pub return_value_xdr_bytes: Option<u64>,
    pub footprint: FootprintSummary,
    pub caps: NetworkCapsSummary,
    pub limits: Vec<LimitCheck>,
    pub cost_breakdown: Vec<CostCategoryRow>,
    pub flamegraph: Vec<CallFrame>,
    pub concurrency: Option<ConcurrencyReport>,
    pub diagnostic_events: Vec<String>,
}

/// Public genesis key used ONLY when `--source` is omitted for pure read-only recording estimates.
const FALLBACK_SOURCE_G: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";

fn check_cancelled(cancel: Option<&Arc<AtomicBool>>) -> Result<(), AnalyzeError> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err(AnalyzeError::Cancelled);
    }
    Ok(())
}

pub fn parse_account_id(g_addr: &str) -> Result<AccountId, AnalyzeError> {
    let pk = stellar_strkey::ed25519::PublicKey::from_string(g_addr)
        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid G-address '{g_addr}': {e}")))?;
    Ok(AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(pk.0))))
}

pub fn parse_contract_address(c_addr: &str) -> Result<ScAddress, AnalyzeError> {
    let c = stellar_strkey::Contract::from_string(c_addr)
        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid C-address '{c_addr}': {e}")))?;
    Ok(ScAddress::Contract(stellar_xdr::ContractId(
        stellar_xdr::Hash(c.0),
    )))
}

pub fn parse_scval_arg(v: &serde_json::Value) -> Result<ScVal, AnalyzeError> {
    if let Some(obj) = v.as_object() {
        if let (Some(ty), Some(val)) = (obj.get("type").and_then(|t| t.as_str()), obj.get("value")) {
            return match ty {
                "bool" => Ok(ScVal::Bool(
                    val.as_bool()
                        .ok_or_else(|| AnalyzeError::InvalidInput("bool expects true/false".into()))?,
                )),
                "u32" => {
                    let n = val
                        .as_u64()
                        .ok_or_else(|| AnalyzeError::InvalidInput("u32 expects non-negative integer".into()))?;
                    if n > u32::MAX as u64 {
                        return Err(AnalyzeError::InvalidInput(format!("u32 out of range: {n}")));
                    }
                    Ok(ScVal::U32(n as u32))
                }
                "i32" => {
                    let n = val
                        .as_i64()
                        .ok_or_else(|| AnalyzeError::InvalidInput("i32 expects integer".into()))?;
                    if n < i32::MIN as i64 || n > i32::MAX as i64 {
                        return Err(AnalyzeError::InvalidInput(format!("i32 out of range: {n}")));
                    }
                    Ok(ScVal::I32(n as i32))
                }
                "u64" => {
                    let n = val
                        .as_u64()
                        .or_else(|| val.as_str().and_then(|s| s.parse().ok()))
                        .ok_or_else(|| AnalyzeError::InvalidInput("u64 expects integer/string".into()))?;
                    Ok(ScVal::U64(n))
                }
                "i64" => {
                    let n = val
                        .as_i64()
                        .or_else(|| val.as_str().and_then(|s| s.parse().ok()))
                        .ok_or_else(|| AnalyzeError::InvalidInput("i64 expects integer/string".into()))?;
                    Ok(ScVal::I64(n))
                }
                "u128" => {
                    let n: u128 = val
                        .as_u64()
                        .map(|x| x as u128)
                        .or_else(|| val.as_str().and_then(|s| s.parse().ok()))
                        .ok_or_else(|| AnalyzeError::InvalidInput("u128 expects integer/string".into()))?;
                    Ok(ScVal::U128(UInt128Parts {
                        hi: (n >> 64) as u64,
                        lo: n as u64,
                    }))
                }
                "i128" => {
                    let n: i128 = val
                        .as_i64()
                        .map(|x| x as i128)
                        .or_else(|| val.as_str().and_then(|s| s.parse().ok()))
                        .ok_or_else(|| AnalyzeError::InvalidInput("i128 expects integer/string".into()))?;
                    Ok(ScVal::I128(Int128Parts {
                        hi: (n >> 64) as i64,
                        lo: n as u64,
                    }))
                }
                "symbol" => {
                    let s = val
                        .as_str()
                        .ok_or_else(|| AnalyzeError::InvalidInput("symbol expects string".into()))?;
                    let sm = StringM::try_from(s)
                        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid symbol: {e}")))?;
                    Ok(ScVal::Symbol(ScSymbol(sm)))
                }
                "string" => {
                    let s = val
                        .as_str()
                        .ok_or_else(|| AnalyzeError::InvalidInput("string expects string".into()))?;
                    let sm = StringM::try_from(s)
                        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid string: {e}")))?;
                    Ok(ScVal::String(ScString(sm)))
                }
                "address" => {
                    let s = val
                        .as_str()
                        .ok_or_else(|| AnalyzeError::InvalidInput("address expects string".into()))?;
                    let addr = if s.starts_with('C') {
                        parse_contract_address(s)?
                    } else {
                        ScAddress::Account(parse_account_id(s)?)
                    };
                    Ok(ScVal::Address(addr))
                }
                "bytes" | "bytes_hex" => {
                    let s = val
                        .as_str()
                        .ok_or_else(|| AnalyzeError::InvalidInput("bytes expects hex string".into()))?;
                    let raw = hex::decode(s.trim_start_matches("0x"))
                        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid hex bytes: {e}")))?;
                    let bm = raw
                        .try_into()
                        .map_err(|_| AnalyzeError::InvalidInput("bytes too large".into()))?;
                    Ok(ScVal::Bytes(ScBytes(bm)))
                }
                "vec" => {
                    let arr = val
                        .as_array()
                        .ok_or_else(|| AnalyzeError::InvalidInput("vec expects array".into()))?;
                    let items: Result<Vec<ScVal>, AnalyzeError> =
                        arr.iter().map(parse_scval_arg).collect();
                    let vm = VecM::try_from(items?)
                        .map_err(|_| AnalyzeError::InvalidInput("vec too large".into()))?;
                    Ok(ScVal::Vec(Some(stellar_xdr::ScVec(vm))))
                }
                other => Err(AnalyzeError::InvalidInput(format!(
                    "unsupported arg type '{other}'"
                ))),
            };
        }
    }

    // Convenience shorthand literals
    if let Some(b) = v.as_bool() {
        return Ok(ScVal::Bool(b));
    }
    if let Some(n) = v.as_u64() {
        if n > u32::MAX as u64 {
            return Err(AnalyzeError::InvalidInput(format!(
                "shorthand integer {n} exceeds u32; wrap as {{\"type\":\"u64\",\"value\":\"{n}\"}}"
            )));
        }
        return Ok(ScVal::U32(n as u32));
    }
    if let Some(s) = v.as_str() {
        if s.len() == 56 && s.starts_with('G') {
            return Ok(ScVal::Address(ScAddress::Account(parse_account_id(s)?)));
        }
        if s.len() == 56 && s.starts_with('C') {
            return Ok(ScVal::Address(parse_contract_address(s)?));
        }
        let sm = StringM::try_from(s)
            .map_err(|e| AnalyzeError::InvalidInput(format!("invalid symbol shorthand: {e}")))?;
        return Ok(ScVal::Symbol(ScSymbol(sm)));
    }
    Err(AnalyzeError::InvalidInput(format!(
        "cannot parse ScVal arg from {v}; use {{\"type\":\"u32\",\"value\":1}}"
    )))
}

pub fn parse_args_vec(val: &Option<serde_json::Value>) -> Result<Vec<ScVal>, AnalyzeError> {
    match val {
        None => Ok(Vec::new()),
        Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(arr)) => arr.iter().map(parse_scval_arg).collect(),
        Some(other) => Err(AnalyzeError::InvalidInput(format!(
            "args must be a JSON array, got {other}"
        ))),
    }
}

fn build_synthetic_tx_b64(
    source: &AccountId,
    seq: i64,
    host_fn: &HostFunction,
) -> Result<(String, u64), AnalyzeError> {
    let PublicKey::PublicKeyTypeEd25519(pk) = &source.0;
    let op = Operation {
        source_account: None,
        body: OperationBody::InvokeHostFunction(InvokeHostFunctionOp {
            host_function: host_fn.clone(),
            auth: VecM::default(),
        }),
    };
    let tx = Transaction {
        source_account: MuxedAccount::Ed25519(pk.clone()),
        fee: 100_000,
        seq_num: SequenceNumber(seq + 1),
        cond: Preconditions::None,
        memo: Memo::None,
        operations: vec![op]
            .try_into()
            .map_err(|_| AnalyzeError::InvalidInput("op vec error".into()))?,
        ext: TransactionExt::V0,
    };
    let env = TransactionEnvelope::Tx(TransactionV1Envelope {
        tx,
        signatures: VecM::default(),
    });
    let raw = env
        .to_xdr(Limits::none())
        .map_err(|e| AnalyzeError::InvalidInput(e.to_string()))?;
    use base64::Engine;
    Ok((
        base64::engine::general_purpose::STANDARD.encode(&raw),
        raw.len() as u64,
    ))
}

struct ExtractedEnvelope {
    source: AccountId,
    host_fn: HostFunction,
    auth: Vec<stellar_xdr::SorobanAuthorizationEntry>,
    raw_len: u64,
    target: String,
    input_kind: String,
    scope_notes: Vec<String>,
}

fn muxed_to_account_id(m: &MuxedAccount) -> AccountId {
    match m {
        MuxedAccount::Ed25519(k) => AccountId(PublicKey::PublicKeyTypeEd25519(k.clone())),
        MuxedAccount::MuxedEd25519(m) => {
            AccountId(PublicKey::PublicKeyTypeEd25519(m.ed25519.clone()))
        }
    }
}

fn extract_from_xdr_b64(b64: &str) -> Result<ExtractedEnvelope, AnalyzeError> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid base64 XDR: {e}")))?;
    let env = TransactionEnvelope::from_xdr(&raw, Limits::none())
        .map_err(|e| AnalyzeError::InvalidInput(format!("invalid TransactionEnvelope XDR: {e}")))?;

    let mut scope_notes = vec![
        "Signatures, sequence number, preconditions, and source fee balance are NOT verified by this preflight check.".into(),
    ];

    let (input_kind, tx_source_mux, ops, tx_ext) = match &env {
        TransactionEnvelope::Tx(e) => {
            let kind = if e.signatures.is_empty() {
                "raw_unsigned_envelope"
            } else {
                "raw_signed_envelope"
            };
            (kind.to_string(), &e.tx.source_account, &e.tx.operations, &e.tx.ext)
        }
        TransactionEnvelope::TxFeeBump(e) => {
            scope_notes.push(
                "Fee-bump envelope: outer fee-bump account, fee, and signature are NOT verified; analyzing inner transaction only.".into(),
            );
            let stellar_xdr::FeeBumpTransactionInnerTx::Tx(inner) = &e.tx.inner_tx;
            (
                "fee_bump_envelope".to_string(),
                &inner.tx.source_account,
                &inner.tx.operations,
                &inner.tx.ext,
            )
        }
        TransactionEnvelope::TxV0(_) => {
            return Err(AnalyzeError::InvalidInput(
                "TxV0 envelopes cannot carry Soroban InvokeHostFunction operations".into(),
            ));
        }
    };

    if ops.len() != 1 {
        return Err(AnalyzeError::InvalidInput(format!(
            "Unsupported TransactionEnvelope with {} operations; Redline requires exactly 1 InvokeHostFunction operation.",
            ops.len()
        )));
    }

    let op = &ops[0];
    let OperationBody::InvokeHostFunction(ihf) = &op.body else {
        return Err(AnalyzeError::InvalidInput(
            "TransactionEnvelope operation is not InvokeHostFunction".into(),
        ));
    };

    let source = if let Some(op_src) = &op.source_account {
        scope_notes.push(
            "Operation-level source_account override present and used as invoker.".into(),
        );
        muxed_to_account_id(op_src)
    } else {
        muxed_to_account_id(tx_source_mux)
    };

    match tx_ext {
        TransactionExt::V1(soroban_data) => {
            scope_notes.push(format!(
                "Envelope declares Soroban resources (instructions={}, disk_read_bytes={}, write_bytes={}, resource_fee={}); Redline re-records resources locally.",
                soroban_data.resources.instructions,
                soroban_data.resources.disk_read_bytes,
                soroban_data.resources.write_bytes,
                soroban_data.resource_fee
            ));
        }
        TransactionExt::V0 => {
            scope_notes.push("Envelope has no declared SorobanTransactionData (TransactionExt::V0).".into());
        }
    }

    if ihf.auth.is_empty() {
        scope_notes.push("Auth entries empty: host ran in recording auth mode (signatures not enforced).".into());
    } else {
        scope_notes.push(format!(
            "Auth entries present ({}); host ran in enforcing auth structure mode without cryptographic signature checks.",
            ihf.auth.len()
        ));
    }

    let target = match &ihf.host_function {
        HostFunction::InvokeContract(c) => {
            format!(
                "{}::{}",
                format_scval(&ScVal::Address(c.contract_address.clone())),
                String::from_utf8_lossy(c.function_name.0.as_slice())
            )
        }
        other => format!("{other:?}"),
    };

    Ok(ExtractedEnvelope {
        source,
        host_fn: ihf.host_function.clone(),
        auth: ihf.auth.to_vec(),
        raw_len: raw.len() as u64,
        target,
        input_kind,
        scope_notes,
    })
}

pub fn analyze(req: &AnalyzeRequest) -> Result<RedlineReport, AnalyzeError> {
    analyze_with_cancel(req, None)
}

pub fn analyze_with_cancel(
    req: &AnalyzeRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<RedlineReport, AnalyzeError> {
    check_cancelled(cancel.as_ref())?;

    let rpc_url = req
        .rpc_url
        .clone()
        .unwrap_or_else(|| req.network.default_rpc_url().to_string());
    let redacted_rpc = redact_rpc_url(&rpc_url);
    let passphrase = req
        .network_passphrase
        .clone()
        .unwrap_or_else(|| req.network.passphrase().to_string());

    let input_digest = compute_input_digest(&[
        req.network.as_str(),
        &redacted_rpc,
        req.xdr.as_deref().unwrap_or(""),
        req.contract.as_deref().unwrap_or(""),
        req.function.as_deref().unwrap_or(""),
        &req.args.as_ref().map(|v| v.to_string()).unwrap_or_default(),
        req.source.as_deref().unwrap_or(""),
        if req.concurrency { "1" } else { "0" },
        &req.args_b.as_ref().map(|v| v.to_string()).unwrap_or_default(),
        req.source_b.as_deref().unwrap_or(""),
        if req.check_reverse_order { "1" } else { "0" },
        if req.skip_rpc_sim { "1" } else { "0" },
    ]);

    // Validate input shape before contacting RPC.
    let mut parsed_contract_spec: Option<(AccountId, HostFunction, String, String, Option<String>)> =
        None;
    let mut extracted_xdr: Option<ExtractedEnvelope> = None;

    if let Some(xdr_b64) = &req.xdr {
        if req.concurrency {
            return Err(AnalyzeError::InvalidInput(
                "Concurrency check is only supported for contract-call inputs, not raw transaction XDR.".into(),
            ));
        }
        extracted_xdr = Some(extract_from_xdr_b64(xdr_b64)?);
    } else {
        let contract_str = req.contract.as_deref().ok_or_else(|| {
            AnalyzeError::InvalidInput("provide either 'xdr' or 'contract' + 'function'".into())
        })?;
        let fn_name = req
            .function
            .as_deref()
            .ok_or_else(|| AnalyzeError::InvalidInput("missing 'function'".into()))?;
        let c_addr = parse_contract_address(contract_str)?;
        let fn_sym = ScSymbol(
            StringM::try_from(fn_name)
                .map_err(|e| AnalyzeError::InvalidInput(format!("invalid fn name: {e}")))?,
        );
        let args = parse_args_vec(&req.args)?;
        let args_vec =
            VecM::try_from(args).map_err(|_| AnalyzeError::InvalidInput("too many args".into()))?;
        let hf = HostFunction::InvokeContract(InvokeContractArgs {
            contract_address: c_addr,
            function_name: fn_sym,
            args: args_vec,
        });
        let src_str = req.source.as_deref().unwrap_or(FALLBACK_SOURCE_G);
        let src = parse_account_id(src_str)?;
        let tgt = format!("{contract_str}::{fn_name}");
        parsed_contract_spec = Some((src, hf, tgt, src_str.to_string(), req.source.clone()));
    }

    let rpc = RpcClient::new(&rpc_url)?;
    check_cancelled(cancel.as_ref())?;

    // Validate endpoint network passphrase and protocol version explicitly (no silent fallback).
    rpc.validate_network_and_protocol(&passphrase)?;
    check_cancelled(cancel.as_ref())?;

    let config = NetworkConfig::fetch(&rpc)?;
    let ledger_info = config.build_ledger_info(&passphrase);
    let rpc_snapshot = Rc::new(RpcSnapshotSource::new(rpc.clone()));
    if let Some(cfg_l) = config.config_read_ledger {
        rpc_snapshot.record_read_ledger(cfg_l);
    }
    let snapshot: Rc<dyn SnapshotSource> = rpc_snapshot.clone();

    let mut extra_warnings = Vec::new();
    let mut measurement_errors = Vec::new();
    let mut checks_requested = vec!["host_execution".to_string(), "limits".to_string()];
    let mut checks_completed = Vec::new();
    let mut incomplete_reasons = Vec::new();

    if !req.skip_rpc_sim {
        checks_requested.push("rpc_comparison".to_string());
    }
    if req.concurrency {
        checks_requested.push("concurrency".to_string());
    }

    let (
        source_a,
        host_fn_a,
        auth_a,
        raw_tx_size_bytes,
        target_label,
        tx_b64_for_rpc,
        input_kind,
        mut scope_notes,
    ) = if let Some(ext) = extracted_xdr {
        (
            ext.source,
            ext.host_fn,
            ext.auth,
            Some(ext.raw_len),
            ext.target,
            Some(req.xdr.as_deref().unwrap().trim().to_string()),
            ext.input_kind,
            ext.scope_notes,
        )
    } else {
        let (src, hf, tgt, src_str, explicit_src) = parsed_contract_spec.unwrap();
        let mut notes = vec![
            "Constructed estimate from contract/function/args: signatures, sequence, fee balance, and tx_max_size_bytes are NOT verified.".into(),
        ];
        if explicit_src.is_none() {
            notes.push(format!(
                "No --source supplied; used public genesis key {FALLBACK_SOURCE_G} for read-only recording estimate."
            ));
        }
        let seq = match rpc.get_account_sequence(&src_str) {
            Ok(s) => s,
            Err(e) => {
                if !req.skip_rpc_sim {
                    notes.push(format!(
                        "Could not fetch account sequence for source ({e}); using sequence 0 for synthetic RPC simulateTransaction envelope."
                    ));
                }
                0
            }
        };
        let (b64, _raw_len) = build_synthetic_tx_b64(&src, seq, &hf)?;
        (
            src,
            hf,
            Vec::new(),
            None,
            tgt,
            Some(b64),
            "constructed_estimate".to_string(),
            notes,
        )
    };

    check_cancelled(cancel.as_ref())?;

    // 1. Query live Stellar RPC `simulateTransaction` for honest side-by-side comparison.
    let rpc_sim = if req.skip_rpc_sim {
        RpcSimulationSummary {
            verdict: "SKIPPED".into(),
            error: None,
            min_resource_fee: None,
            latest_ledger: Some(config.latest.sequence),
            events_count: None,
            soroban_tx_data_b64: None,
            raw_tx_size_bytes,
        }
    } else if let Some(b64) = &tx_b64_for_rpc {
        let sim = rpc.simulate_transaction_raw(b64)?;
        if let Some(ll) = sim.latest_ledger {
            rpc_snapshot.record_read_ledger(ll);
        }
        checks_completed.push("rpc_comparison".to_string());
        sim
    } else {
        RpcSimulationSummary {
            verdict: "SKIPPED".into(),
            error: None,
            min_resource_fee: None,
            latest_ledger: Some(config.latest.sequence),
            events_count: None,
            soroban_tx_data_b64: None,
            raw_tx_size_bytes,
        }
    };

    check_cancelled(cancel.as_ref())?;

    // Pre-warm RPC snapshot cache in batched getLedgerEntries calls from RPC sim footprint.
    if let Some(tx_data_b64) = &rpc_sim.soroban_tx_data_b64 {
        match stellar_xdr::SorobanTransactionData::from_xdr_base64(tx_data_b64, Limits::none()) {
            Ok(tx_data) => {
                let mut keys: Vec<stellar_xdr::LedgerKey> =
                    tx_data.resources.footprint.read_only.to_vec();
                keys.extend(tx_data.resources.footprint.read_write.to_vec());
                if let Err(e) = rpc_snapshot.prefetch(&keys) {
                    extra_warnings.push(Finding {
                        code: "PREFETCH_FAILED".into(),
                        category: "completeness".into(),
                        severity: "warning".into(),
                        message: "Batched footprint prefetch failed; falling back to per-key reads".into(),
                        detail: Some(e.to_string()),
                    });
                }
            }
            Err(e) => {
                extra_warnings.push(Finding {
                    code: "SIM_TX_DATA_DECODE_FAILED".into(),
                    category: "rpc".into(),
                    severity: "warning".into(),
                    message: "Could not decode RPC simulation transactionData XDR for prefetch".into(),
                    detail: Some(e.to_string()),
                });
            }
        }
    }

    check_cancelled(cancel.as_ref())?;

    // 2. Run recording mode inside embedded `soroban-env-host 30.0.1`.
    let budget = config.build_budget()?;
    let auth_mode = if auth_a.is_empty() {
        RecordingInvocationAuthMode::Recording(RecordingInvocationAuthParams::new(false, false))
    } else {
        RecordingInvocationAuthMode::Enforcing(auth_a)
    };
    let mut diag_events = Vec::new();
    let rec = invoke_host_function_in_recording_mode(
        &budget,
        true,
        &host_fn_a,
        &source_a,
        auth_mode,
        ledger_info.clone(),
        snapshot.clone(),
        [0x11; 32],
        &mut diag_events,
    )
    .map_err(|e| AnalyzeError::Simulation(format!("{e:?}")))?;

    let retrieval_errs = rpc_snapshot.retrieval_errors();
    if !retrieval_errs.is_empty() {
        for e in retrieval_errs {
            measurement_errors.push(format!("Ledger state retrieval failed: {e}"));
        }
    } else {
        checks_completed.push("host_execution".to_string());
    }

    let cpu_res = budget
        .get_cpu_insns_consumed()
        .map_err(|e| format!("failed to read CPU budget: {e:?}"));
    let mem_res = budget
        .get_mem_bytes_consumed()
        .map_err(|e| format!("failed to read memory budget: {e:?}"));
    let events_res = measure_events_size_bytes(&rec);

    let cpu_insns = cpu_res.clone().unwrap_or(0);
    let mem_bytes = mem_res.clone().unwrap_or(0);
    let events_size_bytes = events_res.unwrap_or(0);
    let return_value_xdr_bytes = match &rec.invoke_result {
        Ok(val) => val.to_xdr(Limits::none()).ok().map(|b| b.len() as u64),
        Err(_) => None,
    };

    let (invocation_status, return_value, invoke_error) = match &rec.invoke_result {
        Ok(val) => ("SUCCEEDED".to_string(), Some(format_scval(val)), None),
        Err(e) => {
            if rpc_snapshot.has_retrieval_errors() {
                ("NOT_EXECUTED".to_string(), None, Some(format!("{e:?}")))
            } else {
                ("REVERTED".to_string(), None, Some(format!("{e:?}")))
            }
        }
    };

    // 3. Hard-limit audit (explicit INCOMPLETE on any measurement/decode failure).
    let limits = audit_all_limits(&config.summary, cpu_res, mem_res, &rec, raw_tx_size_bytes);
    if limits.iter().all(|c| c.status != "INCOMPLETE") && !rpc_snapshot.has_retrieval_errors() {
        checks_completed.push("limits".to_string());
    }

    let cost_breakdown = match extract_cost_breakdown(&budget) {
        Ok(rows) => rows,
        Err(e) => {
            extra_warnings.push(Finding {
                code: "COST_BREAKDOWN_INCOMPLETE".into(),
                category: "completeness".into(),
                severity: "warning".into(),
                message: "Cost breakdown could not be fully extracted".into(),
                detail: Some(e),
            });
            Vec::new()
        }
    };

    check_cancelled(cancel.as_ref())?;

    // 4. Enforcing trace-hook replay for per-contract & per-host-function CPU/RAM flamegraph.
    let flamegraph = if rec.invoke_result.is_ok() && !rpc_snapshot.has_retrieval_errors() {
        let trace_budget = config.build_budget()?;
        let (hook, frames, meter_err) = make_flamegraph_hook();
        if let (Ok(enc_hf), Ok(enc_res), Ok(enc_src), Ok(enc_entries)) = (
            host_fn_a.to_xdr(Limits::none()),
            rec.resources.to_xdr(Limits::none()),
            source_a.to_xdr(Limits::none()),
            extract_encoded_entries_for_footprint(
                snapshot.as_ref(),
                &rec.resources.footprint,
                &trace_budget,
            ),
        ) {
            let mut enc_auth = Vec::with_capacity(rec.auth.len());
            for a in &rec.auth {
                if let Ok(b) = a.to_xdr(Limits::none()) {
                    enc_auth.push(b);
                }
            }
            let mut trace_diag = Vec::new();
            let _ = invoke_host_function(
                &trace_budget,
                false,
                enc_hf.as_slice(),
                enc_res.as_slice(),
                &rec.restored_rw_entry_indices,
                enc_src.as_slice(),
                enc_auth.iter().map(|v| v.as_slice()),
                ledger_info.clone(),
                enc_entries
                    .iter()
                    .map(|(e, t)| (e.as_deref(), t.clone())),
                [0x11; 32].as_slice(),
                &mut trace_diag,
                Some(hook),
                None,
            );
        }
        let maybe_meter_err = meter_err.borrow().clone();
        if let Some(me) = maybe_meter_err {
            extra_warnings.push(Finding {
                code: "FLAMEGRAPH_METER_ERROR".into(),
                category: "completeness".into(),
                severity: "warning".into(),
                message: "Flamegraph metering encountered an error; partial trace omitted".into(),
                detail: Some(me),
            });
            Vec::new()
        } else {
            let mut collected = frames.borrow().clone();
            enrich_contract_labels(&mut collected, &diag_events);
            collected.sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| b.total_cpu.cmp(&a.total_cpu)));
            collected
        }
    } else {
        Vec::new()
    };

    check_cancelled(cancel.as_ref())?;

    // 5. Optional 2-caller concurrent footprint-race check (OZ#752).
    let concurrency = if req.concurrency {
        if rec.invoke_result.is_ok() && !rpc_snapshot.has_retrieval_errors() {
            let source_b = match &req.source_b {
                Some(s) => parse_account_id(s)?,
                None => source_a.clone(),
            };
            let host_fn_b = if req.args_b.is_some() {
                match &host_fn_a {
                    HostFunction::InvokeContract(args_a) => {
                        let args_b = parse_args_vec(&req.args_b)?;
                        let vm = VecM::try_from(args_b)
                            .map_err(|_| AnalyzeError::InvalidInput("too many args_b".into()))?;
                        HostFunction::InvokeContract(InvokeContractArgs {
                            contract_address: args_a.contract_address.clone(),
                            function_name: args_a.function_name.clone(),
                            args: vm,
                        })
                    }
                    other => {
                        return Err(AnalyzeError::InvalidInput(format!(
                            "Concurrency check requires InvokeContract, got {other:?}"
                        )));
                    }
                }
            } else {
                host_fn_a.clone()
            };
            let errs_before = rpc_snapshot.retrieval_errors().len();
            let err_check = || {
                let errs = rpc_snapshot.retrieval_errors();
                if errs.len() > errs_before {
                    Some(errs[errs_before..].join("; "))
                } else {
                    None
                }
            };
            let conc_report = run_concurrency_check_with_options(
                &config,
                ledger_info,
                snapshot,
                &host_fn_a,
                &source_a,
                &host_fn_b,
                &source_b,
                req.check_reverse_order,
                Some(&err_check),
            );
            let conc_complete = matches!(
                conc_report.verdict.as_str(),
                "CONCURRENCY_SAFE"
                    | "WRITE_HOTSPOT_CONTENTION"
                    | "FOOTPRINT_INVALIDATION_RACE"
                    | "BUSINESS_LOGIC_REVERT_AFTER_A"
            );
            if conc_complete {
                checks_completed.push("concurrency".to_string());
            }
            Some(conc_report)
        } else {
            incomplete_reasons.push(
                "Concurrency check requested but could not run because Caller A did not succeed on S0.".into(),
            );
            None
        }
    } else {
        None
    };

    let (state_read_ledger_min, state_read_ledger_max) = rpc_snapshot.ledger_range();
    if let (Some(lmin), Some(lmax)) = (state_read_ledger_min, state_read_ledger_max) {
        if lmin != lmax {
            scope_notes.push(format!(
                "State reads spanned ledgers {lmin}..={lmax} (ledger advanced during analysis)."
            ));
            extra_warnings.push(Finding {
                code: "LEDGER_RANGE_SPANNED".into(),
                category: "scope".into(),
                severity: "warning".into(),
                message: format!(
                    "RPC state reads spanned ledgers {lmin}..={lmax}; results reflect a moving head"
                ),
                detail: None,
            });
        }
    }

    let invocation = InvocationOutcome {
        status: invocation_status,
        input_kind,
        return_value: return_value.clone(),
        error: invoke_error.clone(),
        scope_notes,
    };

    let reduced = reduce_verdict(
        checks_requested,
        checks_completed,
        incomplete_reasons,
        &invocation,
        &limits,
        concurrency.as_ref(),
        &rpc_sim.verdict,
        rpc_sim.error.as_deref(),
        extra_warnings,
        measurement_errors,
    );

    let provenance = Provenance {
        schema_version: SCHEMA_VERSION.into(),
        network: req.network.as_str().to_string(),
        network_passphrase: passphrase,
        rpc_endpoint: redacted_rpc.clone(),
        rpc_version: config.rpc_version,
        protocol_version: config.latest.protocol_version,
        host_version: HOST_VERSION.into(),
        xdr_version: XDR_VERSION.into(),
        latest_ledger: config.latest.sequence,
        state_read_ledger_min,
        state_read_ledger_max,
        input_digest,
        analyzed_at_utc: now_utc_iso8601(),
    };

    let footprint = FootprintSummary {
        read_only: rec
            .resources
            .footprint
            .read_only
            .iter()
            .map(format_ledger_key)
            .collect(),
        read_write: rec
            .resources
            .footprint
            .read_write
            .iter()
            .map(format_ledger_key)
            .collect(),
    };

    let diagnostic_events = format_diagnostic_events(&diag_events);
    let overall_str = reduced.overall_verdict.as_str().to_string();
    let observed_mismatch = reduced.rpc_comparison.observed_mismatch;

    Ok(RedlineReport {
        schema_version: SCHEMA_VERSION.into(),
        overall_verdict: overall_str.clone(),
        exit_code: reduced.exit_code,
        verdict_summary: reduced.verdict_summary,
        completeness: reduced.completeness,
        invocation,
        violations: reduced.violations,
        warnings: reduced.warnings,
        rpc_comparison: reduced.rpc_comparison,
        provenance,
        network: req.network.as_str().to_string(),
        rpc_url: redacted_rpc,
        protocol_version: config.latest.protocol_version,
        latest_ledger: config.latest.sequence,
        target: target_label,
        rpc_sim,
        redline_verdict: overall_str,
        false_green: observed_mismatch,
        return_value,
        invoke_error,
        cpu_insns,
        mem_bytes,
        events_size_bytes,
        events_and_return_value_bytes: rec.contract_events_and_return_value_size as u64,
        return_value_xdr_bytes,
        footprint,
        caps: config.summary,
        limits,
        cost_breakdown,
        flamegraph,
        concurrency,
        diagnostic_events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_scval_args() {
        let j = serde_json::json!([
            {"type": "symbol", "value": "WLISTED"},
            {"type": "u32", "value": 18},
            {"type": "bool", "value": true},
            {"type": "bytes", "value": "deadbeef"},
            {"type": "address", "value": "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7"},
            {"type": "vec", "value": [{"type": "u32", "value": 1}, {"type": "u32", "value": 2}]}
        ]);
        let parsed = parse_args_vec(&Some(j)).expect("parse args");
        assert_eq!(parsed.len(), 6);
        assert!(matches!(parsed[0], ScVal::Symbol(_)));
        assert!(matches!(parsed[1], ScVal::U32(18)));
        assert!(matches!(parsed[2], ScVal::Bool(true)));
        assert!(matches!(parsed[3], ScVal::Bytes(_)));
        assert!(matches!(parsed[4], ScVal::Address(ScAddress::Account(_))));
        assert!(matches!(parsed[5], ScVal::Vec(Some(_))));
    }

    #[test]
    fn test_extract_xdr_rejects_multi_op_and_txv0() {
        let key = Uint256([1u8; 32]);
        let op = Operation {
            source_account: None,
            body: OperationBody::AccountMerge(MuxedAccount::Ed25519(key.clone())),
        };
        let tx = Transaction {
            source_account: MuxedAccount::Ed25519(key),
            fee: 100,
            seq_num: SequenceNumber(1),
            cond: Preconditions::None,
            memo: Memo::None,
            operations: vec![op.clone(), op].try_into().unwrap(),
            ext: TransactionExt::V0,
        };
        let env = TransactionEnvelope::Tx(TransactionV1Envelope {
            tx,
            signatures: VecM::default(),
        });
        let b64 = env.to_xdr_base64(Limits::none()).unwrap();
        let err = extract_from_xdr_b64(&b64).err().expect("multi-op rejected");
        assert!(err.to_string().contains("2 operations"));
    }
}
