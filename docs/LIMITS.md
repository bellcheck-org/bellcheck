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

- This rule works from names. A transfer-like function with an unexpected name, or a destination parameter with an unexpected name, is missed.
- A flagged function may be intentional: the contract may never want to accept muxed addresses. Every finding is a question, not a bug report.
- Type aliases and re-exports are matched by the last path segment only.
- Only `#[contractimpl]` blocks are read. Free helper functions that take an `Address` are not flagged.

### BELL005 sdk-cli-mismatch

- Reads the nearest `Cargo.lock` from the scanned path up to the filesystem root. If there is no lockfile, the check is skipped and the report says so.
- Does not resolve which package pulls in which soroban-sdk version. It reports the versions found, not the dependents.
- The stellar-cli version is known only from `--stellar-cli` or from `stellar version` on `PATH`. In a clean CI image without the CLI, the check is skipped and the report says "not checked".
- Only soroban-sdk 28 and 30 and later have a verified minimum CLI. Other majors are not checked.
- Does not read the `rust-toolchain.toml` or CI files to find a pinned CLI version.

## Whole-tool limits

- Rust source only. JavaScript, Go and Python clients are not scanned. (The Protocol 30 guide also asks wallets and exchanges to accept `W` addresses, but those clients are out of scope.)
- Macros such as `#[contractimpl]` and `#[contracttype]` are not expanded. The rule reads the code as written.
- Files that fail to parse are skipped. The report shows a note with the count.

## False-alarm notes

This section is filled in after a review of real findings on public Soroban code. Until then: BELL002 has the highest false-alarm risk because it is name-based. BELL005 can report a "stale CLI" when the user has an old `stellar` on `PATH` that is not the one their CI uses; `--stellar-cli` overrides detection.
