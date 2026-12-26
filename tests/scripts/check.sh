#!/usr/bin/env bash
# The gate: the format, the lints, the tests and the line count. The tests
# need the `openssl` command for their certificates.
set -euo pipefail
cd "$(dirname "$0")/../.."

cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
tests/scripts/lines.sh
