# Redline — Measured Claims & Honest Scope

All numbers below come from direct executions against **Stellar Testnet / Mainnet Protocol 30** (`stellar-rpc 30.0.1`, `stellar-core 30.0.0`) using `soroban-env-host 30.0.1` and `stellar-xdr 30.0.0`. No synthetic adoption metrics or testimonials are reported.

## Event-Size Byte Accounting (`emit_events(count, 1024)`)

Cross-checked directly against `soroban-env-host 30.0.1/src/e2e_invoke.rs` (`encode_contract_events` & `contract_events_and_return_value_size`):

- Each `emit_events` event encodes to **`1,108 bytes`** (`1,024 B` payload + `84 B` XDR topic/metadata framing).
- Live Protocol 30 Testnet cap `tx_max_contract_events_size_bytes` = **`16,384 bytes`** (ledger `6444003`).
- `emit_events(18, 1024)` raw payload alone = **`18,432 bytes`** (18 × 1,024).
- `emit_events(18, 1024)` all-18 encoded `ContractEvent` XDR sum = **`19,944 bytes`** (18 × 1,108; `+3,560 B` over cap).
- Stellar Core halted on event **15** at **`16,620 bytes`** (15 × 1,108 > 16,384), charging `2,382` stroops on Tx `fcbebf7b…`.
- `emit_events(14, 1024)` encoded `ContractEvent` XDR sum = **`15,512 bytes`** (14 × 1,108 <= 16,384). Splitting 18 events into `14 + 4` loses single-transaction atomicity and ordering guarantees; `14` is specific to this event encoding and must not be extrapolated universally.
- `contract_events_and_return_value_size` in `soroban-env-host 30.0.1` additionally includes the XDR byte length of the `Ok(return_value)` (reported separately as `return_value_xdr_bytes`).

## Measured Testnet Proofs (Dec 26, 2026)

