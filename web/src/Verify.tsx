import { useEffect, useState } from "react";
import { cases, compare, type Outcome } from "./verification";
import "./verify.css";

// Only these seven fixed public fixtures can be exported. Omit RPC endpoints,
// raw XDR, error strings and all Custom inspector inputs.
function downloadResults(results: Outcome[]) {
  const data = {
    schema: "redline-verification-v1",
    exportedAt: new Date().toISOString(),
    network: "testnet",
    submitted: false,
    checks: cases.map((c, i) => {
      const result = results[i],
        r = result?.report;
      return {
        ...c,
        status: result?.status ?? "Skipped",
        observation: result?.observation,
        evidence: r && {
          analyzedAt: r.provenance?.analyzed_at_utc,
          engine: r.provenance?.host_version,
          protocol: r.protocol_version,
          ledger: r.latest_ledger,
          stateReads: [
            r.provenance?.state_read_ledger_min,
            r.provenance?.state_read_ledger_max,
          ],
          digest: r.provenance?.input_digest,
          rpc: r.rpc_sim?.verdict,
          verdict: r.overall_verdict,
          exit: r.exit_code,
          warnings: r.warnings?.map((w) => w.code),
          limits: r.limits?.map(({ config_key, measured, limit, status }) => ({
            config_key,
            measured,
            limit,
            status,
          })),
          traces: r.concurrency?.order_traces?.map((t) => ({
            order: t.tested_order,
            verdict: t.verdict,
            first: t.tx_a_on_s0,
            second: t.tx_b_on_s0,
            control: t.tx_b_enforcing_on_s0,
            frozen: t.tx_b_on_s1,
            shared: t.shared_write_keys,
            required: t.newly_required_keys,
            recovery: t.recovery,
          })),
        },
      };
    }),
  };
  const url = URL.createObjectURL(
    new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }),
  );
  const a = document.createElement("a");
  a.href = url;
  a.download = "redline-testnet-verification.json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function Verify() {
  const [results, setResults] = useState<Outcome[]>([]);
  const [run, setRun] = useState(1);
  const [running, setRunning] = useState(true);
  useEffect(() => {
    if (!running) return;
    const controller = new AbortController();
    const timer = setTimeout(async () => {
      for (const c of cases) {
        const timeout = AbortSignal.timeout(35000);
        let result: Outcome;
        try {
          const res = await fetch("/api/analyze", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(c.request),
            signal: AbortSignal.any([timeout, controller.signal]),
          });
          result = res.ok
            ? await compare(
                c,
                await res.json(),
                Date.parse(res.headers.get("date") ?? "") || Date.now(),
              )
            : { status: "Unavailable", observation: "HTTP " + res.status };
        } catch {
          result = {
            status: "Unavailable",
            observation: timeout.aborted ? "Timed out" : "No usable response",
          };
        }
        if (controller.signal.aborted) return;
        setResults((prev) => [...prev, result]);
      }
      setRunning(false);
    }, 0);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [running, run]);
  const matched = results.filter((r) => r.status === "Matched").length;
  const status = running
    ? "Checking " + (results.length + 1) + " of 7"
    : results.length < 7
      ? "Stopped"
      : "Finished";
  return (
    <main className="workspace-single verification">
      <div className="v-head">
        <div>
          <small>STELLAR TESTNET / READ ONLY</small>
          <h1>Verify Redline</h1>
        </div>
        <button
          onClick={() => {
            if (!running) {
              setResults([]);
              setRun(run + 1);
            }
            setRunning(!running);
          }}
        >
          {running ? "Stop" : "Run again"}
        </button>
      </div>
      <p>
        Can a call pass RPC simulation and still break a network rule? Compare
        live checks on two public contracts with their expected outcomes.
        Nothing is signed or submitted.
      </p>
      <div className="v-actions">
        <div className="v-progress" role="status">
          {status} · {matched} of 7 matched
        </div>
        {!running && results.length > 0 && (
          <button className="rl-link" onClick={() => downloadResults(results)}>
            Download report ↓ JSON
          </button>
        )}
      </div>
      <div className="v-track">
        {cases.map((c, i) => (
          <i key={c.name} data-state={results[i]?.status} />
        ))}
      </div>
      {["Event size", "Concurrent grants"].map((title, g) => (
        <section key={title}>
          <h2>{title}</h2>
          <p>
            {g
              ? "Each pair runs in both orders. Changing the role or using separate membership keys should remove the race."
              : "Each event carries 1,024 payload bytes. With encoding, 14 fit under the 16,384-byte cap. The 15th exceeds it."}
          </p>
          {cases.map((c, i) => {
            if ((c.bytes === null) !== (g === 1)) return null;
            const result = results[i],
              r = result?.status === "Unavailable" ? undefined : result?.report;
            return (
              <div key={run + c.name}>
                <details data-state={result?.status}>
                  <summary>
                    <strong>{c.name}</strong>
                    <span>
                      Expect <b>{c.expected}</b>
                    </span>
                    <span
                      className={
                        result?.observation.includes("near cap")
                          ? "v-near"
                          : undefined
                      }
                    >
                      {result?.observation ?? "—"}
                    </span>
                    <b data-verdict={r?.overall_verdict}>
                      {r?.overall_verdict}
                    </b>
                    <span className="v-state">
                      {result?.status ??
                        (i === results.length && running
                          ? "Running…"
                          : running
                            ? "Queued"
                            : "Skipped")}
                    </span>
                  </summary>
                  <div className="v-body">
                    {r && (
                      <p>
                        {g ? "RPC for caller A" : "RPC simulation"} ·{" "}
                        {r.rpc_sim?.verdict === "GREEN"
                          ? "Passed"
                          : r.rpc_sim?.verdict}{" "}
                        · Protocol {r.protocol_version} · Caps ledger{" "}
                        {r.caps?.latest_ledger}
                      </p>
                    )}
                    {r?.warnings?.map((w, j) => (
                      <p key={j}>{w.message}</p>
                    ))}
                    {r?.concurrency?.order_traces?.map((t) => (
                      <p key={t.tested_order}>
                        {t.tested_order} · {t.verdict}{" "}
                        {t.newly_required_keys?.join(", ")}
                        {t.recovery && <> · Fresh replay {t.recovery.status}</>}
                      </p>
                    ))}
                    <pre>
                      {JSON.stringify(
                        {
                          request: c.request,
                          expected: c.expected,
                          expectedEventBytes: c.bytes,
                          report: result?.report,
                        },
                        null,
                        2,
                      )}
                    </pre>
                  </div>
                </details>
                {c.expected === "Race" && result?.status === "Matched" && (
                  <div className="rl-recovered">
                    <strong>Fresh preparation passed in both orders</strong>
                    <p>
                      After the first grant, Redline prepared the second again
                      with the updated keys. Both recipients remained indexed in
                      slots{" "}
                      {r?.concurrency?.order_traces?.[0].recovery?.indexed_slots?.join(
                        " and ",
                      )}
                      . Local replay only.
                    </p>
                  </div>
                )}
              </div>
            );
          })}
        </section>
      ))}
      <p>
        Matched means the prediction agreed with the expected result, including
        expected failures. Changed means the evidence differs from our Protocol
        30 baseline. Unavailable checks provide no verdict. Expand a row for the
        inputs and evidence. These checks predict outcomes. For recorded
        transactions, open Examples.
      </p>
    </main>
  );
}
