# Known limits

Bellcheck is a narrowly scoped migration checker for Protocol 28 and 30 rules. It is not a security scanner and it does not replace an audit. This file lists what it does not do and where each rule can be wrong. Update it when a real false alarm is found.

## What Bellcheck does not do (POC)

- No general vulnerability analysis: no reentrancy checks, no missing-auth checks, no unwrap checks, no access-control review.
- No cost or resource analysis.
- No authorization-tree review, upgrade gating or fleet upgrade tools.
- No auto-fix, no AI analysis, no formal verification.
- It never builds or runs the code it scans, and it makes no network calls.
- No HTML report and no GitHub Action yet. Those come after the POC.

## Rule limits

### BELL001 muxed-storage-key

- Tracking is per function and by variable name. A `MuxedAddress` hidden in a struct field, passed through a helper function, returned from another function, or built in another module is not tracked.
- Only the call form `env.storage().<tier>.<method>(KEY, ...)` is recognized. An aliased storage handle (`let s = env.storage().persistent(); s.set(&to, ...)`) is not followed.
- Macros are not expanded. Generated code is invisible to the rule.
- A key that is a `Val` converted from a `MuxedAddress` through a helper is not seen.

### BELL002 plain-address-destination

- This rule works from names. A transfer-like function with an unexpected name, or a destination parameter with an unexpected name, is missed. A destination named `from`, `user` or `account` is not flagged (seen on `blend-contracts` `backstop::withdraw`).
- A flagged function may be intentional: the contract may never want to accept muxed addresses. Every finding is a question, not a bug report.
- Type aliases and re-exports are matched by the last path segment only.
- Only `#[contractimpl]` blocks are read. Free helper functions that take an `Address` are not flagged.
- Test code is skipped by file name and attribute. A file named `test.rs`, `tests.rs`, `*_test.rs` or `*_tests.rs`, a file under a `tests` directory, and an impl block behind `#[cfg(test)]` are not checked. A mock contract in a file with another name, or an inline test module that is not behind `#[cfg(test)]`, is still flagged. A `#[cfg(test)] mod tests { ... }` block is not read because the rule reads top-level impl blocks only.

### BELL005 sdk-cli-mismatch

- Reads the nearest `Cargo.lock` from the scanned path up to the filesystem root. If there is no lockfile, the check is skipped and the report says so. A repo with one lockfile per crate and no root lockfile (for example `soroban-examples`) gets no BELL005 result at repo level. Scan each crate instead.
- Does not resolve which package pulls in which soroban-sdk version. It reports the versions found, not the dependents.
- A workspace lockfile can hold two majors on purpose, for example an upgrade example kept on an old SDK. The rule reports it and cannot tell planned from accidental.
- The stellar-cli version is known only from `--stellar-cli` or from `stellar version` on `PATH`. In a clean CI image without the CLI, the check is skipped and the report says "not checked".
- Only soroban-sdk 28 and 30 and later have a verified minimum CLI. Other majors (for example 20.5.0) are not checked.
- Does not read the `rust-toolchain.toml` or CI files to find a pinned CLI version.

## Whole-tool limits

- Rust source only. JavaScript, Go and Python clients are not scanned. (The Protocol 30 guide also asks wallets and exchanges to accept `W` addresses, but those clients are out of scope.)
- Macros such as `#[contractimpl]` and `#[contracttype]` are not expanded. The rule reads the code as written.
- Files that fail to parse are skipped. The report shows a note with the count.

## False-alarm notes

- **BELL002 used to flag test mocks.** A mock token in a test file looked the same as a deployed contract. The rule now skips test files and `#[cfg(test)]` code. The first public review run gave 26 BELL002 warnings, 10 of them test-only mocks. The re-run below gives 16 warnings and skips all 10 test mocks.
- **BELL002 flags wrappers of a library function.** An example `mint(to: Address)` can follow a library `mint(e, to: &Address, ...)`, so the example cannot change alone.
- **BELL005 flags an intentional old crate in a workspace.** A lockfile with two majors can be by design, for example an upgrade demo that keeps a v1 contract on an old SDK.
- **BELL005 can report a "stale CLI" when the user has an old `stellar` on `PATH` that is not the one their CI uses.** `--stellar-cli` overrides detection.

## Public repository review (27 December 2026)

Bellcheck was run on three public Soroban repositories. Each clone was a shallow clone of the default branch. The command was `bellcheck scan <repo>` with default options. No `stellar` binary was on `PATH` and no `--stellar-cli` option was given, so the BELL005 "CLI too old" check did not run for any repo. Every report shows a note for this. The first Bellcheck run gave 26 BELL002 warnings, 10 of them test-only mocks. BELL002 was then changed to skip test files and `#[cfg(test)]` code. The three repos were cloned again at the same commits and scanned again with the same command. The table shows the re-run counts. The 10 test-mock warnings are gone; the 16 remaining warnings are unchanged.

| Repository | Commit | Files | BELL001 | BELL002 | BELL005 |
|---|---|---|---|---|---|
| `stellar/soroban-examples` | `2c482d3` | 131 | 0 | 5 warn (was 7) | 0 (skipped, no root `Cargo.lock`) |
| `OpenZeppelin/stellar-contracts` | `bb10b0a` | 414 | 0 | 11 warn (was 19) | 1 error |
| `blend-capital/blend-contracts` | `895845f` | 88 | 0 | 0 | 0 |

### BELL001: no findings in any repo

