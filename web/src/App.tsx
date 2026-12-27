import { CompareRuns, snapshot } from "./CompareRuns";
import { Verify } from "./Verify";
import { useEffect, useMemo, useRef, useState } from "react";
import rawSnapshots from "./data/snapshots.json";
import type { PresetItem, RedlineReport, SnapshotBundle } from "./types";
import { HeaderBar } from "./components/HeaderBar";
import { DivergenceBanner } from "./components/DivergenceBanner";
import { BatchComparePanel } from "./components/BatchComparePanel";
import { LimitTable } from "./components/LimitTable";
import { ConcurrencyPanel } from "./components/ConcurrencyPanel";
import { ProfilerPanel } from "./components/ProfilerPanel";
import { CustomInspector } from "./components/CustomInspector";
import { FooterDisclosure } from "./components/FooterDisclosure";

const snapshots = rawSnapshots as unknown as SnapshotBundle;
const API_BASE = "";

function presetBadge(item: PresetItem): { text: string; cls: string } {
  if (item.report.overall_verdict === "INCONCLUSIVE") {
    return { text: "INCONCLUSIVE", cls: "warn" };
  }
  if (item.report.rpc_comparison?.observed_mismatch)
    return { text: "MISMATCH", cls: "fail" };
  if (item.report.concurrency?.verdict === "FOOTPRINT_INVALIDATION_RACE") {
    return { text: "RACE", cls: "fail" };
  }
  if (item.report.overall_verdict === "PASS")
    return { text: "PASS", cls: "pass" };
  return { text: "FAIL", cls: "fail" };
}

