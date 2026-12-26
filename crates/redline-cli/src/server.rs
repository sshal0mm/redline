use axum::{
    extract::{DefaultBodyLimit, Query, State},
    http::{header, HeaderValue, Method, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use redline_core::{analyze_with_cancel, AnalyzeError, AnalyzeRequest, Network, NetworkConfig, RpcClient, SCHEMA_VERSION};
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

pub const MAX_BODY_BYTES: usize = 256 * 1024;
pub const MAX_JSON_DEPTH: usize = 16;
pub const MAX_JSON_ARRAY_LEN: usize = 256;
pub const MAX_XDR_BYTES: usize = 200_000;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
    pub web_dir: Option<String>,
    pub hosted: bool,
    pub allow_custom_rpc: bool,
    pub allow_origin: Option<String>,
    pub max_concurrency: usize,
    pub max_queue: usize,
    pub timeout_secs: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".to_string(),
            port: 8787,
            web_dir: None,
            hosted: false,
            allow_custom_rpc: false,
            allow_origin: None,
            max_concurrency: 4,
            max_queue: 16,
            timeout_secs: 25,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub hosted: bool,
    pub allow_custom_rpc: bool,
    pub allow_origin: Option<String>,
    pub semaphore: Arc<Semaphore>,
    pub in_flight_and_queued: Arc<AtomicUsize>,
    pub max_total_pending: usize,
    pub timeout: Duration,
    /// Optional local test override mapping network -> mock RPC URL (never exposed via HTTP).
    pub configured_rpc_override_testnet: Option<String>,
    pub configured_rpc_override_mainnet: Option<String>,
}

impl AppState {
    pub fn from_config(cfg: &ServerConfig) -> Self {
        let max_conc = cfg.max_concurrency.max(1);
        let max_total_pending = max_conc.saturating_add(cfg.max_queue);
        Self {
            hosted: cfg.hosted,
            allow_custom_rpc: cfg.allow_custom_rpc && !cfg.hosted,
            allow_origin: cfg.allow_origin.clone(),
            semaphore: Arc::new(Semaphore::new(max_conc)),
            in_flight_and_queued: Arc::new(AtomicUsize::new(0)),
            max_total_pending,
            timeout: Duration::from_secs(cfg.timeout_secs.max(1)),
            configured_rpc_override_testnet: None,
            configured_rpc_override_mainnet: None,
        }
    }

    fn rpc_url_for(&self, net: Network) -> String {
        match net {
            Network::Testnet => self
                .configured_rpc_override_testnet
                .clone()
                .unwrap_or_else(|| net.default_rpc_url().to_string()),
            Network::Mainnet => self
                .configured_rpc_override_mainnet
                .clone()
                .unwrap_or_else(|| net.default_rpc_url().to_string()),
        }
    }
}

struct PendingGuard(Arc<AtomicUsize>);
impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_enter_queue(state: &AppState) -> Option<PendingGuard> {
    let mut cur = state.in_flight_and_queued.load(Ordering::Acquire);
    loop {
        if cur >= state.max_total_pending {
            return None;
        }
        match state.in_flight_and_queued.compare_exchange_weak(
            cur,
            cur + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Some(PendingGuard(state.in_flight_and_queued.clone())),
            Err(next) => cur = next,
        }
    }
}

fn parse_explicit_network(raw: Option<&str>) -> Result<Network, String> {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("testnet") => Ok(Network::Testnet),
        Some("mainnet") => Ok(Network::Mainnet),
        Some(other) => Err(format!("Unsupported network '{other}'. Use 'testnet' or 'mainnet'.")),
        None => Err("Missing required 'network' parameter ('testnet' or 'mainnet').".into()),
    }
}

