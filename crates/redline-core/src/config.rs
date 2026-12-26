use crate::rpc::{LatestLedgerInfo, RpcClient, RpcError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use soroban_env_host::budget::Budget;
use soroban_env_host::LedgerInfo;
use stellar_xdr::{
    ConfigSettingEntry, ConfigSettingId, ContractCostParams, LedgerEntryData, LedgerKey,
    LedgerKeyConfigSetting,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkCapsSummary {
    pub latest_ledger: u32,
    pub protocol_version: u32,
    pub contract_max_size_bytes: u32,
    pub tx_max_instructions: u64,
    pub tx_memory_limit: u32,
    pub tx_max_disk_read_entries: u32,
    pub tx_max_disk_read_bytes: u32,
    pub tx_max_write_ledger_entries: u32,
    pub tx_max_write_bytes: u32,
    pub tx_max_contract_events_size_bytes: u32,
    pub tx_max_size_bytes: u32,
    pub contract_data_key_size_bytes: u32,
    pub contract_data_entry_size_bytes: u32,
    pub tx_max_footprint_entries: u32,
    pub min_persistent_entry_ttl: u32,
    pub min_temp_entry_ttl: u32,
    pub max_entry_ttl: u32,
}

#[derive(Clone)]
pub struct NetworkConfig {
    pub latest: LatestLedgerInfo,
    pub rpc_version: Option<String>,
    pub config_read_ledger: Option<u32>,
    pub summary: NetworkCapsSummary,
    pub cpu_cost_params: ContractCostParams,
    pub mem_cost_params: ContractCostParams,
}

impl NetworkConfig {
    pub fn fetch(rpc: &RpcClient) -> Result<Self, RpcError> {
        let version = rpc.get_version_info().ok();
        let latest = rpc.ledger_for_config(version.as_ref())?;
        let rpc_version = version.map(|v| v.version);

        let ids = [
            ConfigSettingId::ContractMaxSizeBytes,
            ConfigSettingId::ContractComputeV0,
            ConfigSettingId::ContractLedgerCostV0,
            ConfigSettingId::ContractEventsV0,
            ConfigSettingId::ContractBandwidthV0,
            ConfigSettingId::ContractDataKeySizeBytes,
            ConfigSettingId::ContractDataEntrySizeBytes,
            ConfigSettingId::ContractLedgerCostExtV0,
            ConfigSettingId::ContractCostParamsCpuInstructions,
            ConfigSettingId::ContractCostParamsMemoryBytes,
            ConfigSettingId::StateArchival,
        ];
        let keys: Vec<LedgerKey> = ids
            .into_iter()
            .map(|config_setting_id| {
                LedgerKey::ConfigSetting(LedgerKeyConfigSetting { config_setting_id })
            })
            .collect();

        let (entries, config_read_ledger) = rpc.get_ledger_entries_with_ledger(&keys)?;

        let mut contract_max_size_bytes = None;
        let mut tx_max_instructions = None;
        let mut tx_memory_limit = None;
        let mut tx_max_disk_read_entries = None;
        let mut tx_max_disk_read_bytes = None;
        let mut tx_max_write_ledger_entries = None;
        let mut tx_max_write_bytes = None;
        let mut tx_max_contract_events_size_bytes = None;
        let mut tx_max_size_bytes = None;
        let mut contract_data_key_size_bytes = None;
        let mut contract_data_entry_size_bytes = None;
        let mut tx_max_footprint_entries = None;
        let mut cpu_cost_params = None;
        let mut mem_cost_params = None;
        let mut min_persistent_entry_ttl = None;
        let mut min_temp_entry_ttl = None;
        let mut max_entry_ttl = None;

        for (_, entry_opt, _) in entries {
            let Some(entry) = entry_opt else {
                continue;
            };
            let LedgerEntryData::ConfigSetting(cs) = entry.data else {
                continue;
            };
            match cs {
                ConfigSettingEntry::ContractMaxSizeBytes(v) => {
                    contract_max_size_bytes = Some(v);
                }
                ConfigSettingEntry::ContractComputeV0(v) => {
                    if v.tx_max_instructions < 0 {
                        return Err(RpcError::Malformed(
                            "negative tx_max_instructions in ContractComputeV0".into(),
                        ));
                    }
                    tx_max_instructions = Some(v.tx_max_instructions as u64);
                    tx_memory_limit = Some(v.tx_memory_limit);
                }
                ConfigSettingEntry::ContractLedgerCostV0(v) => {
                    tx_max_disk_read_entries = Some(v.tx_max_disk_read_entries);
                    tx_max_disk_read_bytes = Some(v.tx_max_disk_read_bytes);
                    tx_max_write_ledger_entries = Some(v.tx_max_write_ledger_entries);
                    tx_max_write_bytes = Some(v.tx_max_write_bytes);
                }
                ConfigSettingEntry::ContractEventsV0(v) => {
                    tx_max_contract_events_size_bytes = Some(v.tx_max_contract_events_size_bytes);
                }
                ConfigSettingEntry::ContractBandwidthV0(v) => {
                    tx_max_size_bytes = Some(v.tx_max_size_bytes);
                }
                ConfigSettingEntry::ContractDataKeySizeBytes(v) => {
                    contract_data_key_size_bytes = Some(v);
                }
                ConfigSettingEntry::ContractDataEntrySizeBytes(v) => {
                    contract_data_entry_size_bytes = Some(v);
                }
                ConfigSettingEntry::ContractLedgerCostExtV0(v) => {
                    tx_max_footprint_entries = Some(v.tx_max_footprint_entries);
                }
                ConfigSettingEntry::ContractCostParamsCpuInstructions(v) => {
                    cpu_cost_params = Some(v);
                }
                ConfigSettingEntry::ContractCostParamsMemoryBytes(v) => {
                    mem_cost_params = Some(v);
                }
                ConfigSettingEntry::StateArchival(v) => {
                    min_persistent_entry_ttl = Some(v.min_persistent_ttl);
                    min_temp_entry_ttl = Some(v.min_temporary_ttl);
                    max_entry_ttl = Some(v.max_entry_ttl);
                }
                _ => {}
            }
        }

        let summary = NetworkCapsSummary {
            latest_ledger: config_read_ledger.unwrap_or(latest.sequence),
            protocol_version: latest.protocol_version,
            contract_max_size_bytes: contract_max_size_bytes
                .ok_or_else(|| RpcError::Malformed("missing ContractMaxSizeBytes".into()))?,
            tx_max_instructions: tx_max_instructions
                .ok_or_else(|| RpcError::Malformed("missing ContractComputeV0".into()))?,
            tx_memory_limit: tx_memory_limit
                .ok_or_else(|| RpcError::Malformed("missing tx_memory_limit".into()))?,
            tx_max_disk_read_entries: tx_max_disk_read_entries
                .ok_or_else(|| RpcError::Malformed("missing tx_max_disk_read_entries".into()))?,
            tx_max_disk_read_bytes: tx_max_disk_read_bytes
                .ok_or_else(|| RpcError::Malformed("missing tx_max_disk_read_bytes".into()))?,
            tx_max_write_ledger_entries: tx_max_write_ledger_entries.ok_or_else(|| {
                RpcError::Malformed("missing tx_max_write_ledger_entries".into())
            })?,
            tx_max_write_bytes: tx_max_write_bytes
                .ok_or_else(|| RpcError::Malformed("missing tx_max_write_bytes".into()))?,
            tx_max_contract_events_size_bytes: tx_max_contract_events_size_bytes.ok_or_else(
                || RpcError::Malformed("missing tx_max_contract_events_size_bytes".into()),
            )?,
            tx_max_size_bytes: tx_max_size_bytes
                .ok_or_else(|| RpcError::Malformed("missing tx_max_size_bytes".into()))?,
            contract_data_key_size_bytes: contract_data_key_size_bytes.ok_or_else(|| {
                RpcError::Malformed("missing contract_data_key_size_bytes".into())
            })?,
            contract_data_entry_size_bytes: contract_data_entry_size_bytes.ok_or_else(|| {
                RpcError::Malformed("missing contract_data_entry_size_bytes".into())
            })?,
            tx_max_footprint_entries: tx_max_footprint_entries
                .ok_or_else(|| RpcError::Malformed("missing tx_max_footprint_entries".into()))?,
            min_persistent_entry_ttl: min_persistent_entry_ttl
                .ok_or_else(|| RpcError::Malformed("missing StateArchival min_persistent_ttl".into()))?,
            min_temp_entry_ttl: min_temp_entry_ttl
                .ok_or_else(|| RpcError::Malformed("missing StateArchival min_temporary_ttl".into()))?,
            max_entry_ttl: max_entry_ttl
                .ok_or_else(|| RpcError::Malformed("missing StateArchival max_entry_ttl".into()))?,
        };

        Ok(Self {
            latest,
            rpc_version,
            config_read_ledger,
            summary,
            cpu_cost_params: cpu_cost_params
                .ok_or_else(|| RpcError::Malformed("missing cpu cost params".into()))?,
            mem_cost_params: mem_cost_params
                .ok_or_else(|| RpcError::Malformed("missing mem cost params".into()))?,
        })
    }

    pub fn build_budget(&self) -> Result<Budget, RpcError> {
        Budget::try_from_configs(
            self.summary.tx_max_instructions,
            self.summary.tx_memory_limit as u64,
            self.cpu_cost_params.clone(),
            self.mem_cost_params.clone(),
        )
        .map_err(|e| RpcError::Malformed(format!("budget init failed: {e:?}")))
    }

    pub fn build_ledger_info(&self, network_passphrase: &str) -> LedgerInfo {
        let mut hasher = Sha256::new();
        hasher.update(network_passphrase.as_bytes());
        let network_id: [u8; 32] = hasher.finalize().into();

        LedgerInfo {
            protocol_version: self.latest.protocol_version,
            sequence_number: self.latest.sequence,
            timestamp: self.latest.close_time,
            network_id,
            base_reserve: 5_000_000,
            min_temp_entry_ttl: self.summary.min_temp_entry_ttl,
            min_persistent_entry_ttl: self.summary.min_persistent_entry_ttl,
            max_entry_ttl: self.summary.max_entry_ttl,
        }
    }
}
