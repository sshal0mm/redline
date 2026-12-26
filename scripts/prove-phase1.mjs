import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";
import {
  Address,
  Contract,
  Keypair,
  Networks,
  Operation,
  StrKey,
  TransactionBuilder,
  nativeToScVal,
  rpc,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const RPC_URL = "https://soroban-testnet.stellar.org";
const FRIENDBOT_URL = "https://friendbot.stellar.org";
const NETWORK_PASSPHRASE = Networks.TESTNET;
const BASE_FEE = "100000";

const server = new rpc.Server(RPC_URL, { allowHttp: false });

function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

function toJsonSafe(val) {
  if (typeof val === "bigint") return val.toString();
  if (val instanceof Uint8Array) return Buffer.from(val).toString("hex");
  if (Array.isArray(val)) return val.map(toJsonSafe);
  if (val && typeof val === "object") {
    if (typeof val.toXdrObject === "function" && !(val instanceof Date)) {
      try {
        return toJsonSafe(val.toXdrObject());
      } catch {}
    }
    const out = {};
    for (const [k, v] of Object.entries(val)) {
      out[k] = toJsonSafe(v);
    }
    return out;
  }
  return val;
}

async function fundAccount(kp, label) {
  const pub = kp.publicKey();
  for (let attempt = 1; attempt <= 4; attempt++) {
    const res = await fetch(`${FRIENDBOT_URL}?addr=${encodeURIComponent(pub)}`);
    if (res.ok) {
      console.log(`Funded ${label}: ${pub}`);
      return;
    }
    const text = await res.text();
    console.warn(`Friendbot attempt ${attempt} for ${label} failed (${res.status}): ${text.slice(0, 180)}`);
    await sleep(2000 * attempt);
  }
  throw new Error(`Failed to fund ${label} (${pub})`);
}

async function pollTransaction(txHash, maxPolls = 40) {
  for (let i = 0; i < maxPolls; i++) {
    const resp = await server.getTransaction(txHash);
    if (resp.status !== rpc.Api.GetTransactionStatus.NOT_FOUND) {
      return resp;
    }
    await sleep(1500);
  }
  throw new Error(`Timed out waiting for transaction ${txHash}`);
}

function safeXdrDump(obj) {
  if (!obj) return null;
  try {
    if (typeof obj === "string") return obj;
    if (typeof obj.toXdrObject === "function") return toJsonSafe(obj.toXdrObject());
    return toJsonSafe(obj);
  } catch (e) {
    return { dumpError: e.message };
  }
}

function extractDiagEvents(resp) {
  const out = [];
  if (resp.diagnosticEventsXdr && typeof rpc.inspectDiagnosticEvents === "function") {
    try {
      const inspected = rpc.inspectDiagnosticEvents(resp.diagnosticEventsXdr);
      if (inspected) out.push(toJsonSafe(inspected));
    } catch {}
  }
  if (out.length === 0 && resp.diagnosticEventsXdr) {
    for (const ev of resp.diagnosticEventsXdr) {
      out.push(safeXdrDump(ev));
    }
  }
  if (out.length === 0 && resp.resultMetaXdr) {
    try {
      const meta =
        typeof resp.resultMetaXdr === "string"
          ? xdr.TransactionMeta.fromXDR(resp.resultMetaXdr, "base64")
          : resp.resultMetaXdr;
      const obj = toJsonSafe(meta.toXdrObject());
      const diag = obj?.v4?.soroban_meta?.diagnostic_events ?? obj?.v3?.soroban_meta?.diagnostic_events ?? [];
      for (const d of diag) out.push(d);
    } catch (e) {
      out.push({ metaDecodeError: e.message });
    }
  }
  return out;
}

async function fetchConfigSettings() {
  const ids = [
    xdr.ConfigSettingId.configSettingContractMaxSizeBytes,
    xdr.ConfigSettingId.configSettingContractComputeV0,
    xdr.ConfigSettingId.configSettingContractLedgerCostV0,
    xdr.ConfigSettingId.configSettingContractEventsV0,
    xdr.ConfigSettingId.configSettingContractBandwidthV0,
    xdr.ConfigSettingId.configSettingContractDataKeySizeBytes,
    xdr.ConfigSettingId.configSettingContractDataEntrySizeBytes,
    xdr.ConfigSettingId.configSettingContractLedgerCostExtV0,
  ];
  const ledgerKeys = ids.map((id) =>
    xdr.LedgerKey.configSetting(new xdr.LedgerKeyConfigSetting({ configSettingId: id }))
  );
  const resp = await server.getLedgerEntries(...ledgerKeys);
  const merged = {};
  for (const entry of resp.entries) {
    Object.assign(merged, toJsonSafe(entry.val.configSetting));
  }
  return { latestLedger: resp.latestLedger, configSettings: merged };
}

async function prepareSignSend(sourceKp, op, label) {
  const account = await server.getAccount(sourceKp.publicKey());
  const tx = new TransactionBuilder(account, {
    fee: BASE_FEE,
    networkPassphrase: NETWORK_PASSPHRASE,
  })
    .addOperation(op)
    .setTimeout(60)
    .build();

  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) {
    throw new Error(`${label} simulation failed: ${sim.error}`);
  }
  const assembled = rpc.assembleTransaction(tx, sim).build();
  assembled.sign(sourceKp);
  const sendResp = await server.sendTransaction(assembled);
  if (sendResp.status === "ERROR") {
    throw new Error(
      `${label} sendTransaction ERROR: ${JSON.stringify(safeXdrDump(sendResp.errorResult))} diag=${JSON.stringify(
        extractDiagEvents(sendResp)
      )}`
    );
  }
  const finalResp = await pollTransaction(sendResp.hash);
  if (finalResp.status !== rpc.Api.GetTransactionStatus.SUCCESS) {
    throw new Error(
      `${label} tx ${sendResp.hash} status=${finalResp.status} result=${JSON.stringify(
        safeXdrDump(finalResp.resultXdr)
      )} diag=${JSON.stringify(extractDiagEvents(finalResp))}`
    );
  }
  return { hash: sendResp.hash, ledger: finalResp.ledger, returnValue: finalResp.returnValue };
}

