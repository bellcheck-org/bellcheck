# Known limits

Bellcheck is a narrowly scoped migration checker for Protocol 28 and 30 rules. It is not a security scanner and it does not replace an audit. This file lists what it does not do and where each rule can be wrong. Update it when a real false alarm is found.

## What Bellcheck does not do (POC)

- No general vulnerability analysis: no reentrancy checks, no missing-auth checks, no unwrap checks, no access-control review.
- No cost or resource analysis.
- No authorization-tree review, upgrade gating or fleet upgrade tools.
- No AI analysis, no formal verification. Auto-fix is limited to the edits described in "Auto-fix limits".
- Scan mode never builds or runs the code it scans, and makes no network calls. Chain mode makes read-only `getLedgerEntries` calls to the RPC endpoint.
- A Stellar Asset Contract has a fixed, network-defined interface and no Wasm spec, so `chain` stops with an error message for it. Wasm contracts and external executable references are checked. External executable reference resolution was checked live on testnet on 27 December 2026 (EV-003 in `docs/EVIDENCE.md`).

## Rule limits

### BELL001 muxed-storage-key

- Tracking is not name-only any more. The value-flow engine follows `MuxedAddress` values through locals, tuples, arrays, struct constructors, struct fields (including nested struct fields), helper and method return summaries, and simple local `macro_rules!` definitions (one arm, no repetition) across the scanned tree. An unknown helper call or unknown field does not make a key tainted. Summaries are matched by function name, parameter count and impl type or call qualifier.
- Direct storage calls and immutable local handles such as `let s = env.storage().persistent(); s.set(&to, &amount)` are recognized. Mutable handles, copied handles and handles returned by helpers are outside this check. Simple block shadowing and direct assignment are tracked, but match arm bindings, closure parameters and values that pass through heap containers (`Vec`, `Map`) can still be missed.
- Attribute macros such as `#[contractimpl]` and `#[contracttype]` are not expanded. Macros defined with multiple arms, guards or repetitions, and macros from other crates, are not expanded. A single-arm local `macro_rules!` whose body is a simple expression or statement block is expanded at the call site; findings inside the expansion point at the macro call.
- Generics and trait dispatch are not modeled. An associated call such as `Type::func` or `module::func` is matched to a summary on that type or to a free function. A method call uses the receiver type when it is known from a binding, parameter or helper summary. When the receiver type is not known, any method with that name and parameter count can match. If several summaries match, their taint flows are combined, which can add a finding.
- A key that is a `Val` converted from a `MuxedAddress` through an unknown helper or external crate is not seen. `to.to_val()` and `to.as_val()` keep the taint when they are called on a tracked value.

### BELL002 plain-address-destination

- This rule works from names. A transfer-like function with an unexpected name, or a destination parameter with an unexpected name, is missed.
- Destination names are checked in two tiers. Strong names (`to`, `dest`, `destination`, `recipient`, `receiver`, `beneficiary`) are flagged in every transfer-like function. Weaker names (`from`, `user`, `account`) are flagged only when the function has no strong destination name and takes no `MuxedAddress` parameter. `from` is often the source, not the destination: `blend-contracts` `backstop::deposit` and the `deposit` functions in `soroban-examples` (`fuzzing/src/lib.rs`, `privacy-pools/contract/src/lib.rs`, `timelock/src/lib.rs`) are flagged this way, and those are likely false alarms.
- A flagged function may be intentional: the contract may never want to accept muxed addresses. Every finding is a review prompt, not a bug report.
- Type aliases and re-exports are matched by the last path segment only.
- Only `#[contractimpl]` blocks are read. Free helper functions that take an `Address` are not flagged. Methods in a `#[contractimpl]` trait impl (`impl Trait for Type`) are read too, even without `pub`.
- Test code is skipped by file name and attribute. A file named `test.rs`, `tests.rs`, `*_test.rs` or `*_tests.rs`, a file under a `tests` directory, and an impl block behind `#[cfg(test)]` are not checked. A mock contract in a file with another name, or an inline test module that is not behind `#[cfg(test)]`, is still flagged. A `#[cfg(test)] mod tests { ... }` block is not read because the rule reads top-level impl blocks only.

