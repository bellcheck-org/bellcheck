# Contributing to Bellcheck

Pick an open issue and describe the contract behavior you want to reproduce. For a Wave issue, apply through Drips and wait for assignment before starting.

## Reproduce a warning

Install Rust via rustup and make. From the repository root, run these commands. The first build downloads dependencies.

```sh
cargo build --locked
cargo run --locked -p bellcheck-cli -- scan fixtures/contracts/bell002_broken --stellar-cli 30.0.1
cargo run --locked -p bellcheck-cli -- scan fixtures/contracts/bell002_fixed --stellar-cli 30.0.1
```

The first scan should warn about the plain deposit destination. The second should be clean. Both return zero at the default error threshold. Add `--fail-on warn` to see the broken case return one.

## Choose the right test

| Change | Where to work | What to show |
| --- | --- | --- |
| Rule detection | crates/bellcheck-core/src/rules | Minimal failing Rust example and a similar clean example |
| Contract spec parsing | crates/bellcheck-chain | Offline Wasm or XDR test with expected inputs |
| Output format | crates/bellcheck-report/tests | Reviewed snapshot diff with stable locations and severity |
| CLI behavior | crates/bellcheck-cli/tests/cli.rs | Exit code and stdout or stderr assertion |

Run `make check` and `make demo` before requesting review. Explain any skipped check. For new rules include at least two positive and two negative cases, source links, a suggested fix and updates to [rules](docs/RULES.md) and [limits](docs/LIMITS.md). Coordinate live evidence in [bellcheck-fixtures](https://github.com/bellcheck-org/bellcheck-fixtures). Never attach credentials.

In your pull request link the issue, show before and after output and name any false positives that remain. Keep scanned code inert and source scans offline.
