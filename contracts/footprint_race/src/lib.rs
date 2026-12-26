#![no_std]
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Symbol};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    RoleCount(Symbol),
    RoleAccount(Symbol, u32),
    RoleMember(Symbol, Address),
}

#[contract]
pub struct FootprintRace;

#[contractimpl]
impl FootprintRace {
    /// Reproduces OpenZeppelin/stellar-contracts#752: derives the write key from a shared
    /// mutable counter, so concurrent simulations lock the same index and trap on-chain.
    pub fn grant_role_racy(env: Env, role: Symbol, account: Address) -> u32 {
        let storage = env.storage().persistent();
        let count_key = DataKey::RoleCount(role.clone());
        let count: u32 = storage.get(&count_key).unwrap_or(0);
        storage.set(&DataKey::RoleAccount(role, count), &account);
        storage.set(&count_key, &(count + 1));
        count
    }

    /// Contention-free alternative: keys membership directly by `(role, account)`.
    pub fn grant_role_safe(env: Env, role: Symbol, account: Address) -> bool {
        env.storage()
            .persistent()
            .set(&DataKey::RoleMember(role, account), &true);
        true
    }

    pub fn get_count(env: Env, role: Symbol) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey::RoleCount(role))
            .unwrap_or(0)
    }

    pub fn is_member(env: Env, role: Symbol, account: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::RoleMember(role, account))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{symbol_short, testutils::Address as _, Env};

    #[test]
    fn test_footprint_race_sequential() {
        let env = Env::default();
        let contract_id = env.register(FootprintRace, ());
        let client = FootprintRaceClient::new(&env, &contract_id);
        let role = symbol_short!("WLISTED");
        let alice = Address::generate(&env);
        let bob = Address::generate(&env);

        assert_eq!(client.get_count(&role), 0);
        assert_eq!(client.grant_role_racy(&role, &alice), 0);
        assert_eq!(client.grant_role_racy(&role, &bob), 1);
        assert_eq!(client.get_count(&role), 2);

        assert!(!client.is_member(&role, &alice));
        assert!(client.grant_role_safe(&role, &alice));
        assert!(client.grant_role_safe(&role, &bob));
        assert!(client.is_member(&role, &alice));
        assert!(client.is_member(&role, &bob));
    }
}
