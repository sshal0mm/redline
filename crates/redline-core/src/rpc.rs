use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::thread;
use std::time::Duration;
use stellar_xdr::{
    LedgerEntry, LedgerEntryData, LedgerEntryExt, LedgerKey, Limits, ReadXdr, WriteXdr,
};
use thiserror::Error;

pub const SUPPORTED_PROTOCOL_VERSION: u32 = 30;
const MAX_TRANSIENT_RETRIES: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    Testnet,
    Mainnet,
}

impl Network {
    pub fn default_rpc_url(self) -> &'static str {
        match self {
            Network::Testnet => "https://soroban-testnet.stellar.org",
            Network::Mainnet => "https://mainnet.sorobanrpc.com",
        }
    }

    pub fn passphrase(self) -> &'static str {
        match self {
            Network::Testnet => "Test SDF Network ; September 2015",
            Network::Mainnet => "Public Global Stellar Network ; September 2015",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Network::Testnet => "testnet",
            Network::Mainnet => "mainnet",
        }
    }
}

#[derive(Debug, Error)]
pub enum RpcError {
    #[error("HTTP error contacting {url}: {source}")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("HTTP redirect refused from {url} (redirects disabled for safety)")]
    RedirectRefused { url: String },
    #[error("HTTP {status} from {url}")]
    HttpStatus { url: String, status: u16 },
    #[error("JSON-RPC error from {url}: {message}")]
    Rpc { url: String, message: String },
    #[error("Network passphrase mismatch on {url}: expected '{expected}', endpoint reported '{actual}'")]
    NetworkMismatch {
        url: String,
        expected: String,
        actual: String,
    },
    #[error("Unsupported protocol version {actual} on {url}; Redline embeds soroban-env-host 30.0.1 (protocol {expected})")]
    UnsupportedProtocol {
        url: String,
        expected: u32,
        actual: u32,
    },
    #[error("XDR decode error: {0}")]
    Xdr(String),
    #[error("Unexpected RPC response: {0}")]
    Malformed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestLedgerInfo {
    pub sequence: u32,
    pub protocol_version: u32,
    pub close_time: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcNetworkInfo {
    pub passphrase: String,
    pub protocol_version: u32,
    pub friendbot_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionInfo {
    pub version: String,
    pub protocol_version: u32,
    pub captive_core_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcSimulationSummary {
    pub verdict: String, // "GREEN" | "ERROR" | "SKIPPED"
    pub error: Option<String>,
    pub min_resource_fee: Option<String>,
    pub latest_ledger: Option<u32>,
    pub events_count: Option<usize>,
    pub soroban_tx_data_b64: Option<String>,
    pub raw_tx_size_bytes: Option<u64>,
}

/// Strip credentials (`user:pass@`), query strings, and fragments from an RPC URL before display or logging.
pub fn redact_rpc_url(url: &str) -> String {
    let trimmed = url.trim();
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    if let Some((scheme, rest)) = without_query.split_once("://") {
        let authority_and_path = rest.split_once('/');
        let (authority, path) = match authority_and_path {
            Some((a, p)) => (a, Some(p)),
            None => (rest, None),
        };
        let clean_auth = authority
            .rsplit_once('@')
            .map(|(_, host)| host)
            .unwrap_or(authority);
        match path {
            Some(p) => format!("{scheme}://{clean_auth}/{p}"),
            None => format!("{scheme}://{clean_auth}"),
        }
    } else {
        without_query.to_string()
    }
}

#[derive(Clone)]
pub struct RpcClient {
    pub url: String,
    pub redacted_url: String,
    client: reqwest::blocking::Client,
}

impl RpcClient {
    pub fn new(url: impl Into<String>) -> Result<Self, RpcError> {
        let url = url.into();
        let redacted_url = redact_rpc_url(&url);
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(Policy::none())
            .user_agent("redline-soroban-preflight/0.2")
            .build()
            .map_err(|source| RpcError::Http {
                url: redacted_url.clone(),
                source,
            })?;
        Ok(Self {
            url,
            redacted_url,
            client,
        })
    }

    fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, RpcError> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });

        let mut last_err: Option<RpcError> = None;
        for attempt in 0..=MAX_TRANSIENT_RETRIES {
            let started = std::time::Instant::now();
            let timing = |phase: &str| {
                if std::env::var_os("REDLINE_RPC_TIMING").is_some() {
                    eprintln!("rpc {method} attempt={} {phase} {}ms", attempt + 1, started.elapsed().as_millis());
                }
            };
            let response = match self.client.post(&self.url).json(&body).send() {
                Ok(r) => r,
                Err(source) => {
                    let transient = source.is_timeout() || source.is_connect() || source.is_request();
                    last_err = Some(RpcError::Http {
                        url: self.redacted_url.clone(),
                        source,
                    });
                    if transient && attempt < MAX_TRANSIENT_RETRIES {
                        thread::sleep(Duration::from_millis(250 * (attempt as u64 + 1)));
                        continue;
                    }
                    return Err(last_err.unwrap());
                }
            };

            timing("headers");
            let status = response.status();
            if status.is_redirection() {
                return Err(RpcError::RedirectRefused {
                    url: self.redacted_url.clone(),
                });
            }
            if status.is_server_error() && attempt < MAX_TRANSIENT_RETRIES {
                last_err = Some(RpcError::HttpStatus {
                    url: self.redacted_url.clone(),
                    status: status.as_u16(),
                });
                thread::sleep(Duration::from_millis(250 * (attempt as u64 + 1)));
                continue;
            }
            if !status.is_success() {
                return Err(RpcError::HttpStatus {
                    url: self.redacted_url.clone(),
                    status: status.as_u16(),
                });
            }

            // Only read-only RPC methods use this client. A truncated JSON
            // response can arrive with status 200. Never log the response body.
            let resp: serde_json::Value = match response.json() {
                Ok(value) => value,
                Err(source) if attempt < MAX_TRANSIENT_RETRIES &&
                    (source.is_decode() || source.is_body() || source.is_timeout()) => {
                    thread::sleep(Duration::from_millis(250 * (attempt as u64 + 1)));
                    continue;
                }
                Err(source) => return Err(RpcError::Malformed(format!(
                    "{method} at {} returned an unreadable response ({source}). Retry the check.",
                    self.redacted_url
                ))),
            };

            timing("decoded");
            if let Some(err) = resp.get("error") {
                return Err(RpcError::Rpc {
                    url: self.redacted_url.clone(),
                    message: err.to_string(),
                });
            }
            return resp
                .get("result")
                .cloned()
                .ok_or_else(|| RpcError::Malformed(format!("missing result in {method} response")));
        }

        Err(last_err.unwrap_or_else(|| RpcError::Malformed(format!("{method} failed"))))
    }

    pub fn get_network(&self) -> Result<RpcNetworkInfo, RpcError> {
        let r = self.call("getNetwork", json!({}))?;
        let passphrase = r
            .get("passphrase")
            .and_then(|v| v.as_str())
            .ok_or_else(|| RpcError::Malformed("missing passphrase in getNetwork".into()))?
            .to_string();
        let protocol_version = r
            .get("protocolVersion")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| RpcError::Malformed("missing protocolVersion in getNetwork".into()))?
            as u32;
        let friendbot_url = r
            .get("friendbotUrl")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Ok(RpcNetworkInfo {
            passphrase,
            protocol_version,
            friendbot_url,
        })
    }

