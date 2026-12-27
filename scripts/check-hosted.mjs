import { verifiedRecovery } from "./verify-recovery.mjs";
// Exercise the same hosted API as Custom inspector. Public Testnet fixture inputs only.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const origin = new URL(process.argv[2] ?? "https://redline.sshal0mm.dev");
const proof = JSON.parse(
  readFileSync(new URL("../proofs/phase1-testnet.json", import.meta.url)),
);
const { callerA, callerB } = proof.accounts;
const contract = proof.contracts.footprintRace.contractId;
const args = (role, account) => [
  { type: "symbol", value: role },
  { type: "address", value: account },
];

async function request(path, data) {
  const response = await fetch(new URL(path, origin), {
    redirect: "error",
    signal: AbortSignal.timeout(45000),
    ...(data && {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(data),
    }),
  });
  assert.equal(response.status, 200, path);
  return response.json();
}

const health = await request("/api/health");
assert.equal(health.status, "ok");
assert.equal(health.hosted, true);
assert.equal(health.custom_rpc_allowed, false);
for (const [role, expected, verdict] of [
  ["WLISTED", "FAIL", "FOOTPRINT_INVALIDATION_RACE"],
  ["AUDITOR", "PASS", "CONCURRENCY_SAFE"],
]) {
  const result = await request("/api/analyze", {
    network: "testnet",
    contract,
    function: "grant_role_racy",
    args: args("WLISTED", callerA),
    source: callerA,
    args_b: args(role, callerB),
    source_b: callerB,
    concurrency: true,
    check_reverse_order: true,
  });
  assert.equal(result.overall_verdict, expected);
  const traces = result.concurrency.order_traces;
  assert.deepEqual(
    traces.map((t) => t.tested_order),
    ["A -> B", "B -> A"],
  );
  for (const t of traces) {
    assert.equal(t.verdict, verdict);
    assert.equal(t.tx_b_enforcing_on_s0, "SUCCESS");
    assert.equal(t.tx_b_on_s1, expected === "PASS" ? "SUCCESS" : "TRAPPED");
    assert.equal(t.newly_required_keys.length > 0, expected === "FAIL");
    if (expected === "FAIL") assert.ok(verifiedRecovery(t, contract));
    console.log(
      origin.host,
      "Testnet",
      result.latest_ledger,
      "B role",
      role,
      t.tested_order,
      t.verdict,
    );
  }
}
