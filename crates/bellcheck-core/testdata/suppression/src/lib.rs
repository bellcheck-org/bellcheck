use soroban_sdk::{contractimpl, symbol_short, Address, Env, MuxedAddress};

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: Address, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }

    pub fn credit(env: Env, to: MuxedAddress, amount: i128) {
        env.events().publish((symbol_short!("dep"), to.id()), amount);
    }
}
