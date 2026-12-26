# Event-size preflight on Stellar

Checked 26 December 2026. [Full Orbit opened on 14 December](https://www.risein.com/programs/stellar-hacks-full-orbit).

**Finding.** The public RPC release from before the event still exhibits the event-size simulation mismatch on Testnet. Both endpoints checked today run that release. These results establish the behavior of the tested build and the identity of two endpoints today. They cannot reconstruct every provider’s deployment on opening day.

| Date | Evidence | Interpretation |
|---|---|---|
| 28 Aug | [Stellar RPC issue 964](https://github.com/stellar/stellar-rpc/issues/964) | A successful simulation preceded an event-size failure. |
| 9 Sep | [Soroban environment issue 1734](https://github.com/stellar/rs-soroban-env/issues/1734) | Broader request for simulation limit enforcement. Check each limit independently. |
| 12 Nov | [RPC v30.0.1](https://github.com/stellar/stellar-rpc/releases/tag/v30.0.1) | The [release tag](https://api.github.com/repos/stellar/stellar-rpc/git/ref/tags/v30.0.1) points to commit 6b6ec60c8bde5a93984b6290065d3882d384b25d. |
| 20 Nov | [OpenZeppelin PR 896](https://github.com/OpenZeppelin/stellar-contracts/pull/896) | Reduced policy event payloads. This addressed one contract-side trigger. Other contracts can still emit too many bytes in aggregate. |
| 26 Dec | [RPC responses](network-versions-2026-12-26.json) | Both endpoints returned the November commit, Core 30.0.0 and protocol 30. |
| 26 Dec | [Testnet receipt](https://stellar.expert/explorer/testnet/tx/fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86) | RPC passed the 18-event call. Redline counted 19,944 bytes. Core stopped on event 15 at 16,620 bytes against the 16,384-byte cap. |

**Mainnet scope.** The matching binary is evidence that the same simulation code is deployed on the checked Mainnet endpoint. No equivalent oversized call was executed on Mainnet. The recorded Reflector asset read establishes only ordinary read compatibility. The [role enumeration race](https://github.com/OpenZeppelin/stellar-contracts/issues/752) is a separate state-dependent contract pattern. Redline reproduces the pattern on its own Testnet fixture.

**Recheck.** From the project root, build the release binary, run `node scripts/check-network-versions.mjs` and compare the output with the saved observations. Run `node scripts/verify-judge.mjs` for receipt checks and fresh simulations. A missing historical receipt is unavailable evidence. A future RPC rejection of the 18-event call would invalidate the current mismatch demonstration. Keep historical observations dated and rerun before recording a live demo.
