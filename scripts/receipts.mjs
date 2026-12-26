// Only the 6 transactions actually persisted on Testnet ledgers.
// Note: write_blob (7cd78129...) and write_many (3e88f9b5...) were pre-inclusion
// SEND_ERROR rejections (txSorobanInvalid, -17) and have NO persisted ledger transaction.
export const PERSISTED_TX_CHECKS = [
  {
    label: "emit_events (18x1024) — stellar-rpc#964",
    hash: "fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86",
    expectStatus: "FAILED",
    expectSubstring: "total events size exceeds network config maximum",
  },
  {
    label: "emit_safe baseline",
    hash: "b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 racy Tx A",
    hash: "4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 racy Tx B (footprint trap)",
    hash: "b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d",
    expectStatus: "FAILED",
    expectSubstring:
      "trying to access contract data key outside of the footprint",
  },
  {
    label: "OZ#752 safe Tx A",
    hash: "d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
  {
    label: "OZ#752 safe Tx B",
    hash: "2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e",
    expectStatus: "SUCCESS",
    expectSubstring: null,
  },
];
