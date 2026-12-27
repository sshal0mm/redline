import { verifiedRecovery } from "./verify-recovery.mjs";
import { PERSISTED_TX_CHECKS } from "./receipts.mjs";
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const BIN = path.join(ROOT, "target/release/redline");
const RPC = "https://soroban-testnet.stellar.org";
const OFFLINE = process.argv.includes("--offline");

function bothOrders(report, verdict) {
  const traces = report.concurrency?.order_traces;
  return traces?.length === 2 && ["A -> B", "B -> A"].every(order =>
    traces.some(t => t.tested_order === order && t.verdict === verdict &&
      t.tx_b_enforcing_on_s0 === "SUCCESS" &&
      (verdict === "CONCURRENCY_SAFE"
        ? t.tx_b_on_s1 === "SUCCESS" && t.newly_required_keys.length === 0
        : t.tx_b_on_s1 === "TRAPPED" && verifiedRecovery(t, report.target.split("::")[0])))
  );
}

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
    label: "grant_role_racy both orders -> exit 1, FOOTPRINT_INVALIDATION_RACE",
    args: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_racy",
      "--args", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}]',
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}]',
      "--source-b", "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG",
      "--reverse-order", "--json",
    ],
    expectCode: 1,
    check: (j) =>
      j.schema_version === "2.0.0" &&
      j.overall_verdict === "FAIL" &&
      j.concurrency?.verdict === "FOOTPRINT_INVALIDATION_RACE" &&
      bothOrders(j, "FOOTPRINT_INVALIDATION_RACE"),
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

// Negative control: same contract, method and accounts, different role for B.
const pair = LIVE_CLI_CHECKS.find(c => c.args.includes("--reverse-order"));
const controlArgs = [...pair.args];
const bIndex = controlArgs.indexOf("--args-b") + 1;
const bArgs = JSON.parse(controlArgs[bIndex]);
bArgs[0].value = "AUDITOR";
controlArgs[bIndex] = JSON.stringify(bArgs);
LIVE_CLI_CHECKS.push({
  label: "grant_role_racy different roles, both orders -> exit 0, CONCURRENCY_SAFE",
  args: controlArgs,
  expectCode: 0,
  check: j => j.overall_verdict === "PASS" && bothOrders(j, "CONCURRENCY_SAFE"),
});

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
  try {
    execFileSync(process.execPath, ["scripts/check-evidence.mjs"], { cwd: ROOT, stdio: "inherit" });
    return true;
  } catch {
    return false;
  }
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
