#!/usr/bin/env bash
# All checks that must pass before a merge. "Green" means this script ends with 0.
#   scripts/check.sh          everything
#   scripts/check.sh rust     one part: rust | screens | rules
set -uo pipefail
cd "$(dirname "$0")/.."

# Each copy of the repo gets its own port, so two copies never test each other.
: "${ZANTO_TEST_PORT:=$((20000 + $(pwd -P | cksum | cut -d' ' -f1) % 20000))}"
export ZANTO_TEST_PORT

rust() {
  cargo fmt --all --check &&
    cargo clippy --workspace --all-targets --locked -- -D warnings &&
    cargo test --workspace --locked
}
screens() {
  cd crates/zanto-desktop && pnpm install --frozen-lockfile && pnpm check &&
    # No second try: a test that fails now and then isn't green.
    CI=1 pnpm test:ui --retries=0
}
rules() { scripts/check-rules.sh; }

case "${1:-all}" in
  rust | screens | rules) "$1"; exit ;;
  all) ;;
  *) echo "usage: scripts/check.sh [rust|screens|rules]" >&2; exit 2 ;;
esac

logs=$(mktemp -d)
failed=0
for part in rust screens rules; do
  scripts/check.sh "$part" >"$logs/$part" 2>&1 &
  eval "$part=$!"
done
for part in rust screens rules; do
  if wait "${!part}"; then echo "ok      $part"; else
    failed=1
    echo "FAILED  $part"
    tail -40 "$logs/$part"
  fi
done
[ $failed = 0 ] && rm -r "$logs" || echo "Full output: $logs"
exit $failed
