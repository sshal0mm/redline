import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const BIN = path.join(ROOT, "target/release/redline");
const RPC = "https://soroban-testnet.stellar.org";
const OFFLINE = process.argv.includes("--offline");

// Only the 6 transactions actually persisted on Testnet ledgers.
// Note: write_blob (7cd78129...) and write_many (3e88f9b5...) were pre-inclusion
// SEND_ERROR rejections (txSorobanInvalid, -17) and have NO persisted ledger transaction.
const PERSISTED_TX_CHECKS = [
  {
    label: "emit_events (18x1024) — stellar-rpc#964",
    hash: "fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86",
    expectStatus: "FAILED",
    expectSubstring: "total events size exceeds network config maximum",
  },
  {
    label: "emit_safe baseline",
    hash: "b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 racy Tx A",
    hash: "4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 racy Tx B (footprint trap)",
    hash: "b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d",
    expectStatus: "FAILED",
    expectSubstring: "trying to access contract data key outside of the footprint",
  },
  {
    label: "OZ#752 safe Tx A",
    hash: "d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 safe Tx B",
    hash: "2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
];

const LIVE_CLI_CHECKS = [
  {
    label: "emit_events(18,1024) -> exit 1, FAIL, mismatch",
    args: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_events",
      "--args", '[{"type":"u32","value":18},{"type":"u32","value":1024}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
    expectCode: 1,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "FAIL" &&
      j.rpc_sim?.verdict === "GREEN" &&
      j.rpc_comparison?.observed_mismatch === true &&
      j.false_green === true &&
      j.caps?.tx_max_contract_events_size_bytes === 16384 &&
      j.events_size_bytes === 19944 &&
      j.exit_code === 1,
  },
  {
    label: "emit_events(15,1024) -> exit 1, FAIL (16620 / 16384 B)",
    args: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_events",
      "--args", '[{"type":"u32","value":15},{"type":"u32","value":1024}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
    expectCode: 1,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "FAIL" &&
      j.caps?.tx_max_contract_events_size_bytes === 16384 &&
      j.events_size_bytes === 16620,
  },
  {
    label: "emit_events(14,1024) -> exit 0, PASS (15512 / 16384 B)",
    args: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_events",
      "--args", '[{"type":"u32","value":14},{"type":"u32","value":1024}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
    expectCode: 0,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "PASS" &&
      j.events_size_bytes === 15512,
  },
  {
    label: "emit_safe() -> exit 0, PASS",
    args: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_safe",
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
    expectCode: 0,
    check: (j) => j.schema_version === "2.0.0" && j.overall_verdict === "PASS" && j.exit_code === 0,
  },
  {
    label: "grant_role_racy valid pair -> exit 1, FOOTPRINT_INVALIDATION_RACE",
    args: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_racy",
      "--args", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}]',
      "--source-b", "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG",
      "--json",
    ],
    expectCode: 1,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "FAIL" &&
      j.concurrency?.verdict === "FOOTPRINT_INVALIDATION_RACE" &&
      j.concurrency?.tx_b_enforcing_on_s0 === "SUCCESS",
  },
  {
    label: "grant_role_safe valid pair -> exit 0, CONCURRENCY_SAFE",
    args: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_safe",
      "--args", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}]',
      "--source-b", "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG",
      "--json",
    ],
    expectCode: 0,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "PASS" &&
      j.concurrency?.verdict === "CONCURRENCY_SAFE",
  },
  {
    label: "grant_role_racy --concurrency --args-b '[]' -> exit 2, INCONCLUSIVE (regression)",
    args: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_racy",
      "--args", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", "[]",
      "--json",
    ],
    expectCode: 2,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "INCONCLUSIVE" &&
      j.exit_code === 2 &&
      j.concurrency?.verdict === "INVALID_INPUT_B",
  },
];

async function rpcGetTx(hash) {
  const resp = await fetch(RPC, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "getTransaction", params: { hash } }),
  });
  if (!resp.ok) {
    throw new Error(`HTTP ${resp.status} from ${RPC}`);
  }
  const json = await resp.json();
  return json.result;
}

function metaContainsAscii(resultMetaXdrB64, needle) {
  if (!resultMetaXdrB64) return false;
  const text = Buffer.from(resultMetaXdrB64, "base64").toString("latin1");
  return text.includes(needle);
}

