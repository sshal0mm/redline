pub mod concurrency;
pub mod config;
pub mod engine;
pub mod limits;
pub mod profiler;
pub mod rpc;
pub mod snapshot;
pub mod verdict;

pub use config::{NetworkCapsSummary, NetworkConfig};
pub use engine::{analyze, analyze_with_cancel, AnalyzeError, AnalyzeRequest, RedlineReport};
pub use rpc::{redact_rpc_url, Network, RpcClient};
pub use verdict::{OverallVerdict, SCHEMA_VERSION};

#[cfg(test)]
mod tests {
    use soroban_env_host::Host;
    use stellar_xdr::{
        ConfigSettingId, LedgerKey, LedgerKeyConfigSetting, Limits, ReadXdr, WriteXdr,
    };

    #[test]
    fn test_host_budget_and_xdr_smoke() {
        let host = Host::default();
        let budget = host.budget_cloned();
        let _cpu = budget.get_cpu_insns_consumed().expect("cpu budget");
        let _mem = budget.get_mem_bytes_consumed().expect("mem budget");

        let key = LedgerKey::ConfigSetting(LedgerKeyConfigSetting {
            config_setting_id: ConfigSettingId::ContractEventsV0,
        });
        let b64 = key.to_xdr_base64(Limits::none()).expect("encode xdr");
        let decoded = LedgerKey::from_xdr_base64(&b64, Limits::none()).expect("decode xdr");
        assert_eq!(key, decoded);
    }
}
