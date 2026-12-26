#![no_std]
use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Env};

#[contracttype]
#[derive(Clone)]
pub enum Key {
    Counter,
    Claimed,
}

#[contract]
pub struct ConcurrencyExtra;

#[contractimpl]
impl ConcurrencyExtra {
    /// Both callers write the same fixed key `Counter` and succeed on S1 (write hotspot).
    pub fn shared_write_ok(env: Env, delta: u32) -> u32 {
        let storage = env.storage().persistent();
        let cur: u32 = storage.get(&Key::Counter).unwrap_or(0);
        let next = cur.saturating_add(delta);
        storage.set(&Key::Counter, &next);
        next
    }

    /// Second caller reverts with ordinary contract logic after the first caller sets `Claimed`.
    /// Footprint does NOT change between S0 and S1.
    pub fn claim_once(env: Env) -> u32 {
        let storage = env.storage().persistent();
        let claimed: bool = storage.get(&Key::Claimed).unwrap_or(false);
        if claimed {
            panic!("already claimed");
        }
        storage.set(&Key::Claimed, &true);
        let _ = symbol_short!("ok");
        1
    }
}
