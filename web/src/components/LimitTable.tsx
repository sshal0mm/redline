import type { LimitCheck } from "../types";

interface LimitTableProps {
  limits: LimitCheck[];
  protocolVersion: number;
  latestLedger: number;
  network: string;
}

function fmtNum(n: number): string {
  return n.toLocaleString("en-US");
}

function statusMeta(status: string): { label: string; cls: string; barCls: string } {
  if (status === "FAIL") return { label: "FAIL (over cap)", cls: "fail", barCls: "fail" };
  if (status === "INCOMPLETE") return { label: "INCOMPLETE", cls: "warn", barCls: "warn" };
  return { label: "PASS", cls: "pass", barCls: "" };
}

export function LimitTable({ limits, protocolVersion, latestLedger, network }: LimitTableProps) {
  const failedCount = limits.filter((c) => c.status === "FAIL").length;
  const incompleteCount = limits.filter((c) => c.status === "INCOMPLETE").length;

  const summaryParts = [];
  if (failedCount > 0) summaryParts.push(`${failedCount} breached`);
  if (incompleteCount > 0) summaryParts.push(`${incompleteCount} incomplete`);
  if (summaryParts.length === 0) summaryParts.push("No caps breached");

  return (
    <section className="panel" aria-label="Network hard-limit checks">
      <div className="panel-header">
        <h2>Protocol {protocolVersion} hard-limit checks</h2>
        <span className="panel-header-meta mono">
          {summaryParts.join(", ")} | {network} caps from ledger {fmtNum(latestLedger)}
        </span>
      </div>
      <div className="table-wrap">
        <p className="inspector-help">RPC history describes past simulation checks. Stellar Core still enforces the cap even when simulation misses it.</p>
        <table className="limit-grid">
          <thead>
            <tr>
              <th>Limit</th>
              <th>Measured / Cap</th>
              <th>Headroom</th>
              <th>Utilization</th>
              <th>RPC history</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {limits.map((c) => {
              const sm = statusMeta(c.status);
              const barWidth = Math.min(Math.max(c.utilization_pct, 0.5), 100);
              const barClass =
                c.status !== "PASS"
                  ? sm.barCls
                  : c.utilization_pct >= 75
                  ? "warn"
                  : "";
              return (
                <tr
                  key={c.config_key}
                  className={c.status === "FAIL" ? "row-fail" : c.status === "INCOMPLETE" ? "row-warn" : ""}
                >
                  <td data-label="Limit">
                    <div className="limit-name">{c.name}</div>
                    <div className="limit-key">{c.config_key}</div>
                    {c.status !== "PASS" && c.detail && (
                      <div className="limit-detail">{c.detail}</div>
                    )}
                  </td>
                  <td data-label="Measured / cap" className="mono">
                    {c.status === "INCOMPLETE"
                      ? `n/a / ${fmtNum(c.limit)} ${c.unit}`
                      : `${fmtNum(c.measured)} / ${fmtNum(c.limit)} ${c.unit}`}
                    {c.overage > 0 && (
                      <div className="limit-overage mono">+{fmtNum(c.overage)} {c.unit} over</div>
                    )}
                  </td>
                  <td data-label="Headroom" className="bar-cell">
                    <span className="mono">{c.status === "INCOMPLETE" ? "Unknown" :
                      fmtNum(Math.abs(c.limit - c.measured)) + " " + c.unit + (c.measured > c.limit ? " over" : " left")}</span>
                    <div className="bar-track" aria-label={`${c.name} utilization ${c.utilization_pct}%`}>
                      <div
                        className={`bar-fill ${barClass}`}
                        style={{ width: `${c.measured === 0 || c.status === "INCOMPLETE" ? 0 : barWidth}%` }}
                      />
                    </div>
                  </td>
                  <td data-label="Utilization" className="mono">{c.status === "INCOMPLETE" ? "n/a" : `${c.utilization_pct.toFixed(2)}%`}</td>
                  <td data-label="RPC history" className={`status-cell ${c.rpc_enforced_historically ? "muted" : "warn"}`}>
                    {c.rpc_enforced_historically ? "RPC checked" : "RPC missed"}
                  </td>
                  <td data-label="Status" className={`status-cell ${sm.cls}`}>
                    {sm.label}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