### BELL003 muxed-id-assumes-account

- This rule is a low-confidence review prompt. It flags `.id()` calls on a value typed `MuxedAddress`, except an `.id()` call used directly as a struct field value (the event pattern `to_muxed_id: to.id()`) and an `.id()` inside the arguments of `env.events().publish(...)`. An `.id()` passed as a function argument, for example to an event helper `emit_transfer(..., to.id(), ...)`, is still flagged. An `.id()` nested inside a call in a struct field is also flagged. In the public review, all 3 findings were benign uses (two event helpers and an explicit reject-if-muxed policy). The event publish skip was added on 28 December 2026. The three public repositories were scanned again on 29 December 2026 at the same commits: the counts did not change. The 3 prompts come from an `.id()` passed to an event helper and an explicit reject-if-muxed policy check, not from a direct `env.events().publish` call.
- Skipping direct struct field values also skips an `.id()` stored directly inside a struct that is not an event, such as a stored balance record. That use gets no prompt.
- Tracking uses the same value-flow engine as BELL001. A `MuxedAddress` stored in a struct field, returned from a known helper, or built by a simple local `macro_rules!` macro is tracked. The same limits apply: unknown helpers, generics, trait dispatch, attribute macros, multi-arm or repeating macros, and containers are not followed.
- It cannot tell whether the code assumes the base is an account. It can only point at the `id()` read for a human check.
- Test files, `#[cfg(test)]` functions and `#[cfg(test)]` impl blocks are skipped.

### BELL004 custom-account-external-ref

- Reads only `__check_auth` functions in `#[contractimpl]` blocks. If `__check_auth` calls a helper that matches on the executable, the missing arm in the helper is not seen.
- The check looks for the context names `CreateContractHostFn`, `CreateContractWithCtorHostFn` and `CreateContract`, an executable name (`ContractExecutable` or `executable`), and the name `ExternalRef` in the function body. A wildcard arm `_` is not recognized as handling the variant, so it is still flagged; add the `ExternalRef` name to make the decision explicit. An `ExternalRef` arm may also reject the variant on purpose.
- A custom account that inspects the executable without naming a contract-creation context is not flagged.
- Test code is skipped like BELL002.

### BELL002C chain-plain-address-destination (chain mode)

- Reads only the function spec from the deployed contract or local Wasm file. Helper functions, private functions and code that is not exported in the spec are not checked.
- Needs network access to a Stellar RPC endpoint for a contract ID. It sends no keys and changes nothing. `--wasm` reads a local file and makes no network call.
- Reads a deployed Wasm contract or an external executable reference. For an external reference it follows the owner contract's persistent `ExecutableTag` entry to the Wasm hash. Checked on testnet on 27 December 2026 (EV-003): `bellcheck chain` resolved a child contract's `ExternalRef` through the owner contract to the Wasm hash, then reported BELL002C from that Wasm's spec. A Stellar Asset Contract has no Wasm spec, so the command stops with an error message.
- Follows one external reference only. The owner must be a contract address, and the entry must be a persistent `ExecutableTag` value holding a 32-byte Wasm hash. A missing or malformed entry stops the command with an error. It does not show which Wasm hash the reference pointed at before an update.
- `--wasm <FILE>` checks a local Wasm file with no network access. It reads the same `contractspecv0` section and cannot be used together with a contract ID.
- The spec keeps the input names and types from the source, so the same name-based limits as BELL002 apply. It does not prove that the deployed Wasm matches the repository source.
- Findings have no file location unless `--source <PATH>` is given. With `--source`, the rule matches the function and parameter name to the local source and adds a file and line. A function or parameter that does not match the source by name keeps no location.

