import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const BIN = path.join(ROOT, "target/release/redline");
const OUT = path.join(ROOT, "web/src/data/snapshots.json");

function runJson(args, expectExit = 0) {
  let stdout = "";
  let code = 0;
  try {
    stdout = execFileSync(BIN, args, {
      encoding: "utf8",
      maxBuffer: 16 * 1024 * 1024,
    });
  } catch (err) {
    code = err.status ?? -1;
    stdout = err.stdout || "";
    if (code !== expectExit) {
      throw new Error(
        `redline ${args.join(" ")} exited ${code} (expected ${expectExit}): ${err.stderr || err.message}`
      );
    }
  }
  if (code !== expectExit) {
    throw new Error(`redline ${args.join(" ")} exited ${code} (expected ${expectExit})`);
  }
  return JSON.parse(stdout);
}

const VERIFIED_AT = "2026-12-26T00:08:35Z";

const PRESETS = [
  {
    id: "events_overflow_1734",
    group: "Limit mismatches",
    shortLabel: "Events cap (#964)",
    title: "Contract events overflow",
    subtitle: "emit_events(18, 1024) on limit_breaker",
    issueUrl: "https://github.com/stellar/stellar-rpc/issues/964",
    issueLabel: "stellar-rpc#964",
    verifiedTx: "fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86",
    verifiedLedger: 6444005,
    persistedOnLedger: true,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "FAILED",
    verifiedCode: "invokeHostFunctionResourceLimitExceeded",
    verifiedDetail: "total events size exceeds network config maximum (Core halted at event 15: 16,620 > 16,384 B; fee 2,382 stroops)",
    expectExit: 1,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_events",
      "--args", JSON.stringify([{ type: "u32", value: 18 }, { type: "u32", value: 1024 }]),
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
  },
  {
    id: "key_size_1734",
    group: "Limit mismatches",
    shortLabel: "Key size (#1734)",
    title: "Contract data key overflow",
    subtitle: "write_blob(300, 32) on limit_breaker",
    issueUrl: "https://github.com/stellar/rs-soroban-env/issues/1734",
    issueLabel: "rs-soroban-env#1734",
    verifiedTx: null,
    verifiedLedger: null,
    persistedOnLedger: false,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "SEND_ERROR",
    verifiedCode: "txSorobanInvalid",
    verifiedDetail: "sendTransaction returned txSorobanInvalid (code -17) for hash 7cd78129... after RPC returned GREEN",
    expectExit: 1,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "write_blob",
      "--args", JSON.stringify([{ type: "u32", value: 300 }, { type: "u32", value: 32 }]),
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
  },
  {
    id: "write_entries_1734",
    group: "Limit mismatches",
    shortLabel: "Write entries (#1734)",
    title: "Write entry count overflow",
    subtitle: "write_many(205, 32) on limit_breaker",
    issueUrl: "https://github.com/stellar/rs-soroban-env/issues/1734",
    issueLabel: "rs-soroban-env#1734",
    verifiedTx: null,
    verifiedLedger: null,
    persistedOnLedger: false,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "SEND_ERROR",
    verifiedCode: "txSorobanInvalid",
    verifiedDetail: "sendTransaction returned txSorobanInvalid (code -17, 205 write entries > 200 cap) for hash 3e88f9b5... after RPC returned GREEN",
    expectExit: 1,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "write_many",
      "--args", JSON.stringify([{ type: "u32", value: 205 }, { type: "u32", value: 32 }]),
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
  },
  {
    id: "safe_baseline",
    group: "Limit mismatches",
    shortLabel: "Safe baseline",
    title: "Safe single-event write",
    subtitle: "emit_safe() on limit_breaker",
    issueUrl: null,
    issueLabel: null,
    verifiedTx: "b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e",
    verifiedLedger: 6444007,
    persistedOnLedger: true,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "SUCCESS",
    verifiedCode: "txSuccess",
    verifiedDetail: "No live Protocol 30 limits breached; separate function emit_safe() settled on Testnet",
    expectExit: 0,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
      "--fn", "emit_safe",
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--json",
    ],
  },
  {
    id: "oz_752_racy",
    group: "Concurrency races",
    shortLabel: "OZ#752 racy counter",
    title: "Counter-key footprint race",
    subtitle: "grant_role_racy on footprint_race (2 callers)",
    issueUrl: "https://github.com/OpenZeppelin/stellar-contracts/issues/752",
    issueLabel: "OpenZeppelin#752",
    verifiedTxA: "4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666",
    verifiedLedgerA: 6444008,
    verifiedTx: "b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d",
    verifiedLedger: 6444009,
    persistedOnLedger: true,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "FAILED",
    verifiedCode: "invokeHostFunctionTrapped",
    verifiedDetail: "trying to access contract data key outside of the footprint: [RoleAccount, WLISTED, 1]",
    expectExit: 1,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_racy",
      "--args", JSON.stringify([
        { type: "symbol", value: "WLISTED" },
        { type: "address", value: "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO" },
      ]),
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", JSON.stringify([
        { type: "symbol", value: "WLISTED" },
        { type: "address", value: "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG" },
      ]),
      "--source-b", "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG",
      "--json",
    ],
  },
  {
    id: "oz_752_safe",
    group: "Concurrency races",
    shortLabel: "OZ#752 disjoint map",
    title: "Disjoint key membership map",
    subtitle: "grant_role_safe on footprint_race (drops indexed enumeration)",
    issueUrl: "https://github.com/OpenZeppelin/stellar-contracts/issues/752",
    issueLabel: "OpenZeppelin#752",
    verifiedTxA: "d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63",
    verifiedLedgerA: 6444010,
    verifiedTx: "2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e",
    verifiedLedger: 6444011,
    persistedOnLedger: true,
    verifiedAt: VERIFIED_AT,
    verifiedOutcome: "SUCCESS",
    verifiedCode: "txSuccess",
    verifiedDetail: "Both concurrent callers settled with disjoint write footprints (membership map drops indexed enumeration)",
    expectExit: 0,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      "--fn", "grant_role_safe",
      "--args", JSON.stringify([
        { type: "symbol", value: "WLISTED" },
        { type: "address", value: "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO" },
      ]),
      "--source", "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
      "--concurrency",
      "--args-b", JSON.stringify([
        { type: "symbol", value: "WLISTED" },
        { type: "address", value: "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG" },
      ]),
      "--source-b", "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG",
      "--json",
    ],
  },
  {
    id: "ext_blend_testnet",
    group: "External contracts",
    shortLabel: "Blend V2 (Testnet)",
    title: "Blend V2 pool config read",
    subtitle: "get_config() on third-party Testnet pool",
    issueUrl: null,
    issueLabel: null,
    verifiedTx: null,
    verifiedLedger: null,
    persistedOnLedger: false,
    verifiedAt: null,
    verifiedOutcome: "READ_ONLY",
    verifiedCode: "no tx submitted",
    verifiedDetail: "Read-only inspection of live external Blend V2 Testnet pool contract",
    expectExit: 0,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF",
      "--fn", "get_config",
      "--json",
    ],
  },
  {
    id: "ext_reflector_testnet",
    group: "External contracts",
    shortLabel: "Reflector (Testnet)",
    title: "Reflector SEP-40 oracle assets",
    subtitle: "assets() on third-party Testnet oracle",
    issueUrl: null,
    issueLabel: null,
    verifiedTx: null,
    verifiedLedger: null,
    persistedOnLedger: false,
    verifiedAt: null,
    verifiedOutcome: "READ_ONLY",
    verifiedCode: "no tx submitted",
    verifiedDetail: "Read-only inspection of live external Reflector oracle on Testnet",
    expectExit: 0,
    cliArgs: [
      "check", "--network", "testnet",
      "--contract", "CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63",
      "--fn", "assets",
      "--json",
    ],
  },
  {
    id: "ext_reflector_mainnet",
    group: "External contracts",
    shortLabel: "Reflector (Mainnet)",
    title: "Reflector SEP-40 oracle assets",
    subtitle: "assets() on live Stellar Mainnet oracle",
    issueUrl: null,
    issueLabel: null,
    verifiedTx: null,
    verifiedLedger: null,
    persistedOnLedger: false,
    verifiedAt: null,
    verifiedOutcome: "READ_ONLY",
    verifiedCode: "no tx submitted",
    verifiedDetail: "Read-only inspection of live external Reflector oracle on Stellar Mainnet",
    expectExit: 0,
    cliArgs: [
      "check", "--network", "mainnet",
      "--contract", "CAFJZQWSED6YAWZU3GWRTOCNPPCGBN32L7QV43XX5LZLFTK6JLN34DLN",
      "--fn", "assets",
      "--json",
    ],
  },
];

