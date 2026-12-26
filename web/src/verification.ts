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
export function compare(c: (typeof cases)[number], r: RedlineReport): Outcome {
  const unavailable = (observation: string): Outcome => ({
    status: "Unavailable",
    observation,
    report: r,
  });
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
    const verdict = fail ? "FOOTPRINT_INVALIDATION_RACE" : "CONCURRENCY_SAFE";
    match =
      match &&
      r.concurrency?.verdict === verdict &&
      traces.every(
        (t) =>
          t.verdict === verdict &&
          (fail
            ? t.tx_b_on_s1 === "TRAPPED" &&
              t.newly_required_keys.some((k) => k.includes("RoleAccount"))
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
