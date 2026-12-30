# Stellar Hacks: Full Orbit submission notes

Bellcheck is a migration checker for Soroban contracts on Stellar Protocol 28 (Adapter) and Protocol 30 (Bell).

## Links

- Live landing page: <https://bellcheck-org.github.io/bellcheck/>
- Sample HTML report: <https://bellcheck-org.github.io/bellcheck/Bellcheck-report.html>
- Demo video (55 seconds, real terminal output, no audio): <https://bellcheck-org.github.io/bellcheck/demo.mp4>
- Demo video on YouTube: <https://youtu.be/_lBuAicyiNA>
- Main repo: <https://github.com/bellcheck-org/bellcheck>
- Fixtures and deploy script: <https://github.com/bellcheck-org/bellcheck-fixtures>
- GitHub Action: <https://github.com/bellcheck-org/bellcheck-action> (release `v1`, <https://github.com/bellcheck-org/bellcheck-action/releases/tag/v1>)
- Example repo running the Action: <https://github.com/bellcheck-org/bellcheck-example> ([passing run](https://github.com/bellcheck-org/bellcheck-example/actions/runs/52259669321))
- Crates.io (v0.2.0): <https://crates.io/crates/bellcheck-cli> (installs the `bellcheck` binary), <https://crates.io/crates/bellcheck-core>, <https://crates.io/crates/bellcheck-report>, <https://crates.io/crates/bellcheck-chain>
- Releases (prebuilt Linux binary, v0.2.0): <https://github.com/bellcheck-org/bellcheck/releases/tag/v0.2.0>
  - Linux x86_64 binary: <https://github.com/bellcheck-org/bellcheck/releases/download/v0.2.0/bellcheck-0.2.0-x86_64-unknown-linux-gnu.tar.gz>
  - SHA-256 file: <https://github.com/bellcheck-org/bellcheck/releases/download/v0.2.0/bellcheck-0.2.0-x86_64-unknown-linux-gnu.tar.gz.sha256>
- Testnet evidence: <https://github.com/bellcheck-org/bellcheck/blob/main/docs/EVIDENCE.md>
- Rule reference: <https://github.com/bellcheck-org/bellcheck/blob/main/docs/RULES.md>
- Known limits: <https://github.com/bellcheck-org/bellcheck/blob/main/docs/LIMITS.md>

## Short description

Bellcheck finds the places where a Soroban contract will break, or silently refuse customers, after Stellar added muxed contract addresses (`W...`), external contract executables and new SDK and CLI build rules. It has six rules (BELL001, BELL002, BELL003, BELL004, BELL005 and BELL002C), value-flow analysis for `MuxedAddress` values, optional auto-fix (`--fix`, `--fix-review`, `--dry-run`), text, JSON, SARIF and HTML reports, an offline demo, a check for deployed contracts over testnet RPC (`chain`) and a published GitHub Action. Intentional findings can be suppressed in `bellcheck.toml` or with an inline `// bellcheck: allow(RULE)` comment.

## How to run

Fastest path, install the v0.2.0 CLI from crates.io:

```sh
cargo install --locked bellcheck-cli --version 0.2.0
```