async function deployContract(deployerKp, wasmPath, label) {
  const wasm = fs.readFileSync(wasmPath);
  const wasmHash = crypto.createHash("sha256").update(wasm).digest();
  console.log(`\nUploading ${label} (${wasm.length} bytes, sha256=${wasmHash.toString("hex")})...`);
  const uploadRes = await prepareSignSend(
    deployerKp,
    Operation.uploadContractWasm({ wasm }),
    `upload:${label}`
  );
  console.log(`  uploaded tx=${uploadRes.hash} ledger=${uploadRes.ledger}`);

  const salt = crypto.randomBytes(32);
  const createOp = Operation.createCustomContract({
    address: Address.fromString(deployerKp.publicKey()),
    wasmHash,
    salt,
  });
  const createRes = await prepareSignSend(deployerKp, createOp, `create:${label}`);

  let contractId;
  try {
    contractId = scValToNative(createRes.returnValue).toString();
  } catch {
    const preimage = xdr.HashIdPreimage.envelopeTypeContractId(
      new xdr.HashIdPreimageContractId({
        networkId: crypto.createHash("sha256").update(NETWORK_PASSPHRASE).digest(),
        contractIdPreimage: xdr.ContractIdPreimage.contractIdPreimageFromAddress(
          new xdr.ContractIdPreimageFromAddress({
            address: Address.fromString(deployerKp.publicKey()).toScAddress(),
            salt,
          })
        ),
      })
    );
    contractId = StrKey.encodeContract(crypto.createHash("sha256").update(preimage.toXDR()).digest());
  }
  console.log(`  deployed ${label}: ${contractId} (tx=${createRes.hash})`);
  return {
    contractId,
    wasmBytes: wasm.length,
    wasmHash: wasmHash.toString("hex"),
    uploadTx: uploadRes.hash,
    deployTx: createRes.hash,
  };
}

function summarizeSim(sim) {
  const out = {
    minResourceFee: sim.minResourceFee,
    latestLedger: sim.latestLedger,
    eventCount: (sim.events ?? []).length,
  };
  try {
    const built = sim.transactionData?.build?.();
    const obj = built ? toJsonSafe(built.toXdrObject()) : null;
    if (obj?.resources) {
      out.instructions = obj.resources.instructions;
      out.diskReadBytes = obj.resources.diskReadBytes ?? obj.resources.disk_read_bytes;
      out.writeBytes = obj.resources.writeBytes ?? obj.resources.write_bytes;
      out.readOnlyEntries = (obj.resources.footprint?.readOnly ?? obj.resources.footprint?.read_only)?.length ?? 0;
      out.readWriteEntries = (obj.resources.footprint?.readWrite ?? obj.resources.footprint?.read_write)?.length ?? 0;
    }
  } catch {}
  return out;
}

