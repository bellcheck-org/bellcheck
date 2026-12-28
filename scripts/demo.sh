#!/usr/bin/env sh
# Bellcheck demo. Offline, no keys, runs from this one repository.
#
# Scans the fixtures for BELL001 and BELL002, scans lockfile samples for
# BELL005, and prints the recorded testnet evidence. Exits non-zero if any
# expectation fails, so a missing or broken rule cannot pass silently.

set -eu

cd "$(dirname "$0")/.."

failures=0

bellcheck() {
    cargo run --quiet -p bellcheck-cli -- "$@"
}

# run_expect <expected exit code> <check name> <command...>
run_expect() {
    expected=$1
    name=$2
    shift 2
    set +e
    output=$("$@" 2>&1)
    status=$?
    set -e
    printf '%s\n' "$output"
    if [ "$status" -eq "$expected" ]; then
        printf '>> PASS: %s (exit %s)\n\n' "$name" "$status"
    else
        printf '>> FAIL: %s (expected exit %s, got %s)\n\n' "$name" "$expected" "$status"
        failures=$((failures + 1))
    fi
}

echo "Bellcheck demo: offline, one repository, no keys"
echo

echo "== BELL001 muxed-storage-key =="
echo "$ bellcheck scan fixtures/contracts/bell001_broken --stellar-cli 30.0.1"
run_expect 1 "BELL001 must flag bell001_broken" \
    bellcheck scan fixtures/contracts/bell001_broken --stellar-cli 30.0.1
echo "$ bellcheck scan fixtures/contracts/bell001_fixed --stellar-cli 30.0.1"
run_expect 0 "BELL001 must be clean on bell001_fixed" \
    bellcheck scan fixtures/contracts/bell001_fixed --stellar-cli 30.0.1

echo "== BELL002 plain-address-destination =="
echo "$ bellcheck scan fixtures/contracts/bell002_broken --stellar-cli 30.0.1 --fail-on warn"
run_expect 1 "BELL002 must flag bell002_broken" \
    bellcheck scan fixtures/contracts/bell002_broken --stellar-cli 30.0.1 --fail-on warn
echo "$ bellcheck scan fixtures/contracts/bell002_fixed --stellar-cli 30.0.1 --fail-on warn"
run_expect 0 "BELL002 must be clean on bell002_fixed" \
    bellcheck scan fixtures/contracts/bell002_fixed --stellar-cli 30.0.1 --fail-on warn

echo "== BELL005 sdk-cli-mismatch =="
echo "$ bellcheck scan crates/bellcheck-core/testdata/bell005/two_majors --stellar-cli 30.0.1"
run_expect 1 "BELL005 must flag two soroban-sdk majors" \
    bellcheck scan crates/bellcheck-core/testdata/bell005/two_majors --stellar-cli 30.0.1
echo "$ bellcheck scan crates/bellcheck-core/testdata/bell005/one_major --stellar-cli 29.0.0"
run_expect 1 "BELL005 must flag an old stellar-cli" \
    bellcheck scan crates/bellcheck-core/testdata/bell005/one_major --stellar-cli 29.0.0
echo "$ bellcheck scan crates/bellcheck-core/testdata/bell005/one_major --stellar-cli 30.0.1"
run_expect 0 "BELL005 clean with stellar-cli 30.0.1" \
    bellcheck scan crates/bellcheck-core/testdata/bell005/one_major --stellar-cli 30.0.1

echo "== SARIF for GitHub code scanning =="
echo "$ bellcheck scan fixtures/contracts/bell001_broken --stellar-cli 30.0.1 --format sarif --output out/bell001.sarif"
mkdir -p out
set +e
bellcheck scan fixtures/contracts/bell001_broken --stellar-cli 30.0.1 --format sarif --output out/bell001.sarif
status=$?
set -e
if [ "$status" -eq 1 ] && [ -s out/bell001.sarif ]; then
    printf '>> PASS: SARIF report written to out/bell001.sarif (exit %s)\n\n' "$status"
else
    printf '>> FAIL: SARIF report (expected exit 1 and a non-empty file, got exit %s)\n\n' "$status"
    failures=$((failures + 1))
fi

echo "== Recorded testnet evidence (docs/EVIDENCE.md) =="
if grep -q "No testnet runs are recorded yet" docs/EVIDENCE.md; then
    echo "No testnet runs recorded yet."
    echo "Run 'make demo-live' with stellar-cli 30.0.1 and a funded testnet identity, then paste the output into docs/EVIDENCE.md."
else
    grep -E "^(#{2,3} (EV-|BELL002C|Fixture)|-[[:space:]]+(Date|Rule|Network|Contract ID|Wasm hash|Result):|[[:space:]]+-[[:space:]]+Child contract ID returned:|-[[:space:]]+Owner contract)" docs/EVIDENCE.md || true
fi
echo

if [ "$failures" -ne 0 ]; then
    printf '%s check(s) failed.\n' "$failures"
    exit 1
fi

printf 'All demo checks passed.\n'
