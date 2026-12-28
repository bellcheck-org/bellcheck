# Bellcheck roadmap

This is a proposed sequence for January–March 2027. Scope may change with contributor feedback. [Open issues](https://github.com/bellcheck-org/bellcheck/issues) track active work.

## January · Reduce false positives

Focus on BELL001 binding scopes, BELL002 destination selection and BELL003 review prompts. Compare equivalent source and Wasm examples. Measure progress with paired regression cases and record remaining blind spots in [LIMITS.md](docs/LIMITS.md).

## February · Make reports easier to integrate

Improve SARIF paths, test JSON compatibility and explain SDK conflicts by identifying dependent packages. Check human and machine output against the same inputs and preserve exit codes.

## March · Expand offline contract coverage

Add external reference error cases, improve source matching for deployed interfaces and exercise the CLI on multiple operating systems. Use deterministic local tests for CI. Keep live network checks separate from contributor setup.

## How to participate

Choose an [open issue](https://github.com/bellcheck-org/bellcheck/issues), confirm scope with the maintainer and follow [CONTRIBUTING.md](CONTRIBUTING.md). A useful pull request starts with a reproducible case and includes tests of both the expected behavior and a clean control.
