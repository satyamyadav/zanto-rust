#!/usr/bin/env bash
# Rules a compiler can't check. Each work package adds the words it has removed.
set -uo pipefail
cd "$(dirname "$0")/.."
failed=0

# forbid <reason> <pattern> <git pathspec>...
forbid() {
  local reason=$1 pattern=$2
  shift 2
  git grep -nIE --untracked "$pattern" -- "$@"
  case $? in
    0) echo "^ $reason" && failed=1 ;;
    1) ;;
    *) echo "search failed: $reason" && failed=1 ;;
  esac
}
forbid "personal folder or e-mail address in test data" \
  '/Users/|/home/|[[:alnum:]._%+-]+@[[:alnum:]-]+\.[[:alpha:]]{2,}' testdata
forbid "third-party action not pinned to a commit" \
  'uses: +[^./][^@]*@([^0-9a-f]|[0-9a-f]{0,39}([^0-9a-f]|$))' .github/workflows

scripts/make-testdata.py --check || failed=1

# One version everywhere, and equal to the tag when there is one.
versions=$(
  sed -n 's/^version = "\(.*\)"/\1/p' crates/zanto-{core,cli}/Cargo.toml crates/zanto-desktop/src-tauri/Cargo.toml
  sed -n 's/^ *"version": "\(.*\)",/\1/p' crates/zanto-desktop/package.json crates/zanto-desktop/src-tauri/tauri.conf.json
  [ "${GITHUB_REF_TYPE:-}" = tag ] && echo "${GITHUB_REF_NAME#v}"
)
if [ "$(sort -u <<<"$versions" | wc -l)" -ne 1 ]; then
  echo "Versions differ: $(sort <<<"$versions" | uniq -c | xargs)"
  failed=1
fi
exit $failed
