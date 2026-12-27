# Read-only checks on Blend and Reflector

27 December 2026 UTC · Protocol 30 · [Machine-readable measurements](external-2026-12-27.jsonl) · [Reproduction script](../scripts/external-cases.mjs)

**Can Redline inspect existing contracts without a wallet?** We selected the three external deployments in our [earlier inspection](phase2-external.json) and expanded coverage from three calls to ten. We chose public, parameterless reads to avoid credentials, caller-dependent mutations and account setup. We kept every result. Redline never signed or submitted these calls.

## What the readings mean

- **Blend V2.** A lending dashboard needs pool configuration and a list of reserves. Reading the list used 10,767 more CPU instructions than reading the configuration in this sample. Neither method approached the 400 million instruction cap. These measurements say nothing about a deposit or borrow operation.
- **Reflector.** A price client can read supported assets, precision, resolution and the most recent timestamp. On Mainnet, listing assets used 695,593 instructions versus 646,945 for precision. These are observations of two different methods. They do not measure price quality or oracle freshness.
- **Limits.** All ten invocations passed RPC and Redline’s ten resource checks. Four observations read state across two ledgers. No new failure, endorsement or usage by these teams is implied. The same-role race and event overflow are separate controlled examples on Redline contracts.

## Recorded measurements

CPU is in instructions. Memory is in bytes. Caps came from the indicated ledger. The last column shows the ledger span for state reads. A range is a moving-head warning.

| Deployment | Method | Caps ledger | CPU | Memory | State reads |
|---|---|---:|---:|---:|---|
| Blend V2 Testnet | `get_config` | 6,463,503 | 721,872 | 1,274,123 | 6,463,503 |
| Blend V2 Testnet | `get_reserve_list` | 6,463,503 | 732,639 | 1,274,524 | 6,463,503–6,463,504 |
| Reflector Testnet | `assets` | 6,463,504 | 706,208 | 239,615 | 6,463,504 |
| Reflector Testnet | `decimals` | 6,463,504 | 657,560 | 229,118 | 6,463,504 |
| Reflector Testnet | `resolution` | 6,463,504 | 658,022 | 229,238 | 6,463,504–6,463,505 |
| Reflector Testnet | `last_timestamp` | 6,463,505 | 658,982 | 229,258 | 6,463,505 |
| Reflector Mainnet | `assets` | 66,209,943 | 695,593 | 237,599 | 66,209,942–66,209,943 |
| Reflector Mainnet | `decimals` | 66,209,943 | 646,945 | 227,182 | 66,209,943 |
| Reflector Mainnet | `resolution` | 66,209,944 | 647,407 | 227,302 | 66,209,944 |
| Reflector Mainnet | `last_timestamp` | 66,209,943 | 648,367 | 227,322 | 66,209,943–66,209,944 |

## Deployments

- Blend V2 Testnet · [`CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF`](https://stellar.expert/explorer/testnet/contract/CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF)
- Reflector Testnet · [`CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63`](https://stellar.expert/explorer/testnet/contract/CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63)
- Reflector Mainnet · [`CAFJZQWSED6YAWZU3GWRTOCNPPCGBN32L7QV43XX5LZLFTK6JLN34DLN`](https://stellar.expert/explorer/public/contract/CAFJZQWSED6YAWZU3GWRTOCNPPCGBN32L7QV43XX5LZLFTK6JLN34DLN)

## Repeat the checks

In **Custom inspector → Single call**, choose the network, paste a contract ID, enter a method from its row, set the argument array to `[]` and leave the source blank. Run the check. Pin it as a baseline, then change the method on that contract and run again.

Or run from the repository root with Rust and Node.js installed.

```sh
cargo build -p redline-cli --release --locked
node scripts/external-cases.mjs
```

The script emits one JSON line per case. Exit 0 means all checks completed and passed. Exit 1 indicates a completed violation. Exit 2 means one or more observations were unavailable or incomplete. Ledger state and costs can change. Testnet resets may invalidate contract IDs.
