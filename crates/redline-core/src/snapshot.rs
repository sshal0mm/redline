use crate::rpc::{RpcClient, RpcError};
use soroban_env_host::e2e_invoke::{entry_size_for_rent, LedgerEntryChange, TtlLedgerEntryMeta};
use soroban_env_host::storage::{EntryWithLiveUntil, SnapshotSource};
use soroban_env_host::HostError;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use stellar_xdr::{
    LedgerEntry, LedgerFootprint, LedgerKey, Limits, ReadXdr, ScErrorCode, ScErrorType, WriteXdr,
};

pub struct RpcSnapshotSource {
    rpc: RpcClient,
    cache: RefCell<HashMap<Vec<u8>, Option<EntryWithLiveUntil>>>,
    retrieval_errors: RefCell<Vec<String>>,
    ledger_min: RefCell<Option<u32>>,
    ledger_max: RefCell<Option<u32>>,
}

impl RpcSnapshotSource {
    pub fn new(rpc: RpcClient) -> Self {
        Self {
            rpc,
            cache: RefCell::new(HashMap::new()),
            retrieval_errors: RefCell::new(Vec::new()),
            ledger_min: RefCell::new(None),
            ledger_max: RefCell::new(None),
        }
    }

    pub fn record_read_ledger(&self, ledger: u32) {
        let mut min = self.ledger_min.borrow_mut();
        *min = Some(min.map_or(ledger, |m| m.min(ledger)));
        let mut max = self.ledger_max.borrow_mut();
        *max = Some(max.map_or(ledger, |m| m.max(ledger)));
    }

    pub fn ledger_range(&self) -> (Option<u32>, Option<u32>) {
        (*self.ledger_min.borrow(), *self.ledger_max.borrow())
    }

    pub fn retrieval_errors(&self) -> Vec<String> {
        self.retrieval_errors.borrow().clone()
    }

    pub fn has_retrieval_errors(&self) -> bool {
        !self.retrieval_errors.borrow().is_empty()
    }

    /// Pre-warm the cache for an entire footprint in batched RPC calls.
    /// Propagates RPC errors explicitly rather than silently discarding them.
    pub fn prefetch(&self, keys: &[LedgerKey]) -> Result<(), RpcError> {
        if keys.is_empty() {
            return Ok(());
        }
        let (entries, latest_ledger) = self.rpc.get_ledger_entries_with_ledger(keys).map_err(|e| {
            self.retrieval_errors
                .borrow_mut()
                .push(format!("prefetch failed: {e}"));
            e
        })?;
        if let Some(ll) = latest_ledger {
            self.record_read_ledger(ll);
        }
        let mut cache = self.cache.borrow_mut();
        for (k, entry_opt, ttl) in entries {
            let raw_key = k.to_xdr(Limits::none()).map_err(|e| {
                let msg = format!("key XDR encode error during prefetch: {e}");
                self.retrieval_errors.borrow_mut().push(msg.clone());
                RpcError::Xdr(msg)
            })?;
            let val = entry_opt.map(|e| (Rc::new(e), ttl));
            cache.insert(raw_key, val);
        }
        Ok(())
    }
}

impl SnapshotSource for RpcSnapshotSource {
    fn get(&self, key: &Rc<LedgerKey>) -> Result<Option<EntryWithLiveUntil>, HostError> {
        let raw_key = key.to_xdr(Limits::none()).map_err(|e| {
            self.retrieval_errors
                .borrow_mut()
                .push(format!("key XDR encode error: {e}"));
            HostError::from((ScErrorType::Context, ScErrorCode::InternalError))
        })?;

        if let Some(cached) = self.cache.borrow().get(&raw_key) {
            return Ok(cached.clone());
        }

        let (res, latest_ledger) = self
            .rpc
            .get_ledger_entries_with_ledger(&[(**key).clone()])
            .map_err(|e| {
                self.retrieval_errors
                    .borrow_mut()
                    .push(format!("ledger entry retrieval failed: {e}"));
                HostError::from((ScErrorType::Context, ScErrorCode::InternalError))
            })?;
        if let Some(ll) = latest_ledger {
            self.record_read_ledger(ll);
        }
        // Distinguish proven absent entry (Ok(None)) from failed RPC retrieval (Err above).
        let val = match res.into_iter().next() {
            Some((_, Some(entry), ttl)) => Some((Rc::new(entry), ttl)),
            Some((_, None, _)) => None,
            None => {
                self.retrieval_errors
                    .borrow_mut()
                    .push("getLedgerEntries returned fewer items than requested".into());
                return Err(HostError::from((
                    ScErrorType::Context,
                    ScErrorCode::InternalError,
                )));
            }
        };
        self.cache.borrow_mut().insert(raw_key, val.clone());
        Ok(val)
    }
}