async function runLimitProbe(sourceKp, contract, probe) {
  console.log(`\n--- Probe: ${probe.name} (${probe.targetLimit}, cap=${probe.liveCap}, attempted=${probe.attemptedValue}) ---`);
  const account = await server.getAccount(sourceKp.publicKey());
  const tx = new TransactionBuilder(account, {
    fee: BASE_FEE,
    networkPassphrase: NETWORK_PASSPHRASE,
  })
    .addOperation(contract.call(probe.method, ...probe.args))
    .setTimeout(60)
    .build();

  let sim;
  try {
    sim = await server.simulateTransaction(tx);
  } catch (e) {
    console.log(`  RPC simulateTransaction THREW: ${e.message}`);
    return { ...probe, args: undefined, rpcStatus: "THREW", rpcError: e.message, testnetStatus: "NOT_SUBMITTED", falseGreenConfirmed: false };
  }

  if (rpc.Api.isSimulationError(sim)) {
    console.log(`  RPC simulateTransaction ERROR: ${sim.error.slice(0, 320)}`);
    return { ...probe, args: undefined, rpcStatus: "ERROR", rpcError: sim.error, testnetStatus: "NOT_SUBMITTED", falseGreenConfirmed: false };
  }

  const simSummary = summarizeSim(sim);
  console.log(`  RPC simulateTransaction GREEN!`, JSON.stringify(simSummary));

  let assembled;
  try {
    assembled = rpc.assembleTransaction(tx, sim).build();
  } catch (e) {
    console.log(`  assembleTransaction THREW: ${e.message}`);
    return { ...probe, args: undefined, rpcStatus: "GREEN", simSummary, testnetStatus: "ASSEMBLE_ERROR", testnetError: e.message, falseGreenConfirmed: false };
  }

  assembled.sign(sourceKp);
  try {
    simSummary.rawTxSizeBytes = assembled.toEnvelope().toXDR().length;
  } catch {}

  const sendResp = await server.sendTransaction(assembled);
  console.log(`  sendTransaction status=${sendResp.status} hash=${sendResp.hash}`);

  if (sendResp.status === "ERROR") {
    const errDump = safeXdrDump(sendResp.errorResult);
    const diag = extractDiagEvents(sendResp);
    console.log(`  *** FALSE-GREEN CONFIRMED (sendTransaction ERROR): ${JSON.stringify(errDump).slice(0, 400)}`);
    if (diag.length) console.log(`  diag: ${JSON.stringify(diag).slice(0, 400)}`);
    return {
      ...probe,
      args: undefined,
      rpcStatus: "GREEN",
      simSummary,
      testnetStatus: "SEND_ERROR",
      txHash: sendResp.hash,
      errorResult: errDump,
      diagnosticEvents: diag,
      falseGreenConfirmed: true,
    };
  }

  const finalResp = await pollTransaction(sendResp.hash);
  const resDump = safeXdrDump(finalResp.resultXdr);
  const diag = extractDiagEvents(finalResp);
  const falseGreenConfirmed = finalResp.status === rpc.Api.GetTransactionStatus.FAILED;
  console.log(
    `  Final Testnet status=${finalResp.status} ledger=${finalResp.ledger} tx=${sendResp.hash}` +
      (falseGreenConfirmed ? " *** FALSE-GREEN CONFIRMED (TX FAILED ON-CHAIN) ***" : "")
  );
  if (falseGreenConfirmed) {
    console.log(`  resultXdr: ${JSON.stringify(resDump).slice(0, 400)}`);
    console.log(`  diag: ${JSON.stringify(diag).slice(0, 500)}`);
  }

  return {
    ...probe,
    args: undefined,
    rpcStatus: "GREEN",
    simSummary,
    testnetStatus: finalResp.status,
    ledger: finalResp.ledger,
    txHash: sendResp.hash,
    resultDump: resDump,
    diagnosticEvents: diag,
    falseGreenConfirmed,
  };
}

