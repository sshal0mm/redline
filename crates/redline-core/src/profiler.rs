use serde::{Deserialize, Serialize};
use soroban_env_host::budget::Budget;
use soroban_env_host::{Host, TraceEvent, TraceHook};
use std::cell::RefCell;
use std::rc::Rc;
use stellar_xdr::{ContractCostType, DiagnosticEvent, ScVal};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostCategoryRow {
    pub cost_type: String,
    pub iterations: u64,
    pub inputs: Option<u64>,
    pub cpu: u64,
    pub cpu_pct: f64,
    pub mem: u64,
    pub mem_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallFrame {
    pub depth: usize,
    pub label: String,
    pub kind: String, // "contract" | "host_fn"
    pub total_cpu: u64,
    pub self_cpu: u64,
    pub total_mem: u64,
    pub self_mem: u64,
    pub calls: u64,
}

pub fn extract_cost_breakdown(budget: &Budget) -> Result<Vec<CostCategoryRow>, String> {
    let total_cpu = budget
        .get_cpu_insns_consumed()
        .map_err(|e| format!("failed to read CPU budget: {e:?}"))?;
    let mut rows = Vec::new();
    for ty in ContractCostType::variants() {
        let t = budget
            .get_tracker(ty)
            .map_err(|e| format!("failed to read cost tracker {ty:?}: {e:?}"))?;
        if t.cpu > 0 || t.mem > 0 || t.iterations > 0 {
            let cpu_pct = if total_cpu == 0 {
                0.0
            } else {
                ((t.cpu as f64 / total_cpu as f64) * 10000.0).round() / 100.0
            };
            rows.push(CostCategoryRow {
                cost_type: format!("{ty:?}"),
                iterations: t.iterations,
                inputs: t.inputs,
                cpu: t.cpu,
                cpu_pct,
                mem: t.mem,
                mem_pct: 0.0,
            });
        }
    }
    // Trackers accumulate charges. The limit uses peak live memory, which
    // can be smaller after VM teardown refunds transient allocations.
    let charged: u128 = rows.iter().map(|row| u128::from(row.mem)).sum();
    if charged > 0 {
        for row in &mut rows {
            row.mem_pct = (row.mem as f64 * 10000.0 / charged as f64).round() / 100.0;
        }
    }
    rows.sort_by(|a, b| b.cpu.cmp(&a.cpu).then_with(|| b.mem.cmp(&a.mem)));
    Ok(rows)
}

struct ActiveFrame {
    depth: usize,
    label: String,
    kind: &'static str,
    start_cpu: u64,
    start_mem: u64,
    child_cpu: u64,
    child_mem: u64,
}

/// Captures exact per-contract & per-host-function CPU instructions and linear memory bytes
/// using `soroban-env-host::TraceHook`. Records meter read errors explicitly instead of zero-filling.
pub fn make_flamegraph_hook() -> (TraceHook, Rc<RefCell<Vec<CallFrame>>>, Rc<RefCell<Option<String>>>) {
    let frames = Rc::new(RefCell::new(Vec::<CallFrame>::new()));
    let stack = Rc::new(RefCell::new(Vec::<ActiveFrame>::new()));
    let meter_error = Rc::new(RefCell::new(None::<String>));
    let frames_cl = frames.clone();
    let err_cl = meter_error.clone();

    let hook: TraceHook = Rc::new(move |host: &Host, event: TraceEvent| {
        let cpu = match host.budget_cloned().get_cpu_insns_consumed() {
            Ok(v) => v,
            Err(e) => {
                *err_cl.borrow_mut() = Some(format!("TraceHook CPU meter error: {e:?}"));
                return Err(e);
            }
        };
        let mem = match host.budget_cloned().get_mem_bytes_consumed() {
            Ok(v) => v,
            Err(e) => {
                *err_cl.borrow_mut() = Some(format!("TraceHook memory meter error: {e:?}"));
                return Err(e);
            }
        };

        match event {
            TraceEvent::PushCtx(..) => {
                let mut st = stack.borrow_mut();
                let depth = st.len();
                st.push(ActiveFrame {
                    depth,
                    label: "contract_frame".to_string(),
                    kind: "contract",
                    start_cpu: cpu,
                    start_mem: mem,
                    child_cpu: 0,
                    child_mem: 0,
                });
            }
            TraceEvent::PopCtx(..) => {
                let popped = stack.borrow_mut().pop();
                if let Some(f) = popped {
                    let total_cpu = cpu.saturating_sub(f.start_cpu);
                    let total_mem = mem.saturating_sub(f.start_mem);
                    let self_cpu = total_cpu.saturating_sub(f.child_cpu);
                    let self_mem = total_mem.saturating_sub(f.child_mem);
                    if let Some(parent) = stack.borrow_mut().last_mut() {
                        parent.child_cpu = parent.child_cpu.saturating_add(total_cpu);
                        parent.child_mem = parent.child_mem.saturating_add(total_mem);
                    }
                    push_or_merge(
                        &mut frames_cl.borrow_mut(),
                        f.depth,
                        f.label,
                        f.kind,
                        total_cpu,
                        self_cpu,
                        total_mem,
                        self_mem,
                    );
                }
            }
            TraceEvent::EnvCall(name, _) => {
                let mut st = stack.borrow_mut();
                let depth = st.len();
                st.push(ActiveFrame {
                    depth,
                    label: name.to_string(),
                    kind: "host_fn",
                    start_cpu: cpu,
                    start_mem: mem,
                    child_cpu: 0,
                    child_mem: 0,
                });
            }
            TraceEvent::EnvRet(_, _) => {
                let popped = stack.borrow_mut().pop();
                if let Some(f) = popped {
                    let total_cpu = cpu.saturating_sub(f.start_cpu);
                    let total_mem = mem.saturating_sub(f.start_mem);
                    let self_cpu = total_cpu.saturating_sub(f.child_cpu);
                    let self_mem = total_mem.saturating_sub(f.child_mem);
                    if let Some(parent) = stack.borrow_mut().last_mut() {
                        parent.child_cpu = parent.child_cpu.saturating_add(total_cpu);
                        parent.child_mem = parent.child_mem.saturating_add(total_mem);
                    }
                    push_or_merge(
                        &mut frames_cl.borrow_mut(),
                        f.depth,
                        f.label,
                        f.kind,
                        total_cpu,
                        self_cpu,
                        total_mem,
                        self_mem,
                    );
                }
            }
            TraceEvent::Begin | TraceEvent::End => {}
        }
        Ok(())
    });

    (hook, frames, meter_error)
}

fn push_or_merge(
    frames: &mut Vec<CallFrame>,
    depth: usize,
    label: String,
    kind: &'static str,
    total_cpu: u64,
    self_cpu: u64,
    total_mem: u64,
    self_mem: u64,
) {
    if let Some(existing) = frames
        .iter_mut()
        .find(|e| e.depth == depth && e.kind == kind && e.label == label)
    {
        existing.total_cpu = existing.total_cpu.saturating_add(total_cpu);
        existing.self_cpu = existing.self_cpu.saturating_add(self_cpu);
        existing.total_mem = existing.total_mem.saturating_add(total_mem);
        existing.self_mem = existing.self_mem.saturating_add(self_mem);
        existing.calls = existing.calls.saturating_add(1);
    } else {
        frames.push(CallFrame {
            depth,
            label,
            kind: kind.to_string(),
            total_cpu,
            self_cpu,
            total_mem,
            self_mem,
            calls: 1,
        });
    }
}

pub fn format_scval(val: &ScVal) -> String {
    match val {
        ScVal::Bool(b) => b.to_string(),
        ScVal::Void => "void".into(),
        ScVal::U32(n) => n.to_string(),
        ScVal::I32(n) => n.to_string(),
        ScVal::U64(n) => n.to_string(),
        ScVal::I64(n) => n.to_string(),
        ScVal::U128(p) => format!("u128({}, {})", p.hi, p.lo),
        ScVal::I128(p) => format!("i128({}, {})", p.hi, p.lo),
        ScVal::Symbol(s) => format!("\"{}\"", String::from_utf8_lossy(s.0.as_slice())),
        ScVal::String(s) => format!("\"{}\"", String::from_utf8_lossy(s.0.as_slice())),
        ScVal::Bytes(b) => {
            if b.0.len() <= 16 {
                format!("bytes(0x{})", hex::encode(b.0.as_slice()))
            } else {
                format!("bytes({}B)", b.0.len())
            }
        }
        ScVal::Address(addr) => match addr {
            stellar_xdr::ScAddress::Account(acc) => {
                let stellar_xdr::PublicKey::PublicKeyTypeEd25519(k) = &acc.0;
                stellar_strkey::ed25519::PublicKey(k.0)
                    .to_string()
                    .as_str()
                    .to_string()
            }
            stellar_xdr::ScAddress::Contract(c) => {
                stellar_strkey::Contract(c.0 .0)
                    .to_string()
                    .as_str()
                    .to_string()
            }
            other => format!("{other:?}"),
        },
        ScVal::Vec(Some(v)) => {
            let parts: Vec<String> = v.0.iter().map(format_scval).collect();
            format!("[{}]", parts.join(", "))
        }
        ScVal::Map(Some(m)) => {
            let parts: Vec<String> = m
                .0
                .iter()
                .map(|e| format!("{}: {}", format_scval(&e.key), format_scval(&e.val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        ScVal::Error(err) => format!("{err:?}"),
        other => format!("{other:?}"),
    }
}

pub fn enrich_contract_labels(frames: &mut [CallFrame], events: &[DiagnosticEvent]) {
    let mut labels = Vec::new();
    for ev in events {
        let stellar_xdr::ContractEventBody::V0(v0) = &ev.event.body;
        if let Some(ScVal::Symbol(sym)) = v0.topics.first() {
            if sym.0.as_slice() == b"fn_call" && v0.topics.len() >= 3 {
                let contract = match &v0.topics[1] {
                    ScVal::Bytes(b) if b.0.len() == 32 => {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(b.0.as_slice());
                        stellar_strkey::Contract(arr)
                            .to_string()
                            .as_str()
                            .to_string()
                    }
                    other => format_scval(other),
                };
                let fn_name = format_scval(&v0.topics[2]).trim_matches('"').to_string();
                labels.push(format!("{contract}::{fn_name}"));
            }
        }
    }
    let mut idx = 0usize;
    for f in frames.iter_mut() {
        if f.kind == "contract" && f.label == "contract_frame" {
            if let Some(lbl) = labels.get(idx) {
                f.label = lbl.clone();
                idx += 1;
            }
        }
    }
}

pub fn format_diagnostic_events(events: &[DiagnosticEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|ev| {
            let stellar_xdr::ContractEventBody::V0(v0) = &ev.event.body;
            let topics: Vec<String> = v0.topics.iter().map(format_scval).collect();
            let topic0 = topics.first().map(|s| s.as_str()).unwrap_or("");
            if topic0 == "\"core_metrics\"" {
                return None;
            }
            let data = format_scval(&v0.data);
            let status = if ev.in_successful_contract_call {
                "ok"
            } else {
                "err"
            };
            Some(format!("[{status}] [{}] -> {data}", topics.join(", ")))
        })
        .collect()
}
