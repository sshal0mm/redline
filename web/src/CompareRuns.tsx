import type { RedlineReport } from "./types";
export function snapshot(r: RedlineReport, description: string) {
  return {
    description,
    target: r.target,
    network: r.network,
    protocol: r.protocol_version,
    ledger: r.latest_ledger,
    at: r.provenance.analyzed_at_utc,
    digest: r.provenance.input_digest,
    verdict: r.overall_verdict,
    rpc: r.rpc_sim.verdict,
    concurrency: r.concurrency?.verdict,
    limits: r.limits.map(
      ({ config_key, name, unit, status, measured, limit }) => ({
        config_key,
        name,
        unit,
        status,
        measured,
        limit,
      }),
    ),
  };
}
type Mark = ReturnType<typeof snapshot>;
export function CompareRuns({
  description,
  baseline,
  current,
  onPin,
  onClear,
}: {
  description: string;
  baseline: Mark | null;
  current: RedlineReport | null;
  onPin: () => void;
  onClear: () => void;
}) {
  if (!baseline && !current) return null;
  const now = current && snapshot(current, description);
  const valid =
    current?.completeness.status === "COMPLETE" &&
    current.invocation.status === "SUCCEEDED";
  const label = (m: Mark) => (
    <div>
      <strong data-verdict={m.verdict}>{m.verdict}</strong> · {m.network} P
      {m.protocol} · Ledger {m.ledger}
      <br />
      <strong>{m.description}</strong>{" "}
      <span title={m.target}>
        {m.target.length > 40
          ? m.target.slice(0, 6) + "…" + m.target.split("::")[0].slice(-6)
          : m.target}
      </span>
      <br />
      RPC{" "}
      <span
        data-verdict={
          m.rpc === "GREEN" ? "PASS" : m.rpc === "ERROR" ? "FAIL" : ""
        }
      >
        {m.rpc === "GREEN" ? "Passed" : m.rpc}
      </span>{" "}
      · {m.concurrency ?? "Single call"}
      <br />
      {m.at} · Input {m.digest?.slice(0, 12)}
    </div>
  );
  return (
    <section className="rl-compare">
      <div className="v-actions">
        <strong>
          {baseline ? "Compare runs" : "Compare with another run"}
        </strong>
        <div>
          {valid && (
            <button className="rl-link" onClick={onPin}>
              {baseline ? "Replace baseline" : "Pin as baseline"}
            </button>
          )}
          {baseline && (
            <button className="rl-link" onClick={onClear}>
              Clear baseline
            </button>
          )}
        </div>
      </div>
      {!baseline ? (
        <p>
          Pin a completed check, edit your inputs and run again. Only the
          summary stays in this tab.
        </p>
      ) : !now ? (
        <p>
          Baseline saved · {baseline.network} · Ledger {baseline.ledger}. Run a
          check to compare.
        </p>
      ) : (
        <>
          <div className="rl-pair">
            <div>
              <small>BASELINE</small>
              {label(baseline)}
            </div>
            <div>
              <small>CURRENT</small>
              {label(now)}
            </div>
          </div>
          {!valid ? (
            <p>
              Current execution incomplete or reverted. No resource comparison
              available.
            </p>
          ) : (
            <>
              <p>
                {baseline.network !== now.network ||
                baseline.target !== now.target ||
                baseline.protocol !== now.protocol
                  ? "Contract, method, network or protocol differs. "
                  : ""}
                Measurements use each run’s own network state.{" "}
                {baseline.concurrency || now.concurrency
                  ? "Resource figures cover the first call only."
                  : ""}
              </p>
              <div
                className="rl-grid"
                tabIndex={0}
                role="region"
                aria-label="Resource comparison"
              >
                <table>
                  <thead>
                    <tr>
                      <th>Resource</th>
                      <th>Baseline</th>
                      <th>Current</th>
                      <th>Change</th>
                    </tr>
                  </thead>
                  <tbody>
                    {now.limits.map((row) => {
                      const prev = baseline.limits.find(
                        (l) =>
                          l.config_key === row.config_key &&
                          l.unit === row.unit,
                      );
                      const delta =
                        prev &&
                        prev.status !== "INCOMPLETE" &&
                        row.status !== "INCOMPLETE"
                          ? row.measured - prev.measured
                          : null;
                      return (
                        <tr key={row.config_key}>
                          <td>
                            {row.name} · {row.unit}
                          </td>
                          {[prev, row].map((v, i) => (
                            <td key={i} data-verdict={v?.status}>
                              {v && v.status !== "INCOMPLETE"
                                ? v.measured.toLocaleString("en-US")
                                : "—"}
                            </td>
                          ))}
                          <td>
                            {delta === null
                              ? "—"
                              : delta.toLocaleString("en-US", {
                                  signDisplay: "exceptZero",
                                })}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </>
      )}
    </section>
  );
}
