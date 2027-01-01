#!/usr/bin/env bash
# Runs the architecture checks of ADR 0021, on a developer's machine and as the
# job "Architecture" of `checks.yml`. All of them run even if one fails. Needs
# Clippy and the target wasm32-unknown-unknown.
set -uo pipefail
cd "$(dirname "$0")/../.." || exit 1

failed=()

check() {
  local name=$1 start=$SECONDS
  shift
  printf '\n== %s\n%s\n' "$name" "$*"
  if "$@"; then
    printf 'passed after %s s\n' "$((SECONDS - start))"
  else
    printf 'FAILED after %s s\n' "$((SECONDS - start))"
    failed+=("$name")
  fi
}

# `--quiet` leaves only the violations in the log.
check "Dependencies, module rules, lists of forbidden APIs and exceptions" \
  cargo test --quiet --locked --no-fail-fast -p madrguard-cli \
  --test dependencies --test module_rules --test forbidden_apis \
  --test architecture_exceptions
# Other lints of Clippy are a matter of the job "Format and Clippy". An exception
# that is not needed is an unfulfilled expectation.
check "Forbidden APIs" \
  cargo clippy --quiet --locked --workspace --all-targets --keep-going -- \
  -A clippy::all -D clippy::disallowed_macros \
  -D clippy::disallowed_methods -D clippy::disallowed_types \
  -D unfulfilled_lint_expectations
check "Core compiles for WebAssembly" \
  cargo check --quiet --locked -p madrguard-core --target wasm32-unknown-unknown

echo
if [ ${#failed[@]} -eq 0 ]; then
  echo "All architecture checks passed."
  exit 0
fi
for name in "${failed[@]}"; do
  # In GitHub Actions, an annotation that the summary of the run shows.
  echo "${GITHUB_ACTIONS:+::error title=Architecture::}Failed: $name (details above)"
done
echo "The rules and their sources: docs/architecture.md, \"How the boundaries are enforced\"."
exit 1