fn validate_json_bounds(v: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_JSON_DEPTH {
        return Err(format!("JSON nesting depth exceeds limit ({MAX_JSON_DEPTH})."));
    }
    match v {
        Value::Array(arr) => {
            if arr.len() > MAX_JSON_ARRAY_LEN {
                return Err(format!("JSON array length exceeds limit ({MAX_JSON_ARRAY_LEN})."));
            }
            for item in arr {
                validate_json_bounds(item, depth + 1)?;
            }
        }
        Value::Object(map) => {
            if map.len() > MAX_JSON_ARRAY_LEN {
                return Err(format!("JSON object key count exceeds limit ({MAX_JSON_ARRAY_LEN})."));
            }
            for val in map.values() {
                validate_json_bounds(val, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Deserialize)]
struct CapsQuery {
    network: Option<String>,
    rpc_url: Option<String>,
    network_passphrase: Option<String>,
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "service": "redline",
        "schema_version": SCHEMA_VERSION,
        "engine": "soroban-env-host 30.0.1",
        "protocol_target": 30,
        "hosted": state.hosted,
        "custom_rpc_allowed": state.allow_custom_rpc
    }))
}

async fn get_caps(State(state): State<AppState>, Query(q): Query<CapsQuery>) -> impl IntoResponse {
    let network = match parse_explicit_network(q.network.as_deref()) {
        Ok(n) => n,
        Err(msg) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))),
    };

    if !state.allow_custom_rpc && (q.rpc_url.is_some() || q.network_passphrase.is_some()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Custom rpc_url and network_passphrase overrides are disabled on this server."
            })),
        );
    }

    let Some(_pending) = try_enter_queue(&state) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Server busy: analysis queue is full. Retry shortly." })),
        );
    };
    let Ok(_permit) = tokio::time::timeout(state.timeout, state.semaphore.clone().acquire_owned()).await else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Timed out waiting for analysis slot." })),
        );
    };
    let Ok(permit) = _permit else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Server shutting down." })),
        );
    };

    let rpc_url = match q.rpc_url {
        Some(u) if state.allow_custom_rpc => u,
        _ => state.rpc_url_for(network),
    };
    let expected_passphrase = match q.network_passphrase {
        Some(p) if state.allow_custom_rpc => p,
        _ => network.passphrase().to_string(),
    };

    let handle = tokio::task::spawn_blocking(move || {
        // A timeout or disconnected HTTP client cannot cancel a blocking RPC.
        // Hold capacity until the worker actually returns.
        let _permit = permit;
        let rpc = RpcClient::new(&rpc_url)?;
        rpc.validate_network_and_protocol(&expected_passphrase)?;
        let cfg = NetworkConfig::fetch(&rpc)?;
        Ok::<_, redline_core::rpc::RpcError>((rpc.redacted_url, cfg.summary))
    });

    match tokio::time::timeout(state.timeout, handle).await {
        Ok(Ok(Ok((url, summary)))) => (
            StatusCode::OK,
            Json(json!({
                "network": network.as_str(),
                "rpc_url": url,
                "caps": summary
            })),
        ),
        Ok(Ok(Err(e))) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": e.to_string() })),
        ),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Internal task error: {e}") })),
        ),
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(json!({ "error": "Timed out fetching network caps from RPC." })),
        ),
    }
}

