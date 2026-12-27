import { CheckProgress } from "./CheckProgress";
import { useEffect, useRef, useState } from "react";
import type { RedlineReport } from "../types";

interface CustomInspectorProps {
  apiOnline: boolean;
  apiBase: string;
  onResult: (report: RedlineReport, cliCmd: string, description: string) => void;
  onClearResult: () => void;
}

export function CustomInspector({
  apiOnline,
  apiBase,
  onResult,
  onClearResult,
}: CustomInspectorProps) {
  const [inputMode, setInputMode] = useState<"contract" | "xdr">("contract");
  const [network, setNetwork] = useState<"testnet" | "mainnet">("testnet");
  const [contract, setContract] = useState(
    "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
  );
  const [fnName, setFnName] = useState("emit_events");
  const [argsJson, setArgsJson] = useState(
    '[{"type":"u32","value":18},{"type":"u32","value":1024}]',
  );
  const [source, setSource] = useState(
    "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
  );
  const [xdrB64, setXdrB64] = useState("");
  const [concurrency, setConcurrency] = useState(false);
  const [reverseOrder, setReverseOrder] = useState(false);
  const [argsBJson, setArgsBJson] = useState("[]");
  const [sourceB, setSourceB] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const abortRef = useRef<AbortController | null>(null);
  const reqIdRef = useRef(0);

  useEffect(() => {
    return () => {
      abortRef.current?.abort();
    };
  }, []);

  // Any input edit immediately invalidates any in-flight request and clears previous result/errors
  // so no stale receipt, verdict, network, or warning ever persists across edits.
  function invalidateAndUpdate<T>(setter: (v: T) => void, value: T) {
    abortRef.current?.abort();
    reqIdRef.current += 1;
    setLoading(false);
    setError(null);
    onClearResult();
    setter(value);
  }

  const quote = (text: string) =>
    "'" + text.trim().replace(/'/g, `'"'"'`) + "'";
  const builtCli = [
    "redline check --network",
    network,
    ...(inputMode === "xdr"
      ? ["--xdr", quote(xdrB64 || "<BASE64_TX_ENVELOPE>")]
      : [
          "--contract",
          quote(contract),
          "--fn",
          quote(fnName),
          ...(argsJson.trim() && argsJson.trim() !== "[]"
            ? ["--args", quote(argsJson)]
            : []),
          ...(source.trim() ? ["--source", quote(source)] : []),
          ...(concurrency ? ["--concurrency"] : []),
          ...(concurrency && argsBJson.trim()
            ? ["--args-b", quote(argsBJson)]
            : []),
          ...(concurrency && sourceB.trim()
            ? ["--source-b", quote(sourceB)]
            : []),
          ...(concurrency && reverseOrder ? ["--reverse-order"] : []),
        ]),
  ].join(" ");

  async function runAnalysis() {
    abortRef.current?.abort();
    const ac = new AbortController();
    abortRef.current = ac;
    const myId = ++reqIdRef.current;

    setError(null);
    onClearResult();

    let parsedArgs: unknown = undefined;
    let parsedArgsB: unknown = undefined;
    if (inputMode === "contract") {
      try {
        parsedArgs = argsJson.trim() ? JSON.parse(argsJson) : [];
        if (!Array.isArray(parsedArgs)) {
          setError(
            'Arguments must be a JSON array, e.g. [{"type":"u32","value":14}].',
          );
          return;
        }
      } catch (err) {
        setError(
          `Arguments JSON is invalid: ${err instanceof Error ? err.message : String(err)}`,
        );
        return;
      }
      if (concurrency && argsBJson.trim()) {
        try {
          parsedArgsB = JSON.parse(argsBJson);
          if (!Array.isArray(parsedArgsB)) {
            setError("Caller B arguments must be a JSON array.");
            return;
          }
        } catch (err) {
          setError(
            `Caller B arguments JSON is invalid: ${err instanceof Error ? err.message : String(err)}`,
          );
          return;
        }
      }
    }

    setLoading(true);
    try {
      const payload =
        inputMode === "xdr"
          ? { network, xdr: xdrB64.trim(), concurrency: false }
          : {
              network,
              contract: contract.trim(),
              function: fnName.trim(),
              args: parsedArgs,
              source: source.trim() || undefined,
              concurrency,
              args_b: concurrency ? parsedArgsB : undefined,
              source_b:
                concurrency && sourceB.trim() ? sourceB.trim() : undefined,
              check_reverse_order: concurrency && reverseOrder,
            };
      const resp = await fetch(`${apiBase}/api/analyze`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal: ac.signal,
        body: JSON.stringify(payload),
      });
      const data = await resp.json();
      if (myId !== reqIdRef.current) return;
      if (!resp.ok) {
        const cleanErr = String(data.error || "backend unavailable").replace(
          /\.+$/,
          "",
        );
        setError(
          `Live request failed (HTTP ${resp.status}): ${cleanErr}. No result applies to this input.`,
        );
        return;
      }
      // Limit comparison labels to short numeric inputs. Never retain raw XDR.
      const numbers = (args: unknown) => Array.isArray(args) && args.length <= 6
        && args.every(a => Number.isSafeInteger(a?.value))
        ? "(" + args.map(a => a.value).join(", ") + ")" : "(…)";
      const description = inputMode === "xdr" ? "Transaction XDR"
        : fnName.trim() + numbers(parsedArgs) + (concurrency ? " / " + numbers(parsedArgsB) : "");
      onResult(data as RedlineReport, builtCli, description);
    } catch (err) {
      if (myId !== reqIdRef.current) return;
      if (err instanceof DOMException && err.name === "AbortError") return;
      setError(
        `Live request failed: ${err instanceof Error ? err.message : String(err)}. No result applies to this input.`,
      );
    } finally {
      if (myId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    runAnalysis();
  }

  return (
    <section className="panel" aria-label="Custom contract and XDR inspector">
      <div className="panel-header">
        <h2>Inspect a call</h2>
        <div className="segmented" role="tablist" aria-label="Input mode">
          {(["Single call", "Two callers", "Transaction XDR"] as const).map(mode => {
            const active = mode === (inputMode === "xdr" ? "Transaction XDR" : concurrency ? "Two callers" : "Single call");
            return (
              <button type="button" role="tab" key={mode} aria-selected={active}
                className={active ? "active" : ""}
                onClick={() => {
                  if (active) return;
                  invalidateAndUpdate(setInputMode, mode === "Transaction XDR" ? "xdr" : "contract");
                  setConcurrency(mode === "Two callers");
                }}>{mode}</button>
            );
          })}
        </div>
      </div>

      <form className="form-body" onSubmit={handleSubmit}>
        <div className="privacy-notice">
          Read-only analysis sends public inputs to Redline and the selected
          RPC. Nothing is signed or submitted. For sensitive inputs, use the CLI
          with a trusted RPC. Never enter private keys.
        </div>

        {!apiOnline && (
          <div className="inline-note">
            Live API is offline. No fresh browser analysis can run right now.
            Start <code>redline serve</code> locally to enable live checks, or
            copy the CLI command below.
          </div>
        )}

        {inputMode === "contract" && (
          <div className="inspector-help">
            <div className="input-actions">
              <button type="button" className="btn-secondary" onClick={() => {
                invalidateAndUpdate(setContract, "");
                setFnName("");
                setArgsJson("[]");
                setSource("");
                setArgsBJson("[]");
                setSourceB("");
                setReverseOrder(false);
              }}>Clear inputs</button>
            {network === "testnet" && contract === "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM" && fnName === "emit_events" &&
              <div>Events cap sample contract · Testnet</div>}
            </div>
            {concurrency
              ? <div>Both callers use the same contract and function. Replay B after A to see if the first call changes the ledger keys B needs.</div>
              : <div>Checking one call leaves conflicts between callers untested. Choose Two callers to replay a pair.</div>}
            <details><summary>How to enter arguments</summary>
              Supply one typed JSON object per argument in function order. Use [] for no arguments.
              Use bool for true or false, u32 or i32 for small integers, and quoted decimal strings for u64, i64, u128 or i128 to preserve precision. Use string for text, symbol for identifiers, bytes or bytes_hex for hexadecimal data, and vec for a list of typed values. An address takes a public G… account or C… contract ID.
              <pre className="code-block">{'[{"type":"symbol","value":"WLISTED"},{"type":"address","value":"G…"}]'}</pre>
              <pre className="code-block">{'[{"type":"u32","value":18},{"type":"u32","value":1024}]'}</pre>
            </details>
          </div>
        )}
        <div className="form-grid">
          <div className="field">
            <label htmlFor="rl-network">Network</label>
            <select
              id="rl-network"
              value={network}
              onChange={(e) =>
                invalidateAndUpdate(
                  setNetwork,
                  e.target.value as "testnet" | "mainnet",
                )
              }
            >
              <option value="testnet">
                Testnet (soroban-testnet.stellar.org)
              </option>
              <option value="mainnet">Mainnet (mainnet.sorobanrpc.com)</option>
            </select>
          </div>

          {inputMode === "contract" ? (
            <>
              <div className="field">
                <label htmlFor="rl-fn">Function name</label>
                <input
                  id="rl-fn"
                  value={fnName}
                  onChange={(e) =>
                    invalidateAndUpdate(setFnName, e.target.value)
                  }
                  placeholder="assets"
                  required
                />
              </div>
              <div className="field full">
                <label htmlFor="rl-contract">Contract ID (C...)</label>
                <input
                  id="rl-contract"
                  value={contract}
                  onChange={(e) =>
                    invalidateAndUpdate(setContract, e.target.value)
                  }
                  placeholder="C..."
                  required
                />
              </div>
              <div className="field full">
                <label htmlFor="rl-args">{concurrency ? "Caller A arguments" : "Arguments"} (typed JSON array)</label>
                <textarea
                  id="rl-args"
                  rows={3}
                  value={argsJson}
                  onChange={(e) =>
                    invalidateAndUpdate(setArgsJson, e.target.value)
                  }
                  placeholder='[{"type":"symbol","value":"WLISTED"}]'
                />
              </div>
              <div className="field full">
                <label htmlFor="rl-source">
                  {concurrency ? "Caller A account" : "Source account"} (optional G...)
                </label>
                <input
                  id="rl-source"
                  value={source}
                  onChange={(e) =>
                    invalidateAndUpdate(setSource, e.target.value)
                  }
                  placeholder="G… public account ID"
                />
              </div>
              <div className="field full inspector-help">Leaving the source blank uses a public fallback account for simulation. Supply the real public account to model caller identity. Signatures are never verified here.</div>
              {concurrency && (
                <>
                  <div className="field full">
                    <label htmlFor="rl-args-b">
                      Caller B arguments (typed JSON array)
                    </label>
                    <textarea rows={3}
                      id="rl-args-b"
                      placeholder='[{"type":"symbol","value":"WLISTED"}]' 
                      value={argsBJson}
                      onChange={(e) =>
                        invalidateAndUpdate(setArgsBJson, e.target.value)
                      }
                    />
                  </div>
                  <div className="field full">
                    <label htmlFor="rl-source-b">
                      Caller B account (optional G...)
                    </label>
                    <input
                      id="rl-source-b"
                      placeholder="Blank uses Caller A’s source"
                      value={sourceB}
                      onChange={(e) =>
                        invalidateAndUpdate(setSourceB, e.target.value)
                      }
                    />
                  </div>
                  <div className="field full">
                    <label className="checkbox-row">
                      <input
                        type="checkbox"
                        checked={reverseOrder}
                        onChange={(e) =>
                          invalidateAndUpdate(setReverseOrder, e.target.checked)
                        }
                      />
                      Also test reverse order (B -&gt; A)
                    </label>
                  </div>
                </>
              )}
            </>
          ) : (
            <div className="field full">
              <label htmlFor="rl-xdr">Transaction envelope XDR (base64)</label>
              <textarea
                id="rl-xdr"
                rows={4}
                value={xdrB64}
                onChange={(e) => invalidateAndUpdate(setXdrB64, e.target.value)}
                placeholder="AAAAAgAAA..."
                required
              />
            </div>
          )}
        </div>

        <details className="command-preview">
          <summary>Equivalent local CLI command</summary>
          <pre className="code-block">{builtCli}</pre>
        </details>

        {error && (
          <div
            className="inline-error"
            role="alert"
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              gap: 12,
              flexWrap: "wrap",
            }}
          >
            <span>{error}</span>
            {apiOnline && (
              <button
                type="button"
                className="btn-secondary btn-sm"
                onClick={runAnalysis}
              >
                Retry
              </button>
            )}
          </div>
        )}

        {loading && <CheckProgress />}
        <div className="form-footer">
          <span style={{ fontSize: "var(--text-sm)", color: "var(--muted)" }}>
            Read-only simulation. Editing any field clears prior results
            immediately.
          </span>
          <button
            type="submit"
            className="btn-primary"
            disabled={loading || !apiOnline}
          >
            {loading ? "Analyzing..." : "Run preflight check"}
          </button>
        </div>
      </form>
    </section>
  );
}
