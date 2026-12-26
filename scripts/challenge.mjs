import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
const proof = JSON.parse(
  readFileSync(new URL("../proofs/phase1-testnet.json", import.meta.url)),
);
const cases = JSON.parse(
  readFileSync(
    process.argv[2] ?? new URL("./challenges.json", import.meta.url),
  ),
);
const { callerA, callerB } = proof.accounts;
const args = (role, value) =>
  JSON.stringify([
    { type: "symbol", value: role },
    { type: "address", value },
  ]);
const types = {
  SAFE: "CONCURRENCY_SAFE",
  CONTENTION: "WRITE_HOTSPOT_CONTENTION",
  RACE: "FOOTPRINT_INVALIDATION_RACE",
};
let misses = 0,
  unknown = 0;
assert.ok(Array.isArray(cases) && cases.length > 0 && cases.length <= 30);
for (const c of cases) {
  const event = "count" in c;
  const a = [
    "check",
    "--network",
    "testnet",
    "--json",
    "--source",
    callerA,
    "--contract",
    proof.contracts[event ? "limitBreaker" : "footprintRace"].contractId,
  ];
  if (event) {
    assert.ok(
      Number.isInteger(c.count) &&
        c.count > 0 &&
        c.count <= 32 &&
        Number.isInteger(c.payload) &&
        c.payload >= 0 &&
        c.payload <= 2200,
    );
    assert.ok(
      ["PASS", "FAIL"].includes(c.expectedVerdict) &&
        Number.isInteger(c.expectedBytes),
    );
    a.push(
      "--fn",
      "emit_events",
      "--args",
      JSON.stringify(
        [c.count, c.payload].map((value) => ({ type: "u32", value })),
      ),
    );
  } else {
    assert.ok(
      ["grant_role_safe", "grant_role_racy"].includes(c.method) &&
        Object.hasOwn(types, c.expectedVerdict) &&
        typeof c.sameRecipient === "boolean",
    );
    for (const role of [c.roleA, c.roleB])
      assert.ok(typeof role === "string" && /^[A-Z0-9_]{1,8}$/.test(role));
    a.push(
      "--fn",
      c.method,
      "--args",
      args(c.roleA, callerA),
      "--source-b",
      callerB,
      "--concurrency",
      "--reverse-order",
      "--args-b",
      args(c.roleB, c.sameRecipient ? callerA : callerB),
    );
  }
  const proc = spawnSync(
    fileURLToPath(new URL("../target/release/redline", import.meta.url)),
    a,
    { encoding: "utf8", timeout: 45000 },
  );
  const expected = c.expectedVerdict;
  let r;
  try {
    r = JSON.parse(proc.stdout);
  } catch {}
  const fail = expected === "RACE" || expected === "FAIL";
  const unavailable =
    !r ||
    proc.status === 2 ||
    r.completeness?.status !== "COMPLETE" ||
    r.protocol_version !== 30;
  const matches =
    !unavailable &&
    proc.status === (fail ? 1 : 0) &&
    r.overall_verdict === (fail ? "FAIL" : "PASS") &&
    (event
      ? r.events_size_bytes === c.expectedBytes &&
        r.caps.tx_max_contract_events_size_bytes === 16384
      : r.concurrency?.order_traces?.length === 2 &&
        ["A -> B", "B -> A"].every((order) =>
          r.concurrency.order_traces.some(
            (t) =>
              t.tested_order === order &&
              t.verdict === types[expected] &&
              t.tx_b_enforcing_on_s0 === "SUCCESS" &&
              t.tx_b_on_s1 === (fail ? "TRAPPED" : "SUCCESS"),
          ),
        ));
  if (unavailable) unknown++;
  else if (!matches) misses++;
  console.log(
    JSON.stringify({
      case: c,
      ledger: r?.latest_ledger,
      bytes: r?.events_size_bytes,
      verdict: r?.overall_verdict,
      orders: r?.concurrency?.order_traces?.map((t) => t.verdict),
      result: unavailable ? "INCONCLUSIVE" : matches ? "MATCH" : "MISS",
    }),
  );
}
console.error({ total: cases.length, misses, unknown });
process.exitCode = misses ? 1 : unknown ? 2 : 0;