| Claim | Measured Value | Evidence |
|---|---|---|
| `emit_events(18, 1024)` mismatch | RPC `GREEN` → Testnet `FAILED` (`invokeHostFunctionResourceLimitExceeded`, fee `2,382` stroops, Core halted at event 15: `16,620 > 16,384 B`; Redline all-18 sum: `19,944 B`) | [Tx `fcbebf7b…`](https://stellar.expert/explorer/testnet/tx/fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86) (ledger `6444005`) |
| `write_blob(300, 32)` pre-inclusion rejection | RPC `GREEN` → Testnet `SEND_ERROR` (`txSorobanInvalid`, code `-17`); Redline measures key `352 / 250 B` | Hash `7cd78129…` (**not persisted on ledger**, no fee charged) |
| `write_many(205, 32)` pre-inclusion rejection | RPC `GREEN` → Testnet `SEND_ERROR` (`txSorobanInvalid`, code `-17`); Redline measures `205 / 200` write entries | Hash `3e88f9b5…` (**not persisted on ledger**, no fee charged) |
| `emit_safe()` baseline (different function) | RPC `GREEN` → Redline `PASS` (`0`) → Testnet `SUCCESS` | [Tx `b563cac9…`](https://stellar.expert/explorer/testnet/tx/b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e) (ledger `6444007`) |
| `grant_role_racy` concurrent race (`OZ#752`) | Both simulated `GREEN` on `S0` (`count=0`). Tx A `SUCCESS` (L`6444008`), Tx B `FAILED` (L`6444009`, `"trying to access contract data key outside of the footprint"`, `["RoleAccount", "WLISTED", 1]`) | [Tx A `4f0444f5…`](https://stellar.expert/explorer/testnet/tx/4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666), [Tx B `b3b5ebf1…`](https://stellar.expert/explorer/testnet/tx/b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d) |
| `grant_role_safe` disjoint membership map | Both concurrent txs `SUCCESS` (`S0` and `S1`). **Drops indexed enumeration** — not a drop-in equivalent for enumerable roles. | [Tx A `d31e0574…`](https://stellar.expert/explorer/testnet/tx/d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63), [Tx B `2f7ce253…`](https://stellar.expert/explorer/testnet/tx/2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e) |
| Empirical RPC enforcement boundary | `entry_size_over_cap` (`67,536 / 65,536 B`) and `write_bytes_over_cap` (`140,288 / 132,096 B`) **were** caught by live Stellar RPC 30.0.1 (`HostError: Error(Budget, ExceededLimit)`) | `proofs/phase1-testnet.json` |
| External read-only contract inspections | Blend V2 Testnet Pool `get_config`, Reflector Testnet `assets`, Reflector Mainnet `assets` (L`66,190,634`) — **read-only checks only; not customers or endorsements** | `proofs/phase2-external.json` |

## What changes the verdict?

These are controlled checks against the sample contracts. They measure behavior on these cases only.

| Change | Expected result | How to reproduce |
|---|---|---|
| Increase the event count from 14 to 15 at 1,024 bytes each | Pass becomes fail, RPC stays green under the recorded conditions | Live CLI verifier |
| Keep both grants on the same role, reverse order | The caller who goes second traps in either order | Live CLI verifier and offline case 7 |
| Change only the second grant’s role to AUDITOR | Neither ordering needs a new key | Live CLI verifier and offline case 8 |
| Write the same fixed counter twice without changing keys | Contention warning, both executions succeed | Offline case 2 |
| Claim a single-use benefit twice | Contract revert, no footprint race | Offline case 4 |
| Lose required ledger evidence | Inconclusive | Offline case 5 |

[Run the checks](README.md#offline-vs-live-verification) · [Inspect the offline fixtures](crates/redline-core/tests/concurrency_offline.rs)

A frozen replay needs both a typed storage-limit error and a successful fresh recording showing new or upgraded key access to establish a footprint race. Ambiguous replay failures are inconclusive. A pair can execute successfully and still have an undesirable business outcome. Redline does not verify application-specific invariants or that the two orders return identical values.

## Recovery and external checks · 27 December 2026

After a confirmed footprint race Redline can prepare the second call again and enforce the new resources against the same local post-first-call state. Each direction retains its original trap and failing exit code. The optional `recovery` object reports the fresh execution separately. For the indexed grant example, `indexed_slots` is present only when the final overlay contains both expected recipients at the returned consecutive slots and the role count has advanced past both. No recovery transaction was broadcast. A successful replay cannot guarantee on-chain success.

The web verification fixture checks both orders, the shared counter and slot, the new writable key for the correct contract and role, and the verified slots. The different-role and membership-map cases are controls. Only fresh preparation preserves both the requested role and the indexed design in this example.

[Ten external reads](proofs/EXTERNAL.md) expand the earlier three inspections on the same deployments. These are successful read paths, separate from the two Redline failure fixtures.

## Checked vs. Trusted / Known Limitations

| Area | Checked deterministically | Trusted / Limitation |
|---|---|---|
| Network hard caps | Fetched live from `CONFIG_SETTING_*` entries | RPC endpoint faithfully serves current config; protocol mismatch is rejected (`INCONCLUSIVE`, exit `2`) |
| CPU & linear memory metering | Executed inside `soroban-env-host 30.0.1` using live cost params | Host crate matches deployed `stellar-core 30.0.0` rules |
| Input scope | Distinguishes `raw_signed_envelope`, `raw_unsigned_envelope`, `fee_bump_envelope`, and `constructed_estimate` | Signatures, sequence numbers, preconditions, outer fee-bump fee, and fee balances are **not** verified. Multi-op envelopes are rejected explicitly. |
| Concurrency replay | Deterministic `S0 -> A -> S1` with unchanged-`S0` enforcing control for B, canonical full XDR `LedgerKey` comparison, and out-of-footprint vs. business-logic revert classification | Default runs `A -> B` only unless `--reverse-order` is passed. Does not explore >2-tx mempool reorderings or cross-ledger TTL expiry. |
| State retrieval & errors | Missing/errored ledger reads, corrupt XDR, meter errors, and malformed inputs yield `INCONCLUSIVE` (exit `2`) rather than substituting `0` | Multi-ledger reads (`state_read_ledger_min != max`) emit a warning |
| Static UI snapshots | Bundled directly from live `redline check --json` output (`schema_version: "2.0.0"`) | Reflect capture-time state until re-run live; live failures never silently pose as fresh results |

## Gas, Fees & Testnet Accounts Disclosure

- Proof contracts (`limit_breaker`, `footprint_race`) were deployed and exercised on **Stellar Testnet** using disposable keypairs funded solely by `https://friendbot.stellar.org`. Secret keys were discarded after `proofs/phase1-testnet.json` was generated.
- External Mainnet checks (`Reflector SEP-40`) are strictly **read-only RPC calls**; no Mainnet transactions were signed or submitted.
- Redline itself requires **zero private keys and zero wallet connections**.
