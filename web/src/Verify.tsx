import { useEffect, useState } from "react";
import { cases, compare, type Outcome } from "./verification";
import "./verify.css";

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
            ? compare(c, await res.json())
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
      <div className="v-progress" role="status">
        {status} · {matched} of 7 matched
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
              <details key={run + c.name} data-state={result?.status}>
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
                  <b data-verdict={r?.overall_verdict}>{r?.overall_verdict}</b>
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
