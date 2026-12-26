// Offline consistency check. Only verify-judge's live RPC path can confirm inclusion.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { PERSISTED_TX_CHECKS as receipts } from "./receipts.mjs";

const read = (path) =>
  JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));
const saved = {
  proof: read("../proofs/phase1-testnet.json"),
  external: read("../proofs/phase2-external.json"),
  ui: read("../web/src/data/snapshots.json"),
};

function check({ proof, external, ui }) {
  assert.equal(proof.networkPassphrase, "Test SDF Network ; September 2015");
  assert.equal(proof.versionInfo.protocolVersion, 30);
  assert.equal(
    proof.contracts.limitBreaker.contractId,
    "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
  );
  assert.equal(
    proof.contracts.footprintRace.contractId,
    "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
  );
  for (const [name, id] of Object.entries(ui.proofContracts))
    assert.equal(id, proof.contracts[name].contractId);
  const example = (id) => {
    const matches = ui.presets.filter((p) => p.id === id);
    assert.equal(matches.length, 1, id);
    return matches[0];
  };
  const probe = (name) => {
    const matches = proof.limitProbes.filter((p) => p.name === name);
    assert.equal(matches.length, 1, name);
    return matches[0];
  };
  for (const [name, id] of [
    ["key_size_over_cap", "key_size_1734"],
    ["write_entries_over_cap", "write_entries_1734"],
  ]) {
    const p = probe(name),
      card = example(id);
    assert.equal(p.testnetStatus, "SEND_ERROR");
    assert.ok(
      p.ledger == null &&
        card.verifiedLedger == null &&
        card.verifiedTx == null,
    );
    assert.equal(card.persistedOnLedger, false);
    assert.equal(card.verifiedOutcome, "SEND_ERROR");
  }
  const breach = probe("events_size_over_cap"),
    baseline = probe("safe_baseline");
  const events = example("events_overflow_1734"),
    safe = example("safe_baseline");
  const racy = example("oz_752_racy"),
    disjoint = example("oz_752_safe");
  const race = proof.footprintRace;
  const pairs = [
    [breach, events],
    [baseline, safe],
    [race.racy.txA, racy, true],
    [race.racy.txB, racy],
    [race.safe.txA, disjoint, true],
    [race.safe.txB, disjoint],
  ];
  assert.equal(new Set(pairs.map(([tx]) => tx.txHash)).size, 6);
  for (const [i, [tx, card, first]] of pairs.entries()) {
    const expected = receipts[i];
    assert.equal(tx.txHash, expected.hash, expected.label);
    assert.equal(i < 2 ? tx.testnetStatus : tx.status, expected.expectStatus);
    assert.ok(Number.isSafeInteger(tx.ledger) && tx.ledger > 0);
    assert.equal(card.persistedOnLedger, true);
    assert.equal(card.report.network, "testnet");
    assert.equal(card.report.rpc_sim.verdict, "GREEN");
    assert.equal(first ? card.verifiedTxA : card.verifiedTx, tx.txHash);
    assert.equal(first ? card.verifiedLedgerA : card.verifiedLedger, tx.ledger);
    if (!first) {
      assert.equal(card.verifiedOutcome, expected.expectStatus);
      assert.equal(
        card.report.overall_verdict,
        expected.expectStatus === "FAILED" ? "FAIL" : "PASS",
      );
    }
  }
  assert.equal(breach.rpcStatus, "GREEN");
  assert.equal(breach.resultDump.feeCharged, "2382");
  assert.equal(breach.liveCap, 16384);
  assert.equal(
    events.report.caps.tx_max_contract_events_size_bytes,
    breach.liveCap,
  );
  assert.equal(events.report.events_size_bytes, 19944);
  assert.equal(racy.report.concurrency.verdict, "FOOTPRINT_INVALIDATION_RACE");
  assert.equal(disjoint.report.concurrency.verdict, "CONCURRENCY_SAFE");
  for (const [key, id, network] of [
    ["blend_v2_testnet_get_config", "ext_blend_testnet", "testnet"],
    ["reflector_testnet_assets", "ext_reflector_testnet", "testnet"],
    ["reflector_mainnet_assets", "ext_reflector_mainnet", "mainnet"],
  ]) {
    const record = external[key],
      card = example(id);
    assert.equal(record.network, network);
    assert.equal(card.report.network, network);
    assert.equal(record.target, card.report.target);
    assert.equal(record.redline_verdict, "PASS");
    assert.equal(card.persistedOnLedger, false);
  }
}

check(saved);
console.log(
  "Archive and UI agree on six Testnet receipts, two pre-inclusion rejections and three external read-only examples.",
);
console.log(
  "Events: RPC passed, 19,944 / 16,384 bytes, transaction failed. Safe baseline succeeded.",
);
console.log(
  "Grants: second indexed grant failed. Both membership-only grants succeeded (no indexed enumeration).",
);
const mutations = [
  [
    "wrong network",
    (x) =>
      (x.proof.networkPassphrase =
        "Public Global Stellar Network ; September 2015"),
  ],
  [
    "missing baseline",
    (x) =>
      (x.proof.limitProbes = x.proof.limitProbes.filter(
        (p) => p.name !== "safe_baseline",
      )),
  ],
  [
    "duplicate receipt",
    (x) =>
      (x.proof.footprintRace.safe.txB.txHash =
        x.proof.footprintRace.safe.txA.txHash),
  ],
  ["wrong result", (x) => (x.proof.footprintRace.racy.txB.status = "SUCCESS")],
  [
    "wrong fee",
    (x) =>
      (x.proof.limitProbes.find(
        (p) => p.name === "events_size_over_cap",
      ).resultDump.feeCharged = "0"),
  ],
  [
    "invented ledger",
    (x) =>
      (x.proof.limitProbes.find((p) => p.name === "key_size_over_cap").ledger =
        1),
  ],
  [
    "wrong UI size",
    (x) =>
      (x.ui.presets.find(
        (p) => p.id === "events_overflow_1734",
      ).report.events_size_bytes = 1),
  ],
  [
    "wrong external network",
    (x) => (x.external.reflector_mainnet_assets.network = "testnet"),
  ],
];
for (const [name, mutate] of mutations) {
  const copy = structuredClone(saved);
  mutate(copy);
  assert.throws(() => check(copy), assert.AssertionError, name);
}
console.log(
  `Rejected ${mutations.length} deliberately altered copies. Offline consistency only. No RPC calls or submissions.`,
);