### BELL005 sdk-cli-mismatch

- Reads the nearest `Cargo.lock` from the scanned path up to the filesystem root. If there is none and the scanned path is a directory, it checks every `Cargo.lock` under that directory, skipping `target`, `node_modules`, `out` and hidden directories. Each crate lockfile is reported at its own path, so a repo with one lockfile per crate (for example `soroban-examples`) gets results at repo level. If no lockfile exists at all, the check is skipped and the report says so. A scan of a single file does not use this fallback.
- In the per-crate fallback, the CLI check runs once per lockfile. A repo with 40 crates on soroban-sdk 30.0.0 and `--stellar-cli 29.0.0` gives 40 findings, one for each crate `Cargo.lock`.
- Does not resolve which package pulls in which soroban-sdk version. It reports the versions found, not the dependents.
- A workspace lockfile can hold two majors on purpose, for example an upgrade example kept on an old SDK. The rule reports it and cannot tell planned from accidental.
- The stellar-cli version is known only from `--stellar-cli` or from `stellar version` on `PATH`. In a clean CI image without the CLI, the check is skipped and the report says "not checked".
- Only soroban-sdk 28 and 30 and later have a verified minimum CLI. Other majors (for example 20.5.0) are not checked.
- Does not read the `rust-toolchain.toml` or CI files to find a pinned CLI version.

## Auto-fix limits

- `--fix` applies only BELL001 edits. It replaces a fixable key path with `<name>.address()`. It skips keys whose taint comes only from a helper return or a struct constructor, keys expanded from a macro, keys that read a `MuxedAddress` field of a struct whose declared field type would then be wrong, typed tuple locals, and local tuple keys that have any use outside a storage key. Those findings stay in the report with their fix hint.
- `--fix` edits text in place and does not format, compile or test the result. A key expression with a comment inside a span, an unusual borrow, or code outside the scanned tree can still need a manual fix. Review the diff before you commit.
- `--fix-review` is opt-in and heuristic. The BELL002 edit changes the parameter type and shadows the parameter with its base address; it skips trait impls, type aliases and functions that read `.id()` on the parameter. The BELL003 edit replaces a flagged `.id()` read with `.address()`. Both can change behavior or fail to type-check where the value is used in another role. Review and compile after applying them.
- There is no fix for BELL004 or BELL005. There is no undo or backup file; use version control.
- Fixes run after suppression. A suppressed finding is not fixed, and a key that becomes clean is not suppressed.

## Whole-tool limits

- Suppressions live in `bellcheck.toml` in the scanned root, or in `// bellcheck: allow(...)` comments. They do not change the code, and the next reviewer sees them in the diff. A suppression hides a finding completely; the report only gives the count per rule in a note.
- Rust source only. JavaScript, Go and Python clients are not scanned. (The Protocol 30 guide also asks wallets and exchanges to accept `W` addresses, but those clients are out of scope.)
- Attribute macros such as `#[contractimpl]` and `#[contracttype]` are not expanded. The rule reads the code as written. Simple local `macro_rules!` macros in expression and statement position are expanded for BELL001 and BELL003; code generated by other macros is not analyzed.
- Files that fail to parse are skipped. The report shows a note with the count.

## False-alarm notes

