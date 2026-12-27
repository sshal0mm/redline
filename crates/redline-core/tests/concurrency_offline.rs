use redline_core::concurrency::run_concurrency_check_with_options;
use redline_core::config::{NetworkCapsSummary, NetworkConfig};
use redline_core::rpc::LatestLedgerInfo;
use redline_core::verdict::{reduce_verdict, InvocationOutcome, OverallVerdict};
use soroban_env_host::storage::{EntryWithLiveUntil, SnapshotSource};
use soroban_env_host::{HostError, LedgerInfo};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use stellar_xdr::{
    AccountEntry, AccountId, ContractCostParams, ContractDataDurability, ContractDataEntry,
    ContractExecutable, ContractId, ExtensionPoint, Hash, HostFunction, InvokeContractArgs,
    LedgerEntry, LedgerEntryData, LedgerEntryExt, LedgerKey, LedgerKeyContractCode,
    LedgerKeyContractData, Limits, PublicKey, ScAddress, ScContractInstance, ScErrorCode,
    ScErrorType, ScSymbol, ScVal, SequenceNumber, StringM, Thresholds, Uint256, VecM, WriteXdr,
};

struct MemorySnapshotSource {
    entries: HashMap<Vec<u8>, Option<EntryWithLiveUntil>>,
    fail_on_key: Option<Vec<u8>>,
    fail_after_gets: Option<usize>,
    gets: std::cell::Cell<usize>,
}

impl MemorySnapshotSource {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            fail_on_key: None,
            fail_after_gets: None,
            gets: std::cell::Cell::new(0),
        }
    }

    fn insert(&mut self, key: &LedgerKey, entry: LedgerEntry, live_until: Option<u32>) {
        let raw = key.to_xdr(Limits::none()).expect("encode key");
        self.entries.insert(raw, Some((Rc::new(entry), live_until)));
    }
}

impl SnapshotSource for MemorySnapshotSource {
    fn get(&self, key: &Rc<LedgerKey>) -> Result<Option<EntryWithLiveUntil>, HostError> {
        let n = self.gets.get();
        self.gets.set(n + 1);
        if let Some(limit) = self.fail_after_gets {
            if n >= limit {
                return Err(HostError::from((
                    ScErrorType::Context,
                    ScErrorCode::InternalError,
                )));
            }
        }
        let raw = key
            .to_xdr(Limits::none())
            .map_err(|_| HostError::from((ScErrorType::Context, ScErrorCode::InternalError)))?;
        if let Some(bad) = &self.fail_on_key {
            if &raw == bad {
                return Err(HostError::from((
                    ScErrorType::Context,
                    ScErrorCode::InternalError,
                )));
            }
        }
        Ok(self.entries.get(&raw).cloned().flatten())
    }
}

fn default_config() -> NetworkConfig {
    // Load zero-slope minimal cost params via Host::default() budget? Easier: empty ContractCostParams
    // aren't valid for Budget::try_from_configs if cost types are missing. Extract from a dummy vec of 0-slope entries!
    use stellar_xdr::ContractCostParamEntry;
    let count = stellar_xdr::ContractCostType::variants().len();
    let entries: Vec<ContractCostParamEntry> = (0..count)
        .map(|_| ContractCostParamEntry {
            ext: ExtensionPoint::V0,
            const_term: 1,
            linear_term: 0,
        })
        .collect();
    let params = ContractCostParams(VecM::try_from(entries).expect("cost params"));
    let summary = NetworkCapsSummary {
        latest_ledger: 6444003,
        protocol_version: 30,
        contract_max_size_bytes: 131_072,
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
    };
    NetworkConfig {
        latest: LatestLedgerInfo {
            sequence: 6444003,
            protocol_version: 30,
            close_time: 1_766_707_200,
        },
        rpc_version: Some("offline-test".into()),
        config_read_ledger: Some(6444003),
        summary,
        cpu_cost_params: params.clone(),
        mem_cost_params: params,
    }
}

fn default_ledger_info(cfg: &NetworkConfig) -> LedgerInfo {
    cfg.build_ledger_info("Test SDF Network ; September 2015")
}

