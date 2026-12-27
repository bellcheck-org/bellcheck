# Bellcheck rules

Every finding carries: rule id, severity, confidence, location when it applies, message, fix hint and source links. Rule metadata lives in code (`RuleMeta`) and matches this file.

## POC rules

### BELL001 muxed-storage-key

- **Severity:** error. **Confidence:** high.
- **Kind:** per-file rule over each function body.
- **What it flags:** a value of type `MuxedAddress` (a parameter, or a local bound from one) used as a storage key, directly or inside a tuple, array, or tuple-struct, struct or enum constructor, in a call to `env.storage().<persistent|instance|temporary>().<get|set|has|remove|extend_ttl>(KEY, ...)`.
- **Why:** Protocol 30 "Bell" (CAP-84). A muxed contract address cannot be used in a contract storage key. The host traps.
- **Fix:** key storage by `to.address()` (the underlying `G...` or `C...` address). Put `to.id()` in events, or in the stored value, when you need to attribute deposits to one customer.

Flagged:

```rust
use soroban_sdk::{contract, contractimpl, Env, MuxedAddress};

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        // BELL001: `to` is a MuxedAddress and is used as the storage key.
        env.storage().persistent().set(&to, &amount);
    }
}
```

Fixed:

```rust
use soroban_sdk::{contract, contractevent, contractimpl, Address, Env, MuxedAddress};

#[contractevent]
pub struct Deposit {
    #[topic]
    to: Address,
    to_muxed_id: Option<u64>,
    amount: i128,
}

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let base = to.address();
        env.storage().persistent().set(&base, &amount);
        Deposit { to: base, to_muxed_id: to.id(), amount }.publish(&env);
    }
}
```

- **Not flagged:** keys that use `to.address()`; plain `Address` keys.
- **Testnet proof:** `docs/EVIDENCE.md`, entry EV-001, fixtures `bell001_broken` and `bell001_fixed`.
- **Sources:**
  - Bell, Protocol 30 upgrade guide: <https://stellar.org/blog/developers/bell-protocol-30-upgrade-guide>
  - CAP-84: <https://github.com/stellar/stellar-protocol/blob/master/core/cap-0084.md>
  - Soroban Rust SDK v30 release notes: <https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0>

### BELL002 plain-address-destination

- **Severity:** warn. **Confidence:** medium.
- **Kind:** per-file rule over `#[contractimpl]` blocks, both inherent impls and trait impls. Test code is skipped.
- **What it flags:** a `pub fn` (or a trait-impl method without `pub`) whose name is in the transfer-like list (default: `transfer`, `deposit`, `pay`, `mint`, `send`, `withdraw`, `credit`, `fund`) and that has a destination parameter typed as plain `Address`. Destination names have two tiers: strong names (`to`, `dest`, `destination`, `recipient`, `receiver`, `beneficiary`) are always checked; weaker names (`from`, `user`, `account`) are checked only when the function has no strong destination name and takes no `MuxedAddress` parameter.
- **Why:** Protocol 30. A function declared with a plain `Address` rejects a `W` (muxed contract) address. A function declared with `MuxedAddress` accepts both plain and muxed addresses.
- **This is a compatibility warning, not a bug.** A contract that never wants muxed addresses needs no change. Treat each finding as a question: should this function accept deposits to `W` addresses?
- **Fix:** if yes, change the destination parameter to `MuxedAddress`, use `to.address()` for the address that holds the balance or authorizes, and publish `to.id()` in events. If no, ignore the finding.

Flagged:

```rust
use soroban_sdk::{contract, contractimpl, Address, Env};

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    // BELL002: `to` is a plain Address, so the host rejects W and M addresses.
    pub fn deposit(env: Env, to: Address, amount: i128) {
        env.storage().persistent().set(&to, &amount);
    }
}
```

Fixed (accepts plain and muxed addresses):

```rust
use soroban_sdk::{contract, contractimpl, Address, Env, MuxedAddress};

#[contract]
pub struct Vault;

#[contractimpl]
impl Vault {
    pub fn deposit(env: Env, to: MuxedAddress, amount: i128) {
        let base: Address = to.address();
        env.storage().persistent().set(&base, &amount);
        // Publish to.id() in a Deposit event for attribution.
    }
}
```

