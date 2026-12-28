use soroban_sdk::{contractimpl, Address, Env};

#[contractimpl]
impl LegacyVault {
    pub fn deposit(env: Env, to: Address, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }
}