async function runFootprintRaceProof(callerAKp, callerBKp, contract) {
  console.log("\n=== Part D: OZ#752 Concurrent Footprint Race Proof ===");
  const roleVal = nativeToScVal("WLISTED", { type: "symbol" });
  const aliceVal = nativeToScVal(Address.fromString(callerAKp.publicKey()), { type: "address" });
  const bobVal = nativeToScVal(Address.fromString(callerBKp.publicKey()), { type: "address" });

  // 1. Racy pair — simulate BOTH before submitting either
  const accA = await server.getAccount(callerAKp.publicKey());
  const accB = await server.getAccount(callerBKp.publicKey());

  const txARaw = new TransactionBuilder(accA, { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(contract.call("grant_role_racy", roleVal, aliceVal))
    .setTimeout(120)
    .build();
  const txBRaw = new TransactionBuilder(accB, { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(contract.call("grant_role_racy", roleVal, bobVal))
    .setTimeout(120)
    .build();

  const [simA, simB] = await Promise.all([
    server.simulateTransaction(txARaw),
    server.simulateTransaction(txBRaw),
  ]);
  if (rpc.Api.isSimulationError(simA)) throw new Error(`racy simA failed: ${simA.error}`);
  if (rpc.Api.isSimulationError(simB)) throw new Error(`racy simB failed: ${simB.error}`);

  const simASummary = summarizeSim(simA);
  const simBSummary = summarizeSim(simB);

  const txA = rpc.assembleTransaction(txARaw, simA).build();
  const txB = rpc.assembleTransaction(txBRaw, simB).build();
  txA.sign(callerAKp);
  txB.sign(callerBKp);

  console.log("  Both racy txs simulated GREEN on snapshot S0 (count=0).");
  const sendA = await server.sendTransaction(txA);
  if (sendA.status === "ERROR") throw new Error(`racy sendA ERROR: ${JSON.stringify(safeXdrDump(sendA.errorResult))}`);
  const finalA = await pollTransaction(sendA.hash);
  console.log(`  Racy Tx A: status=${finalA.status} ledger=${finalA.ledger} tx=${sendA.hash}`);

  const sendB = await server.sendTransaction(txB);
  let racyB;
  if (sendB.status === "ERROR") {
    racyB = {
      txHash: sendB.hash,
      status: "SEND_ERROR",
      errorResult: safeXdrDump(sendB.errorResult),
      diagnosticEvents: extractDiagEvents(sendB),
      simSummary: simBSummary,
    };
  } else {
    const finalB = await pollTransaction(sendB.hash);
    racyB = {
      txHash: sendB.hash,
      status: finalB.status,
      ledger: finalB.ledger,
      resultDump: safeXdrDump(finalB.resultXdr),
      diagnosticEvents: extractDiagEvents(finalB),
      simSummary: simBSummary,
    };
  }
  console.log(`  Racy Tx B: status=${racyB.status} tx=${racyB.txHash}`);
  if (racyB.diagnosticEvents?.length) {
    console.log(`  Racy Tx B diag: ${JSON.stringify(racyB.diagnosticEvents).slice(0, 700)}`);
  }

  // 2. Safe pair — simulate BOTH before submitting either
  const accA2 = await server.getAccount(callerAKp.publicKey());
  const accB2 = await server.getAccount(callerBKp.publicKey());

  const safeARaw = new TransactionBuilder(accA2, { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(contract.call("grant_role_safe", roleVal, aliceVal))
    .setTimeout(120)
    .build();
  const safeBRaw = new TransactionBuilder(accB2, { fee: BASE_FEE, networkPassphrase: NETWORK_PASSPHRASE })
    .addOperation(contract.call("grant_role_safe", roleVal, bobVal))
    .setTimeout(120)
    .build();

  const [safeSimA, safeSimB] = await Promise.all([
    server.simulateTransaction(safeARaw),
    server.simulateTransaction(safeBRaw),
  ]);
  if (rpc.Api.isSimulationError(safeSimA)) throw new Error(`safe simA failed: ${safeSimA.error}`);
  if (rpc.Api.isSimulationError(safeSimB)) throw new Error(`safe simB failed: ${safeSimB.error}`);

  const safeTxA = rpc.assembleTransaction(safeARaw, safeSimA).build();
  const safeTxB = rpc.assembleTransaction(safeBRaw, safeSimB).build();
  safeTxA.sign(callerAKp);
  safeTxB.sign(callerBKp);

  const safeSendA = await server.sendTransaction(safeTxA);
  if (safeSendA.status === "ERROR") throw new Error(`safe sendA ERROR: ${JSON.stringify(safeXdrDump(safeSendA.errorResult))}`);
  const safeFinalA = await pollTransaction(safeSendA.hash);

  const safeSendB = await server.sendTransaction(safeTxB);
  if (safeSendB.status === "ERROR") throw new Error(`safe sendB ERROR: ${JSON.stringify(safeXdrDump(safeSendB.errorResult))}`);
  const safeFinalB = await pollTransaction(safeSendB.hash);

  console.log(`  Safe Tx A: status=${safeFinalA.status} ledger=${safeFinalA.ledger} tx=${safeSendA.hash}`);
  console.log(`  Safe Tx B: status=${safeFinalB.status} ledger=${safeFinalB.ledger} tx=${safeSendB.hash}`);

  return {
    racy: {
      txA: { txHash: sendA.hash, status: finalA.status, ledger: finalA.ledger, simSummary: simASummary },
      txB: racyB,
    },
    safe: {
      txA: { txHash: safeSendA.hash, status: safeFinalA.status, ledger: safeFinalA.ledger },
      txB: { txHash: safeSendB.hash, status: safeFinalB.status, ledger: safeFinalB.ledger },
    },
  };
}

async function main() {
  const versionInfo = await server.getVersionInfo();
  console.log("Testnet RPC Version:", JSON.stringify(versionInfo));

  console.log("\n=== Part A: Fetching Live Protocol 30 CONFIG_SETTING_* Caps ===");
  const { latestLedger, configSettings } = await fetchConfigSettings();
  console.log("Latest ledger:", latestLedger);
  console.log(JSON.stringify(configSettings, null, 2));

  console.log("\n=== Part B: Funding Disposable Accounts & Deploying Proof Contracts ===");
  const callerA = Keypair.random();
  const callerB = Keypair.random();
  await Promise.all([fundAccount(callerA, "callerA"), fundAccount(callerB, "callerB")]);

  const existingLB = process.env.LIMIT_BREAKER_ID;
  const existingFR = process.env.FOOTPRINT_RACE_ID;
  const limitBreaker = existingLB
    ? {
        contractId: existingLB,
        wasmBytes: 1731,
        wasmHash: "ce689ba98fc6073d085560c06d88a7040f03583ffab508193537f5e976d74a21",
        uploadTx: "008078f4d907d9683406606a4e3a1d39aa164e6a7f22b23176895a58db2837a5",
        deployTx: "86b110d7ca335992232a3e3f3d5db33a6b774d7848474c0444dea2ec7ee2742e",
      }
    : await deployContract(
        callerA,
        path.join(ROOT, "target/wasm32v1-none/release/limit_breaker.wasm"),
        "limit_breaker"
      );
  const footprintRace = existingFR
    ? {
        contractId: existingFR,
        wasmBytes: 2132,
        wasmHash: "de1dd10dca0a46461fe614be97e4e47bbf22328fe837fe66b444fd643131be4a",
        uploadTx: "ecb38d0e87431dc9fdf34876ed3beeafc4075acfa6689a2a13585d57d3856f5c",
        deployTx: "787d8fbdca7d32976255e3e931a86fc773a7597af5d82a2b6671bda9a96afaba",
      }
    : await deployContract(
        callerA,
        path.join(ROOT, "target/wasm32v1-none/release/footprint_race.wasm"),
        "footprint_race"
      );

  const lbContract = new Contract(limitBreaker.contractId);
  const frContract = new Contract(footprintRace.contractId);

  console.log("\n=== Part C: Probing rs-soroban-env#1734 (RPC Simulation vs Testnet Core) ===");
  const eventsCap = Number(configSettings.contractEvents.txMaxContractEventsSizeBytes);
  const keyCap = Number(configSettings.contractDataKeySizeBytes);
  const entryCap = Number(configSettings.contractDataEntrySizeBytes);
  const writeEntriesCap = Number(configSettings.contractLedgerCost.txMaxWriteLedgerEntries);
  const writeBytesCap = Number(configSettings.contractLedgerCost.txMaxWriteBytes);

  const probes = [
    {
      name: "events_size_over_cap",
      method: "emit_events",
      targetLimit: "tx_max_contract_events_size_bytes",
      liveCap: eventsCap,
      attemptedValue: 18 * 1024,
      args: [nativeToScVal(18, { type: "u32" }), nativeToScVal(1024, { type: "u32" })],
    },
    {
      name: "key_size_over_cap",
      method: "write_blob",
      targetLimit: "contract_data_key_size_bytes",
      liveCap: keyCap,
      attemptedValue: keyCap + 50,
      args: [nativeToScVal(keyCap + 50, { type: "u32" }), nativeToScVal(32, { type: "u32" })],
    },
    {
      name: "entry_size_over_cap",
      method: "write_blob",
      targetLimit: "contract_data_entry_size_bytes",
      liveCap: entryCap,
      attemptedValue: entryCap + 2000,
      args: [nativeToScVal(16, { type: "u32" }), nativeToScVal(entryCap + 2000, { type: "u32" })],
    },
    {
      name: "write_entries_over_cap",
      method: "write_many",
      targetLimit: "tx_max_write_ledger_entries",
      liveCap: writeEntriesCap,
      attemptedValue: writeEntriesCap + 5,
      args: [nativeToScVal(writeEntriesCap + 5, { type: "u32" }), nativeToScVal(32, { type: "u32" })],
    },
    {
      name: "write_bytes_over_cap",
      method: "write_many",
      targetLimit: "tx_max_write_bytes",
      liveCap: writeBytesCap,
      attemptedValue: 4 * Math.ceil((writeBytesCap + 8192) / 4),
      args: [
        nativeToScVal(4, { type: "u32" }),
        nativeToScVal(Math.ceil((writeBytesCap + 8192) / 4), { type: "u32" }),
      ],
    },
    {
      name: "safe_baseline",
      method: "emit_safe",
      targetLimit: "none",
      liveCap: null,
      attemptedValue: 1,
      args: [],
    },
  ];

  const probeResults = [];
  for (const probe of probes) {
    try {
      const res = await runLimitProbe(callerA, lbContract, probe);
      probeResults.push(res);
    } catch (e) {
      console.log(`  Probe ${probe.name} threw unexpected error: ${e.message}`);
      probeResults.push({
        name: probe.name,
        method: probe.method,
        targetLimit: probe.targetLimit,
        liveCap: probe.liveCap,
        attemptedValue: probe.attemptedValue,
        unexpectedError: e.message,
      });
    }
  }

  const footprintRaceResult = await runFootprintRaceProof(callerA, callerB, frContract);

  const proof = {
    generatedAt: new Date().toISOString(),
    rpcUrl: RPC_URL,
    networkPassphrase: NETWORK_PASSPHRASE,
    versionInfo,
    latestLedger,
    configSettings,
    accounts: {
      callerA: callerA.publicKey(),
      callerB: callerB.publicKey(),
      note: "Disposable Testnet-only accounts funded via Friendbot. Secret keys discarded.",
    },
    contracts: {
      limitBreaker,
      footprintRace,
    },
    limitProbes: probeResults,
    footprintRace: footprintRaceResult,
  };

  const outDir = path.join(ROOT, "proofs");
  fs.mkdirSync(outDir, { recursive: true });
  const outPath = path.join(outDir, "phase1-testnet.json");
  fs.writeFileSync(outPath, JSON.stringify(toJsonSafe(proof), null, 2));
  console.log(`\nSaved Phase 1 proof artifact to ${outPath}`);

  const falseGreens = probeResults.filter((p) => p.falseGreenConfirmed);
  console.log(`\n=== SUMMARY ===`);
  console.log(`False-green #1734 probes confirmed on live Testnet: ${falseGreens.length}`);
  for (const fg of falseGreens) {
    console.log(`  - ${fg.name} (${fg.targetLimit}: cap=${fg.liveCap}, attempted=${fg.attemptedValue}) -> ${fg.testnetStatus} tx=${fg.txHash}`);
  }
  console.log(`OZ#752 racy Tx A: ${footprintRaceResult.racy.txA.status} (${footprintRaceResult.racy.txA.txHash})`);
  console.log(`OZ#752 racy Tx B: ${footprintRaceResult.racy.txB.status} (${footprintRaceResult.racy.txB.txHash})`);
  console.log(`OZ#752 safe Tx A: ${footprintRaceResult.safe.txA.status} (${footprintRaceResult.safe.txA.txHash})`);
  console.log(`OZ#752 safe Tx B: ${footprintRaceResult.safe.txB.status} (${footprintRaceResult.safe.txB.txHash})`);
}

main().catch((err) => {
  console.error("FATAL:", err);
  process.exit(1);
});