- **Not flagged:** destination typed `MuxedAddress`; weaker names (`from`, `user`, `account`) when a strong destination name or a `MuxedAddress` parameter is present; functions whose name is not in the transfer-like list; private and `pub(crate)` functions of an inherent impl; contract functions with no destination-like parameter; impl blocks behind `#[cfg(test)]`; files named `test.rs`, `tests.rs`, `*_test.rs` or `*_tests.rs`; files under a `tests` directory.
- **Testnet proof:** `docs/EVIDENCE.md`, entry EV-002, fixtures `bell002_broken` and `bell002_fixed`.
- **Sources:**
  - Bell, Protocol 30 upgrade guide: <https://stellar.org/blog/developers/bell-protocol-30-upgrade-guide>
  - Soroban Rust SDK v30 post: <https://stellar.org/blog/developers/soroban-rust-sdk-v30>

### BELL005 sdk-cli-mismatch

- **Severity:** error. **Confidence:** high.
- **Kind:** whole-project rule.
- **What it flags:** two checks.
  1. **Lockfile conflict.** `Cargo.lock` contains soroban-sdk packages with more than one major version, for example 22.0.1 and 30.0.0. Reported at the `Cargo.lock` path.
  2. **CLI too old.** A soroban-sdk is present and the stellar-cli version is known and older than the SDK needs:
     - soroban-sdk 30 and later: stellar-cli major version equal to or greater than the SDK major version, minimum 30.0.0. The Protocol 30 guide and the hackathon resources recommend stellar-cli 30.0.1. A wasm build with an older CLI fails with `error: soroban-sdk requires stellar-cli v30.0.0+ to build a contract`.
     - soroban-sdk 28: stellar-cli 25.2.0 or newer (required for the wasm build with spec shaking v2).
- **Lockfile source:** the nearest `Cargo.lock` from the scanned path up to the filesystem root. If there is none and the target is a directory, the rule checks every `Cargo.lock` under the target, skips `target`, `node_modules`, `out` and hidden directories, and reports each crate lockfile at its own path. If there is still no lockfile, the rule emits no finding and the report shows a "no Cargo.lock" note.
- **CLI version source:** the `--stellar-cli <version>` option, or `stellar version` found on `PATH` and run by the CLI layer. If the version is not known, the rule emits no finding and the report shows a "not checked" note.
- **Fix:** align every dependency on one soroban-sdk major and regenerate `Cargo.lock`; upgrade stellar-cli to the minimum version above (30.0.1 for SDK 30).
- **Proof:** lockfile samples in `crates/bellcheck-core/testdata/bell005/` and the documented build error above.
- **Sources:**
  - Soroban Rust SDK v30 release notes: <https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0>
  - Soroban Rust SDK v30 migration guide: <https://docs.rs/soroban-sdk/30.0.0/soroban_sdk/_migrating/index.html>
  - Soroban Rust SDK v28 release notes: <https://github.com/stellar/rs-soroban-sdk/releases/tag/v28.0.0>
  - Contract setup (CLI vs SDK rule): <https://developers.stellar.org/docs/build/smart-contracts/getting-started/setup>

## Deferred rules (after the POC)

### BELL004 custom-account-missing-external-ref

- **Severity:** warn (planned). **Confidence:** medium (planned). CAP-85.
- **What it will flag:** a custom account's `__check_auth` that parses the authorization context and matches the create-contract case, but has no arm for the external executable type (`CONTRACT_EXECUTABLE_EXTERNAL_REF`, to verify).
- **Why:** Protocol 28. Custom account contracts that parse the authorization context and are not updated for the new external executable type cannot authorize contract creation that uses an external executable reference. Narrow: only that case.
- **Sources:** Adapter, Protocol 28 upgrade guide: <https://stellar.org/blog/developers/adapter-protocol-28-upgrade-guide>

### BELL003 muxed-id-assumes-account

- **Severity:** warn (planned). **Confidence:** low (planned). CAP-84.
- **What it will flag:** code that reads `MuxedAddress::id()` and treats the base address as an account.
- **Why:** In SDK 30, a muxed address with an id may be a muxed contract. Use `MuxedAddress::address()` for the address that holds a balance or authorizes.
- **Sources:** Soroban Rust SDK v30 release notes: <https://github.com/stellar/rs-soroban-sdk/releases/tag/v30.0.0>

### BELL002C chain-plain-address-destination

- **Severity:** warn (planned). **Confidence:** medium (planned). CAP-84.
- **What it will flag:** BELL002 run on a deployed contract's spec, read from Stellar RPC with the new `chain` subcommand.
- **Why:** The same compatibility question, for contracts without public source.
