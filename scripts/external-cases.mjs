// Public no-argument reads only. Preserve failed and inconclusive observations.
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";
const fixtures = JSON.parse(
  readFileSync(new URL("../proofs/phase2-external.json", import.meta.url)),
);
for (const [id, fixture] of Object.entries(fixtures)) {
  const { network, target } = fixture;
  const contract = target.split("::")[0];
  const methods = id.startsWith("blend")
    ? ["get_config", "get_reserve_list"]
    : ["assets", "decimals", "resolution", "last_timestamp"];
  for (const method of methods) {
    const args = [
      "check",
      "--network",
      network,
      "--contract",
      contract,
      "--fn",
      method,
      "--json",
    ];
    const proc = spawnSync(
      fileURLToPath(new URL("../target/release/redline", import.meta.url)),
      args,
      { encoding: "utf8", timeout: 45000 },
    );
    let r;
    try {
      r = JSON.parse(proc.stdout);
    } catch {}
    const complete =
      r?.completeness?.status === "COMPLETE" &&
      r.network === network &&
      r.target === contract + "::" + method &&
      r.rpc_sim?.verdict === "GREEN" &&
      r.invocation?.status === "SUCCEEDED" &&
      r.limits?.length === 10 &&
      [0, 1].includes(proc.status) &&
      proc.status === r.exit_code;
    if (!complete) process.exitCode = 2;
    else if (proc.status === 1 && !process.exitCode) process.exitCode = 1;
    console.log(
      JSON.stringify({
        network,
        contract,
        method,
        exit: proc.status,
        observed: r?.overall_verdict,
        complete: !!complete,
        at: r?.provenance?.analyzed_at_utc,
        protocol: r?.protocol_version,
        ledger: r?.latest_ledger,
        stateReads: [
          r?.provenance?.state_read_ledger_min,
          r?.provenance?.state_read_ledger_max,
        ],
        rpc: r?.rpc_sim?.verdict,
        invocation: r?.invocation?.status,
        summary: r?.verdict_summary,
        warnings: r?.warnings?.map((w) => w.code),
        limits: r?.limits?.map(({ config_key, measured, limit, status }) => ({
          config_key,
          measured,
          limit,
          status,
        })),
      }),
    );
  }
}