- **Intentional warnings can be suppressed.** Add a `bellcheck.toml` entry or a `// bellcheck: allow(RULE)` comment for a finding you reviewed and accept. The report notes the suppressed count per rule.
- **BELL003 flags correct event helper code.** It flags `.id()` passed to a helper function call, such as the recommended event helper `emit_transfer(..., to.id(), ...)`. The direct event struct field `to_muxed_id: to.id()` is not flagged. The message says review prompt, the confidence is low, and the fix hint explains when no change is needed.
- **BELL002 used to flag test mocks.** A mock token in a test file looked the same as a deployed contract. The rule now skips test files and `#[cfg(test)]` code. The first public review run gave 26 BELL002 warnings, 10 of them test-only mocks. After the test-code skip it gave 16 warnings and skipped all 10 test mocks. After later rule changes it gives 24 warnings (see the review below).
- **BELL002 flags `from` in payer functions.** A deposit that takes `from: Address` uses `from` as the source. The rule flags it because `from` is also the account name on `blend-contracts` `backstop::withdraw`, where the tokens go back to `from`. The three `deposit(from: Address)` findings in `soroban-examples` and the one in `blend-contracts` are likely false alarms.
- **BELL002 flags wrappers of a library function.** An example `mint(to: Address)` can follow a library `mint(e, to: &Address, ...)`, so the example cannot change alone.
- **BELL005 flags an intentional old crate in a workspace.** A lockfile with two majors can be by design, for example an upgrade demo that keeps a v1 contract on an old SDK.
- **BELL005 can report a "stale CLI" when the user has an old `stellar` on `PATH` that is not the one their CI uses.** `--stellar-cli` overrides detection.

## Public repository review (27 December 2026)

Bellcheck was run on three public Soroban repositories. Each clone was a shallow clone of the default branch. The command was `bellcheck scan <repo>` with default options. No `stellar` binary was on `PATH` and no `--stellar-cli` option was given, so the BELL005 "CLI too old" check did not run for any repo. Every report shows a note for this. The first Bellcheck run gave 26 BELL002 warnings, 10 of them test-only mocks. BELL002 was then changed to skip test files and `#[cfg(test)]` code. The three repos were cloned again at the same commits and scanned again with the same command. The table shows the re-run counts. The 10 test-mock warnings are gone; the 16 remaining warnings are unchanged. BELL005 was re-run on `soroban-examples` after the per-crate lockfile fallback was added; see the BELL005 section. BELL002 was re-run on all three repos after it started to read trait-impl contract functions and to match weaker destination names (`from`, `user`, `account`); the table shows that re-run. BELL001 and BELL004 returned 0 in all three repos. BELL004 was added on 27 December 2026 and the three repos were scanned again at the same commits with the same command. BELL003 was added later the same day and the three repos were scanned again: 3 review prompts in total, all benign (see the BELL003 section). BELL003 was then tightened (direct struct field values are still skipped; an `.id()` nested in a call inside a struct field is now flagged) and the three repos were scanned again on 28 December 2026 with the same command: the counts did not change, and the same 3 prompts appeared at the same lines. BELL003 was then changed to skip `.id()` calls inside the arguments of `env.events().publish(...)`, and the three repos were scanned again on 29 December 2026 with the same command: the counts did not change, and the same 3 prompts appeared at the same lines. The two event-helper prompts stay because `.id()` is passed as an argument to the helper, not written inside the `publish` call.

| Repository | Commit | Files | BELL001 | BELL002 | BELL003 | BELL004 | BELL005 |
|---|---|---|---|---|---|---|---|
| `stellar/soroban-examples` | `2c482d3` | 131 | 0 | 8 warn (was 5, first run 7) | 0 | 0 | 0 (44 crate lockfiles checked by fallback; was skipped) |
| `OpenZeppelin/stellar-contracts` | `bb10b0a` | 414 | 0 | 14 warn (was 11, first run 19) | 3 warn | 0 | 1 error |
| `blend-capital/blend-contracts` | `895845f` | 88 | 0 | 2 warn (was 0) | 0 | 0 | 0 |

### BELL001: no findings in any repo

`MuxedAddress` appears in one file of `soroban-examples` (`token/src/contract.rs`, `transfer(..., to_muxed: MuxedAddress)`) and in 41 files of `stellar-contracts` (library, tests and examples). No storage key built from a `MuxedAddress` was flagged. The OpenZeppelin fungible `transfer` shows the fixed pattern: it keys by `to.address()` and emits `to.id()` in the event.

### BELL002: 24 warnings after name widening (was 16 after the test-code skip, 26 first)