    pub fn validate_network_and_protocol(&self, expected_passphrase: &str) -> Result<RpcNetworkInfo, RpcError> {
        let info = self.get_network()?;
        if info.passphrase != expected_passphrase {
            return Err(RpcError::NetworkMismatch {
                url: self.redacted_url.clone(),
                expected: expected_passphrase.to_string(),
                actual: info.passphrase,
            });
        }
        if info.protocol_version != SUPPORTED_PROTOCOL_VERSION {
            return Err(RpcError::UnsupportedProtocol {
                url: self.redacted_url.clone(),
                expected: SUPPORTED_PROTOCOL_VERSION,
                actual: info.protocol_version,
            });
        }
        Ok(info)
    }

    pub fn get_version_info(&self) -> Result<VersionInfo, RpcError> {
        let r = self.call("getVersionInfo", json!({}))?;
        Ok(VersionInfo {
            version: r
                .get("version")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::Malformed("missing version in getVersionInfo".into()))?
                .to_string(),
            protocol_version: r
                .get("protocolVersion")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| RpcError::Malformed("missing protocolVersion in getVersionInfo".into()))?
                as u32,
            captive_core_version: r
                .get("captiveCoreVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
        })
    }

    /// Avoid downloading the full header and ledger metadata on each check.
    /// Callers have already verified getNetwork. Check getVersionInfo too.
    pub(crate) fn ledger_for_config(&self, version: Option<&VersionInfo>) -> Result<LatestLedgerInfo, RpcError> {
        let Some(v) = version else { return self.get_latest_ledger() };
        if v.protocol_version != SUPPORTED_PROTOCOL_VERSION {
            return Err(RpcError::UnsupportedProtocol {
                url: self.redacted_url.clone(),
                expected: SUPPORTED_PROTOCOL_VERSION,
                actual: v.protocol_version,
            });
        }
        let health = match self.call("getHealth", json!({})) {
            Ok(h) => h,
            Err(RpcError::Rpc { .. }) => return self.get_latest_ledger(),
            Err(e) => return Err(e),
        };
        if health["status"] != "healthy" {
            return Err(RpcError::Malformed("RPC did not report healthy ledger state".into()));
        }
        let seq = health["latestLedger"].as_u64().and_then(|n| u32::try_from(n).ok());
        let time = health["latestLedgerCloseTime"].as_u64()
            .or_else(|| health["latestLedgerCloseTime"].as_str()?.parse().ok());
        match (seq, time) {
            (Some(sequence), Some(close_time)) if sequence > 0 && close_time > 0 =>
                Ok(LatestLedgerInfo {sequence, close_time, protocol_version: v.protocol_version}),
            _ => self.get_latest_ledger(),
        }
    }

    pub fn get_latest_ledger(&self) -> Result<LatestLedgerInfo, RpcError> {
        let r = self.call("getLatestLedger", json!({}))?;
        let sequence = r
            .get("sequence")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| RpcError::Malformed("missing sequence in getLatestLedger".into()))?
            as u32;
        let protocol_version = r
            .get("protocolVersion")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                RpcError::Malformed("missing protocolVersion in getLatestLedger".into())
            })? as u32;
        if protocol_version != SUPPORTED_PROTOCOL_VERSION {
            return Err(RpcError::UnsupportedProtocol {
                url: self.redacted_url.clone(),
                expected: SUPPORTED_PROTOCOL_VERSION,
                actual: protocol_version,
            });
        }
        let close_time = r
            .get("closeTime")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .ok_or_else(|| RpcError::Malformed("missing closeTime in getLatestLedger".into()))?;
        Ok(LatestLedgerInfo {
            sequence,
            protocol_version,
            close_time,
        })
    }

    /// Batch-fetch ledger entries (returns `(entries, latest_ledger)` preserving input key order).
    pub fn get_ledger_entries_with_ledger(
        &self,
        keys: &[LedgerKey],
    ) -> Result<(Vec<(LedgerKey, Option<LedgerEntry>, Option<u32>)>, Option<u32>), RpcError> {
        if keys.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut out = Vec::with_capacity(keys.len());
        let mut max_ledger: Option<u32> = None;
        for chunk in keys.chunks(100) {
            let mut key_b64s = Vec::with_capacity(chunk.len());
            for k in chunk {
                key_b64s.push(
                    k.to_xdr_base64(Limits::none())
                        .map_err(|e| RpcError::Xdr(e.to_string()))?,
                );
            }
            let r = self.call("getLedgerEntries", json!({ "keys": key_b64s }))?;
            if let Some(ll) = r.get("latestLedger").and_then(|v| v.as_u64()) {
                let seq = ll as u32;
                max_ledger = Some(max_ledger.map_or(seq, |m| m.max(seq)));
            }
            let mut map = std::collections::HashMap::<String, (LedgerEntry, Option<u32>)>::new();
            if let Some(entries) = r.get("entries").and_then(|v| v.as_array()) {
                for e in entries {
                    let k_b64 = e
                        .get("key")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError::Malformed("entry missing key".into()))?;
                    let xdr_b64 = e
                        .get("xdr")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError::Malformed("entry missing xdr".into()))?;
                    let data = LedgerEntryData::from_xdr_base64(xdr_b64, Limits::none())
                        .map_err(|err| RpcError::Xdr(format!("LedgerEntryData: {err}")))?;
                    let last_modified_ledger_seq = e
                        .get("lastModifiedLedgerSeq")
                        .and_then(|v| v.as_u64())
                        .ok_or_else(|| {
                            RpcError::Malformed("entry missing lastModifiedLedgerSeq".into())
                        })? as u32;
                    let le = LedgerEntry {
                        last_modified_ledger_seq,
                        data,
                        ext: LedgerEntryExt::V0,
                    };
                    let live_until = e
                        .get("liveUntilLedgerSeq")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32);
                    map.insert(k_b64.to_string(), (le, live_until));
                }
            }
            for (k, k_b64) in chunk.iter().zip(key_b64s.into_iter()) {
                if let Some((le, ttl)) = map.remove(&k_b64) {
                    out.push((k.clone(), Some(le), ttl));
                } else {
                    out.push((k.clone(), None, None));
                }
            }
        }
        Ok((out, max_ledger))
    }

    pub fn get_ledger_entries(
        &self,
        keys: &[LedgerKey],
    ) -> Result<Vec<(LedgerKey, Option<LedgerEntry>, Option<u32>)>, RpcError> {
        let (entries, _) = self.get_ledger_entries_with_ledger(keys)?;
        Ok(entries)
    }

    pub fn get_account_sequence(&self, account_id_str: &str) -> Result<i64, RpcError> {
        let r = self.call("getAccount", json!({ "address": account_id_str }));
        if let Ok(val) = r {
            if let Some(seq) = val.get("seqNum").and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<i64>().ok())
                    .or_else(|| v.as_i64())
            }) {
                return Ok(seq);
            }
        }
        // Fallback via getLedgerEntries for Account key
        let pk = stellar_strkey::ed25519::PublicKey::from_string(account_id_str)
            .map_err(|e| RpcError::Malformed(format!("invalid G-address: {e}")))?;
        let key = LedgerKey::Account(stellar_xdr::LedgerKeyAccount {
            account_id: stellar_xdr::AccountId(stellar_xdr::PublicKey::PublicKeyTypeEd25519(
                stellar_xdr::Uint256(pk.0),
            )),
        });
        let entries = self.get_ledger_entries(&[key])?;
        if let Some((_, Some(le), _)) = entries.into_iter().next() {
            if let stellar_xdr::LedgerEntryData::Account(acc) = le.data {
                return Ok(acc.seq_num.0);
            }
        }
        Err(RpcError::Malformed(format!(
            "account {account_id_str} not found on network"
        )))
    }

    pub fn simulate_transaction_raw(
        &self,
        tx_xdr_b64: &str,
    ) -> Result<RpcSimulationSummary, RpcError> {
        let r = self.call("simulateTransaction", json!({ "transaction": tx_xdr_b64 }))?;
        let raw_tx_size_bytes = B64
            .decode(tx_xdr_b64)
            .map_err(|e| RpcError::Xdr(format!("invalid tx base64: {e}")))?
            .len() as u64;
        if let Some(err) = r.get("error").and_then(|v| v.as_str()) {
            return Ok(RpcSimulationSummary {
                verdict: "ERROR".into(),
                error: Some(err.to_string()),
                min_resource_fee: None,
                latest_ledger: r
                    .get("latestLedger")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32),
                events_count: None,
                soroban_tx_data_b64: None,
                raw_tx_size_bytes: Some(raw_tx_size_bytes),
            });
        }
        let min_fee = r
            .get("minResourceFee")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let events_count = r
            .get("events")
            .and_then(|v| v.as_array())
            .map(|a| a.len());
        let tx_data = r
            .get("transactionData")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Ok(RpcSimulationSummary {
            verdict: "GREEN".into(),
            error: None,
            min_resource_fee: min_fee,
            latest_ledger: r
                .get("latestLedger")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            events_count,
            soroban_tx_data_b64: tx_data,
            raw_tx_size_bytes: Some(raw_tx_size_bytes),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn test_redact_rpc_url() {
        assert_eq!(
            redact_rpc_url("https://user:secret@rpc.example.com/soroban?api_key=abc#frag"),
            "https://rpc.example.com/soroban"
        );
        assert_eq!(
            redact_rpc_url("https://soroban-testnet.stellar.org"),
            "https://soroban-testnet.stellar.org"
        );
    }

    #[test]
    fn truncated_json_retries_read_only_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            for body in ["{", r#"{"result":{"passphrase":"test","protocolVersion":30}}"#] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                stream.read_exact(&mut buf[..1]).unwrap();
                let _ = stream.read(&mut buf);
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            }
        });
        let client = RpcClient::new(format!("http://{addr}")).unwrap();
        assert_eq!(client.get_network().unwrap().passphrase, "test");
        handle.join().unwrap();
    }

    #[test]
    fn ledger_summary_and_legacy_fallback() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            for body in [
                r#"{"result":{"status":"healthy","latestLedger":101,"latestLedgerCloseTime":"1720000001"}}"#,
                r#"{"result":{"status":"healthy","latestLedger":102}}"#,
                r#"{"result":{"sequence":103,"protocolVersion":30,"closeTime":1720000003}}"#,
                r#"{"result":{"status":"unhealthy"}}"#,
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            }
        });
        let client = RpcClient::new(format!("http://{addr}")).unwrap();
        let mut version = VersionInfo {
            version: "30".into(), protocol_version: 30, captive_core_version: "30".into()
        };
        let compact = client.ledger_for_config(Some(&version)).unwrap();
        assert_eq!((compact.sequence, compact.close_time), (101, 1720000001));
        let full = client.ledger_for_config(Some(&version)).unwrap();
        assert_eq!((full.sequence, full.close_time), (103, 1720000003));
        assert!(client.ledger_for_config(Some(&version)).is_err());
        version.protocol_version = 31;
        assert!(matches!(client.ledger_for_config(Some(&version)), Err(RpcError::UnsupportedProtocol { .. })));
        handle.join().unwrap();
    }

    #[test]
    fn test_redirect_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let resp = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        let client = RpcClient::new(format!("http://{addr}")).expect("client");
        let err = client.get_latest_ledger().expect_err("should refuse redirect");
        assert!(matches!(err, RpcError::RedirectRefused { .. }), "got: {err:?}");
        let _ = handle.join();
    }

    #[test]
    fn test_network_mismatch_and_protocol_mismatch() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock");
        let addr = listener.local_addr().expect("addr");
        let handle = thread::spawn(move || {
            for body in [
                r#"{"jsonrpc":"2.0","id":1,"result":{"passphrase":"Public Global Stellar Network ; September 2015","protocolVersion":30}}"#,
                r#"{"jsonrpc":"2.0","id":1,"result":{"passphrase":"Test SDF Network ; September 2015","protocolVersion":29}}"#,
            ] {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut buf = [0u8; 2048];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });
        let client = RpcClient::new(format!("http://{addr}")).expect("client");
        let err1 = client
            .validate_network_and_protocol(Network::Testnet.passphrase())
            .expect_err("mismatch passphrase");
        assert!(matches!(err1, RpcError::NetworkMismatch { .. }), "got: {err1:?}");

        let err2 = client
            .validate_network_and_protocol(Network::Testnet.passphrase())
            .expect_err("mismatch protocol");
        assert!(matches!(err2, RpcError::UnsupportedProtocol { .. }), "got: {err2:?}");
        let _ = handle.join();
    }
}
