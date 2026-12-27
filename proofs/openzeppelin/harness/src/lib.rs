#![no_std]
// Local storage behavior test only. No deployed application, key or signature.
use soroban_sdk::{contract, contractimpl, Address, Env, Symbol};
use stellar_access::access_control as ac;
#[contract]
pub struct Fixture;
#[contractimpl]
impl Fixture {
    pub fn enumerate(env: Env, role: Symbol, recipient: Address) {
        ac::add_to_role_enumeration(&env, &recipient, &role);
    }
}
