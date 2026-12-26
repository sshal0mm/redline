#![no_std]
use soroban_sdk::{contract, contractimpl, symbol_short, Bytes, Env};

#[contract]
pub struct LimitBreaker;

#[contractimpl]
impl LimitBreaker {
    /// Emits `count` contract events, each carrying a deterministic `payload_bytes` payload.
    #[allow(deprecated)]
    pub fn emit_events(env: Env, count: u32, payload_bytes: u32) -> u32 {
        let mut buf = Bytes::new(&env);
        for _ in 0..payload_bytes {
            buf.push_back(0x42u8);
        }
        for i in 0..count {
            env.events().publish((symbol_short!("burst"), i), buf.clone());
        }
        count.saturating_mul(payload_bytes)
    }

    /// Writes a single persistent entry with a `key_len`-byte key and `val_len`-byte value.
    pub fn write_blob(env: Env, key_len: u32, val_len: u32) -> u32 {
        let mut key = Bytes::new(&env);
        for i in 0..key_len {
            key.push_back((i & 0xff) as u8);
        }
        let mut val = Bytes::new(&env);
        for _ in 0..val_len {
            val.push_back(0x55u8);
        }
        env.storage().persistent().set(&key, &val);
        key_len.saturating_add(val_len)
    }

    /// Writes `count` distinct persistent entries, each with a `val_len`-byte value.
    pub fn write_many(env: Env, count: u32, val_len: u32) -> u32 {
        let mut val = Bytes::new(&env);
        for _ in 0..val_len {
            val.push_back(0x77u8);
        }
        for i in 0..count {
            env.storage().persistent().set(&i, &val);
        }
        count
    }

    /// Safe baseline: one tiny event and one small persistent write.
    #[allow(deprecated)]
    pub fn emit_safe(env: Env) -> u32 {
        env.storage().persistent().set(&symbol_short!("safe"), &1u32);
        env.events().publish((symbol_short!("ok"),), 1u32);
        1
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::Env;

    #[test]
    fn test_limit_breaker_methods() {
        let env = Env::default();
        let contract_id = env.register(LimitBreaker, ());
        let client = LimitBreakerClient::new(&env, &contract_id);

        assert_eq!(client.emit_events(&3, &16), 48);
        assert_eq!(client.write_blob(&16, &32), 48);
        assert_eq!(client.write_many(&4, &8), 4);
        assert_eq!(client.emit_safe(), 1);
    }
}
