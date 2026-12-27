import type { ConcurrencyReport } from "../types";

interface ConcurrencyPanelProps {
  report: ConcurrencyReport;
  verifiedTxA?: string | null;
  verifiedTxB?: string | null;
  persistedOnLedger?: boolean;
}

function verdictCls(v: string): string {
  if (v === "FOOTPRINT_INVALIDATION_RACE" || v === "BUSINESS_LOGIC_REVERT_AFTER_A") return "fail";
  if (v === "CONCURRENCY_SAFE") return "pass";
  return "warn";
}

export function ConcurrencyPanel({
  report,
  verifiedTxA,
  verifiedTxB,
  persistedOnLedger = false,
}: ConcurrencyPanelProps) {
  if (report.order_traces?.length) {
    return <section className="order-list" aria-label="Replay results by order">
      <p className="inspector-help">Both directions tested. Each trace starts from the same initial state.</p>
      {report.order_traces.map(trace => (
        <details key={trace.tested_order} className="deep direction" open={trace.verdict === report.verdict}>
          <summary>{trace.tested_order} · <span className={verdictCls(trace.verdict)}>{trace.verdict}</span></summary>
          <ConcurrencyPanel report={trace} />
        </details>
      ))}
    </section>;
  }
  const [first, second] = report.tested_order === "B -> A" ? ["B", "A"] : ["A", "B"];
  const cls = verdictCls(report.verdict);
  const controlOk = report.tx_b_enforcing_on_s0 === "SUCCESS";
  const b1Ok = report.tx_b_on_s1 === "SUCCESS";
  const b1Cls = b1Ok ? "ok" : report.tx_b_on_s1 === "NOT_RUN" || report.tx_b_on_s1 === "UNKNOWN" ? "warn" : "trapped";

  return (
    <section className="panel" aria-label="Concurrent footprint race analysis">
      <div className="panel-header">
        <h2>Two-caller footprint race analysis (order: {report.tested_order})</h2>
        <span className={`status-cell ${cls}`}>{report.verdict}</span>
      </div>

      <div className="conc-body">
        <p style={{ margin: 0, fontSize: "var(--text-body)", color: "var(--ink)", maxWidth: "74ch" }}>
          {report.summary}
        </p>

        <div className="inspector-help">S0 is the starting state. S1 is a local copy after {first} runs. The frozen footprint is the set of keys {second} declared on S0. The control checks those same keys before any changes.</div>
        <div className="conc-flow conc-flow-4">
          <div className={`conc-step ${report.tx_a_on_s0 === "SUCCESS" ? "ok" : report.tx_a_on_s0 === "TRAPPED" ? "trapped" : "warn"}`}>
            <span className="conc-step-title">1. Caller {first} on S0</span>
            <span className={`conc-step-state ${report.tx_a_on_s0 === "SUCCESS" ? "pass" : report.tx_a_on_s0 === "TRAPPED" ? "fail" : "warn"}`}>
              {report.tx_a_on_s0}
            </span>
            <span className="conc-step-note">
              Apply changes to a local copy of the starting state.
              {persistedOnLedger && verifiedTxA && (
                <>
                  {" "}
                  <a
                    href={`https://stellar.expert/explorer/testnet/tx/${verifiedTxA}`}
                    target="_blank"
                    rel="noreferrer"
                    className="mono"
                  >
                    Receipt {verifiedTxA.slice(0, 8)}...
                  </a>
                </>
              )}
            </span>
          </div>

          <div className={`conc-step ${report.tx_b_on_s0 === "SUCCESS" ? "ok" : report.tx_b_on_s0 === "TRAPPED" ? "trapped" : "warn"}`}>
            <span className="conc-step-title">2. Caller {second} recorded on S0</span>
            <span className={`conc-step-state ${report.tx_b_on_s0 === "SUCCESS" ? "pass" : report.tx_b_on_s0 === "TRAPPED" ? "fail" : "warn"}`}>
              {report.tx_b_on_s0}
            </span>
            <span className="conc-step-note">Save the keys {second} needs before {first} runs.</span>
          </div>

          <div className={`conc-step ${controlOk ? "ok" : report.tx_b_enforcing_on_s0 === "TRAPPED" ? "trapped" : "warn"}`}>
            <span className="conc-step-title">3. Check {second} on S0</span>
            <span className={`conc-step-state ${controlOk ? "pass" : report.tx_b_enforcing_on_s0 === "TRAPPED" ? "fail" : "warn"}`}>
              {report.tx_b_enforcing_on_s0}
            </span>
            <span className="conc-step-note">Test those keys on the unchanged state.</span>
          </div>

          <div className={`conc-step ${b1Cls}`}>
            <span className="conc-step-title">4. Replay {second} on S1</span>
            <span className={`conc-step-state ${b1Ok ? "pass" : b1Cls === "warn" ? "warn" : "fail"}`}>
              {report.tx_b_on_s1}
            </span>
            <span className="conc-step-note">
              Use only the saved keys after {first} runs.
              {persistedOnLedger && verifiedTxB && (
                <>
                  {" "}
                  <a
                    href={`https://stellar.expert/explorer/testnet/tx/${verifiedTxB}`}
                    target="_blank"
                    rel="noreferrer"
                    className="mono"
                  >
                    Receipt {verifiedTxB.slice(0, 8)}...
                  </a>
                </>
              )}
            </span>
          </div>
        </div>

        {report.recovery && <div className="rl-recovered">
          <strong className={report.recovery.status === "SUCCESS" ? "pass" : report.recovery.status === "TRAPPED" ? "fail" : "warn"}>Fresh replay · {report.recovery.status}</strong>
          <p>Redline prepared {second} again on the state after {first} and tested the new footprint locally.
          {report.recovery.indexed_slots && <> Both recipients were verified in slots {report.recovery.indexed_slots.join(" and ")}.</>} No transaction was submitted.</p>
        </div>}
        <div className="rec-box">
          <div style={{ fontSize: "var(--text-sm)", fontWeight: 600, marginBottom: 4 }}>
            Operational recommendation
          </div>
          <p style={{ margin: 0, fontSize: "var(--text-sm)", color: "var(--ink)" }}>
            {report.recommendation}
          </p>
        </div>

        {report.shared_write_keys.length > 0 && (
          <div>
            <div style={{ fontSize: "var(--text-sm)", fontWeight: 600, marginBottom: 6 }}>
              Overlapping write keys (canonical full LedgerKey identity)
            </div>
            <pre className="code-block">{report.shared_write_keys.join("\n")}</pre>
          </div>
        )}

        {report.newly_required_keys.length > 0 && (
          <div>
            <div style={{ fontSize: "var(--text-sm)", fontWeight: 600, marginBottom: 6, color: "var(--red)" }}>
              Keys {second} needs after {first} that were missing from the original footprint
            </div>
            <pre className="code-block trap">{report.newly_required_keys.join("\n")}</pre>
          </div>
        )}

        {(report.missing_footprint_key || report.trap_message) && (
          <div>
            <div style={{ fontSize: "var(--text-sm)", fontWeight: 600, marginBottom: 6, color: "var(--red)" }}>
              Diagnostic output
            </div>
            <pre className="code-block trap">
              {Array.from(new Set([report.missing_footprint_key, report.trap_message].filter(Boolean))).join("\n")}
            </pre>
          </div>
        )}

        {report.untested_scope.length > 0 && (
          <div>
            <div style={{ fontSize: "var(--text-sm)", fontWeight: 600, marginBottom: 4, color: "var(--muted)" }}>
              Untested scope
            </div>
            <ul className="scope-list">
              {report.untested_scope.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </section>
  );
}
