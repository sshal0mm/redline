type Mode = "proofs" | "custom" | "verify";
interface Props {
  mode: Mode;
  onModeChange: (mode: Mode) => void;
  apiStatus: "checking" | "online" | "offline";
}
export function HeaderBar({ mode, onModeChange, apiStatus }: Props) {
  return (
    <header className="topbar">
      <div className="topbar-inner">
        <div className="brand">
          <svg width="32" height="28" viewBox="0 0 32 28" aria-hidden="true">
            <path
              fill="currentColor"
              d="M0 25 10 3h7L7 25zm10 0L20 3h7L17 25zm10 0 6-13 6 13z"
            />
          </svg>
          Redline
        </div>
        <nav aria-label="Workspace" role="tablist">
          {(["proofs", "custom", "verify"] as const).map((m) => (
            <button
              key={m}
              role="tab"
              aria-selected={mode === m}
              onClick={() => onModeChange(m)}
            >
              {m === "proofs"
                ? "Examples"
                : m === "custom"
                  ? "Custom inspector"
                  : "Verify Redline"}
            </button>
          ))}
        </nav>
        <div className="connection">
          <i className={apiStatus} />
          {apiStatus === "online"
            ? "API connected"
            : apiStatus === "checking"
              ? "Connecting…"
              : "API offline"}
        </div>
      </div>
    </header>
  );
}