Or use the prebuilt Linux binary from [Releases v0.2.0](https://github.com/bellcheck-org/bellcheck/releases/tag/v0.2.0), or build from source:

```sh
git clone https://github.com/bellcheck-org/bellcheck.git
cd bellcheck
make demo
```

The README has an "Install" section and a "Verify in five minutes" block with commands, expected exit codes and links.

## Testnet proof

- `docs/EVIDENCE.md` holds the real testnet contract IDs, `W` addresses, Wasm hashes and transaction hashes for EV-001, EV-002, the BELL002C deployed-contract check and EV-003 (CAP-85 external executable reference).
- BELL003 and BELL004 have no testnet fixture and no fixture contracts. They are proven by unit tests only (12 tests for BELL003 and 4 tests for BELL004).

## Demo video

Watch the 55-second terminal demo: <https://bellcheck-org.github.io/bellcheck/demo.mp4>, or on YouTube: <https://youtu.be/_lBuAicyiNA>. It plays real command output captured on 28 December 2026 from a fresh clone at commit `f92d47e`: `make demo`, the broken and fixed scan, and the `chain` check on the deployed testnet contract. There is no audio. The shot list below is the plan for a longer narrated version.

## Demo video shot list (about 2 min 30 s, one take)

### Before you press record

- Clone the repo and build once, so nothing compiles on camera:
  ```sh
  git clone https://github.com/bellcheck-org/bellcheck.git
  cd bellcheck
  cargo build --workspace
  ```
- Use a large terminal font and clear the screen (`clear`).
- Keep `stellar` off your PATH. The scan then prints the note that the CLI version was not checked, which is honest.
- Put the four commands in a text file so you can paste them in order.

### Shot 1: What Bellcheck is (0:00 to 0:15)

- Screen: terminal at the repo root.
- Say: "Bellcheck checks Soroban contracts for Stellar Protocol 28 and 30 migration problems before they ship. I will show three things: the offline demo, a scan, and a check on a deployed testnet contract."

### Shot 2: `make demo` (0:15 to 0:55)

- Type: `make demo`
- The output shows each check and `>> PASS:`, then the recorded testnet contract IDs from `docs/EVIDENCE.md`.
- Say: "The demo is offline. It scans the broken fixtures and the fixed fixtures. Every broken one is flagged and every fixed one is clean. It also checks the lockfile rule and writes a SARIF report for GitHub code scanning. At the end it prints the testnet contract IDs from the recorded evidence."
- Let the last line show: `All demo checks passed.`

### Shot 3: A scan run (0:55 to 1:25)

- Type:
  ```sh
  cargo run -q -p bellcheck-cli -- scan fixtures/contracts/bell002_broken --fail-on warn
  ```
- The warning shows the rule ID, line 18, the fix hint and the official source link.
- Say: "This function takes a plain `Address` as the destination. On Protocol 30 the host rejects muxed addresses for that. Bellcheck flags it as a review prompt, with a fix and a source link."
- Optional second command, if it fits:
  ```sh
  cargo run -q -p bellcheck-cli -- scan fixtures/contracts/bell002_fixed --fail-on warn
  ```
- Say: "The fixed fixture is clean."

### Shot 4: `chain` on testnet (1:25 to 2:05)

- Type:
  ```sh
  cargo run -q -p bellcheck-cli -- chain CBTOJQRMDII3VKX6VLC7RMMP6R6VJIZCCIIZL2CT5TZJ76VWYAOJFKSA --source fixtures --fail-on warn
  ```
- The output shows one BELL002C warning at `contracts/bell002_broken/src/lib.rs:18` and the Wasm hash. The exit code is 1.
- Say: "This contract is live on Stellar testnet. Bellcheck reads its spec over RPC, with no keys and no writes. It finds the same problem in the deployed contract and points to the source line. The Wasm hash matches the recorded evidence."

### Shot 5: Close and evidence (2:05 to 2:30)

- Open `docs/EVIDENCE.md` or show the repo page on screen.
- Say: "The repo has the contract IDs, `W` addresses and transaction hashes in `docs/EVIDENCE.md`, so you can check every testnet run yourself. The README has the quick start, the rule list and the known limits. The GitHub Action is published as `bellcheck-action`."
- Hold on the repo link: `https://github.com/bellcheck-org/bellcheck`. Stop the recording.

### One-take tips

- Pause one second after each command finishes, so the output is easy to read and easy to cut.
- Do not edit files on camera. Every command above was tested on a fresh clone at `788074c`.
- If you make a mistake, stop, run `clear`, and start again from the top of the current shot. A cut between shots is fine for this submission.