/// Overlay snapshot layering in-memory `LedgerEntryChange` mutations from Tx A on top of S0.
pub struct OverlaySnapshotSource {
    base: Rc<dyn SnapshotSource>,
    overrides: HashMap<Vec<u8>, Option<EntryWithLiveUntil>>,
}

impl OverlaySnapshotSource {
    pub fn apply_changes(
        base: Rc<dyn SnapshotSource>,
        changes: &[LedgerEntryChange],
        default_live_until: u32,
    ) -> Result<Self, String> {
        let mut overrides = HashMap::new();
        for ch in changes {
            if ch.read_only {
                continue;
            }
            let ttl = ch
                .ttl_change
                .as_ref()
                .map(|t| t.new_live_until_ledger)
                .unwrap_or(default_live_until);
            match &ch.encoded_new_value {
                Some(bytes) => {
                    let entry = LedgerEntry::from_xdr(bytes, Limits::none())
                        .map_err(|e| format!("OverlaySnapshotSource failed to decode new entry XDR: {e}"))?;
                    overrides.insert(ch.encoded_key.clone(), Some((Rc::new(entry), Some(ttl))));
                }
                None => {
                    overrides.insert(ch.encoded_key.clone(), None);
                }
            }
        }
        Ok(Self { base, overrides })
    }
}

impl SnapshotSource for OverlaySnapshotSource {
    fn get(&self, key: &Rc<LedgerKey>) -> Result<Option<EntryWithLiveUntil>, HostError> {
        let raw_key = key
            .to_xdr(Limits::none())
            .map_err(|_| HostError::from((ScErrorType::Context, ScErrorCode::InternalError)))?;
        if let Some(val) = self.overrides.get(&raw_key) {
            return Ok(val.clone());
        }
        self.base.get(key)
    }
}

/// Extract encoded `(entry_xdr, ttl_meta)` pairs in the exact footprint order expected by
/// `soroban_env_host::e2e_invoke::invoke_host_function` (`read_only` then `read_write`).
pub fn extract_encoded_entries_for_footprint(
    snapshot: &dyn SnapshotSource,
    footprint: &LedgerFootprint,
    budget: &soroban_env_host::budget::Budget,
) -> Result<Vec<(Option<Vec<u8>>, Option<TtlLedgerEntryMeta>)>, HostError> {
    let mut out = Vec::with_capacity(footprint.read_only.len() + footprint.read_write.len());
    for key in footprint
        .read_only
        .iter()
        .chain(footprint.read_write.iter())
    {
        let rc_key = Rc::new(key.clone());
        match snapshot.get(&rc_key)? {
            Some((entry, ttl_opt)) => {
                let encoded = entry.to_xdr(Limits::none()).map_err(|_| {
                    HostError::from((ScErrorType::Context, ScErrorCode::InternalError))
                })?;
                let ttl_meta = match ttl_opt {
                    Some(live_until_ledger) => {
                        let size = entry_size_for_rent(budget, &entry, encoded.len() as u32)?;
                        Some(TtlLedgerEntryMeta {
                            live_until_ledger,
                            entry_size_for_rent: size,
                        })
                    }
                    None => None,
                };
                out.push((Some(encoded), ttl_meta));
            }
            None => out.push((None, None)),
        }
    }
    Ok(out)
}
