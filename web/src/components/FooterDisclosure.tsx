import { useState } from "react";
import type { RedlineReport } from "../types";

interface FooterDisclosureProps {
  cliCommand: string;
  engine: string;
  report?: RedlineReport | null;
}

function redactReportJson(report: RedlineReport): string {
  const redacted = {
    schema_version: report.schema_version,
    overall_verdict: report.overall_verdict,
    exit_code: report.exit_code,
    verdict_summary: report.verdict_summary,
    completeness: report.completeness,
    invocation: {
      status: report.invocation.status,
      input_kind: report.invocation.input_kind,
      error: report.invocation.error,
      scope_notes: report.invocation.scope_notes,
    },
    rpc_comparison: report.rpc_comparison,
    violations: report.violations,
    warnings: report.warnings,
    provenance: report.provenance,
    target: report.target,
    usage: {
      cpu_insns: report.cpu_insns,
      mem_bytes: report.mem_bytes,
      events_size_bytes: report.events_size_bytes,
      events_and_return_value_bytes: report.events_and_return_value_bytes,
      return_value_xdr_bytes: report.return_value_xdr_bytes,
    },
    concurrency: report.concurrency,
  };
  return JSON.stringify(redacted, null, 2);
}

export function FooterDisclosure({ cliCommand, engine, report }: FooterDisclosureProps) {
  const [copied, setCopied] = useState<"cli" | "json" | null>(null);

  async function handleCopy(kind: "cli" | "json", text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(kind);
      setTimeout(() => setCopied(null), 1800);
    } catch {
      setCopied(null);
    }
  }

  return (
    <section className="panel" aria-label="Reproduce via CLI and scope disclosures">
      <div className="footer-body">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
          <div style={{ fontSize: "var(--text-sm)", fontWeight: 600 }}>Reproduce locally via CLI</div>
          {report && (
            <button
              type="button"
              className="btn-secondary"
              onClick={() => handleCopy("json", redactReportJson(report))}
            >
              {copied === "json" ? "Copied redacted JSON" : "Copy redacted JSON"}
            </button>
          )}
        </div>
        <div className="cli-row">
          <pre className="code-block">{cliCommand}</pre>
          <button
            type="button"
            className="btn-secondary"
            onClick={() => handleCopy("cli", cliCommand)}
          >
            {copied === "cli" ? "Copied" : "Copy"}
          </button>
        </div>
        <p className="disclosure">
          Engine: {engine}. Concurrency analysis simulates a deterministic two-caller race on one state snapshot rather than arbitrary multi-ledger mempool orderings. Constructed estimates do not verify signatures, sequence numbers, fee balances, or raw envelope size. Testnet proof accounts were disposable Friendbot wallets with secret keys discarded.
        </p>
      </div>
    </section>
  );
}