async fn get_presets() -> impl IntoResponse {
    Json(json!({
        "proof_contracts": {
            "limit_breaker": {
                "network": "testnet",
                "contract_id": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
                "wasm_sha256": "ce689ba98fc6073d085560c06d88a7040f03583ffab508193537f5e976d74a21",
                "upload_tx": "008078f4d907d9683406606a4e3a1d39aa164e6a7f22b23176895a58db2837a5",
                "deploy_tx": "86b110d7ca335992232a3e3f3d5db33a6b774d7848474c0444dea2ec7ee2742e"
            },
            "footprint_race": {
                "network": "testnet",
                "contract_id": "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
                "wasm_sha256": "de1dd10dca0a46461fe614be97e4e47bbf22328fe837fe66b444fd643131be4a",
                "upload_tx": "ecb38d0e87431dc9fdf34876ed3beeafc4075acfa6689a2a13585d57d3856f5c",
                "deploy_tx": "787d8fbdca7d32976255e3e931a86fc773a7597af5d82a2b6671bda9a96afaba"
            }
        },
        "presets": [
            {
                "id": "events_overflow_1734",
                "title": "Contract events overflow (stellar-rpc#964)",
                "issue_url": "https://github.com/stellar/stellar-rpc/issues/964",
                "verified_testnet_tx": "fcbebf7b7c727173dc0a3fd0a2cfa7e5779c4548e40ef6555fa7dc19a0d0ff86",
                "persisted_on_ledger": true,
                "request": {
                    "network": "testnet",
                    "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
                    "function": "emit_events",
                    "args": [{"type": "u32", "value": 18}, {"type": "u32", "value": 1024}],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": false
                }
            },
            {
                "id": "key_size_1734",
                "title": "Contract data key overflow (rs-soroban-env#1734)",
                "issue_url": "https://github.com/stellar/rs-soroban-env/issues/1734",
                "verified_testnet_tx": null,
                "persisted_on_ledger": false,
                "request": {
                    "network": "testnet",
                    "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
                    "function": "write_blob",
                    "args": [{"type": "u32", "value": 300}, {"type": "u32", "value": 32}],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": false
                }
            },
            {
                "id": "write_entries_1734",
                "title": "Write entry count overflow (rs-soroban-env#1734)",
                "issue_url": "https://github.com/stellar/rs-soroban-env/issues/1734",
                "verified_testnet_tx": null,
                "persisted_on_ledger": false,
                "request": {
                    "network": "testnet",
                    "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
                    "function": "write_many",
                    "args": [{"type": "u32", "value": 205}, {"type": "u32", "value": 32}],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": false
                }
            },
            {
                "id": "safe_baseline",
                "title": "Safe single-event write (emit_safe)",
                "verified_testnet_tx": "b563cac9b28f60b97045d3b8bd277df702e04984b7b9d87b07a68e38f3c6fc0e",
                "persisted_on_ledger": true,
                "request": {
                    "network": "testnet",
                    "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
                    "function": "emit_safe",
                    "args": [],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": false
                }
            },
            {
                "id": "oz_752_racy",
                "title": "OZ#752 concurrent footprint race (grant_role_racy)",
                "issue_url": "https://github.com/OpenZeppelin/stellar-contracts/issues/752",
                "verified_testnet_tx_a": "4f0444f5b36c3defb6a8667d62b1b5499d3b1435773992c35a35a97aef340666",
                "verified_testnet_tx_b": "b3b5ebf17585e488735cd00b117834185e7a6e119df434b2034f5011d311840d",
                "persisted_on_ledger": true,
                "request": {
                    "network": "testnet",
                    "contract": "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
                    "function": "grant_role_racy",
                    "args": [{"type": "symbol", "value": "WLISTED"}, {"type": "address", "value": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": true,
                    "args_b": [{"type": "symbol", "value": "WLISTED"}, {"type": "address", "value": "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}],
                    "source_b": "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"
                }
            },
            {
                "id": "oz_752_safe",
                "title": "OZ#752 disjoint membership map (grant_role_safe)",
                "issue_url": "https://github.com/OpenZeppelin/stellar-contracts/issues/752",
                "verified_testnet_tx_a": "d31e05745458ae0f1846f2dfe7e4327bde36384cc7ea4f92f43751adb236ba63",
                "verified_testnet_tx_b": "2f7ce253ea0047a8ff75c47ebc2a4bc0d2be65a8c24c7b07308890338df0e73e",
                "persisted_on_ledger": true,
                "request": {
                    "network": "testnet",
                    "contract": "CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX",
                    "function": "grant_role_safe",
                    "args": [{"type": "symbol", "value": "WLISTED"}, {"type": "address", "value": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO"}],
                    "source": "GBLYK3UE26G43Z4EGDV2MBIKCTM6RP443KAHIYHJJ7EJZUONKOPWBMDO",
                    "concurrency": true,
                    "args_b": [{"type": "symbol", "value": "WLISTED"}, {"type": "address", "value": "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"}],
                    "source_b": "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG"
                }
            },
            {
                "id": "ext_blend_testnet",
                "title": "External — Blend V2 Testnet Pool (get_config)",
                "persisted_on_ledger": false,
                "request": {
                    "network": "testnet",
                    "contract": "CCEBVDYM32YNYCVNRXQKDFFPISJJCV557CDZEIRBEE4NCV4KHPQ44HGF",
                    "function": "get_config",
                    "args": [],
                    "concurrency": false
                }
            },
            {
                "id": "ext_reflector_testnet",
                "title": "External — Reflector SEP-40 Oracle Testnet (assets)",
                "persisted_on_ledger": false,
                "request": {
                    "network": "testnet",
                    "contract": "CCYOZJCOPG34LLQQ7N24YXBM7LL62R7ONMZ3G6WZAAYPB5OYKOMJRN63",
                    "function": "assets",
                    "args": [],
                    "concurrency": false
                }
            },
            {
                "id": "ext_reflector_mainnet",
                "title": "External — Reflector SEP-40 Oracle Mainnet (assets)",
                "persisted_on_ledger": false,
                "request": {
                    "network": "mainnet",
                    "contract": "CAFJZQWSED6YAWZU3GWRTOCNPPCGBN32L7QV43XX5LZLFTK6JLN34DLN",
                    "function": "assets",
                    "args": [],
                    "concurrency": false
                }
            }
        ]
    }))
}

async fn post_analyze(State(state): State<AppState>, body: axum::body::Bytes) -> impl IntoResponse {
    let raw_json: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid JSON body: {e}") })),
            );
        }
    };

    if let Err(msg) = validate_json_bounds(&raw_json, 0) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })));
    }

    let mut req: AnalyzeRequest = match serde_json::from_value(raw_json) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid analyze request: {e}") })),
            );
        }
    };

    if !state.allow_custom_rpc && (req.rpc_url.is_some() || req.network_passphrase.is_some()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Custom rpc_url and network_passphrase overrides are disabled on this server."
            })),
        );
    }

    if let Some(xdr) = &req.xdr {
        if xdr.len() > MAX_XDR_BYTES {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("XDR payload exceeds limit ({MAX_XDR_BYTES} chars).") })),
            );
        }
    }

    if !state.allow_custom_rpc {
        req.rpc_url = Some(state.rpc_url_for(req.network));
        req.network_passphrase = Some(req.network.passphrase().to_string());
    }

    let Some(_pending) = try_enter_queue(&state) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": "Server busy: analysis queue is full. Retry shortly." })),
        );
    };

    let permit = match tokio::time::timeout(state.timeout, state.semaphore.clone().acquire_owned()).await {
        Ok(Ok(p)) => p,
        Ok(Err(_)) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "Server shutting down." })),
            );
        }
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "Timed out waiting for analysis slot." })),
            );
        }
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = cancel.clone();
    let timeout = state.timeout;

    let handle = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        analyze_with_cancel(&req, Some(cancel_bg))
    });

    match tokio::time::timeout(timeout, handle).await {
        Ok(Ok(Ok(report))) => (StatusCode::OK, Json(serde_json::to_value(report).unwrap())),
        Ok(Ok(Err(e))) => {
            let status = match e {
                AnalyzeError::InvalidInput(_) => StatusCode::BAD_REQUEST,
                AnalyzeError::Rpc(_) => StatusCode::BAD_GATEWAY,
                AnalyzeError::Cancelled => StatusCode::GATEWAY_TIMEOUT,
                AnalyzeError::Simulation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            };
            (
                status,
                Json(json!({
                    "schema_version": SCHEMA_VERSION,
                    "overall_verdict": "INCONCLUSIVE",
                    "exit_code": 2,
                    "error": e.to_string()
                })),
            )
        }
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Internal task error: {e}") })),
        ),
        Err(_) => {
            cancel.store(true, Ordering::Relaxed);
            (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({
                    "schema_version": SCHEMA_VERSION,
                    "overall_verdict": "INCONCLUSIVE",
                    "exit_code": 2,
                    "error": "Analysis timed out and was cancelled."
                })),
            )
        }
    }
}

