export interface RpcSimulationSummary {
  verdict: string;
  error: string | null;
  min_resource_fee: string | null;
  latest_ledger: number | null;
  events_count: number | null;
  soroban_tx_data_b64: string | null;
  raw_tx_size_bytes: number | null;
}

export interface AnalysisCompleteness {
  status: string; // "COMPLETE" | "INCOMPLETE"
  checks_requested: string[];
  checks_completed: string[];
  incomplete_reasons: string[];
}

export interface InvocationOutcome {
  status: string; // "SUCCEEDED" | "REVERTED" | "INVALID_INPUT" | "NOT_EXECUTED"
  input_kind: string; // "raw_signed_envelope" | "raw_unsigned_envelope" | "fee_bump_envelope" | "constructed_estimate"
  return_value: string | null;
  error: string | null;
  scope_notes: string[];
}

export interface Finding {
  code: string;
  category: string;
  severity: string;
  message: string;
  detail: string | null;
}

export interface RpcComparison {
  status: string; // "MISMATCH_RPC_GREEN_REDLINE_FAIL" | "BOTH_PASS" | "BOTH_FAIL" | "SKIPPED" | "UNRESOLVED"
  rpc_verdict: string; // "GREEN" | "ERROR" | "SKIPPED"
  rpc_error: string | null;
  observed_mismatch: boolean;
  summary: string;
}

export interface Provenance {
  schema_version: string;
  network: string;
  network_passphrase: string;
  rpc_endpoint: string;
  rpc_version: string | null;
  protocol_version: number;
  host_version: string;
  xdr_version: string;
  latest_ledger: number;
  state_read_ledger_min: number | null;
  state_read_ledger_max: number | null;
  input_digest: string;
  analyzed_at_utc: string;
}

export interface NetworkCapsSummary {
  latest_ledger: number;
  protocol_version: number;
  contract_max_size_bytes: number;
  tx_max_instructions: number;
  tx_memory_limit: number;
  tx_max_disk_read_entries: number;
  tx_max_disk_read_bytes: number;
  tx_max_write_ledger_entries: number;
  tx_max_write_bytes: number;
  tx_max_contract_events_size_bytes: number;
  tx_max_size_bytes: number;
  contract_data_key_size_bytes: number;
  contract_data_entry_size_bytes: number;
  tx_max_footprint_entries: number;
  min_persistent_entry_ttl: number;
  min_temp_entry_ttl: number;
  max_entry_ttl: number;
}

export interface LimitCheck {
  name: string;
  config_key: string;
  measured: number;
  limit: number;
  overage: number;
  unit: string;
  utilization_pct: number;
  status: string; // "PASS" | "FAIL" | "INCOMPLETE"
  passed: boolean;
  rpc_enforced_historically: boolean;
  detail: string | null;
}

export interface CostCategoryRow {
  cost_type: string;
  iterations: number;
  inputs: number | null;
  cpu: number;
  cpu_pct: number;
  mem: number;
  mem_pct: number;
}

export interface CallFrame {
  depth: number;
  label: string;
  kind: string;
  total_cpu: number;
  self_cpu: number;
  total_mem: number;
  self_mem: number;
  calls: number;
}

export interface ConcurrencyReport {
  recovery?: { status: "SUCCESS" | "TRAPPED" | "UNAVAILABLE"; indexed_slots: [number,number] | null };
  verdict: string;
  tx_a_on_s0: string;
  tx_b_on_s0: string;
  tx_b_enforcing_on_s0: string;
  tx_b_on_s1: string;
  tested_order: string;
  order_traces?: ConcurrencyReport[];
  untested_scope: string[];
  shared_write_keys: string[];
  shared_read_write_keys: string[];
  newly_required_keys: string[];
  missing_footprint_key: string | null;
  trap_message: string | null;
  recommendation: string;
  summary: string;
}

export interface FootprintSummary {
  read_only: string[];
  read_write: string[];
}

export interface RedlineReport {
  schema_version: string;
  overall_verdict: "PASS" | "FAIL" | "INCONCLUSIVE" | string;
  exit_code: number;
  verdict_summary: string;
  completeness: AnalysisCompleteness;
  invocation: InvocationOutcome;
  violations: Finding[];
  warnings: Finding[];
  rpc_comparison: RpcComparison;
  provenance: Provenance;

  network: string;
  rpc_url: string;
  protocol_version: number;
  latest_ledger: number;
  target: string;
  rpc_sim: RpcSimulationSummary;
  redline_verdict: string;
  false_green: boolean;
  return_value: string | null;
  invoke_error: string | null;
  cpu_insns: number;
  mem_bytes: number;
  events_size_bytes: number;
  events_and_return_value_bytes: number;
  return_value_xdr_bytes: number | null;
  footprint: FootprintSummary;
  caps: NetworkCapsSummary;
  limits: LimitCheck[];
  cost_breakdown: CostCategoryRow[];
  flamegraph: CallFrame[];
  concurrency: ConcurrencyReport | null;
  diagnostic_events: string[];
}

export interface PresetItem {
  id: string;
  group: string;
  shortLabel: string;
  title: string;
  subtitle: string;
  issueUrl: string | null;
  issueLabel: string | null;
  verifiedTx: string | null;
  verifiedLedger: number | null;
  verifiedTxA: string | null;
  verifiedLedgerA: number | null;
  persistedOnLedger: boolean;
  verifiedAt: string | null;
  verifiedOutcome: string;
  verifiedCode: string;
  verifiedDetail: string;
  cliCommand: string;
  report: RedlineReport;
}

export interface SnapshotBundle {
  capturedAt: string;
  schemaVersion: string;
  engine: string;
  proofContracts: {
    limitBreaker: string;
    footprintRace: string;
  };
  caps: {
    testnet: NetworkCapsSummary;
    mainnet: NetworkCapsSummary;
  };
  presets: PresetItem[];
}