fn make_account(seed: u8) -> AccountId {
    AccountId(PublicKey::PublicKeyTypeEd25519(Uint256([seed; 32])))
}

fn install_contract(mem: &mut MemorySnapshotSource, contract_id: [u8; 32], wasm: Vec<u8>) -> ScAddress {
    let wasm_hash = {
        use sha2::{Digest, Sha256};
        let d = Sha256::digest(&wasm);
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&d);
        Hash(arr)
    };
    let code_key = LedgerKey::ContractCode(LedgerKeyContractCode {
        hash: wasm_hash.clone(),
    });
    let code_entry = LedgerEntry {
        last_modified_ledger_seq: 1,
        data: LedgerEntryData::ContractCode(stellar_xdr::ContractCodeEntry {
            ext: stellar_xdr::ContractCodeEntryExt::V0,
            hash: wasm_hash.clone(),
            code: wasm.try_into().expect("wasm bytes"),
        }),
        ext: LedgerEntryExt::V0,
    };
    mem.insert(&code_key, code_entry, Some(10_000_000));

    let addr = ScAddress::Contract(ContractId(Hash(contract_id)));
    let inst_key = LedgerKey::ContractData(LedgerKeyContractData {
        contract: addr.clone(),
        key: ScVal::LedgerKeyContractInstance,
        durability: ContractDataDurability::Persistent,
    });
    let inst_entry = LedgerEntry {
        last_modified_ledger_seq: 1,
        data: LedgerEntryData::ContractData(ContractDataEntry {
            ext: ExtensionPoint::V0,
            contract: addr.clone(),
            key: ScVal::LedgerKeyContractInstance,
            durability: ContractDataDurability::Persistent,
            val: ScVal::ContractInstance(ScContractInstance {
                executable: ContractExecutable::Wasm(wasm_hash),
                storage: None,
            }),
        }),
        ext: LedgerEntryExt::V0,
    };
    mem.insert(&inst_key, inst_entry, Some(10_000_000));
    addr
}

fn insert_account(mem: &mut MemorySnapshotSource, acc: &AccountId) {
    let key = LedgerKey::Account(stellar_xdr::LedgerKeyAccount {
        account_id: acc.clone(),
    });
    let entry = LedgerEntry {
        last_modified_ledger_seq: 1,
        data: LedgerEntryData::Account(AccountEntry {
            account_id: acc.clone(),
            balance: 100_000_000_000,
            seq_num: SequenceNumber(1),
            num_sub_entries: 0,
            inflation_dest: None,
            flags: 0,
            home_domain: stellar_xdr::String32(StringM::default()),
            thresholds: Thresholds([1, 0, 0, 0]),
            signers: VecM::default(),
            ext: stellar_xdr::AccountEntryExt::V0,
        }),
        ext: LedgerEntryExt::V0,
    };
    mem.insert(&key, entry, None);
}

fn call_fn(contract: &ScAddress, name: &str, args: Vec<ScVal>) -> HostFunction {
    HostFunction::InvokeContract(InvokeContractArgs {
        contract_address: contract.clone(),
        function_name: ScSymbol(StringM::try_from(name).unwrap()),
        args: VecM::try_from(args).unwrap(),
    })
}

fn footprint_race_wasm() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/footprint_race.wasm");
    std::fs::read(&path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()))
}

fn concurrency_extra_wasm() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/concurrency_extra/concurrency_extra.wasm");
    std::fs::read(&path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()))
}

fn role_args(role: &str, acc: &AccountId) -> Vec<ScVal> {
    vec![
        ScVal::Symbol(ScSymbol(StringM::try_from(role).unwrap())),
        ScVal::Address(ScAddress::Account(acc.clone())),
    ]
}

fn ok_inv() -> InvocationOutcome {
    InvocationOutcome {
        status: "SUCCEEDED".into(),
        input_kind: "constructed_estimate".into(),
        return_value: None,
        error: None,
        scope_notes: vec![],
    }
}

