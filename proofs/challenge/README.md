# Additional Testnet checks · 26 December 2026

A one-byte input change can cost more than one byte. With 16 events, payloads of 937 and 940 bytes both filled the 16,384-byte budget exactly. A payload of 941 bytes brought the total to 16,448 bytes because each payload is padded to a multiple of four.

We checked the release binary and core source hashes against the same local manifest before the Gemini run. A fresh Antigravity session received [the fixture rules](prompt.txt) and produced [these inputs and predictions](gemini.json) before execution. The session was asked to use no tools or previous context. We ran the same CLI harness for both sets.

| Source | Matched | Mismatches | Unavailable |
| --- | ---: | ---: | ---: |
| [Developer cases](../../scripts/challenges.json) · [results](results.jsonl) | 11 | 0 | 0 |
| [Gemini cases](gemini.json) · [results](gemini-results.jsonl) | 11 | 0 | 0 |

Two event inputs repeat across sets (16 × 940 and 8 × 1,965). Several grant cases also exercise similar patterns under different role names. These are fixture regression checks with supplied rules. They do not measure accuracy on arbitrary contracts or human adoption.

Each event check compares the expected byte count, cap, verdict and exit code. Each grant check covers both orders, including a control on the original state. Repeated writes to a membership key can show contention while both replays succeed. A race requires evidence of invalidated access. The logs are read-only CLI observations, separate from the [six recorded Testnet receipts](../../CLAIMS.md).

From the repository root with Node and Rust installed, run

```sh
cargo build --release --locked -p redline-cli
node scripts/challenge.mjs
node scripts/challenge.mjs proofs/challenge/gemini.json
```

The harness exits 1 on mismatch and 2 if only unavailable cases prevent completion. Testnet resets or protocol changes may prevent reproduction.