export function App() {
  const [mode, setMode] = useState<"proofs" | "custom" | "verify">("proofs");
  const [selectedId, setSelectedId] = useState<string>(snapshots.presets[0].id);
  const [liveOverrides, setLiveOverrides] = useState<
    Record<string, RedlineReport>
  >({});
  const [baseline,setBaseline] = useState<ReturnType<typeof snapshot>|null>(null);
  const [customResult, setCustomResult] = useState<{
    report: RedlineReport;
    cli: string;
    description: string;
  } | null>(null);
  const [apiStatus, setApiStatus] = useState<"checking" | "online" | "offline">(
    "checking",
  );
  const apiOnline = apiStatus === "online";
  const [rerunning, setRerunning] = useState(false);
  const [liveFailures, setLiveFailures] = useState<Record<string, string>>({});
  const [showRecordedAfterFail, setShowRecordedAfterFail] = useState<
    Record<string, boolean>
  >({});

  const reqIdRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    let active = true;
    fetch(`${API_BASE}/api/health`)
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => {
        if (active) setApiStatus(d?.status === "ok" ? "online" : "offline");
      })
      .catch(() => {
        if (active) setApiStatus("offline");
      });
    return () => {
      active = false;
      abortRef.current?.abort();
    };
  }, []);

  useEffect(() => {
    if (customResult)
      document
        .querySelector(".workspace-single .result")
        ?.scrollIntoView({ block: "start" });
  }, [customResult]);

  const groups = useMemo(() => {
    const map = new Map<string, PresetItem[]>();
    for (const p of snapshots.presets) {
      const list = map.get(p.group) ?? [];
      list.push(p);
      map.set(p.group, list);
    }
    return Array.from(map.entries());
  }, []);

  const activePreset =
    snapshots.presets.find((p) => p.id === selectedId) ?? snapshots.presets[0];
  const activeFailure = liveFailures[activePreset.id] ?? null;
  const hideRecordedDueToFailure = Boolean(
    activeFailure && !showRecordedAfterFail[activePreset.id],
  );
  const activeReport = liveOverrides[activePreset.id] ?? activePreset.report;
  const activeSource: "recorded" | "live" = liveOverrides[activePreset.id]
    ? "live"
    : "recorded";

  function handleModeChange(next: "proofs" | "custom" | "verify") {
    if (next !== mode && mode === "custom") {
      // Clear previous custom result when leaving Custom inspector so returning
      // to a fresh form never renders a stale result beneath reset inputs.
      setCustomResult(null);
      setBaseline(null);
    }
    setMode(next);
  }

  function selectPreset(id: string) {
    abortRef.current?.abort();
    reqIdRef.current += 1;
    setRerunning(false);
    setSelectedId(id);
  }

  async function rerunPresetLive() {
    const targetId = activePreset.id;
    abortRef.current?.abort();
    const ac = new AbortController();
    abortRef.current = ac;
    const myId = ++reqIdRef.current;

    setRerunning(true);
    setLiveFailures((prev) => {
      const next = { ...prev };
      delete next[targetId];
      return next;
    });
    setShowRecordedAfterFail((prev) => ({ ...prev, [targetId]: false }));

    try {
      const presetListResp = await fetch(`${API_BASE}/api/presets`, {
        signal: ac.signal,
      });
      if (!presetListResp.ok) {
        throw new Error(
          `Failed to fetch presets (HTTP ${presetListResp.status})`,
        );
      }
      const presetList = await presetListResp.json();
      const match = presetList.presets.find(
        (x: { id: string }) => x.id === targetId,
      );
      if (!match) {
        throw new Error(`Preset ${targetId} not found on API server.`);
      }
      const resp = await fetch(`${API_BASE}/api/analyze`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal: ac.signal,
        body: JSON.stringify(match.request),
      });
      const data = await resp.json();
      if (myId !== reqIdRef.current) return;
      if (!resp.ok) {
        throw new Error(data.error || `HTTP ${resp.status}`);
      }
      setLiveOverrides((prev) => ({
        ...prev,
        [targetId]: data as RedlineReport,
      }));
    } catch (err) {
      if (myId !== reqIdRef.current) return;
      if (err instanceof DOMException && err.name === "AbortError") return;
      const msg = err instanceof Error ? err.message : String(err);
      resetLive(targetId);
      setLiveFailures((prev) => ({ ...prev, [targetId]: msg }));
    } finally {
      if (myId === reqIdRef.current) {
        setRerunning(false);
      }
    }
  }

  function resetLive(id: string) {
    setLiveOverrides((prev) => {
      const next = { ...prev };
      delete next[id];
      return next;
    });
  }

  return (
    <div>
      <HeaderBar
        mode={mode}
        onModeChange={handleModeChange}
        apiStatus={apiStatus}
      />

      {mode === "verify" ? <Verify /> : mode === "proofs" ? (
        <main className="workspace">
          <select
            className="mobile-preset-select"
            aria-label="Select proof scenario"
            value={selectedId}
            onChange={(e) => selectPreset(e.target.value)}
          >
            {snapshots.presets.map((p) => (
              <option key={p.id} value={p.id}>
                {p.shortLabel} (
                {
                  presetBadge({ ...p, report: liveOverrides[p.id] ?? p.report })
                    .text
                }
                )
              </option>
            ))}
          </select>

          <aside className="sidebar" aria-label="Proof scenarios">
            {groups.map(([groupName, items]) => (
              <div className="sidebar-group" key={groupName}>
                <div className="sidebar-group-title">{groupName}</div>
                {items.map((item) => {
                  const badge = presetBadge({
                    ...item,
                    report: liveOverrides[item.id] ?? item.report,
                  });
                  const isSel = item.id === activePreset.id;
                  const isFail = badge.cls === "fail";
                  return (
                    <button
                      type="button"
                      key={item.id}
                      aria-current={isSel}
                      title={badge.text}
                      className={`preset-row ${isSel ? "selected" : ""} ${
                        isFail ? "is-fail" : ""
                      }`}
                      onClick={() => selectPreset(item.id)}
                    >
                      <div className="preset-row-top">
                        <span className="preset-label">
                          {item.shortLabel
                            .replace(/ \(#\d+\)/, "")
                            .replace("OZ#752 ", "")}
                        </span>
                        <span
                          className={`verdict-word ${badge.cls}`}
                          aria-label={badge.text}
                        />
                      </div>
                      <span className="preset-sub">
                        {item.report.target.split("::")[1] ||
                          item.report.target}
                      </span>
                    </button>
                  );
                })}
              </div>
            ))}
          </aside>

          <div className="main-col">
            {hideRecordedDueToFailure ? (
              <section className="panel" aria-label="Live analysis failure">
                <div className="failure-strip" role="alert">
                  <div>
                    <strong>
                      Live analysis failed for {activePreset.shortLabel}:
                    </strong>{" "}
                    {activeFailure}
                  </div>
                  <div className="hero-actions">
                    <button
                      type="button"
                      className="btn-primary"
                      onClick={rerunPresetLive}
                    >
                      Retry live
                    </button>
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={() =>
                        setShowRecordedAfterFail((prev) => ({
                          ...prev,
                          [activePreset.id]: true,
                        }))
                      }
                    >
                      View recorded snapshot (
                      {snapshots.capturedAt.slice(0, 10)})
                    </button>
                  </div>
                </div>
                <div
                  style={{
                    padding: "18px 20px",
                    fontSize: "var(--text-sm)",
                    color: "var(--muted)",
                  }}
                >
                  Recorded evidence is hidden until you choose to inspect it
                  separately, so a failed live request cannot be mistaken for a
                  live result.
                </div>
              </section>
            ) : (
              <>
                <DivergenceBanner
                  preset={activePreset}
                  report={activeReport}
                  dataSource={activeSource}
                  capturedAt={snapshots.capturedAt}
                  apiOnline={apiOnline}
                  loading={rerunning}
                  liveFailure={activeFailure}
                  onRerunLive={rerunPresetLive}
                  onReset={() => resetLive(activePreset.id)}
                />

                {!rerunning && (
                  <>
                    {activePreset.id === "events_overflow_1734" && (
                      <BatchComparePanel
                        apiOnline={apiOnline}
                        apiBase={API_BASE}
                        key={activeReport.provenance.analyzed_at_utc}
                        baselineReport={activeReport}
                        contract={snapshots.proofContracts.limitBreaker}
                        source="GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"
                        network="testnet"
                      />
                    )}

                    {activeReport.concurrency && (
                      <ConcurrencyPanel
                        report={activeReport.concurrency}
                        verifiedTxA={
                          activeSource === "recorded"
                            ? activePreset.verifiedTxA
                            : null
                        }
                        verifiedTxB={
                          activeSource === "recorded"
                            ? activePreset.verifiedTx
                            : null
                        }
                        persistedOnLedger={
                          activeSource === "recorded" &&
                          activePreset.persistedOnLedger
                        }
                      />
                    )}

                    <details className="deep">
                      <summary>Resource limits{activeReport.concurrency && " · Caller A only"}</summary>
                      <LimitTable
                        limits={activeReport.limits}
                        protocolVersion={activeReport.protocol_version}
                        latestLedger={activeReport.caps.latest_ledger}
                        network={activeReport.network}
                      />
                    </details>
                    <details className="deep">
                      <summary>CPU and memory profile{activeReport.concurrency && " · Caller A only"}</summary>
                      <ProfilerPanel
                        flamegraph={activeReport.flamegraph}
                        costBreakdown={activeReport.cost_breakdown}
                        returnValue={activeReport.return_value}
                      />
                    </details>
                    <FooterDisclosure
                      cliCommand={activePreset.cliCommand}
                      engine={snapshots.engine}
                      report={activeReport}
                    />
                  </>
                )}
              </>
            )}
          </div>
        </main>
      ) : (
        <main className="workspace-single">
          <div className="main-col">
            <CustomInspector
              apiOnline={apiOnline}
              apiBase={API_BASE}
              onResult={(report, cli, description) => setCustomResult({ report, cli, description })}
              onClearResult={() => setCustomResult(null)}
            />
            <CompareRuns description={customResult?.description??""} baseline={baseline} current={customResult?.report??null}
              onPin={()=>{if(customResult)setBaseline(snapshot(customResult.report,customResult.description))}}
              onClear={()=>setBaseline(null)} />
            {customResult && (
              <>
                <DivergenceBanner
                  preset={null}
                  report={customResult.report}
                  dataSource="live"
                  capturedAt={customResult.report.provenance.analyzed_at_utc}
                  apiOnline={apiOnline}
                  loading={false}
                  onRerunLive={null}
                />
                {customResult.report.concurrency && (
                  <ConcurrencyPanel report={customResult.report.concurrency} />
                )}
                <details className="deep">
                  <summary>Resource limits{customResult.report.concurrency && " · Caller A only"}</summary>
                  <LimitTable
                    limits={customResult.report.limits}
                    protocolVersion={customResult.report.protocol_version}
                    latestLedger={customResult.report.caps.latest_ledger}
                    network={customResult.report.network}
                  />
                </details>
                <details className="deep">
                  <summary>CPU and memory profile{customResult.report.concurrency && " · Caller A only"}</summary>
                  <ProfilerPanel
                    flamegraph={customResult.report.flamegraph}
                    costBreakdown={customResult.report.cost_breakdown}
                    returnValue={customResult.report.return_value}
                  />
                </details>
                <FooterDisclosure
                  cliCommand={customResult.cli}
                  engine={snapshots.engine}
                  report={customResult.report}
                />
              </>
            )}
          </div>
        </main>
      )}
    </div>
  );
}
export default App;