`MuxedAddress` appears in one file of `soroban-examples` (`token/src/contract.rs`, `transfer(..., to_muxed: MuxedAddress)`) and in 41 files of `stellar-contracts` (library, tests and examples). No storage key built from a `MuxedAddress` was flagged. The OpenZeppelin fungible `transfer` shows the fixed pattern: it keys by `to.address()` and emits `to.id()` in the event.

### BELL002: 16 warnings after the test-code skip (was 26)

`soroban-examples` (5, was 7):

- `liquidity_pool/src/lib.rs:169` `deposit(to: Address)` and `:299` `withdraw(to: Address)`. Example contracts; the compatibility question applies.
- `mint-lock/src/lib.rs:112` `mint(to: Address)`. Example contract.
- `privacy-pools/contract/src/lib.rs:208` `withdraw(to: Address)`. Example contract.
- `token/src/contract.rs:52` `mint(to: Address)`. Example contract. In the same file `transfer` takes `to_muxed: MuxedAddress`, so `transfer` is not flagged. `mint` rejects muxed addresses while `transfer` accepts them.
- The 2 warnings in `privacy-pools/contract/src/test.rs` (mock token in a test file) no longer appear.

`stellar-contracts` (11, was 19):

- 11 example contracts, all `mint(e, to: Address, amount: i128)`: `examples/fungible-capped/src/contract.rs:28`, `examples/fungible-governor/token/src/token.rs:23`, `examples/fungible-governor-timelock/token/src/token.rs:23`, `examples/fungible-pausable/src/contract.rs:52`, `examples/fungible-votes/src/contract.rs:20`, `examples/nft-access-control/src/contract.rs:30`, `examples/nft-enumerable/src/contract.rs:29`, `examples/nft-royalties/src/contract.rs:40`, `examples/nft-sequential-minting/src/contract.rs:25`, `examples/upgradeable/v1/src/contract.rs:29`, `examples/upgradeable/v2/src/contract.rs:58`. These examples wrap the OpenZeppelin token library. The library `transfer` takes `to: &MuxedAddress` (`packages/tokens/src/fungible/storage.rs:335`, `packages/tokens/src/rwa/storage.rs:873`) but the library `mint` takes `to: &Address` (`fungible/storage.rs:467`, `rwa/storage.rs:144`). The warnings are a real question for the library signature, not a defect in the examples.
- The 8 warnings in mock tokens in test files (`mod test;` behind `#[cfg(test)]`) no longer appear: `examples/fungible-merkle-airdrop/src/test.rs:19` `mint`; `examples/timelock-controller/src/test.rs:343` `transfer`; `packages/governance/src/governor/test.rs:2026` `transfer`; `packages/governance/src/timelock/test.rs:420` `transfer`; `packages/governance/src/votes/test.rs:26` `mint` and `:30` `transfer`; `packages/tokens/src/vault/test.rs:34` `transfer` and `:78` `mint`.

`blend-contracts` (0):

- No warning. `backstop/src/contract.rs:253` is `fn withdraw(e: Env, from: Address, pool_address: Address, amount: i128)`. It is transfer-like and takes a plain `Address`, but its destination is named `from`, so BELL002 skips it. **This is a miss by name; the 0 is not a clean bill.**

### BELL005: 1 error, and it is intentional

- `soroban-examples`: the report shows "no Cargo.lock found at or above the scanned path; soroban-sdk version checks were skipped". The repo has no root lockfile. By hand, its 44 lockfiles contain: 40 on soroban-sdk 30.0.0, 2 on 28.0.0 (`privacy-pools`, `groth16_verifier`), and 2 with no soroban-sdk (arkworks test data, a CLI signer crate). A scan of `privacy-pools` or `groth16_verifier` reads that crate's lockfile and gives no BELL005 finding; the CLI check is still skipped.
- `stellar-contracts`: **1 error** at `Cargo.lock:1`: soroban-sdk 26.1.0 and 30.0.0 in one lockfile. The 26.1.0 side comes from `examples/upgradeable/v1/Cargo.toml`, which pins `soroban-sdk = "=26.1.0"` and `stellar-* = "=0.7.2"` on purpose. The comment in that file says it stands for a token deployed before the total supply moved out of instance storage, and `v2` migrates it. All other packages use 30.0.0. **The finding is correct for the lockfile, but it is a planned fixture for an upgrade demo, not a migration defect.** A scan of a subfolder such as `examples/upgradeable/v2` finds the same root lockfile and reports the same error.
- `blend-contracts`: `Cargo.lock` has soroban-sdk 20.5.0 only. One major, and no verified minimum-CLI row for SDK 20, so no finding. This does not say that SDK 20 works with every CLI.

### What to remember from this review

1. BELL002 used to flag test mocks: 10 of 26 warnings in the first run (`soroban-examples` 2, `stellar-contracts` 8). After the test-code skip, the re-run gives 16 warnings and none come from test code.
2. BELL002 flags wrappers of a plain-`Address` library function: the 11 example `mint` warnings in `stellar-contracts`.
3. BELL005 flags an intentional old crate in a workspace: the only BELL005 error (`stellar-contracts` `examples/upgradeable/v1`).
4. Repo-level BELL005 is skipped when lockfiles live per crate (`soroban-examples`): scan each crate.
5. A 0 from BELL002 is not proof: `blend-contracts` `backstop::withdraw` takes `from: Address` and was missed.
6. BELL005 has no verdict for soroban-sdk 20.5.0 (`blend-contracts`), and the "CLI too old" check did not run in this review.
