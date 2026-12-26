mod server;

use clap::{Parser, Subcommand, ValueEnum};
use redline_core::{
    analyze, AnalyzeError, AnalyzeRequest, Network, NetworkConfig, RedlineReport, RpcClient,
};
use serde_json::json;
use std::process::ExitCode;

#[derive(Debug, Clone, ValueEnum)]
enum NetArg {
    Testnet,
    Mainnet,
}

impl From<NetArg> for Network {
    fn from(n: NetArg) -> Self {
        match n {
            NetArg::Testnet => Network::Testnet,
            NetArg::Mainnet => Network::Mainnet,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "redline",
    about = "Soroban Protocol 30 hard-limit preflight profiler & concurrent footprint-race detector"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch and display live Protocol 30 CONFIG_SETTING_* network caps
    Caps {
        #[arg(long, value_enum, default_value = "testnet")]
        network: NetArg,
        #[arg(long)]
        rpc: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Audit a Soroban transaction XDR or contract call (exit 0=PASS, 1=FAIL, 2=INCONCLUSIVE)
    Check {
        #[arg(long, value_enum, default_value = "testnet")]
        network: NetArg,
        #[arg(long)]
        rpc: Option<String>,
        #[arg(long)]
        xdr: Option<String>,
        #[arg(long)]
        contract: Option<String>,
        #[arg(long, visible_alias = "fn")]
        function: Option<String>,
        /// Typed JSON array of ScVal args, e.g. '[{"type":"u32","value":18}]'. Types: bool|u32|i32|u64|i64|u128|i128|symbol|string|address|bytes|vec
        #[arg(long)]
        args: Option<String>,
        /// Optional G... source account for RPC simulation (defaults to public genesis key GAAZI4...CWN7 for read-only estimates)
        #[arg(long)]
        source: Option<String>,
        /// Enable two-caller concurrent footprint-race check (OZ#752)
        #[arg(long)]
        concurrency: bool,
        /// Caller B typed JSON args array (same schema as --args; defaults to --args if omitted)
        #[arg(long)]
        args_b: Option<String>,
        /// Optional Caller B G... source account (defaults to --source)
        #[arg(long)]
        source_b: Option<String>,
        /// Also test reverse concurrency order (B -> A) in addition to (A -> B)
        #[arg(long)]
        reverse_order: bool,
        /// Skip calling RPC simulateTransaction (cannot substantiate RPC mismatch)
        #[arg(long)]
        skip_rpc_sim: bool,
        /// Emit schema v2.0.0 JSON (report on stdout; CLI input/RPC errors as JSON on stderr with exit 2)
        #[arg(long)]
        json: bool,
    },
    /// Start the local Axum HTTP API server (defaults to loopback 127.0.0.1)
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        #[arg(long, default_value = "8787")]
        port: u16,
        #[arg(long)]
        web_dir: Option<String>,
        /// Hosted mode: enforce strict server-configured RPC endpoints only
        #[arg(long)]
        hosted: bool,
        /// Explicitly allow caller-supplied rpc_url / network_passphrase overrides (ignored if --hosted)
        #[arg(long)]
        allow_custom_rpc: bool,
        /// Optional explicit CORS allowed origin (default: same-origin only)
        #[arg(long)]
        allow_origin: Option<String>,
        /// Maximum concurrent analyses
        #[arg(long, default_value = "4")]
        max_concurrency: usize,
        /// Maximum queued waiting requests before returning 503
        #[arg(long, default_value = "16")]
        max_queue: usize,
        /// Per-request analysis timeout in seconds
        #[arg(long, default_value = "25")]
        timeout_secs: u64,
    },
}

fn print_report(r: &RedlineReport) {
    println!("=== REDLINE PREFLIGHT REPORT (schema v{}) ===", r.schema_version);
    println!(
        "Network: {} (Protocol {}, Ledger {}, RPC={})",
        r.provenance.network, r.provenance.protocol_version, r.provenance.latest_ledger, r.provenance.rpc_endpoint
    );
    println!("Target:  {}", r.target);
    println!(
        "Overall: {} (exit {}) — {}",
        r.overall_verdict, r.exit_code, r.verdict_summary
    );
    println!(
        "Completeness: {} (requested: {} | completed: {})",
        r.completeness.status,
        r.completeness.checks_requested.join(", "),
        r.completeness.checks_completed.join(", ")
    );
    println!(
        "Input Kind: {} | Invocation: {}",
        r.invocation.input_kind, r.invocation.status
    );
    println!(
        "RPC Comparison: {} (rpc_verdict={}, observed_mismatch={})",
        r.rpc_comparison.status,
        r.rpc_comparison.rpc_verdict,
        if r.rpc_comparison.observed_mismatch { "YES" } else { "no" }
    );
    if let Some(err) = &r.invoke_error {
        println!("Invoke Error: {err}");
    }
    if let Some(rv) = &r.return_value {
        println!("Return Value: {rv}");
    }
    println!(
        "Usage:   CPU={} insns | Memory={} bytes | Events={} bytes | Footprint RO={} RW={}",
        r.cpu_insns,
        r.mem_bytes,
        r.events_size_bytes,
        r.footprint.read_only.len(),
        r.footprint.read_write.len()
    );

    if !r.violations.is_empty() {
        println!("\n--- Violations / Incomplete Blockers ---");
        for v in &r.violations {
            println!("  [{}] {} — {}", v.severity.to_uppercase(), v.code, v.message);
            if let Some(d) = &v.detail {
                println!("      -> {d}");
            }
        }
    }

    if !r.warnings.is_empty() {
        println!("\n--- Warnings ---");
        for w in &r.warnings {
            println!("  [WARN] {} — {}", w.code, w.message);
        }
    }

    println!("\n--- Hard-Limit Checks (live CONFIG_SETTING_*) ---");
    for c in &r.limits {
        let enf = if c.rpc_enforced_historically { "hist:yes" } else { "hist:NO " };
        println!(
            "  [{:10}] [{enf}] {:32} {:>10} / {:<10} {:<7} ({:>6.2}%)",
            c.status, c.name, c.measured, c.limit, c.unit, c.utilization_pct
        );
        if c.status != "PASS" {
            if let Some(d) = &c.detail {
                println!("               -> {d}");
            }
        }
    }

    if !r.cost_breakdown.is_empty() {
        println!("\n--- Top CPU / cumulative memory charges (% of all categories) ---");
        for row in r.cost_breakdown.iter().take(8) {
            println!(
                "  {:30} cpu={:>9} ({:>5.2}%)  mem={:>9} ({:>5.2}%)  iters={}",
                row.cost_type, row.cpu, row.cpu_pct, row.mem, row.mem_pct, row.iterations
            );
        }
    }

    if !r.flamegraph.is_empty() {
        println!("\n--- Call Trace Flamegraph (top 10 frames) ---");
        for f in r.flamegraph.iter().take(10) {
            let indent = "  ".repeat(f.depth.min(4));
            println!(
                "  {indent}[{}] {} (x{}) total_cpu={} self_cpu={} total_mem={}",
                f.kind, f.label, f.calls, f.total_cpu, f.self_cpu, f.total_mem
            );
        }
    }

    if let Some(conc) = &r.concurrency {
        println!("\n--- 2-Caller Concurrent Footprint Check ({}) ---", conc.tested_order);
        println!("  Verdict: {}", conc.verdict);
        println!(
            "  Tx A@S0={} | Tx B@S0={} | Tx B(enf control)@S0={} | Tx B(frozen)@S1={}",
            conc.tx_a_on_s0, conc.tx_b_on_s0, conc.tx_b_enforcing_on_s0, conc.tx_b_on_s1
        );
        println!("  Summary: {}", conc.summary);
        println!("  Recommendation: {}", conc.recommendation);
        if !conc.shared_write_keys.is_empty() {
            println!("  Shared write keys: {:?}", conc.shared_write_keys);
        }
        if !conc.newly_required_keys.is_empty() {
            println!("  Newly required keys on S1: {:?}", conc.newly_required_keys);
        }
        if let Some(mk) = &conc.missing_footprint_key {
            println!("  Missing footprint key: {mk}");
        }
        if !conc.untested_scope.is_empty() {
            println!("  Untested scope: {}", conc.untested_scope.join("; "));
        }
    }

    if !r.invocation.scope_notes.is_empty() {
        println!("\n--- Scope Notes ---");
        for n in &r.invocation.scope_notes {
            println!("  - {n}");
        }
    }
}

fn emit_cli_error(json_mode: bool, code: &str, message: &str) -> ExitCode {
    if json_mode {
        let payload = json!({
            "schema_version": redline_core::SCHEMA_VERSION,
            "overall_verdict": "INCONCLUSIVE",
            "exit_code": 2,
            "error_code": code,
            "error": message
        });
        eprintln!("{}", serde_json::to_string_pretty(&payload).unwrap());
    } else {
        eprintln!("Redline INCONCLUSIVE ({code}): {message}");
    }
    ExitCode::from(2)
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.cmd {
        Command::Caps { network, rpc, json } => {
            let net: Network = network.into();
            let url = rpc.unwrap_or_else(|| net.default_rpc_url().to_string());
            let res = tokio::task::spawn_blocking(move || {
                let client = RpcClient::new(&url)?;
                client.validate_network_and_protocol(net.passphrase())?;
                NetworkConfig::fetch(&client).map(|c| c.summary)
            })
            .await;
            match res {
                Ok(Ok(summary)) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&summary).unwrap());
                    } else {
                        println!(
                            "Live Protocol {} Caps ({}, ledger {}):",
                            summary.protocol_version,
                            net.as_str(),
                            summary.latest_ledger
                        );
                        println!("  tx_max_instructions:               {}", summary.tx_max_instructions);
                        println!("  tx_memory_limit:                   {} bytes", summary.tx_memory_limit);
                        println!("  tx_max_contract_events_size_bytes: {} bytes", summary.tx_max_contract_events_size_bytes);
                        println!("  contract_data_key_size_bytes:      {} bytes", summary.contract_data_key_size_bytes);
                        println!("  contract_data_entry_size_bytes:    {} bytes", summary.contract_data_entry_size_bytes);
                        println!("  tx_max_write_ledger_entries:       {}", summary.tx_max_write_ledger_entries);
                        println!("  tx_max_write_bytes:                {} bytes", summary.tx_max_write_bytes);
                        println!("  tx_max_disk_read_entries:          {}", summary.tx_max_disk_read_entries);
                        println!("  tx_max_disk_read_bytes:            {} bytes", summary.tx_max_disk_read_bytes);
                        println!("  tx_max_footprint_entries:          {}", summary.tx_max_footprint_entries);
                        println!("  tx_max_size_bytes:                 {} bytes", summary.tx_max_size_bytes);
                        println!("  contract_max_size_bytes:           {} bytes", summary.contract_max_size_bytes);
                    }
                    ExitCode::SUCCESS
                }
                Ok(Err(e)) => emit_cli_error(json, "CAPS_ERROR", &e.to_string()),
                Err(e) => emit_cli_error(json, "JOIN_ERROR", &e.to_string()),
            }
        }
        Command::Check {
            network,
            rpc,
            xdr,
            contract,
            function,
            args,
            source,
            concurrency,
            args_b,
            source_b,
            reverse_order,
            skip_rpc_sim,
            json,
        } => {
            let parsed_args = match args {
                Some(s) => match serde_json::from_str(&s) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        return emit_cli_error(json, "INVALID_ARGS_JSON", &format!("Invalid --args JSON: {e}"));
                    }
                },
                None => None,
            };
            let parsed_args_b = match args_b {
                Some(s) => match serde_json::from_str(&s) {
                    Ok(v) => Some(v),
                    Err(e) => {
                        return emit_cli_error(json, "INVALID_ARGS_B_JSON", &format!("Invalid --args-b JSON: {e}"));
                    }
                },
                None => None,
            };
            let req = AnalyzeRequest {
                network: network.into(),
                rpc_url: rpc,
                network_passphrase: None,
                xdr,
                contract,
                function,
                args: parsed_args,
                source,
                concurrency,
                args_b: parsed_args_b,
                source_b,
                check_reverse_order: reverse_order,
                skip_rpc_sim,
            };
            let res = tokio::task::spawn_blocking(move || analyze(&req)).await;
            match res {
                Ok(Ok(report)) => {
                    if json {
                        println!("{}", serde_json::to_string_pretty(&report).unwrap());
                    } else {
                        print_report(&report);
                    }
                    ExitCode::from(report.exit_code)
                }
                Ok(Err(e)) => {
                    let code = match e {
                        AnalyzeError::InvalidInput(_) => "INVALID_INPUT",
                        AnalyzeError::Rpc(_) => "RPC_ERROR",
                        AnalyzeError::Simulation(_) => "SIMULATION_ERROR",
                        AnalyzeError::Cancelled => "CANCELLED",
                    };
                    emit_cli_error(json, code, &e.to_string())
                }
                Err(e) => emit_cli_error(json, "JOIN_ERROR", &e.to_string()),
            }
        }
        Command::Serve {
            bind,
            port,
            web_dir,
            hosted,
            allow_custom_rpc,
            allow_origin,
            max_concurrency,
            max_queue,
            timeout_secs,
        } => {
            let cfg = server::ServerConfig {
                bind,
                port,
                web_dir,
                hosted,
                allow_custom_rpc: allow_custom_rpc && !hosted,
                allow_origin,
                max_concurrency: max_concurrency.max(1),
                max_queue,
                timeout_secs: timeout_secs.max(1),
            };
            match server::run_server(cfg).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Server error: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
