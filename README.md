# Bellcheck

A migration checker for Soroban contracts on Stellar Protocol 28 (Adapter) and Protocol 30 (Bell).

Bellcheck finds the places where a Soroban contract will break, or silently refuse customers, after Stellar added muxed contract addresses (`W...`), external contract executables and the new SDK and CLI build rules. It tells you before the contract ships.

> **Status:** POC in progress for Stellar Hacks: Full Orbit (submission 29 December 2026). All three POC rules (BELL001, BELL002, BELL005), the scan engine, text/JSON/SARIF output, the CLI and the four fixture contracts are in place. `make demo` passes its offline checks. The fixtures ran on Stellar testnet on 27 December 2026: `docs/EVIDENCE.md` holds the real contract IDs, `W` addresses, transaction hashes and observed results. Everything below describes the POC scope.

## Who it is for

- Soroban contract developers and small teams that upgrade to Soroban Rust SDK 30 or want to accept `W` addresses.
- Auditors who review Protocol 30 changes.
- CI maintainers who want machine-readable output (JSON, SARIF).

Not for end users, merchants, or general security audits.

## What it checks (POC)

| ID | Name | Severity | Confidence | What it flags |
|---|---|---|---|---|
| BELL001 | muxed-storage-key | error | high | A `MuxedAddress` value used as a storage key. The host traps. |
| BELL002 | plain-address-destination | warning | medium | A transfer-like function that takes its destination as a plain `Address`, so it rejects `W` and `M` addresses. This is a compatibility warning, not a bug. |
| BELL005 | sdk-cli-mismatch | error | high | Two soroban-sdk major versions in `Cargo.lock`, or a soroban-sdk that needs a newer `stellar-cli` than the one you have. |

Every finding has a rule ID, severity, confidence, file and line, a message, a fix hint and a link to the official source. Full rule reference: [`docs/RULES.md`](docs/RULES.md).

BELL003, BELL004 and the deployed-contract check are listed in [`PRD.md`](PRD.md) as post-POC work.

## How to run

Requirements: Rust stable (install from <https://rustup.rs>). No keys, no network.

```sh
git clone https://github.com/bellcheck-org/bellcheck.git
cd bellcheck
make demo
```

`make demo` runs offline from this one repository. It scans the broken fixtures (each must be flagged), the fixed fixtures (each must be clean), and a lockfile sample with two soroban-sdk majors. It then prints the recorded testnet evidence from `docs/EVIDENCE.md`.

Scan any Soroban crate or workspace:

```sh
cargo run -p bellcheck-cli -- scan path/to/contract
```

| Option | Values | Default |
|---|---|---|
| `--format` | `text`, `json`, `sarif` | `text` |
| `--output` | file path | stdout |
| `--fail-on` | `error`, `warn`, `never` | `error` |
| `--stellar-cli` | version, for example `30.0.1` | detect `stellar` on PATH |

Exit codes: `0` no findings at or above `--fail-on`; `1` findings at or above `--fail-on`; `2` usage error; `3` internal error.

### Redeploy the fixtures to testnet (optional)

Only needed to reproduce `docs/EVIDENCE.md`. Needs Stellar CLI 30.0.1 and a funded testnet identity.

```sh
make demo-live
```

## On-chain evidence

[`docs/EVIDENCE.md`](docs/EVIDENCE.md) records the testnet contract IDs, `W` addresses, transaction hashes and observed results for the BELL001 and BELL002 fixtures, dated 27 December 2026. Judges can check them on a testnet explorer without cloning anything. The file holds only real command output.

## Limits

Bellcheck is a narrow migration checker, not a security scanner. It reads source code and `Cargo.lock`; it never builds or runs the code it scans, and it makes no network calls. BELL002 works from function and parameter names and is a heuristic: treat each finding as a question to answer, not a proof of a bug. Read [`docs/LIMITS.md`](docs/LIMITS.md) for the full list.

## Repository layout

- `crates/bellcheck-core`: data model, project loading, rules.
- `crates/bellcheck-report`: text, JSON and SARIF output.
- `crates/bellcheck-cli`: command line wiring and exit codes.
- `fixtures/`: Soroban fixture contracts on soroban-sdk 30, in their own Cargo workspace.
- `scripts/`: `demo.sh` (offline) and `deploy-fixtures.sh` (testnet).
- `docs/`: `RULES.md`, `LIMITS.md`, `EVIDENCE.md`.

## The organization

- [`bellcheck`](https://github.com/bellcheck-org/bellcheck) (this repository): the tool, its fixtures, and the recorded evidence. One clone runs the whole demo.
- [`bellcheck-fixtures`](https://github.com/bellcheck-org/bellcheck-fixtures): a standalone copy of the fixture contracts, the deploy script and `docs/EVIDENCE.md`, for readers who want the "runs on Stellar" proof without the tool. The source of truth is this repository.
- [`bellcheck-action`](https://github.com/bellcheck-org/bellcheck-action): planned GitHub Action that runs Bellcheck in CI and uploads SARIF. Not part of the POC.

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

All code in this repository was written fresh during the Stellar Hacks: Full Orbit submission period (14 to 29 December 2026). No code was imported from other projects. The commit history shows the work in order. `docs/EVIDENCE.md` holds only real testnet output; no value in this repository was invented.

## License

Apache-2.0. See [LICENSE](LICENSE).
