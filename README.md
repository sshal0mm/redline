# Redline

**Stellar RPC passed our simulation. [The transaction failed on Testnet](https://stellar.expert/explorer/testnet/tx/fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86), and we still paid 2,382 stroops.**

Our contract tried to emit 18 events. Only 14 fit. Redline shows Soroban developers exactly where a call crosses a network limit and when one transaction can break another, before anyone signs.

[**Try Redline →**](https://redline.sshal0mm.dev) 
· [Watch the 82-second demo](https://www.youtube.com/watch?v=xQN0oraoxYQ) 
· [Captions and MP4](https://github.com/sshal0mm/redline/releases/tag/demo-v6)

Built by Null Labs for [Stellar Hacks: Full Orbit](https://dorahacks.io/build/56736).

## Verify Redline in one click

Select **Verify Redline** in the inspector. 

It runs seven read-only checks on two public Testnet contracts. No wallet, installation or funds required.

- **Change the count.** RPC passed both simulations. Redline showed that 14 events fit with 872 bytes left and 15 exceeded the cap by 236 bytes.
- **Change only the second role.** Keep the contract, function and callers fixed. Two grants for the same role broke the second call in either order. With different roles, both orders succeeded in replay.

**Keep the same role and repair the call.** The original second grant still fails. Redline prepares it again against the first grant’s local writes, enforces the new footprint and checks that both recipients occupy consecutive slots. This is a local recovery replay in both orders. The recorded transactions remain unchanged.

Expand a row for its inputs, ledger and execution evidence. Choose **Download report** to save the seven results as JSON. **Matched** means the report’s input digest matches the requested example and its outcome agrees with the prediction. A different input digest or an analysis time more than five minutes from the response time yields **Unavailable**. A red **FAIL** can be exactly what we expected. Open **Examples** for recorded transactions and **Custom inspector** to check your own call.

[Run locally](#how-to-run) 
· [Inspect the verification logic](web/src/verification.ts) 
· [Check the Testnet evidence](CLAIMS.md)

## Three developer reports that shaped Redline

Over 13 months, developers described three decisions they struggled to make before signing.

- **July 22, 2025 · [Stellar RPC #477](https://github.com/stellar/stellar-rpc/issues/477)** — How much memory does this call use? A developer requested memory measurements during simulation to identify expensive calls.
- **June 19, 2026 · [OpenZeppelin #752](https://github.com/OpenZeppelin/stellar-contracts/issues/752)** — Can we prepare two grants together? A developer reported a Mainnet failure when two grants targeted the same storage slot for a role with about 7,000 members.
- **August 28, 2026 · [Stellar RPC #964](https://github.com/stellar/stellar-rpc/issues/964)** — How much can this input grow? The OpenZeppelin Accounts Policy Builder team changed an argument by four bytes. Both calls passed simulation. Only one succeeded on Testnet.

To verify both pairs against the hosted inspector, run `node scripts/check-hosted.mjs` from this checkout with Node.js 22.12+. It checks the hosted settings and all four Testnet replay traces without a wallet, Rust build or package installation. [See the control cases and limitations](CLAIMS.md#what-changes-the-verdict).

## How to run

With Docker, run these commands to start the inspector on your own machine.

```sh
git clone https://github.com/sshal0mm/redline.git
cd redline
docker build -t redline .
docker run --rm -p 127.0.0.1:8787:8787 redline
```

Open [localhost:8787](http://127.0.0.1:8787) and choose **Examples → Events cap**. 

The Docker image runs in hosted mode with custom RPC URLs disabled.

### Native CLI and web inspector

From the repository root, use Rust 1.99 with Cargo, Node.js 22.12+ and npm. 

No environment variables, wallet, API key or funded account are required. The first build downloads dependencies. The inspector opens with recorded Testnet evidence. Live checks send public inputs to Stellar RPC.

```sh
cargo build -p redline-cli --release --locked && (cd web && npm ci && npm run build) && ./target/release/redline serve --port 8787
```

Open [localhost:8787](http://127.0.0.1:8787). On subsequent runs, start with `./target/release/redline serve --port 8787`. If RPC is unavailable, review the recorded example or use [offline verification](#offline-vs-live-verification).

![Redline comparing Stellar RPC simulation, preflight and the recorded Testnet outcome](proofs/screenshots/redline-desktop.png)

## What developers ran into

### How big can this call get before it fails?

In the [Policy Builder report](https://github.com/stellar/stellar-rpc/issues/964), a policy copied authorization data into an event. A control call with an even larger argument succeeded when the policy emitted no events. Looking at the input size alone would have sent the team in the wrong direction.

[OpenZeppelin reduced those event payloads](https://github.com/OpenZeppelin/stellar-contracts/pull/896). Other contracts can still cross the aggregate limit by emitting many smaller events. That’s why Redline counts the encoded events for the whole call. The [Soroban environment follow-up](https://github.com/stellar/rs-soroban-env/issues/1734) cites the same incident and describes the manual alternative of comparing simulation results with network limits.

### Can we prepare these two requests together?

A developer [reported a Mainnet failure in OpenZeppelin’s role management code](https://github.com/OpenZeppelin/stellar-contracts/issues/752) on a role with roughly 7,000 members. Two grants read the same counter and each declared the same next slot. Once the first grant landed, the second needed a different storage key. Its **footprint**, the list of keys it had declared in advance, didn’t include that key.

For a service granting roles in parallel, retrying the same prepared transaction leaves the old footprint in place. **Redline shows which key the second caller needs.** If the service must keep an indexed member list, it can confirm the first grant and simulate the next one against the updated state. The [receipts from our Testnet contracts](CLAIMS.md#measured-testnet-proofs-dec-26-2026) show what happened when we prepared both together.

**Does this happen outside our demo contract?** We ran [OpenZeppelin’s role enumeration code locally](proofs/openzeppelin/README.md). For the same role, whichever grant went second failed until we prepared it again. For different new roles, both grants still wrote to the shared role list, yet both orders succeeded. Redline distinguished a shared write from a broken transaction.

### How close is the contract to its memory limit?

[Stellar RPC #477](https://github.com/stellar/stellar-rpc/issues/477) asks for memory consumption in simulation results so developers can diagnose expensive calls. Redline runs the call locally using Stellar’s Protocol 30 host and shows peak memory against the network cap. Expand **CPU and memory profile** to investigate which operations account for the most memory charges.

### What does Redline add if RPC catches the error?

In our [Protocol 30 tests](CLAIMS.md#measured-testnet-proofs-dec-26-2026), RPC already caught oversized ledger entries and excessive write bytes. It missed the event overflow below. Even if a future RPC release flags that overflow, a service preparing two transactions still needs to know whether the second call can run after the first changes state. [See the versions tested and the limits of our Mainnet checks](proofs/NETWORK-STATUS.md).

## Follow the demo

Open **Examples → Events cap**. In [our own Testnet reproduction](https://stellar.expert/explorer/testnet/tx/fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86), RPC simulation passed for 18 events. Redline measured **3,560 bytes over the limit**. Stellar Core stopped at event 15 and charged **2,382 stroops**. Select **View receipt** to check the historical outcome.

Choose **Test 14 & 15 events live** to change only the count. Then use **Run count** to check 9. Each event in this contract carries 1,024 payload bytes and 84 bytes of encoding overhead. Here is what we observed against a 16,384-byte cap.

| Event count | Encoded bytes | Redline result | Evidence |
|---|---:|---|---|
| 18 | 19,944 | Fail by 3,560 bytes | Recorded failure with receipt |
| 15 | 16,620 | Fail by 236 bytes | Read-only check |
| 14 | 15,512 | Pass with 872 bytes left | Read-only check |
| 9 | 9,972 | Pass with 6,412 bytes left | Read-only check |

**14 is the largest count that fit this example.** If splitting is acceptable, try **9 + 9**. Both 9 + 9 and 14 + 4 take two calls. With 9 + 9, each call has 6,412 bytes to spare. With 14 + 4, the first has only 872. Check each call against current state before signing. The two batches can succeed or fail independently, so keep them together if they must commit atomically and reduce the event data instead.

Next, open **Racy counter**. Follow the four replay cards from the successful checks on the starting state to the missing key after A commits. Compare **Disjoint map** to see what changes if you give up indexed membership.

## Inspect your own call

**Compare two checks.** After a completed contract execution, choose **Pin as baseline**. Change the arguments and run again. The comparison shows resource usage and signed differences. A smaller number does not guarantee success. Each run uses its own network state. **Clear baseline** or leave Custom inspector to discard the saved summary.

[See ten read-only checks on Blend and Reflector](proofs/EXTERNAL.md), with Testnet and Mainnet measurements, warnings and instructions to reproduce each call.

Choose **Custom inspector → Two callers** to test the same contract function with different arguments and accounts. Select **Also test reverse order** to compare both directions. Each trace starts at the original state (S0) and applies the first call locally to create S1. The second call must use only keys declared before the first call. Expand **Evidence and run details → Ledger keys** to inspect the main call’s footprint.

For CLI users, `--reverse-order` adds both traces under `concurrency.order_traces`. In each trace, `tx_a` fields describe the first caller in `tested_order`, and `tx_b` fields describe the second. The overall verdict still reflects the more severe finding.

**Reading the profile.** The limit check uses peak memory. Cost categories track cumulative charges, including memory released when a VM exits. Current `mem_pct` values use the sum of all category charges as their denominator. The UI recalculates these shares for archived reports. CPU frames come from a separate replay with an enforced footprint and can differ from the initial run.

## Verdict & Exit-Code Contract (`schema_version: "2.0.0"`)

A single pure reducer drives the CLI, JSON report, HTTP API, web inspector, and CI workflow:

| Overall Verdict | Exit Code | Meaning |
|---|---|---|
| **`INCONCLUSIVE`** | **`2`** | Invalid input, unsupported scope, incomplete required evidence, RPC/protocol mismatch, unresolved RPC error, or errored concurrency check. **Never treat as pass.** |
| **`FAIL`** | **`1`** | Complete analysis demonstrated a hard-limit breach, contract revert, footprint invalidation race, or business-logic revert after Caller A. |
| **`PASS`** | **`0`** | All requested checks completed with no demonstrated violation (“No violation found in these checks” — not a guarantee of on-chain execution). Warnings are still surfaced. |

- **JSON mismatch note:** `false_green` / `rpc_comparison.observed_mismatch` is `true` only for **single-transaction hard-limit breaches** where RPC returned `GREEN`. Concurrency races report `rpc_comparison.status: "MISMATCH_RPC_GREEN_REDLINE_FAIL"` with `concurrency.verdict: "FOOTPRINT_INVALIDATION_RACE"` (and `false_green: false`). Always gate CI on `overall_verdict == "PASS"` (exit `0`) and `completeness.status == "COMPLETE"`.

---

## Live Stellar Testnet Proofs (Recorded Dec 26, 2026)

Proof contracts on **Stellar Testnet Protocol 30** (`stellar-rpc 30.0.1`, `stellar-core 30.0.0`):
- `limit_breaker` (`1,731 B`): [`CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM`](https://stellar.expert/explorer/testnet/contract/CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM)
- `footprint_race` (`2,132 B`): [`CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX`](https://stellar.expert/explorer/testnet/contract/CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX)

| Scenario | RPC `simulateTransaction` | Redline (`exit`) | Recorded Testnet Outcome | Receipt |
|---|---|---|---|---|
| `emit_events(18, 1024)` (cap `16,384 B`) | **GREEN** | **FAIL (`1`)** · `19,944 B` (all 18 events XDR) | **FAILED** (`invokeHostFunctionResourceLimitExceeded`; Core halted at event 15: `16,620 > 16,384 B`, fee `2,382` stroops) | [Tx `fcbebf7b…`](https://stellar.expert/explorer/testnet/tx/fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86) (L`6444005`) |
| `write_blob(300, 32)` (cap `250 B`) | **GREEN** | **FAIL (`1`)** · `352 B` key | **SEND_ERROR** (`txSorobanInvalid`, code `-17`) | Rejected before ledger inclusion — no ledger tx persisted, no fee charged |
| `write_many(205, 32)` (cap `200` writes) | **GREEN** | **FAIL (`1`)** · `205` writes | **SEND_ERROR** (`txSorobanInvalid`, code `-17`) | Rejected before ledger inclusion — no ledger tx persisted, no fee charged |
| `emit_safe()` (separate baseline fn) | **GREEN** | **PASS (`0`)** | **SUCCESS** | [Tx `b563cac9…`](https://stellar.expert/explorer/testnet/tx/b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e) (L`6444007`) |
| `grant_role_racy` (2 callers, `A -> B`) | **GREEN** (both on `S0`) | **FAIL (`1`)** · `FOOTPRINT_INVALIDATION_RACE` | Tx A **SUCCESS**, Tx B **FAILED** (`"trying to access contract data key outside of the footprint"`) | [A `4f0444f5…`](https://stellar.expert/explorer/testnet/tx/4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666) · [B `b3b5ebf1…`](https://stellar.expert/explorer/testnet/tx/b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d) |
| `grant_role_safe` (disjoint membership map) | **GREEN** (both on `S0`) | **PASS (`0`)** · `CONCURRENCY_SAFE` | Tx A **SUCCESS**, Tx B **SUCCESS** | [A `d31e0574…`](https://stellar.expert/explorer/testnet/tx/d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63) · [B `2f7ce253…`](https://stellar.expert/explorer/testnet/tx/2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e) |

> **Concurrency tradeoff note:** For `grant_role_racy`, confirming Caller A on-ledger first and re-simulating Caller B fresh preserves indexed enumeration. `grant_role_safe` uses a `(role, account)` membership map to eliminate counter contention, which **drops indexed enumeration** and is not a drop-in equivalent.

---

## Docker alternative

From the repository root, run these commands with Docker running.

```sh
docker build -t redline:local .
docker run --rm --read-only --cap-drop ALL --security-opt no-new-privileges -p 127.0.0.1:8787:8787 redline:local
```

Open [the inspector](http://127.0.0.1:8787). The first example shows the recorded 18-event failure. **Re-run live** checks that same call without submitting it. **Test 14 & 15 events live** compares two smaller calls with the same payload. Historical receipts stay attached to the recorded example. The live checks need a reachable Stellar RPC and the Testnet fixture contracts.

The image runs as a non-root user with custom RPC overrides disabled. The port mapping above limits access to this computer. Before any public deployment, put TLS and request rate limits in front of the service and keep the raw backend port private.

## Offline vs. Live Verification

We reproduced both failure patterns on our own contracts and preserved [six Testnet receipts](CLAIMS.md). The seven live checks are read-only predictions. They do not create new receipts.

We also ran [two sets of 11 regression cases](proofs/challenge/README.md) against the same engine. We wrote the first set. A fresh Gemini session used the supplied contract rules to generate the second set and predict the outcomes. All 11 cases in each set matched. Two event inputs appeared in both sets.

For example, 16 payloads of 940 bytes filled the event budget exactly. Adding one byte per payload pushed the total 64 bytes over the cap because XDR pads each payload to a multiple of four.

**Start with the evidence.** From a checkout, run `node scripts/check-evidence.mjs` with Node.js 22.12+ and no package install. It compares the UI examples with six archived receipts, two pre-inclusion rejections and three external inspections. It then checks that eight deliberately altered copies are rejected. This verifies local consistency only. Use the live command to check receipts against Stellar RPC.

```bash
# Build the native CLI first. A Docker build alone does not create this local binary.
cargo build --locked --release -p redline-cli

# Offline verification runs the workspace tests, including eight concurrency cases.
node scripts/verify-judge.mjs --offline

# Live read-only Testnet verification (checks persisted receipts, exit codes 0 / 1 / 2, and diagnostics)
node scripts/verify-judge.mjs
```

---

## Running the Web Inspector (Loopback Safe Defaults)

```bash
./target/release/redline serve --port 8787
```

Open `http://127.0.0.1:8787/`. By default, `redline serve`:
- Binds strictly to **`127.0.0.1`** (override explicitly with `--bind`).
- Enforces **same-origin CORS** (no permissive `*`; configure explicitly with `--allow-origin`).
- **Rejects `rpc_url` and `network_passphrase` overrides** on both `/api/caps` and `/api/analyze` unless `--allow-custom-rpc` is explicitly passed in local mode (always disabled under `--hosted`).
- Disables HTTP redirects on RPC requests, caps request bodies (`256 KB`), bounds JSON depth (`16`), bounds concurrency (`--max-concurrency 4`, `--max-queue 16`), and enforces per-request timeouts (`--timeout-secs 25`).

No wallet connection, login, or private keys are required.

---

## CLI & CI Example

```bash
# Live Protocol 30 network caps
./target/release/redline caps --network mainnet

# Event-batch check with JSON output (exit 1 on overflow, exit 0 when reduced to 14 on same function)
# --fn is an alias for --function; omitting --source uses the public genesis key for read-only estimates
./target/release/redline check --network testnet \
  --contract CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM \
  --fn emit_events --args '[{"type":"u32","value":18},{"type":"u32","value":1024}]' \
  --source GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO --json

# Two-caller check. Repeat with AUDITOR in --args-b only.
./target/release/redline check --network testnet \
  --contract CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX \
  --fn grant_role_racy \
  --args '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}]' \
  --source GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO \
  --concurrency --reverse-order \
  --args-b '[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}]' \
  --source-b GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG
```

The example starts with a passing 14-event Testnet fixture. Change the count to 18 to exercise the failure path. Replace the fixture with your own contract and inputs before using the job to gate your project. See [`examples/redline-ci.yml`](./examples/redline-ci.yml) for a GitHub Actions workflow that runs offline tests first, attaches `redline-report.json`, and blocks merges on exit `1` and exit `2` with distinct alerts.

See [`CLAIMS.md`](./CLAIMS.md) for measured-only evidence, event-byte accounting notes, and scope limitations.

## License

MIT — see [`LICENSE`](./LICENSE).

## Reproducing the browser checks

For a local browser check without a Stellar connection, start the inspector and run `cd web && node test-layout.mjs` with Chrome installed. It uses archived reports and synthetic variations to test narrow tables, small overflows, memory shares and replay labels. Set `REDLINE_URL` if the inspector runs on another port.

For an intermittent RPC issue, run a CLI check with `REDLINE_RPC_TIMING=1` to log RPC method names and elapsed milliseconds to stderr. Redline checks the endpoint network and protocol, then uses the ledger number and close time from a healthy RPC response when version information is available. Older endpoints without those fields use the full ledger response. A timed-out check is inconclusive.

### Live browser checks

With the release server serving the latest web build on port 8787, run `cd web && npm run test:ui` in a second terminal. This uses installed Chrome and read-only live Testnet calls. Override the base address with `REDLINE_URL`. The suite checks verdict colors, all nine examples at four widths, both caller orders, 9/14/15/18 events, the overflow meter and memory shares, a controlled outage after a successful rerun, invalid arguments and clearing stale custom results.

To test **Verify Redline** on the same server, run `REDLINE_URL=http://127.0.0.1:8787 node web/test-verify.mjs` from the repository root. This covers seven live checks, then uses simulated responses to exercise throttling, missing evidence, changed measurements and cancellation.

The live judge verifier exits 1 for failed assertions and 2 if evidence is unavailable without another failure. A missing receipt cannot produce a clean run.