#[test]
fn test_case1_disjoint_writes_concurrency_safe() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xaa; 32], footprint_race_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "grant_role_safe", role_args("WLISTED", &a));
    let hf_b = call_fn(&c, "grant_role_safe", role_args("WLISTED", &b));
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_eq!(conc.verdict, "CONCURRENCY_SAFE", "summary: {}", conc.summary);
    assert_eq!(conc.tx_b_enforcing_on_s0, "SUCCESS");
    assert_eq!(conc.tested_order, "A -> B");
    assert!(conc.untested_scope.iter().any(|s| s.contains("B -> A")));

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "SKIPPED",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Pass);
    assert_eq!(reduced.exit_code, 0);
}

#[test]
fn test_case2_shared_writes_that_succeed_are_contention_warning() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xbb; 32], concurrency_extra_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "shared_write_ok", vec![ScVal::U32(5)]);
    let hf_b = call_fn(&c, "shared_write_ok", vec![ScVal::U32(7)]);
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_eq!(conc.verdict, "WRITE_HOTSPOT_CONTENTION", "summary: {}", conc.summary);
    assert_eq!(conc.tx_b_enforcing_on_s0, "SUCCESS");
    assert!(!conc.shared_write_keys.is_empty());

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "SKIPPED",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Pass);
    assert_eq!(reduced.exit_code, 0);
    assert!(reduced.warnings.iter().any(|w| w.code == "WRITE_HOTSPOT_CONTENTION"));
}

#[test]
fn test_case3_known_missing_key_footprint_invalidation_race() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xcc; 32], footprint_race_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "grant_role_racy", role_args("WLISTED", &a));
    let hf_b = call_fn(&c, "grant_role_racy", role_args("WLISTED", &b));
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_eq!(conc.verdict, "FOOTPRINT_INVALIDATION_RACE", "summary: {}", conc.summary);
    assert_eq!(conc.tx_a_on_s0, "SUCCESS");
    assert_eq!(conc.tx_b_on_s0, "SUCCESS");
    assert_eq!(conc.tx_b_enforcing_on_s0, "SUCCESS");
    assert_eq!(conc.tx_b_on_s1, "TRAPPED");
    assert!(
        conc.newly_required_keys.iter().any(|k| k.contains("RoleAccount") && k.contains(", 1]")),
        "expected RoleAccount(..., 1) in {:?}",
        conc.newly_required_keys
    );
    // Must NOT contain truncated ".." in canonical keys.
    for k in conc.shared_write_keys.iter().chain(conc.newly_required_keys.iter()) {
        assert!(!k.contains(".."), "key was truncated: {k}");
    }
    // Recommendation must mention preserving enumeration via sequential confirm + re-sim.
    assert!(conc.recommendation.to_lowercase().contains("enumeration"));

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "GREEN",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Fail);
    assert_eq!(reduced.exit_code, 1);
}

#[test]
fn test_case4_business_logic_revert_after_a_not_footprint_race() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xdd; 32], concurrency_extra_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "claim_once", vec![]);
    let hf_b = call_fn(&c, "claim_once", vec![]);
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_eq!(conc.verdict, "BUSINESS_LOGIC_REVERT_AFTER_A", "summary: {} trap: {:?}", conc.summary, conc.trap_message);
    assert_eq!(conc.tx_b_enforcing_on_s0, "SUCCESS");
    assert!(conc.newly_required_keys.is_empty());

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "GREEN",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Fail);
    assert_eq!(reduced.exit_code, 1);
}

#[test]
fn test_case5_missing_evidence_during_replay_is_inconclusive() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xee; 32], footprint_race_wasm());
    // Allow A and B recording on S0, then fail subsequent snapshot retrieval during control/S1.
    mem.fail_after_gets = Some(12);
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "grant_role_racy", role_args("WLISTED", &a));
    let hf_b = call_fn(&c, "grant_role_racy", role_args("WLISTED", &b));
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_ne!(conc.verdict, "FOOTPRINT_INVALIDATION_RACE");
    assert_ne!(conc.verdict, "CONCURRENCY_SAFE");
    assert!(matches!(
        conc.verdict.as_str(),
        "ERROR" | "TX_A_FAILED_ON_S0" | "TX_B_FAILED_ON_S0" | "CONTROL_FAILED"
    ), "got {}", conc.verdict);

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "GREEN",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Inconclusive);
    assert_eq!(reduced.exit_code, 2);
}

