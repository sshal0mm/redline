import { CheckProgress } from "./CheckProgress";
import { useEffect, useRef, useState } from "react";
import type { RedlineReport } from "../types";

interface BatchComparePanelProps {
  apiOnline: boolean;
  apiBase: string;
  baselineReport: RedlineReport;
  contract: string;
  source: string;
  network: string;
}

interface BatchRun {
  count: number;
  status: "loading" | "ok" | "error";
  report?: RedlineReport;
  error?: string;
}

function fmtNum(n: number): string {
  return n.toLocaleString("en-US");
}

export function BatchComparePanel({
  apiOnline,
  apiBase,
  baselineReport,
  contract,
  source,
  network,
}: BatchComparePanelProps) {
  const [runs, setRuns] = useState<Record<number, BatchRun>>({});
  const [customCount, setCustomCount] = useState("9");
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const reqIdRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      abortRef.current?.abort();
    };
  }, []);

  function cliFor(count: number): string {
    return `redline check --network ${network} --contract ${contract} --fn emit_events --args '[{"type":"u32","value":${count}},{"type":"u32","value":1024}]' --source ${source}`;
  }

  async function runCounts(counts: number[]) {
    abortRef.current?.abort();
    const ac = new AbortController();
    abortRef.current = ac;
    const myId = ++reqIdRef.current;

    setRuns((prev) => {
      const copy = { ...prev };
      for (const c of counts) {
        copy[c] = { count: c, status: "loading" };
      }
      return copy;
    });

    for (const c of counts) {
      try {
        const resp = await fetch(`${apiBase}/api/analyze`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          signal: ac.signal,
          body: JSON.stringify({
            network,
            contract,
            function: "emit_events",
            args: [
              { type: "u32", value: c },
              { type: "u32", value: 1024 },
            ],
            source,
            concurrency: false,
          }),
        });
        const data = await resp.json();
        if (myId !== reqIdRef.current) return;
        if (!resp.ok) {
          setRuns((prev) => ({
            ...prev,
            [c]: {
              count: c,
              status: "error",
              error: data.error || `HTTP ${resp.status}`,
            },
          }));
        } else {
          setRuns((prev) => ({
            ...prev,
            [c]: { count: c, status: "ok", report: data as RedlineReport },
          }));
        }
      } catch (err) {
        if (myId !== reqIdRef.current) return;
        if (err instanceof DOMException && err.name === "AbortError") return;
        setRuns((prev) => ({
          ...prev,
          [c]: {
            count: c,
            status: "error",
            error: err instanceof Error ? err.message : String(err),
          },
        }));
      }
    }
  }

  async function copyText(key: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1500);
    } catch {
      setCopiedKey(null);
    }
  }

  const orderedCounts = Array.from(
    new Set([15, 14, ...Object.keys(runs).map((k) => Number(k))]),
  ).sort((a, b) => b - a);
  const anyLoading = Object.values(runs).some((r) => r.status === "loading");
  const baselineCap = baselineReport.caps.tx_max_contract_events_size_bytes;

  return (
    <section
      className="panel"
      aria-label="Try a smaller batch on the same emit_events function"
    >
      <div className="panel-header">
        <div>
          <h2>Try a smaller batch</h2>
          <span className="panel-header-meta">
            Keep the payload at 1,024 bytes and vary the event count.
          </span>
        </div>
        <div className="hero-actions">
          <button
            type="button"
            className="btn-primary"
            disabled={anyLoading || !apiOnline}
            onClick={() => runCounts([14, 15])}
          >
            {anyLoading ? "Testing live..." : "Test 14 & 15 events live"}
          </button>
        </div>
      </div>

      <div className="conc-body">
        {anyLoading && <CheckProgress />}
        {!apiOnline && (
          <div className="inline-note">
            Live API is offline, so 14 and 15 have not been re-run in this
            session. Start <code>redline serve</code> to run live comparisons,
            or copy the CLI commands below.
          </div>
        )}

        <div className="table-wrap">
          <table className="batch">
            <thead>
              <tr>
                <th>Event count</th>
                <th>Events XDR / Cap</th>
                <th>RPC sim</th>
                <th>Redline verdict</th>
                <th>Network receipt</th>
                <th>Provenance / CLI</th>
              </tr>
            </thead>
            <tbody>
              <tr
                className={
                  baselineReport.overall_verdict === "FAIL" ? "row-fail" : ""
                }
              >
                <td data-label="Events" className="mono">
                  <strong>18</strong> (original)
                </td>
                <td data-label="Encoded / limit" className="mono">
                  {fmtNum(baselineReport.events_size_bytes)} /{" "}
                  {fmtNum(baselineCap)} B
                  {baselineReport.events_size_bytes > baselineCap && (
                    <div className="limit-overage mono">
                      +
                      {fmtNum(
                        Math.max(
                          0,
                          baselineReport.events_size_bytes - baselineCap,
                        ),
                      )}{" "}
                      B over
                    </div>
                  )}
                </td>
                <td data-label="RPC" className={`status-cell ${baselineReport.rpc_sim.verdict === "GREEN" ? "pass" : baselineReport.rpc_sim.verdict === "ERROR" ? "fail" : "warn"}`}>
                  {baselineReport.rpc_sim.verdict}
                </td>
                <td data-label="Redline" className={`status-cell ${baselineReport.overall_verdict === "PASS" ? "pass" : baselineReport.overall_verdict === "FAIL" ? "fail" : "warn"}`}>
                  {baselineReport.overall_verdict} (exit{" "}
                  {baselineReport.exit_code})
                </td>
                <td data-label="Receipt" className="limit-key">
                  Historical only
                </td>
                <td
                  data-label="Source"
                  className="mono"
                  style={{ fontSize: "var(--text-sm)" }}
                >
                  Ledger {fmtNum(baselineReport.latest_ledger)}
                </td>
              </tr>

              {orderedCounts.map((count) => {
                const run = runs[count];
                const rep = run?.report;
                const overage = rep
                  ? Math.max(
                      0,
                      rep.events_size_bytes -
                        rep.caps.tx_max_contract_events_size_bytes,
                    )
                  : 0;
                const isPass = rep?.overall_verdict === "PASS";
                const isFail = rep?.overall_verdict === "FAIL";
                return (
                  <tr
                    key={count}
                    className={
                      rep
                        ? isFail
                          ? "row-fail"
                          : isPass
                            ? "row-pass"
                            : "row-warn"
                        : ""
                    }
                  >
                    <td data-label="Events" className="mono">
                      <strong>{count}</strong>
                    </td>
                    <td data-label="Encoded / limit" className="mono">
                      {run?.status === "loading" && "Running live..."}
                      {run?.status === "error" && (
                        <span className="limit-overage">{run.error}</span>
                      )}
                      {!run && "Not yet tested live"}
                      {rep && (
                        <>
                          {fmtNum(rep.events_size_bytes)} /{" "}
                          {fmtNum(rep.caps.tx_max_contract_events_size_bytes)} B
                          {overage > 0 && (
                            <div className="limit-overage mono">
                              +{fmtNum(overage)} B over
                            </div>
                          )}
                        </>
                      )}
                    </td>
                    <td
                      data-label="RPC"
                      className={`status-cell ${rep?.rpc_sim.verdict === "GREEN" ? "pass" : rep?.rpc_sim.verdict === "ERROR" ? "fail" : rep ? "warn" : "muted"}`}
                    >
                      {rep ? rep.rpc_sim.verdict : "—"}
                    </td>
                    <td
                      data-label="Redline"
                      className={`status-cell ${isPass ? "pass" : isFail ? "fail" : rep ? "warn" : "muted"}`}
                    >
                      {rep
                        ? `${rep.overall_verdict} (exit ${rep.exit_code})`
                        : run?.status === "error"
                          ? "UNAVAILABLE"
                          : "—"}
                    </td>
                    <td data-label="Receipt" className="limit-key">
                      No receipt for this input
                    </td>
                    <td data-label="Source">
                      <div
                        style={{
                          display: "flex",
                          alignItems: "center",
                          gap: 8,
                          flexWrap: "wrap",
                        }}
                      >
                        {rep && (
                          <span
                            className="mono"
                            style={{
                              fontSize: "var(--text-sm)",
                              color: "var(--muted)",
                            }}
                          >
                            L{fmtNum(rep.latest_ledger)}
                          </span>
                        )}
                        <button
                          type="button"
                          className="btn-secondary btn-sm"
                          onClick={() =>
                            copyText(`cli-${count}`, cliFor(count))
                          }
                        >
                          {copiedKey === `cli-${count}`
                            ? "Copied CLI"
                            : "Copy CLI"}
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>

        <form
          className="inline-batch-form"
          onSubmit={(e) => {
            e.preventDefault();
            const parsed = Number.parseInt(customCount, 10);
            if (Number.isFinite(parsed) && parsed >= 1 && parsed <= 100) {
              runCounts([parsed]);
            }
          }}
        >
          <label
            htmlFor="rl-custom-batch"
            style={{ fontSize: "var(--text-sm)", fontWeight: 600 }}
          >
            Test another event count:
          </label>
          <input
            id="rl-custom-batch"
            type="number"
            min={1}
            max={100}
            value={customCount}
            onChange={(e) => setCustomCount(e.target.value)}
            style={{ width: 90 }}
          />
          <button
            type="submit"
            className="btn-secondary"
            disabled={anyLoading || !apiOnline}
          >
            Run count
          </button>
        </form>

        <div className="rec-box">
          <div
            style={{
              fontSize: "var(--text-sm)",
              fontWeight: 600,
              marginBottom: 4,
            }}
          >
            If you split the batch
          </div>
          <p style={{ margin: 0, fontSize: "var(--text-sm)" }}>
            Try 9 + 9 for more room than 14 + 4 with the same two calls.
            Use Run count to check 9 against current limits. Split only if the
            second call can fail independently. Recheck when payloads or topics change.
          </p>
        </div>
      </div>
    </section>
  );
}