const capturedAt = new Date().toISOString();
const testnetCaps = runJson(["caps", "--network", "testnet", "--json"], 0);
const mainnetCaps = runJson(["caps", "--network", "mainnet", "--json"], 0);

const items = [];
for (const p of PRESETS) {
  console.log(`Capturing ${p.id}...`);
  const report = runJson(p.cliArgs, p.expectExit);
  items.push({
    id: p.id,
    group: p.group,
    shortLabel: p.shortLabel,
    title: p.title,
    subtitle: p.subtitle,
    issueUrl: p.issueUrl,
    issueLabel: p.issueLabel,
    verifiedTx: p.verifiedTx,
    verifiedLedger: p.verifiedLedger,
    verifiedTxA: p.verifiedTxA ?? null,
    verifiedLedgerA: p.verifiedLedgerA ?? null,
    persistedOnLedger: p.persistedOnLedger,
    verifiedAt: p.verifiedAt,
    verifiedOutcome: p.verifiedOutcome,
    verifiedCode: p.verifiedCode,
    verifiedDetail: p.verifiedDetail,
    cliCommand: `redline ${p.cliArgs
      .filter((a) => a !== "--json")
      .map((a) => (a.includes("{") || a === "[]" ? `'${a}'` : a))
      .join(" ")}`,
    report,
  });
  console.log(
    `  ok: schema=${report.schema_version} overall=${report.overall_verdict} exit=${report.exit_code} rpc=${report.rpc_sim.verdict} mismatch=${report.rpc_comparison.observed_mismatch} conc=${report.concurrency?.verdict ?? "none"}`
  );
}

fs.mkdirSync(path.dirname(OUT), { recursive: true });
fs.writeFileSync(
  OUT,
  JSON.stringify(
    {
      capturedAt,
      schemaVersion: "2.0.0",
      engine: "soroban-env-host 30.0.1",
      proofContracts: {
        limitBreaker: "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
        footprintRace: "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
      },
      caps: { testnet: testnetCaps, mainnet: mainnetCaps },
      presets: items,
    },
    null,
    2
  )
);
console.log(`Wrote ${items.length} schema v2.0.0 snapshots to ${OUT}`);