#[test]
fn test_case6_invalid_args_b_regression_is_inconclusive_exit_2() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0x12; 32], footprint_race_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "grant_role_racy", role_args("WLISTED", &a));
    // Reproduced regression: --args-b '[]'
    let hf_b = call_fn(&c, "grant_role_racy", vec![]);
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, false, None);

    assert_eq!(conc.verdict, "INVALID_INPUT_B", "summary: {}", conc.summary);
    assert!(conc.summary.contains("--args-b") || conc.summary.contains("Caller B"));

    let reduced = reduce_verdict(
        vec!["host_execution".into(), "limits".into(), "concurrency".into()],
        vec!["host_execution".into(), "limits".into()],
        vec![],
        &ok_inv(),
        &[],
        Some(&conc),
        "GREEN",
        None,
        vec![],
        vec![],
    );
    assert_eq!(reduced.overall_verdict, OverallVerdict::Inconclusive);
    assert_eq!(reduced.exit_code, 2);
}

#[test]
fn test_case7_reversed_ordering_both_orders_labeled() {
    let cfg = default_config();
    let li = default_ledger_info(&cfg);
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0x34; 32], footprint_race_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);

    let hf_a = call_fn(&c, "grant_role_racy", role_args("WLISTED", &a));
    let hf_b = call_fn(&c, "grant_role_racy", role_args("WLISTED", &b));
    let conc = run_concurrency_check_with_options(&cfg, li, snap, &hf_a, &a, &hf_b, &b, true, None);

    assert_eq!(conc.verdict, "FOOTPRINT_INVALIDATION_RACE");
    assert_eq!(conc.tested_order, "A -> B and B -> A");
    assert_eq!(conc.order_traces.len(), 2);
    for (trace, order) in conc.order_traces.iter().zip(["A -> B", "B -> A"]) {
        assert_eq!(trace.tested_order, order);
        assert_eq!(trace.verdict, "FOOTPRINT_INVALIDATION_RACE");
        assert_eq!(trace.tx_b_on_s1, "TRAPPED");
        let recovery = trace.recovery.as_ref().expect("fresh enforcing replay");
        assert_eq!(recovery.status, "SUCCESS");
        assert_eq!(recovery.indexed_slots, Some([0,1]));
        assert!(!trace.newly_required_keys.is_empty());
        assert_eq!(trace.untested_scope, conc.untested_scope);
        assert!(trace.order_traces.is_empty());
    }
    assert!(!conc.untested_scope.iter().any(|s| s.contains("Reverse order")));
    assert!(conc.summary.contains("A -> B:") && conc.summary.contains("B -> A:"));
}

#[test]
fn test_case8_change_only_the_role_to_remove_the_race() {
    let cfg = default_config();
    let mut mem = MemorySnapshotSource::new();
    let a = make_account(1);
    let b = make_account(2);
    insert_account(&mut mem, &a);
    insert_account(&mut mem, &b);
    let c = install_contract(&mut mem, [0xfc; 32], footprint_race_wasm());
    let snap: Rc<dyn SnapshotSource> = Rc::new(mem);
    let first = call_fn(&c, "grant_role_racy", role_args("WLISTED", &a));

    // Same WASM and method. Only the second caller's role changes.
    for (role, expected) in [
        ("WLISTED", "FOOTPRINT_INVALIDATION_RACE"),
        ("AUDITOR", "CONCURRENCY_SAFE"),
    ] {
        let second = call_fn(&c, "grant_role_racy", role_args(role, &b));
        let result = run_concurrency_check_with_options(
            &cfg, default_ledger_info(&cfg), snap.clone(), &first, &a, &second, &b, true, None,
        );
        assert_eq!(result.verdict, expected);
        assert_eq!(result.order_traces.len(), 2);
        for trace in result.order_traces {
            assert_eq!(trace.tx_b_enforcing_on_s0, "SUCCESS");
            assert_eq!(trace.verdict, expected);
            assert_eq!(trace.newly_required_keys.is_empty(), role == "AUDITOR");
            assert_eq!(trace.shared_write_keys.is_empty(), role == "AUDITOR");
        }
    }
}

include!("support/oz_replay.rs");
