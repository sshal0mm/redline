// Read-only. These methods establish RPC identity, never historical deployment or behavior.
const endpoints = [
  [
    "testnet",
    "https://soroban-testnet.stellar.org",
    "Test SDF Network ; September 2015",
  ],
  [
    "mainnet",
    "https://mainnet.sorobanrpc.com",
    "Public Global Stellar Network ; September 2015",
  ],
];
async function read(url, method) {
  const res = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method }),
    signal: AbortSignal.timeout(15000),
  });
  if (!res.ok) throw Error("HTTP " + res.status);
  const { result, error } = await res.json();
  if (!result) throw Error(error?.message ?? "Missing RPC result");
  return result;
}
const observations = [];
for (const [network, url, expected] of endpoints) {
  try {
    const identity = await read(url, "getNetwork");
    const version = await read(url, "getVersionInfo");
    if (
      identity.passphrase !== expected ||
      !version.commitHash ||
      identity.protocolVersion !== version.protocolVersion
    )
      throw Error("Network or version could not be established");
    observations.push({
      network,
      url,
      identity,
      version,
      matchesNovemberRelease:
        version.commitHash === "6b6ec60c8bde5a93984b6290065d3882d384b25d",
    });
  } catch (e) {
    observations.push({ network, url, error: e.message });
    process.exitCode = 2;
  }
}
console.log(
  JSON.stringify(
    { observedAt: new Date().toISOString(), observations },
    null,
    2,
  ),
);