fn resolve_web_dir(override_dir: Option<String>) -> Option<PathBuf> {
    if let Some(d) = override_dir {
        let p = PathBuf::from(d);
        if p.join("index.html").is_file() {
            return Some(p);
        }
        return None;
    }
    for candidate in ["web/dist", "./dist", "../web/dist"] {
        let p = PathBuf::from(candidate);
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    None
}

pub fn build_router(state: AppState, web_dir: Option<String>) -> Router {
    let mut app = Router::new()
        .route("/api/health", get(health))
        .route("/api/caps", get(get_caps))
        .route("/api/presets", get(get_presets))
        .route("/api/analyze", post(post_analyze))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES));

    if let Some(origin) = &state.allow_origin {
        if let Ok(hv) = origin.parse::<HeaderValue>() {
            let cors = CorsLayer::new()
                .allow_origin(hv)
                .allow_methods([Method::GET, Method::POST])
                .allow_headers([header::CONTENT_TYPE]);
            app = app.layer(cors);
        }
    }

    let app = app.with_state(state);
    if let Some(dir) = resolve_web_dir(web_dir) {
        let index = dir.join("index.html");
        app.fallback_service(ServeDir::new(dir).not_found_service(ServeFile::new(index)))
    } else {
        app
    }
}

pub async fn run_server(cfg: ServerConfig) -> Result<(), Box<dyn std::error::Error>> {
    let ip: IpAddr = cfg.bind.parse()?;
    let addr = SocketAddr::new(ip, cfg.port);
    let state = AppState::from_config(&cfg);
    let mode = if cfg.hosted {
        "hosted (strict)"
    } else if cfg.allow_custom_rpc {
        "local (custom RPC allowed)"
    } else {
        "local (default safe)"
    };
    let app = build_router(state, cfg.web_dir.clone());
    println!(
        "Redline API listening on http://{addr} [mode={mode}, max_conc={}, max_queue={}, timeout={}s]",
        cfg.max_concurrency, cfg.max_queue, cfg.timeout_secs
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn http_req(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String, String) {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() {
            req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        if !body.is_empty() {
            stream.write_all(body.as_bytes()).await.unwrap();
        }
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let raw = String::from_utf8_lossy(&buf).to_string();
        let (head, resp_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let status_line = head.lines().next().unwrap_or("");
        let code: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (code, head.to_ascii_lowercase(), resp_body.to_string())
    }

    async fn start_test_server(cfg: ServerConfig, mock_rpc: Option<String>) -> SocketAddr {
        let mut state = AppState::from_config(&cfg);
        state.configured_rpc_override_testnet = mock_rpc;
        let app = build_router(state, Some("/nonexistent-dir-for-api-tests".into()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        addr
    }

    #[test]
    fn test_default_bind_is_loopback() {
        let cfg = ServerConfig::default();
        assert_eq!(cfg.bind, "127.0.0.1");
        assert!(!cfg.allow_custom_rpc);
        assert!(cfg.allow_origin.is_none());
    }

    #[tokio::test]
    async fn test_rejects_overrides_bad_network_cors_body_and_depth() {
        let cfg = ServerConfig::default();
        let addr = start_test_server(cfg, None).await;

        // 1. No permissive Access-Control-Allow-Origin: *
        let (code, head, _) = http_req(
            addr,
            "GET",
            "/api/health",
            &[("Origin", "https://evil.example")],
            "",
        )
        .await;
        assert_eq!(code, 200);
        assert!(!head.contains("access-control-allow-origin"));

        // 2. Reject rpc_url and network_passphrase overrides on /api/caps
        let (code, _, _) = http_req(
            addr,
            "GET",
            "/api/caps?network=testnet&rpc_url=http://127.0.0.1:9",
            &[],
            "",
        )
        .await;
        assert_eq!(code, 400);

        let (code, _, _) = http_req(
            addr,
            "GET",
            "/api/caps?network=testnet&network_passphrase=custom",
            &[],
            "",
        )
        .await;
        assert_eq!(code, 400);

        // 3. Reject missing/unknown network on /api/caps
        let (code, _, _) = http_req(addr, "GET", "/api/caps?network=futurenet", &[], "").await;
        assert_eq!(code, 400);

        let (code, _, _) = http_req(addr, "GET", "/api/caps", &[], "").await;
        assert_eq!(code, 400);

        // 4. Reject rpc_url / network_passphrase overrides on /api/analyze
        let body = json!({
            "network": "testnet",
            "rpc_url": "http://127.0.0.1:9",
            "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
            "function": "emit_safe",
            "concurrency": false
        })
        .to_string();
        let (code, _, _) = http_req(
            addr,
            "POST",
            "/api/analyze",
            &[("Content-Type", "application/json")],
            &body,
        )
        .await;
        assert_eq!(code, 400);

        // 5. Reject body > 256 KB
        let huge = "a".repeat(MAX_BODY_BYTES + 1024);
        let huge_body = format!(r#"{{"network":"testnet","xdr":"{huge}","concurrency":false}}"#);
        let (code, _, _) = http_req(
            addr,
            "POST",
            "/api/analyze",
            &[("Content-Type", "application/json")],
            &huge_body,
        )
        .await;
        assert_eq!(code, 413);

        // 6. Reject excessive JSON nesting depth
        let mut nested = json!(1);
        for _ in 0..20 {
            nested = json!([nested]);
        }
        let deep_body = json!({
            "network": "testnet",
            "contract": "CBADAE5WUJSOUWNZSWM7H7R3QXY32STKVQOGY2NNJOL564IL3RVCDCZM",
            "function": "emit_safe",
            "args": nested,
            "concurrency": false
        })
        .to_string();
        let (code, _, _) = http_req(
            addr,
            "POST",
            "/api/analyze",
            &[("Content-Type", "application/json")],
            &deep_body,
        )
        .await;
        assert_eq!(code, 400);
    }

    #[tokio::test]
    async fn disconnected_caps_request_keeps_its_worker_slot() {
        let rpc = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut state = AppState::from_config(&ServerConfig {
            max_concurrency: 1,
            ..Default::default()
        });
        state.configured_rpc_override_testnet = Some(format!("http://{}", rpc.local_addr().unwrap()));
        let slots = state.semaphore.clone();
        let request = tokio::spawn(get_caps(State(state), Query(CapsQuery {
            network: Some("testnet".to_owned()),
            rpc_url: None,
            network_passphrase: None,
        })));
        let (mut socket, _) = tokio::time::timeout(Duration::from_secs(3), rpc.accept())
            .await.unwrap().unwrap();
        let mut buffer = [0; 2048];
        socket.read(&mut buffer).await.unwrap();
        request.abort();
        let _ = request.await;
        let available_during_rpc = slots.available_permits();
        socket.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        drop(rpc);
        let _slot = tokio::time::timeout(Duration::from_secs(3), slots.acquire())
            .await.unwrap().unwrap();
        assert_eq!(available_during_rpc, 0);
    }

    #[tokio::test]
    async fn test_queue_overflow_returns_503_and_redirect_mock_fails() {
        // Redirect mock RPC
        let rpc_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rpc_addr = rpc_listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = rpc_listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let cfg = ServerConfig {
            max_concurrency: 1,
            max_queue: 0,
            timeout_secs: 5,
            ..ServerConfig::default()
        };
        let state = AppState {
            configured_rpc_override_testnet: Some(format!("http://{rpc_addr}")),
            ..AppState::from_config(&cfg)
        };
        state.in_flight_and_queued.store(1, Ordering::Release);
        let app = build_router(state.clone(), Some("/nonexistent".into()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let (code, _, _) = http_req(addr, "GET", "/api/caps?network=testnet", &[], "").await;
        assert_eq!(code, 503);

        // Release slot and verify redirect mock is rejected with 502.
        state.in_flight_and_queued.store(0, Ordering::Release);
        let (code, _, text) = http_req(addr, "GET", "/api/caps?network=testnet", &[], "").await;
        assert_eq!(code, 502);
        assert!(text.contains("redirect refused"), "got: {text}");
    }
}
