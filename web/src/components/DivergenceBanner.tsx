import type { PresetItem, RedlineReport } from "../types";

interface Props {
  preset: PresetItem | null;
  report: RedlineReport;
  dataSource: "recorded" | "live";
  capturedAt: string;
  apiOnline: boolean;
  loading: boolean;
  liveFailure?: string | null;
  onRerunLive: (() => void) | null;
  onReset?: () => void;
}

const fmt = (n: number) => n.toLocaleString("en-US");

export function DivergenceBanner({
  preset,
  report: r,
  dataSource,
  capturedAt,
  apiOnline,
  loading,
  liveFailure,
  onRerunLive,
  onReset,
}: Props) {
  const recorded = dataSource === "recorded";
  const event = preset?.id === "events_overflow_1734";
  const breach = r.limits.find((c) => c.status === "FAIL");
  const status = r.overall_verdict;
  const rpc = r.rpc_sim.verdict;
  const decision =
    status === "FAIL" ? "fail" : status === "PASS" ? "pass" : "warn";
  const outcome = preset?.verifiedOutcome;
  const receipt = preset?.persistedOnLedger && preset.verifiedTx;
  const date = recorded
    ? capturedAt.slice(0, 10)
    : r.provenance.analyzed_at_utc.slice(0, 19).replace("T", " ") + " UTC";
  const reason =
    decision === "warn"
      ? "Analysis incomplete. Resolve the missing checks before proceeding."
      : breach
        ? (event ? "Encoded events" : breach.name) +
          (event ? " exceed" : " exceeds") +
          " the limit by " +
          fmt(breach.measured - breach.limit) +
          " " +
          breach.unit +
          "."
        : r.concurrency?.verdict === "FOOTPRINT_INVALIDATION_RACE"
          ? "The first write changes the keys needed by the second call."
          : r.verdict_summary;
  const pair = Boolean(r.concurrency);
  const eventMetric = r.limits.find(c => c.config_key === "tx_max_contract_events_size_bytes");
  const metric = breach ?? (event || (eventMetric && eventMetric.measured > 0) ? eventMetric : undefined);
  const start = r.provenance.state_read_ledger_min;
  const end = r.provenance.state_read_ledger_max;
  const [contract, fn] = r.target.split("::");
  return (
    <section
      className="result"
      aria-label="Preflight verdict comparison"
      aria-busy={loading}
    >
      {liveFailure && (
        <div role="alert" className="failure-strip">
          Live analysis failed. Showing the recorded example. {liveFailure}
        </div>
      )}
      <div className="source-line">
        <span>
          {recorded ? "Recorded example" : "Live check"} · {date}
        </span>
        <span>
          {r.network} · Protocol {r.protocol_version} · Analysis ledger{" "}
          {fmt(r.latest_ledger)}
        </span>
      </div>
      <div className="result-head">
        <div>
          <h1
            className={
              preset && !preset.group.includes("External")
                ? "example-title"
                : ""
            }
          >
            {preset?.title ?? (fn ? fn : r.target)}
          </h1>
          {preset && <code>{preset.subtitle}</code>}
          {!preset && fn && <code className="contract-id">{contract}</code>}
        </div>
        <div className="hero-actions">
          {!recorded && onReset && (
            <button className="btn-secondary" onClick={onReset}>
              View recording
            </button>
          )}
          {onRerunLive && (
            <button
              className="btn-primary"
              disabled={loading || !apiOnline}
              onClick={onRerunLive}
            >
              <span aria-hidden="true">↻</span>{" "}
              {loading ? "Checking…" : "Re-run live"}
            </button>
          )}
        </div>
      </div>
      {loading ? (
        <div className="panel waiting" role="status">
          Checking the current network limits and replaying the call…
        </div>
      ) : (
        <div className="panel report-body" aria-live="polite">
          <div className="outcomes">
            <div>
              <small>RPC simulation{pair && " · A only"}</small>
              <strong className={rpc === "GREEN" ? "pass" : rpc === "ERROR" ? "fail" : "warn"}>
                {rpc === "GREEN" ? "Passed" : rpc}
              </strong>
              <span>
                {r.rpc_comparison.observed_mismatch
                  ? "Missed a limit breach"
                  : "Stellar RPC"}
              </span>
            </div>
            <div>
              <small>Redline check{pair && " · pair"}</small>
              <strong className={decision}>
                {decision === "fail"
                  ? "Flagged"
                  : decision === "pass"
                    ? "Passed"
                    : "Inconclusive"}
              </strong>
              <span>
                {r.exit_code === 1 ? "Violation found" : r.exit_code === 0 ? "Checks passed" : "Incomplete"} · CLI exit {r.exit_code}
              </span>
            </div>
            <div>
              <small>{recorded && receipt ? "Historical outcome" : "Network outcome"}</small>
              <strong
                className={
                  !recorded
                    ? ""
                    : outcome === "FAILED" || outcome === "SEND_ERROR"
                      ? "fail"
                      : outcome === "SUCCESS"
                        ? "pass"
                        : ""
                }
              >
                {!recorded
                  ? "Not submitted"
                  : outcome === "SEND_ERROR"
                    ? "Rejected"
                    : outcome === "FAILED"
                      ? "Failed"
                      : outcome === "SUCCESS"
                        ? "Succeeded"
                        : "Read only"}
              </strong>
              {recorded && receipt ? (
                <a
                  target="_blank"
                  rel="noreferrer"
                  href={"https://stellar.expert/explorer/testnet/tx/" + receipt}
                >
                  View receipt ↗
                </a>
              ) : (
                <span>
                  {recorded && outcome === "SEND_ERROR"
                    ? "Before inclusion · no fee"
                    : "No receipt for this run"}
                </span>
              )}
            </div>
          </div>
          <div className="analysis">
            <div className="reason">
              <b>{reason}</b>
              {preset?.issueUrl && (
                <a href={preset.issueUrl} target="_blank" rel="noreferrer">
                  {preset.issueLabel} ↗
                </a>
              )}
            </div>
            {metric && metric.limit > 0 && metric.status !== "INCOMPLETE" && (
              <div className="meter">
                <div className={"segments " + (metric.status === "FAIL" ? "over" : metric.utilization_pct >= 75 ? "near" : "within")} aria-hidden="true">
                  {metric.measured > metric.limit && <span className="cap-line" style={{left: (100 * metric.limit / metric.measured) + "%"}} />}
                  {Array.from({ length: 60 }, (_, i) => (
                    <i
                      key={i}
                      className={
                        i >=
                        (60 * metric.measured) /
                          Math.max(metric.measured, metric.limit)
                          ? "empty"
                          : (i + 1) * metric.measured > 60 * metric.limit
                            ? "excess"
                            : ""
                      }
                    />
                  ))}
                </div>
                <div>
                  <span>
                    {metric.name}{pair ? " · A" : ""} · {fmt(metric.measured)} {metric.unit} used
                  </span>
                  <span>
                    Limit {fmt(metric.limit)} · {metric.utilization_pct}%
                  </span>
                </div>
                <p className="meter-note">{metric.measured > metric.limit
                  ? <>Grey within cap · Red over cap · <strong className="fail">{fmt(metric.measured - metric.limit)} {metric.unit} over</strong></>
                  : <strong className={metric.utilization_pct >= 75 ? "warn" : "pass"}>{fmt(metric.limit - metric.measured)} {metric.unit} left</strong>}
                </p>
              </div>
            )}
            {!preset && rpc === "GREEN" && breach && (
              <p className="inspector-help">RPC simulation passed, but the encoded call exceeds a network limit. Do not submit it unchanged.</p>
            )}
            {!preset && breach?.config_key === "tx_max_contract_events_size_bytes" && (
              <p className="inspector-help">Try fewer events or smaller payloads and recheck. Split the batch only if partial completion is acceptable. Each transaction can fail independently.</p>
            )}
            {r.warnings.map((w, i) => (
              <p className="warn" key={i}>
                {w.message}
              </p>
            ))}
          </div>
          <details className="evidence">
            <summary>Evidence and run details</summary>
            {pair && <p>RPC simulation, ledger keys, limits and profiling cover Caller A on the initial state. The pair verdict uses the separate replay traces below.</p>}
            {fn && <p className="contract-id">Contract · {contract}</p>}
            <p>Analysis started at ledger {fmt(r.latest_ledger)}. Limits came from ledger {fmt(r.caps.latest_ledger)}.
              {start != null && end != null && <> State reads used {start === end ? "ledger " + fmt(start) : "ledgers " + fmt(start) + "–" + fmt(end)}.
                {(start !== end || start !== r.latest_ledger) && " The network advanced while the check ran."}</>}
            </p>
            {r.invocation.input_kind === "constructed_estimate" && <p>Built from call inputs. This estimate does not verify signatures, sequence numbers, fee balances or final envelope size.</p>}
            {event && (
              <p>
                In the recorded run, 18 payloads of 1,024 bytes occupied 18,432
                bytes. Encoding added 84 bytes per event. Core stopped at event
                15 (16,620 bytes), before all 19,944 bytes could be applied.
              </p>
            )}
            {preset?.verifiedDetail && (
              <p>
                Historical evidence{preset.verifiedLedger ? " · receipt ledger " + fmt(preset.verifiedLedger) : ""} · {preset.verifiedDetail}
                {preset.id === "oz_752_racy" && " The original failure involved index 1. The later replay started after the counter advanced, so its missing index is 2."}{" "}
                {!recorded && receipt && (
                  <a
                    href={
                      "https://stellar.expert/explorer/testnet/tx/" + receipt
                    }
                  >
                    Original receipt ↗
                  </a>
                )}
              </p>
            )}
            <p>{r.verdict_summary}</p>
            {r.footprint && (
              <details className="keys">
                <summary>Ledger keys for {pair ? "Caller A" : "this call"} ({r.footprint.read_write.length} writable, {r.footprint.read_only.length} read-only)</summary>
                A footprint lists the ledger keys a call can access. A writable key may also be used by another caller.
                <pre className="code-block">{[...r.footprint.read_write.map(k => "Write · " + k), ...r.footprint.read_only.map(k => "Read · " + k)].join("\n")}</pre>
              </details>
            )}
            <p>
              CPU · {fmt(r.cpu_insns)} instructions &nbsp; Memory ·{" "}
              {fmt(r.mem_bytes)} bytes &nbsp; Events ·{" "}
              {fmt(r.events_size_bytes)} bytes
            </p>
            <code>
              {r.invocation.input_kind} · {r.provenance.host_version} ·{" "}
              {r.provenance.rpc_endpoint} · schema {r.schema_version} · input{" "}
              {r.provenance.input_digest.slice(0, 12)}
            </code>
          </details>
        </div>
      )}
    </section>
  );
}
