import { proofContracts } from "./data/snapshots.json";
import type { RedlineReport } from "./types";

const source = "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO";
const source_b = "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG";
const grant = (role: string, account: string) => [
  { type: "symbol", value: role },
  { type: "address", value: account },
];
const pairs = [
  ["Same role", "grant_role_racy", "WLISTED", "Race"],
  ["Different roles", "grant_role_racy", "AUDITOR", "No race"],
  ["Separate membership keys", "grant_role_safe", "WLISTED", "No race"],
] as const;
export const cases = [
  ...[18, 15, 14, 9].map((count) => ({
    name: count + " events",
    expected:
      count > 14 ? "Over cap" : count === 14 ? "Near cap" : "Within cap",
    bytes: count * 1108,
    request: {
      network: "testnet",
      source,
      contract: proofContracts.limitBreaker,
      function: "emit_events",
      args: [count, 1024].map((value) => ({ type: "u32", value })),
      concurrency: false,
    },
  })),
  ...pairs.map(([name, method, role, expected]) => ({
    name,
    expected,
    bytes: null,
    request: {
      network: "testnet",
      source,
      source_b,
      contract: proofContracts.footprintRace,
      function: method,
      args: grant("WLISTED", source),
      args_b: grant(role, source_b),
      concurrency: true,
      check_reverse_order: true,
    },
  })),
];
export type Outcome = {
  status: "Matched" | "Changed" | "Unavailable";
  observation: string;
  report?: RedlineReport;
};
// Mirror engine.rs compute_input_digest for the seven fixed public fixtures.
// This checks request correlation, not server authenticity.
async function expectedInput(c: (typeof cases)[number], endpoint: string) {
  const q = c.request;
  const pair = "args_b" in q ? q : undefined;
  const fields = [
    q.network,
    endpoint,
    "",
    q.contract,
    q.function,
    JSON.stringify(q.args),
    q.source,
    pair ? "1" : "0",
    pair ? JSON.stringify(pair.args_b) : "",
    pair?.source_b ?? "",
    pair?.check_reverse_order ? "1" : "0",
    "0",
  ];
  const bytes: number[] = [];
  for (const value of fields) {
    const field = new TextEncoder().encode(value);
    const length = new Uint8Array(8);
    new DataView(length.buffer).setBigUint64(0, BigInt(field.length));
    bytes.push(...length, ...field);
  }
  const digest = await crypto.subtle.digest("SHA-256", new Uint8Array(bytes));
  return Array.from(new Uint8Array(digest), (x) =>
    x.toString(16).padStart(2, "0"),
  ).join("");
}