function runCliExpect(label, args, expectCode, checkFn, useStderrOnError = false) {
  let code = 0;
  let stdout = "";
  let stderr = "";
  try {
    stdout = execFileSync(BIN, args, { encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
  } catch (err) {
    code = err.status ?? -1;
    stdout = err.stdout || "";
    stderr = err.stderr || "";
  }
  if (code !== expectCode) {
    console.log(`  FAIL: ${label} — expected exit ${expectCode}, got ${code}`);
    return false;
  }
  const raw = (useStderrOnError ? stderr : stdout) || stdout || stderr;
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch {
    console.log(`  FAIL: ${label} — output was not valid JSON`);
    return false;
  }
  if (!checkFn(parsed)) {
    console.log(`  FAIL: ${label} — JSON predicate failed`);
    return false;
  }
  console.log(`  PASS: ${label} (exit=${code})`);
  return true;
}

function verifyArchivedEvidence() {
  let ok = true;
  const p1Path = path.join(ROOT, "proofs/phase1-testnet.json");
  const p2Path = path.join(ROOT, "proofs/phase2-external.json");
  const p1 = JSON.parse(fs.readFileSync(p1Path, "utf8"));
  const p2 = JSON.parse(fs.readFileSync(p2Path, "utf8"));

  if (p1.contracts?.limitBreaker?.contractId !== "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM") {
    console.log("  FAIL: phase1 limitBreaker contractId mismatch");
    ok = false;
  }
  const sendErrs = (p1.limitProbes || []).filter((p) => p.testnetStatus === "SEND_ERROR");
  for (const se of sendErrs) {
    if (se.ledger != null) {
      console.log(`  FAIL: ${se.name} SEND_ERROR unexpectedly has ledger ${se.ledger}`);
      ok = false;
    } else {
      console.log(`  PASS: archived ${se.name} confirmed pre-inclusion SEND_ERROR (no ledger tx)`);
    }
  }
  if (!Array.isArray(p2.externalChecks || p2.results || []) && typeof p2 !== "object") {
    console.log("  FAIL: phase2-external.json malformed");
    ok = false;
  } else {
    console.log("  PASS: archived proofs/phase1-testnet.json and proofs/phase2-external.json readable");
  }
  return ok;
}

let failures = 0;
let unavailable = 0;

if (OFFLINE) {
  console.log("=== Offline Mode: Archived Evidence + Local Tests + CLI Exit-2 Check ===");
  if (!verifyArchivedEvidence()) failures++;
  if (
    !runCliExpect(
      "CLI malformed --args JSON -> exit 2, INCONCLUSIVE",
      ["check", "--network", "testnet", "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM", "--fn", "emit_safe", "--args", "{bad-json", "--json"],
      2,
      (j) => j.overall_verdict === "INCONCLUSIVE" && j.exit_code === 2,
      true
    )
  ) {
    failures++;
  }
  try {
    execFileSync("cargo", ["test", "--workspace", "--locked"], { cwd: ROOT, stdio: "inherit" });
    console.log("  PASS: cargo test --workspace --locked");
  } catch {
    console.log("  FAIL: cargo test --workspace --locked");
    failures++;
  }
  console.log(`\nOffline verification complete: ${failures === 0 ? "ALL CHECKS PASSED" : `${failures} FAILED`}`);
  process.exit(failures ? 1 : unavailable ? 2 : 0);
}

console.log("=== Part 1: Live Stellar Testnet Receipt Lookup (zero keys, read-only) ===");
console.log("  NOTE: write_blob(300,32) and write_many(205,32) were pre-inclusion SEND_ERROR rejections (txSorobanInvalid, -17) with NO persisted ledger transaction.");
for (const tc of PERSISTED_TX_CHECKS) {
  try {
    const r = await rpcGetTx(tc.hash);
    if (!r || r.status === "NOT_FOUND") {
      console.log(`  UNAVAILABLE: ${tc.label} (${tc.hash}) — not returned by RPC (retention window expired or network reset)`);
      unavailable++;
      continue;
    }
    if (r.status !== tc.expectStatus) {
      console.log(`  FAIL: ${tc.label} — expected status ${tc.expectStatus}, got ${r.status}`);
      failures++;
      continue;
    }
    if (tc.expectSubstring && !metaContainsAscii(r.resultMetaXdr, tc.expectSubstring)) {
      console.log(`  FAIL: ${tc.label} — diagnostic substring not found: ${tc.expectSubstring}`);
      failures++;
      continue;
    }
    console.log(`  PASS: ${tc.label} (status=${r.status}, ledger=${r.ledger})`);
  } catch (err) {
    console.log(`  UNAVAILABLE: ${tc.label} — RPC lookup error: ${err.message}`);
    unavailable++;
  }
}

console.log("\n=== Part 2: Redline CLI Exit-Code & Schema v2.0.0 Verification ===");
for (const cc of LIVE_CLI_CHECKS) {
  if (!runCliExpect(cc.label, cc.args, cc.expectCode, cc.check)) {
    failures++;
  }
}
if (
  !runCliExpect(
    "Malformed --args JSON -> exit 2, INCONCLUSIVE",
    ["check", "--network", "testnet", "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM", "--fn", "emit_safe", "--args", "{bad-json", "--json"],
    2,
    (j) => j.overall_verdict === "INCONCLUSIVE" && j.exit_code === 2,
    true
  )
) {
  failures++;
}

console.log(
  `\nVerification complete: ${failures} failed, ${unavailable} unavailable`
);
process.exit(failures ? 1 : unavailable ? 2 : 0);
