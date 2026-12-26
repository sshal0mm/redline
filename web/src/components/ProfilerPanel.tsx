import { useState } from "react";
import type { CallFrame, CostCategoryRow } from "../types";

interface ProfilerPanelProps {
  flamegraph: CallFrame[];
  costBreakdown: CostCategoryRow[];
  returnValue: string | null;
}

function fmtNum(n: number): string {
  return n.toLocaleString("en-US");
}

function fmtBytes(n: number): string {
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MiB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${n} B`;
}

export function ProfilerPanel({ flamegraph, costBreakdown, returnValue }: ProfilerPanelProps) {
  const [metric, setMetric] = useState<"cpu" | "mem">("cpu");

  // Archived reports used peak usage as the denominator. Recompute from raw charges.
  const charges = costBreakdown.reduce((total, row) => total + row.mem, 0);
  const topFrames = [...flamegraph]
    .sort((a, b) =>
      metric === "cpu" ? b.total_cpu - a.total_cpu : b.total_mem - a.total_mem
    )
    .slice(0, 12);

  const maxVal = Math.max(
    1,
    ...topFrames.map((f) => (metric === "cpu" ? f.total_cpu : f.total_mem))
  );

  return (
    <section className="panel" aria-label="CPU and memory call profiler">
      <div className="panel-header">
        <h2>Execution flamegraph and metering</h2>
        <div className="segmented" role="tablist" aria-label="Flamegraph metric">
          <button
            type="button"
            role="tab"
            aria-selected={metric === "cpu"}
            className={metric === "cpu" ? "active" : ""}
            onClick={() => setMetric("cpu")}
          >
            CPU instructions
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={metric === "mem"}
            className={metric === "mem" ? "active" : ""}
            onClick={() => setMetric("mem")}
          >
            Linear memory
          </button>
        </div>
      </div>

      <p className="inspector-help">Frames come from a separate replay that enforces the recorded ledger keys. Nested frames include their children. Use the original run in Resource limits for cap checks.</p>
      {topFrames.length > 0 ? (
        <div className="flame-list">
          {topFrames.map((f, i) => {
            const val = metric === "cpu" ? f.total_cpu : f.total_mem;
            const width = Math.max((val / maxVal) * 100, val > 0 ? 1.5 : 0);
            const barCls =
              metric === "mem"
                ? "mem"
                : f.kind === "contract"
                ? "contract"
                : "";
            return (
              <div className="flame-row" key={`${f.depth}-${f.label}-${i}`}>
                <span
                  className={`flame-label ${f.kind}`}
                  style={{ paddingLeft: `${Math.min(f.depth, 4) * 12}px` }}
                  title={`${f.label} (${f.calls}x)`}
                >
                  {f.label} ({f.calls}x)
                </span>
                <div className="flame-track">
                  <div className={`flame-bar ${barCls}`} style={{ width: `${width}%` }} />
                </div>
                <span className="flame-num">
                  {metric === "cpu" ? `${fmtNum(val)} insns` : fmtBytes(val)}
                </span>
              </div>
            );
          })}
        </div>
      ) : (
        <div style={{ padding: "16px 20px", fontSize: "var(--text-sm)", color: "var(--muted)" }}>
          No TraceHook frames captured for this invocation.
        </div>
      )}

      <div className="table-wrap" style={{ borderTop: "1px solid var(--border)" }}>
        <p className="inspector-help">Top categories by CPU. Memory shares use all {fmtNum(charges)} bytes charged during the original run. Released memory still counts here, so charges can exceed peak usage.</p>
        <table className="profile-grid">
          <thead>
            <tr>
              <th>Cost category</th>
              <th>Iterations</th>
              <th>CPU instructions</th>
              <th>CPU share</th>
              <th>Bytes charged</th>
              <th>Memory share</th>
            </tr>
          </thead>
          <tbody>
            {costBreakdown.slice(0, 8).map((row) => (
              <tr key={row.cost_type}>
                <td data-label="Cost category" className="mono">{row.cost_type}</td>
                <td data-label="Iterations" className="mono">{fmtNum(row.iterations)}</td>
                <td data-label="CPU instructions" className="mono">{fmtNum(row.cpu)}</td>
                <td data-label="CPU share" className="mono">{row.cpu_pct.toFixed(2)}%</td>
                <td data-label="Bytes charged" className="mono">{fmtNum(row.mem)}</td>
                <td data-label="Memory share" className="mono">{(charges ? 100 * row.mem / charges : 0).toFixed(2)}%</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      {returnValue && (
        <div style={{ padding: "12px 20px", borderTop: "1px solid var(--border)" }}>
          <div style={{ fontSize: "var(--text-sm)", color: "var(--muted)", marginBottom: 4 }}>
            Decoded return value
          </div>
          <pre className="code-block" style={{ maxHeight: 110, overflowY: "auto" }}>
            {returnValue}
          </pre>
        </div>
      )}
    </section>
  );
}