`soroban-examples` (8, was 5):

- `liquidity_pool/src/lib.rs:169` `deposit(to: Address)` and `:299` `withdraw(to: Address)`. Example contracts; the compatibility question applies.
- `mint-lock/src/lib.rs:112` `mint(to: Address)`. Example contract.
- `privacy-pools/contract/src/lib.rs:208` `withdraw(to: Address)`. Example contract.
- `token/src/contract.rs:52` `mint(to: Address)`. Example contract. In the same file `transfer` takes `to_muxed: MuxedAddress`, so `transfer` is not flagged. `mint` rejects muxed addresses while `transfer` accepts them.
- 3 new warnings for a destination named `from`: `fuzzing/src/lib.rs:63` `deposit` (a contract, not a trait impl; `from` is the depositor), `privacy-pools/contract/src/lib.rs:151` `deposit` and `timelock/src/lib.rs:59` `deposit`. In all three, `from` pays into the contract, so these are likely false alarms from the weaker `from` name.
- The 2 warnings in `privacy-pools/contract/src/test.rs` (mock token in a test file) no longer appear.

`stellar-contracts` (14, was 11):

- 13 example contracts, all `mint(e, to: Address, ...)`: `examples/fungible-capped/src/contract.rs:28`, `examples/fungible-governor/token/src/token.rs:23`, `examples/fungible-governor-timelock/token/src/token.rs:23`, `examples/fungible-pausable/src/contract.rs:52`, `examples/fungible-votes/src/contract.rs:20`, `examples/nft-access-control/src/contract.rs:30`, `examples/nft-enumerable/src/contract.rs:29`, `examples/nft-royalties/src/contract.rs:40`, `examples/nft-sequential-minting/src/contract.rs:25`, `examples/rwa/token/src/contract.rs:101`, `examples/sac-admin-wrapper/src/contract.rs:34`, `examples/upgradeable/v1/src/contract.rs:29`, `examples/upgradeable/v2/src/contract.rs:58`. These examples wrap the OpenZeppelin token library. The library `transfer` takes `to: &MuxedAddress` (`packages/tokens/src/fungible/storage.rs:335`, `packages/tokens/src/rwa/storage.rs:873`) but the library `mint` takes `to: &Address` (`fungible/storage.rs:467`, `rwa/storage.rs:144`). The warnings are a real question for the library signature, not a defect in the examples. `rwa/token` and `sac-admin-wrapper` are new: they are trait-impl functions without `pub`, so the earlier run did not read them.
- 1 new trait-impl warning: `examples/nft-consecutive/src/contract.rs:52` `transfer(e: &Env, from: Address, to: Address, token_id: u32)`. It takes `to` as a plain `Address`; same compatibility question.
- The 8 warnings in mock tokens in test files (`mod test;` behind `#[cfg(test)]`) no longer appear: `examples/fungible-merkle-airdrop/src/test.rs:19` `mint`; `examples/timelock-controller/src/test.rs:343` `transfer`; `packages/governance/src/governor/test.rs:2026` `transfer`; `packages/governance/src/timelock/test.rs:420` `transfer`; `packages/governance/src/votes/test.rs:26` `mint` and `:30` `transfer`; `packages/tokens/src/vault/test.rs:34` `transfer` and `:78` `mint`.

`blend-contracts` (2, was 0):

- `backstop/src/contract.rs:253` `fn withdraw(e: Env, from: Address, pool_address: Address, amount: i128)` is now flagged. Both changes are needed for it: the function is a trait-impl method without `pub` (`#[contractimpl] impl Backstop for BackstopContract`), and its destination is named `from`. The withdrawal returns tokens to `from`, so the warning is right.
- `backstop/src/contract.rs:215` `fn deposit(e: Env, from: Address, pool_address: Address, amount: i128)` is flagged by the same `from` rule. Here `from` is the payer, so this is likely a false alarm. The 0 from the earlier run was not a clean bill; the 2 now include one real miss caught and one false alarm.