export async function compare(
  c: (typeof cases)[number],
  r: RedlineReport,
  responseTime = Date.now(),
): Promise<Outcome> {
  const unavailable = (observation: string): Outcome => ({
    status: "Unavailable",
    observation,
    report: r,
  });
  const changed = (observation: string): Outcome => ({
    status: "Changed",
    observation,
    report: r,
  });
  const p = r.provenance;
  if (!p?.input_digest || !p.rpc_endpoint || !crypto.subtle)
    return unavailable("Cannot verify inputs");
  if (p.input_digest !== (await expectedInput(c, p.rpc_endpoint)))
    return unavailable("Response for different inputs");
  const time = Date.parse(p.analyzed_at_utc);
  if (
    !Number.isFinite(time) ||
    !Number.isFinite(responseTime) ||
    Math.abs(responseTime - time) > 300000
  )
    return unavailable("Stale or undated response");
  if (
    p.network !== r.network ||
    p.protocol_version !== r.protocol_version ||
    p.latest_ledger !== r.latest_ledger
  )
    return unavailable("Inconsistent provenance");
  const required = ["rpc_comparison", "host_execution", "limits"];
  if (c.bytes === null) required.push("concurrency");
  if (
    r.network !== "testnet" ||
    r.target !== c.request.contract + "::" + c.request.function ||
    !(r.latest_ledger > 0) ||
    r.completeness.status !== "COMPLETE" ||
    !required.every((k) => r.completeness.checks_completed.includes(k)) ||
    !["PASS", "FAIL"].includes(r.overall_verdict) ||
    r.invocation.status !== "SUCCEEDED" ||
    r.rpc_sim.verdict === "SKIPPED"
  )
    return unavailable("Incomplete check");
  const fail = c.expected === "Over cap" || c.expected === "Race";
  let match =
    r.protocol_version === 30 &&
    r.rpc_sim.verdict === "GREEN" &&
    r.overall_verdict === (fail ? "FAIL" : "PASS") &&
    r.exit_code === (fail ? 1 : 0);
  let observation;
  if (c.bytes !== null) {
    const key = "tx_max_contract_events_size_bytes";
    const limit = r.limits.find((l) => l.config_key === key);
    if (!limit || !["PASS", "FAIL"].includes(limit.status))
      return unavailable("Missing event measurement");
    const near = r.warnings.some((w) => w.code === "LIMIT_HEADROOM_LOW:" + key);
    match =
      match &&
      limit.limit === 16384 &&
      r.caps.tx_max_contract_events_size_bytes === limit.limit &&
      limit.measured === c.bytes &&
      r.events_size_bytes === c.bytes &&
      limit.status === r.overall_verdict &&
      near === (c.expected === "Near cap");
    observation =
      limit.measured.toLocaleString("en-US") +
      " / " +
      limit.limit.toLocaleString("en-US") +
      " B" +
      (near ? " · near cap" : "");
  } else {
    const traces = r.concurrency?.order_traces;
    if (
      traces?.length !== 2 ||
      !["A -> B", "B -> A"].every((order) =>
        traces.some((t) => t.tested_order === order),
      ) ||
      traces.some(
        (t) =>
          [t.tx_a_on_s0, t.tx_b_on_s0, t.tx_b_enforcing_on_s0].some(
            (s) => s !== "SUCCESS",
          ) ||
          !["SUCCESS", "TRAPPED"].includes(t.tx_b_on_s1) ||
          !Array.isArray(t.newly_required_keys),
      )
    )
      return unavailable("Incomplete replay");
    if (
      fail &&
      r.concurrency?.verdict === "CONCURRENCY_SAFE" &&
      traces.every(
        (t) => t.verdict === "CONCURRENCY_SAFE" && t.tx_b_on_s1 === "SUCCESS",
      )
    )
      return changed("Expected race did not reproduce");
    if (!fail) {
      for (const t of traces) {
        if (
          !Array.isArray(t.shared_write_keys) ||
          !Array.isArray(t.shared_read_write_keys)
        )
          return unavailable("Missing overlap evidence");
        if (t.shared_write_keys.length || t.shared_read_write_keys.length)
          return changed("Unexpected overlap");
      }
    }
    if (fail) {
      // Verify the indexed fixture, including its initial slot, in each order.
      // The original state can advance between runs, so do not hardcode an index.
      const prefix = "ContractData(Persistent, " + c.request.contract + ', ["';
      const role = c.request.args[0].value;
      const countKey = prefix + 'RoleCount", "' + role + '"])';
      const slotKey = (i: number) =>
        prefix + 'RoleAccount", "' + role + '", ' + i + "])";
      let initial: number | undefined;
      for (const t of traces) {
        if (
          !Array.isArray(t.shared_write_keys) ||
          t.shared_write_keys.length < 2 ||
          !t.newly_required_keys.length ||
          !t.recovery ||
          t.recovery.status === "UNAVAILABLE"
        )
          return unavailable("Missing grant evidence");
        const slots = t.recovery.indexed_slots;
        if (t.recovery.status === "SUCCESS" && !slots)
          return unavailable("Membership unverified");
        if (
          !slots ||
          slots.length !== 2 ||
          !Number.isSafeInteger(slots[0]) ||
          slots[0] < 0 ||
          slots[1] !== slots[0] + 1 ||
          slots[1] >= 4294967295 ||
          (initial !== undefined && initial !== slots[0]) ||
          t.recovery.status !== "SUCCESS" ||
          t.shared_write_keys.length !== 2 ||
          !t.shared_write_keys.includes(countKey) ||
          !t.shared_write_keys.includes(slotKey(slots[0])) ||
          t.newly_required_keys.length !== 1 ||
          t.newly_required_keys[0] !== "RW: " + slotKey(slots[1])
        )
          return {
            status: "Changed",
            observation: "Grant evidence differs",
            report: r,
          };
        initial = slots[0];
      }
    }
    const verdict = fail ? "FOOTPRINT_INVALIDATION_RACE" : "CONCURRENCY_SAFE";
    match =
      match &&
      r.concurrency?.verdict === verdict &&
      traces.every(
        (t) =>
          t.verdict === verdict &&
          (fail
            ? t.tx_b_on_s1 === "TRAPPED" && t.recovery?.status === "SUCCESS"
            : t.tx_b_on_s1 === "SUCCESS" && !t.newly_required_keys.length),
      );
    observation = traces
      .map(
        (t) =>
          t.tested_order.replace(" -> ", "→") +
          " " +
          (t.tx_b_on_s1 === "SUCCESS" ? "passed" : "trapped"),
      )
      .join(" · ");
  }
  return { status: match ? "Matched" : "Changed", observation, report: r };
}
