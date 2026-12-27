# When does a shared write break a grant?

We compiled [OpenZeppelin’s role enumeration helper](https://github.com/OpenZeppelin/stellar-contracts/blob/bb10b0a51dd331e6cacb6adf7bf87b706e413a12/packages/access/src/access_control/storage.rs#L668-L698) unchanged through a [minimal contract](harness/src/lib.rs). Two accounts start with an empty role list. Only the second role changes between cases.

| Roles | Shared writes | Second call in both orders |
| --- | --- | --- |
| WLISTED and WLISTED | ExistingRoles, role count and slot 0 | Traps on undeclared slot 1. Fresh preparation succeeds. |
| WLISTED and AUDITOR | ExistingRoles | Succeeds with its original keys. Redline reports contention. |

In each order, the second call first succeeds on unchanged state with its declared keys enforced. We then apply the first call’s writes locally and enforce those same keys again. The different-role control matters because a service that queued every shared write would also queue the successful pair.

## Reproduce

From the repository root with Rust, the wasm32v1-none target, Stellar CLI (tested with 30.1.0), curl and tar installed, run

```sh
sh proofs/openzeppelin/check.sh
```

The script downloads the pinned source, builds the adapter using its lockfile and runs [the assertions](../../crates/redline-core/tests/support/oz_replay.rs). Look for two RESULT lines and one passing test. The [recorded output](results.json) includes both order traces per case. Network access is needed for source and dependency downloads. The replay itself runs in memory.

This isolates the storage behavior described in [OpenZeppelin #752](https://github.com/OpenZeppelin/stellar-contracts/issues/752). It skips authorization and uses a synthetic Protocol 30 ledger. The recovery assertion checks successful execution. The final membership decoder used for Redline’s own fixture does not cover this storage schema. No Mainnet incident replay, fee measurement or new transaction receipt is claimed.