### BELL003: 3 review prompts, all benign

- `stellar-contracts` (3): `packages/tokens/src/fungible/storage.rs:338` and `packages/tokens/src/rwa/storage.rs:901` pass `to.id()` to an event helper `emit_transfer`; `examples/rwa/token/src/contract.rs:83` checks `to.id().is_some()` and rejects muxed destinations as an explicit policy. None assumes the base is an account. The helper prompts stay after the event publish skip, because `.id()` is passed to the helper, not written inside `env.events().publish(...)`.
- `soroban-examples` (0): the one `.id()` read, `token/src/contract.rs:135`, is the event struct field `to_muxed_id: to_muxed.id()`, which the rule does not flag.
- `blend-contracts` (0): the repo uses an older SDK and does not read `MuxedAddress::id()`.

This shows the limit of the rule: the event struct field is silent, the event helper call is a prompt, and a human decides. In these repos the signal is low, and the rule says so with low confidence.

### BELL004: no findings in any repo

None of the three repos had a `__check_auth` that handles contract creation and inspects the executable without an `ExternalRef` name. Most contracts in these repos run on SDK 30, where the SDK type already has the arm, or they do not authorize contract creation. A repo on an older SDK with its own `ContractExecutable` match is the case to test; `OpenZeppelin/stellar-contracts` issue #865 shows that shape before the SDK 30 update.

### BELL005: 1 error, and it is intentional

- `soroban-examples`: no root lockfile, so the first run gave "no Cargo.lock found at or above the scanned path; soroban-sdk version checks were skipped". A re-run on 27 December 2026 with the per-crate fallback notes "no root Cargo.lock found; checked 44 crate Cargo.lock file(s) under the scanned path" and gives 0 BELL005 findings. Its 44 lockfiles contain: 40 on soroban-sdk 30.0.0, 2 on 28.0.0 (`privacy-pools`, `groth16_verifier`), and 2 with no soroban-sdk (arkworks test data, a CLI signer crate). No single lockfile holds two majors, so check 1 finds nothing. Each lockfile has one major, and the CLI check did not run. With `--stellar-cli 29.0.0` the scan gives 40 BELL005 errors, one for each lockfile on SDK 30.0.0.
- `stellar-contracts`: **1 error** at `Cargo.lock:1`: soroban-sdk 26.1.0 and 30.0.0 in one lockfile. The 26.1.0 side comes from `examples/upgradeable/v1/Cargo.toml`, which pins `soroban-sdk = "=26.1.0"` and `stellar-* = "=0.7.2"` on purpose. The comment in that file says it stands for a token deployed before the total supply moved out of instance storage, and `v2` migrates it. All other packages use 30.0.0. **The finding is correct for the lockfile, but it is a planned fixture for an upgrade demo, not a migration defect.** A scan of a subfolder such as `examples/upgradeable/v2` finds the same root lockfile and reports the same error.
- `blend-contracts`: `Cargo.lock` has soroban-sdk 20.5.0 only. One major, and no verified minimum-CLI row for SDK 20, so no finding. This does not say that SDK 20 works with every CLI.

### What to remember from this review

