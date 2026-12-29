# Bellcheck

[![CI](https://github.com/bellcheck-org/bellcheck/actions/workflows/ci.yml/badge.svg)](https://github.com/bellcheck-org/bellcheck/actions/workflows/ci.yml)
[Website](https://bellcheck-org.github.io/bellcheck/) · [Sample report](https://bellcheck-org.github.io/bellcheck/Bellcheck-report.html) · [Testnet evidence](docs/EVIDENCE.md) · [Roadmap](ROADMAP.md) · [Contribute](CONTRIBUTING.md)

Bellcheck is a Rust CLI for teams migrating Soroban contracts to Stellar Protocols 28 and 30. It checks source code, Cargo lockfiles and contract interfaces for compatibility problems.

A deposit can succeed with a plain account and fail with a muxed destination. Bellcheck flags the parameter to review. Its report shows the rule, confidence, suggested fix and source location when available.

[Watch the 55-second terminal demo](https://bellcheck-org.github.io/bellcheck/demo.mp4) · [Linux releases](https://github.com/bellcheck-org/bellcheck/releases) · [crates.io](https://crates.io/crates/bellcheck-cli)

## Install

Install from crates.io:

```sh
cargo install --locked bellcheck-cli --version 0.2.0
```

Published crates for v0.2.0: [bellcheck-cli](https://crates.io/crates/bellcheck-cli) (installs the `bellcheck` binary), [bellcheck-core](https://crates.io/crates/bellcheck-core), [bellcheck-report](https://crates.io/crates/bellcheck-report) and [bellcheck-chain](https://crates.io/crates/bellcheck-chain).

Prebuilt binary for Linux x86_64: open [Releases](https://github.com/bellcheck-org/bellcheck/releases/latest), download the `.tar.gz` file and its `.sha256` file, check the hash, then unpack `bellcheck` and put it on your `PATH`.

```sh
sha256sum -c bellcheck-0.2.0-x86_64-unknown-linux-gnu.tar.gz.sha256
tar -xzf bellcheck-0.2.0-x86_64-unknown-linux-gnu.tar.gz
./bellcheck-0.2.0-x86_64-unknown-linux-gnu/bellcheck --version
```

Or install from the repository source with Cargo:

```sh
git clone https://github.com/bellcheck-org/bellcheck.git
cd bellcheck
cargo install --locked --path crates/bellcheck-cli
```

## Verify in five minutes

Start with Rust (rustup), Git and Make installed. The first build takes a few minutes and needs network. The `chain` command also needs network. After `make demo`, the scans run offline.

```sh
git clone https://github.com/bellcheck-org/bellcheck.git
cd bellcheck
make demo
cargo run -q -p bellcheck-cli -- scan fixtures/contracts/bell002_broken --fail-on warn
cargo run -q -p bellcheck-cli -- scan fixtures/contracts/bell002_fixed --fail-on warn
cargo run -q -p bellcheck-cli -- chain CBTOJQRMDII3VKX6VLC7RMMP6R6VJIZCCIIZL2CT5TZJ76VWYAOJFKSA --source fixtures --fail-on warn
```

Expected results:

1. `make demo` exits `0`. Every check prints `>> PASS`, and the last line is `All demo checks passed.`
2. `scan fixtures/contracts/bell002_broken --fail-on warn` exits `1` with one `BELL002` warning for `deposit`. This is a review prompt, not a proof of a bug.
3. `scan fixtures/contracts/bell002_fixed --fail-on warn` exits `0` with `No findings.`
4. `chain CBTOJQRMDII3VKX6VLC7RMMP6R6VJIZCCIIZL2CT5TZJ76VWYAOJFKSA --source fixtures --fail-on warn` exits `1` with one `BELL002C` warning for `deposit` at `contracts/bell002_broken/src/lib.rs:18`.

The recorded testnet contract IDs, `W` addresses and transaction hashes are in [`docs/EVIDENCE.md`](docs/EVIDENCE.md). CI runs the workspace tests, formatting and lint checks on each push to `main`: see the [CI workflow](https://github.com/bellcheck-org/bellcheck/actions/workflows/ci.yml) for the latest run.

## What it checks

| ID | Name | Severity | Confidence | What it flags |
|---|---|---|---|---|
| BELL001 | muxed-storage-key | error | high | A `MuxedAddress` value used as a storage key. The host traps. |
| BELL002 | plain-address-destination | warning | medium | A transfer-like function that takes its destination as a plain `Address`, so it rejects `W` and `M` addresses. This is a review prompt, not a bug. |
| BELL003 | muxed-id-assumes-account | warning | low | A read of `MuxedAddress::id()` where the base address may now be a contract, not an account (CAP-84). Review prompt. |
| BELL004 | custom-account-external-ref | warning | medium | A custom account `__check_auth` that handles contract creation but has no `ContractExecutable::ExternalRef` arm (CAP-85). |
| BELL005 | sdk-cli-mismatch | error | high | Two soroban-sdk major versions in `Cargo.lock`, or a soroban-sdk that needs a newer `stellar-cli` than the one you have. |
| BELL002C | chain-plain-address-destination | warning | medium | BELL002 run on a deployed contract's spec over Stellar RPC (`bellcheck chain <contract-id>`) or on a local Wasm file (`bellcheck chain --wasm <FILE>`). |

Every finding has a rule ID, severity, confidence, a location (file and line where it applies), a message, a fix hint and a link to the official source. Full rule reference: [`docs/RULES.md`](docs/RULES.md).

All six rules are registered in the tool. BELL003 is a low-confidence review prompt. Chain mode handles Wasm contracts and external executable references (CAP-85); a Stellar Asset Contract has no Wasm spec, so the command stops with an error message.

## How to run

Install the CLI from a clone with `cargo install --locked --path crates/bellcheck-cli`. The examples below also work from the repository without installing.

Scan any Soroban crate or workspace:

```sh
cargo run -p bellcheck-cli -- scan path/to/contract
```

Save a self-contained migration report for offline review. Both `scan` and `chain` support HTML. The file includes the target, findings, fixes, source links and known limits. Check paths and contract details before sharing.

```sh
cargo run -p bellcheck-cli -- scan fixtures/contracts/bell002_broken --format html --output report.html
```

Open `report.html` in a browser. Select a severity to filter the findings and expand a row to review its fix. Printing includes all findings and details. The usual exit thresholds still apply when writing a file.

| Option | Values | Default |
|---|---|---|
| `--config` | explicit TOML file for scan defaults | none |
| `--format` | `text`, `json`, `sarif`, `html` | `text` |
| `--output` | file path | stdout |
| `--fail-on` | `error`, `warn`, `never` | `error` |
| `--stellar-cli` | version, for example `30.0.1` | detect `stellar` on PATH |

### Shared scan settings

Use the [example TOML](bellcheck.example.toml) to select a report format, failure threshold and optional Stellar CLI version.

```sh
bellcheck scan fixtures/contracts/bell002_broken --config bellcheck.example.toml
```

Expect a JSON warning and exit code 1. Add `--fail-on never` to keep the warning and return 0. Command-line flags take precedence. Scan defaults are opt-in. Keep them separate from the automatically loaded suppression file named `bellcheck.toml`. Unknown keys and invalid formats return usage errors. This option applies to `scan` only.

Exit codes: `0` no findings at or above `--fail-on`; `1` findings at or above `--fail-on`; `2` usage error; `3` internal error.

## Suppress intentional warnings

Put a `bellcheck.toml` file in the scanned root to hide findings that you reviewed and want to keep. Each entry is a file, a directory, or `path:line`, relative to the scanned root. `*` matches every file. Suppressions apply to `scan` and to `chain --source`.

```toml
[suppress]
BELL002 = ["contracts/legacy", "contracts/vault/src/lib.rs:12"]
BELL003 = ["*"]
```

To suppress one line, add a comment on that line or the line above: `// bellcheck: allow(BELL002)`. To suppress a rule in the whole file, add `// bellcheck: allow-file(BELL002)`.

The report notes how many findings were suppressed and for which rule. Suppressed findings do not count in the summary or exit code. An unknown rule ID or a bad path in `bellcheck.toml` stops the scan with an error. Keep the reason next to each entry, because reviewers can see the config file and the comments in your diff.

## Use it in CI

The [GitHub Action](https://github.com/bellcheck-org/bellcheck-action) (release `v1`) runs `bellcheck scan` and can upload the SARIF report to GitHub code scanning. [`bellcheck-example`](https://github.com/bellcheck-org/bellcheck-example) is a separate repository with a clean contract; it runs the published Action on each push. See the [passing run](https://github.com/bellcheck-org/bellcheck-example/actions/runs/52259669321).

Check a deployed contract over Stellar RPC (needs network; no keys):

```sh
cargo run -p bellcheck-cli -- chain CBTOJQRMDII3VKX6VLC7RMMP6R6VJIZCCIIZL2CT5TZJ76VWYAOJFKSA
```

`chain` reads the contract instance and code entries with `getLedgerEntries`, resolves an external executable reference through the owner's tag entry (live-checked on testnet, EV-003 in [`docs/EVIDENCE.md`](docs/EVIDENCE.md)), decodes the `contractspecv0` section, and runs BELL002C on the function spec. `--source <PATH>` adds a matching source file and line to each finding. `--rpc-url` changes the endpoint (default: public testnet RPC). It accepts the same `--format`, `--output` and `--fail-on` options.

No network? Check a local Wasm file, and add source lines from a local source tree:

```sh
cargo run -p bellcheck-cli -- chain --wasm path/to/contract.wasm --source .
```

### Redeploy the fixtures to testnet (optional)

Only needed to reproduce `docs/EVIDENCE.md`. Needs Stellar CLI 30.0.1 and a funded testnet identity.

```sh
make demo-live
```

## On-chain evidence

[`docs/EVIDENCE.md`](docs/EVIDENCE.md) records the testnet contract IDs, `W` addresses, transaction hashes and observed results for the BELL001 and BELL002 fixtures and the CAP-85 external reference check (EV-003), dated 27 December 2026. Judges can check them on a testnet explorer without cloning anything. The file holds only real command output.

## Limits

Bellcheck is a narrow migration checker, not a security scanner. `scan` reads source code and `Cargo.lock`; it never builds or runs the code it scans, and it makes no network calls. `chain` makes read-only `getLedgerEntries` calls to the RPC endpoint you give it. BELL002, BELL002C and BELL003 work from syntax, names and types, and are heuristics: treat each finding as a review prompt, not a proof of a bug. Read [`docs/LIMITS.md`](docs/LIMITS.md) for the full list.

## Repository layout

- `crates/bellcheck-core`: data model, project loading, rules.
- `crates/bellcheck-report`: text, JSON, SARIF and HTML output.
- `crates/bellcheck-chain`: contract spec reading over Stellar RPC (chain mode, BELL002C).
- `crates/bellcheck-cli`: command line wiring and exit codes.
- `fixtures/`: Soroban fixture contracts on soroban-sdk 30, in their own Cargo workspace.
- `scripts/`: `demo.sh` (offline) and `deploy-fixtures.sh` (testnet).
- `docs/`: `RULES.md`, `LIMITS.md`, `EVIDENCE.md`, `SUBMISSION.md` (submission text and demo shot list).
- `site/`: landing page and sample HTML report, published at <https://bellcheck-org.github.io/bellcheck/> by `.github/workflows/pages.yml`.

## Contributing

Start with the [contributor guide](CONTRIBUTING.md). Each repository owns a different part of the migration check.

- [bellcheck](https://github.com/bellcheck-org/bellcheck) owns the scanner, reports, rule definitions and limits. It includes a snapshot of the contracts and evidence for the offline demo.
- [bellcheck-fixtures](https://github.com/bellcheck-org/bellcheck-fixtures) owns the Soroban contracts, deployment script and testnet evidence. Submit contract changes there first.
- [bellcheck-action](https://github.com/bellcheck-org/bellcheck-action) owns the reusable GitHub Action and CI examples.

## Public repository review

Bellcheck was run on three public Soroban repositories on 27 December 2026, with default options and no `stellar` binary on PATH. Results and false-alarm notes are in [`docs/LIMITS.md`](docs/LIMITS.md). The BELL003 rule was tightened and the three repositories were scanned again on 28 December 2026; the counts did not change. The rule was then changed to skip `.id()` calls inside `env.events().publish(...)`, and the repositories were scanned again on 29 December 2026; the counts did not change.

| Repository | Commit | Files | BELL001 | BELL002 | BELL003 | BELL004 | BELL005 |
|---|---|---|---|---|---|---|---|
| `stellar/soroban-examples` | `2c482d3` | 131 | 0 | 8 warn | 0 | 0 | 0 (44 crate lockfiles checked) |
| `OpenZeppelin/stellar-contracts` | `bb10b0a` | 414 | 0 | 14 warn | 3 warn | 0 | 1 error (intentional old crate) |
| `blend-capital/blend-contracts` | `895845f` | 88 | 0 | 2 warn | 0 | 0 | 0 |

All three BELL003 prompts were reviewed by hand. Two pass `id()` to an event helper and one uses it for an explicit policy check, so they are benign. The event struct pattern `to_muxed_id: to.id()` is not flagged. BELL002C (chain mode) was not run on these repositories. Intentional findings, such as the `from` payer prompts or the `stellar-contracts` BELL005 lockfile, can be hidden with `bellcheck.toml` or a `// bellcheck: allow(RULE)` comment; the report notes how many findings were suppressed.

## Related work

| Project | What it does | How Bellcheck differs |
|---|---|---|
| Scout (CoinFabrik) | Open-source Soroban static analyzer for common vulnerability patterns and best practices. SDK 28 support in Scout 0.3.17 (25 Sep 2026). | Bellcheck has no generic security rules. It covers Protocol 28 and 30 migration behavior only. |
| Certora Sunbeam | Formal verification of Soroban Wasm bytecode. | Different job: proofs over specs, not migration checks. |
| Soroban Security Scanner (StellarFoundry) | Early-stage scanner with 39 detectors. | Different job: general security detectors. |
| Sanctifier | Security and formal verification suite. | Different job: general security. |
| soroban-devkit (SaboLabs) | Release assurance tool: inspect, verify, audit, upgrade diffs. | Overlaps on deployed checks, not on the Protocol 28/30 migration rules. |
| Proofgate, Soroban Auth Sentinel, soroban-gauge | Upgrade gating, signing safety, cost measurement. | Different problems. |

Our searches were limited. We do not claim to be first or only. Check the tools above before you rely on that.

## Provenance

Bellcheck began during Stellar Hacks: Full Orbit in December 2026. The scanner was developed for this repository. See the commit history and [recorded testnet runs](docs/EVIDENCE.md). The website bundles [Three.js](site/THREE-LICENSE.txt), [Manrope](site/MANROPE-LICENSE.txt) and [Fraunces](site/FRAUNCES-LICENSE.txt) under their respective licenses.

## License

Apache-2.0. See [LICENSE](LICENSE).