1. BELL002 used to flag test mocks: 10 of 26 warnings in the first run (`soroban-examples` 2, `stellar-contracts` 8). After the test-code skip, the re-run gave 16 warnings with none from test code. After trait-impl reading and the weaker name tier, the re-run gives 24 warnings.
2. BELL002 flags wrappers of a plain-`Address` library function: the 13 example `mint` warnings in `stellar-contracts`.
3. BELL005 flags an intentional old crate in a workspace: the only BELL005 error (`stellar-contracts` `examples/upgradeable/v1`).
4. Repos with one lockfile per crate (`soroban-examples`, 44 lockfiles) are checked per crate at repo level by the BELL005 fallback. Mixed majors are only flagged inside one lockfile, and the CLI check runs once per crate lockfile.
5. A 0 from BELL002 is not proof of no destination gaps. `blend-contracts` `backstop::withdraw` was missed before, and is now flagged. The weaker `from` name also adds likely false alarms on payer functions: 3 in `soroban-examples` and 1 in `blend-contracts`.
6. BELL005 has no verdict for soroban-sdk 20.5.0 (`blend-contracts`), and the "CLI too old" check did not run in this review.
7. BELL002 now reads trait-impl contract functions without `pub`, which added 3 real warnings in `stellar-contracts` and 2 in `blend-contracts`.
8. BELL004 returned 0 on these three repos. That is a fair result (they use SDK 30), not proof that old custom accounts are safe. BELL002C was checked against the two deployed BELL002 fixtures, not against these repos.
9. BELL003 returned 3 review prompts, all benign. A rule on `id()` reads cannot separate events from account logic, so treat it as a checklist item with low confidence. The event struct field and a direct `id()` inside `env.events().publish(...)` are skipped; `id()` passed to a helper call is not. A re-scan on 29 December 2026 after the publish skip gave the same 3 prompts.
10. BELL002C works offline with `--wasm <FILE>` and can add source lines with `--source <PATH>`. External executable references are resolved because they point to a Wasm contract. EV-003 on testnet confirms this: a child deployed from an `ExternalRef` resolved to owner `CDGIXOYF...`, Wasm hash `9034971c...`, and the BELL002C warning at source line 18. A Stellar Asset Contract has no Wasm spec and is not checked.
11. On 30 December 2026, after the value-flow engine was added, the three repositories were scanned again at `soroban-examples` `2c482d3`, `stellar-contracts` `e330dec` and `blend-contracts` `895845f`. The counts did not change: BELL002 8, 14 and 2; BELL003 0, 3 and 0; BELL005 0, 1 and 0; BELL001 and BELL004 0 in all three. The new engine added no findings on these repositories.

## Value-flow engine scan of 30 more repositories (30 December 2026)

Bellcheck was run on 30 more public Soroban repositories. Each clone was a shallow clone of the default branch. The command was `bellcheck scan <repo>` with default options. The reports say BELL005's CLI check did not run because `stellar` was not found on PATH, so the BELL005 counts below show only lockfile checks. All 30 repositories have 0 BELL001, 0 BELL004 and 0 BELL005 findings. The 50 BELL002 warnings were not reviewed by hand for this table.

| Repository | Commit | Files | BELL001 | BELL002 | BELL003 | BELL004 | BELL005 |
|---|---|---|---|---|---|---|---|
| `ASTROIDX556/astroid-contract` | `8f7d52d` | 77 | 0 | 4 | 0 | 0 | 0 |
| `CoinFabrik/scout-soroban` | `53157fd` | 125 | 0 | 1 | 0 | 0 | 0 |
| `D-Indexer/Indexer-Contract` | `5ae3cbd` | 46 | 0 | 1 | 0 | 0 | 0 |
| `Kinlock-Org/kinlock-contracts` | `e438850` | 22 | 0 | 0 | 0 | 0 | 0 |
| `Meet-hybrid/soroban-forge` | `ed104b4` | 161 | 0 | 3 | 0 | 0 | 0 |
| `Pactwright/Pactwright-contracts` | `2264c3d` | 119 | 0 | 0 | 0 | 0 | 0 |
| `Primex-tech-labs/Educhain-Academy` | `46af011` | 5 | 0 | 0 | 0 | 0 | 0 |
| `StacksTrench/EpochSend-smartcontract` | `692c654` | 2 | 0 | 0 | 0 | 0 | 0 |
| `Stellar-Kolo/kolo-contracts` | `2fa6f6c` | 2 | 0 | 0 | 0 | 0 | 0 |
| `Stellar-Policy-Pay/contracts` | `9143584` | 6 | 0 | 1 | 0 | 0 | 0 |
| `Stellar-Promiscope/promiscope-contracts` | `744bd62` | 82 | 0 | 0 | 0 | 0 | 0 |
| `Stellar-Sentinel/sentinel-contracts` | `60d5116` | 2 | 0 | 0 | 0 | 0 | 0 |
| `Stellar-VaultLink/invofi-contracts` | `ae89db6` | 21 | 0 | 1 | 0 | 0 | 0 |
| `Stellar-tradehub/stellar-trade-contracts` | `38f4b58` | 13 | 0 | 3 | 0 | 0 | 0 |
| `StellarAid-network/contracts` | `b581360` | 18 | 0 | 0 | 0 | 0 | 0 |
| `StellarHyperion/stellarhyperion-contracts` | `3aa75b6` | 396 | 0 | 7 | 1 | 0 | 0 |
| `Tollcraft/soroban-budget-assert` | `49c6271` | 307 | 0 | 2 | 0 | 0 | 0 |
| `TrusTrove/TrusTrove-contract` | `08edb91` | 52 | 0 | 3 | 0 | 0 | 0 |
| `Trustless-Work/trustlesswork-smart-contract-stellar` | `ec41825` | 22 | 0 | 0 | 0 | 0 | 0 |
| `accensa/accensa-contracts` | `077847d` | 330 | 0 | 4 | 0 | 0 | 0 |
| `armlynobinguar/Stellar-Bootcamp-2026` | `e7cb102` | 36 | 0 | 0 | 0 | 0 | 0 |
| `blend-capital/blend-contracts-v2` | `0bf9b74` | 91 | 0 | 2 | 0 | 0 | 0 |
| `daccred/soroban-by-example` | `897d050` | 41 | 0 | 4 | 0 | 0 | 0 |
| `kalepail/KALE-sc` | `96a0241` | 19 | 0 | 0 | 0 | 0 | 0 |
| `salazarsebas/cougr` | `8779423` | 353 | 0 | 0 | 0 | 0 | 0 |
| `script3/soroban-governor` | `a2ac6de` | 55 | 0 | 4 | 0 | 0 | 0 |
| `soroswap/core` | `6438eb7` | 74 | 0 | 5 | 0 | 0 | 0 |
| `stellar/soroban-example-dapp` | `07504b9` | 12 | 0 | 4 | 0 | 0 | 0 |
| `xycloo/xycloans` | `d9a7ae1` | 34 | 0 | 1 | 0 | 0 | 0 |
| `yieldstream-org/yieldstream-contract` | `2d5782a` | 24 | 0 | 0 | 0 | 0 | 0 |

Total: 30 repositories, 2547 files scanned, 51 findings (50 BELL002 warnings and 1 BELL003 warning).

- `D-Indexer/Indexer-Contract` has an invalid `Cargo.lock`: the scan stops with an internal error about a `toml_edit` dependency parse failure. The count in the table comes from a copy with that lockfile moved aside, so the 46 files are the source files only and BELL005 did not check its lockfile. The default scan fails on this repository.
- The first scan found 12 BELL001 hits in `StellarHyperion/stellarhyperion-contracts`, all in test helpers. They were false alarms. `String::from_str(env, text)` matched the return type of `MuxedAddress::from_str(env, text)` from the vendored SDK because helper lookup used only the function name and parameter count. Helper and method lookup now match the impl type or call qualifier, and method calls use the receiver type when it is known. Three regression tests cover this case. The rerun gives 0 BELL001 hits.
- The only BELL003 hit is `soroban/vendor/soroban-env-host/src/builtin_contracts/stellar_asset_contract/contract.rs:224` in `StellarHyperion/stellarhyperion-contracts`. It passes `to_mux.id()` to the event helper `transfer_maybe_with_issuer`, which puts the id in event data only. This is the intended event pattern from upstream `soroban-env-host` vendor code, not a contract defect.
- No BELL001 hit is a real defect in these 30 repositories. The single BELL003 hit is benign vendor code.
