#!/usr/bin/env bash
# Rules a compiler can't check. Each work package adds the words it has removed.
set -uo pipefail
cd "$(dirname "$0")/.."
failed=0

# forbid <reason> <pattern> <git pathspec>...
forbid() {
  local reason=$1 pattern=$2
  shift 2
  # -a: also inside binary files.
  git grep -naE --untracked "$pattern" -- "$@" | cut -c1-200 | LC_ALL=C tr -cd '[:print:]\n'
  case ${PIPESTATUS[0]} in
    0) echo "^ $reason" && failed=1 ;;
    1) ;;
    *) echo "search failed: $reason" && failed=1 ;;
  esac
}
# shortcut: text inside compressed PDF and XLSX files isn't seen; read those before adding them.
forbid "personal folder or e-mail address in test data" \
  '/Users/|/home/|[[:alnum:]._%+-]+@[[:alnum:]-]+\.[[:alpha:]]{2,}' testdata
forbid "third-party action not pinned to a commit" \
  'uses: +(docker:|[^./ ][^@ ]*( |$)|[^./ ][^@ ]*@([^0-9a-f]|[0-9a-f]{0,39}([^0-9a-f]|$)))' .github/workflows

# 1c: the assistant comes back in phase 3, with new code and new permissions.
forbid "the window may not show foreign HTML or call plugins directly" '\{@html|plugin:' \
  crates/zanto-desktop/src
forbid "use Confirm.svelte: a browser pop-up blocks the window" '(^|[^.[:alnum:]_])(window\.)?(alert|prompt)\(|window\.confirm\(' \
  crates/zanto-desktop/src
# The exact text: any change here is a decision, so it needs a change in both places.
tauri=crates/zanto-desktop/src-tauri
grep -qF "\"csp\": \"default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: blob:; connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'; object-src 'none'\"" $tauri/tauri.conf.json &&
  [ "$(ls $tauri/capabilities)" = default.json ] &&
  grep -qF '"permissions": ["core:event:allow-listen", "core:event:allow-unlisten"]' $tauri/capabilities/default.json || {
  echo "The content policy or the window's permissions changed"
  failed=1
}
forbid "the window can't allow a path by its name" 'add_allowed' \
  crates/zanto-desktop/src-tauri/src
# 2b: the assistant is back, and everything it opens goes through the guard. The import by the
# user stays without it: it opens only files the user picked.
forbid "the statement import opens only files the user picked" 'PermissionGuard' \
  crates/zanto-desktop/src-tauri/src/ipc/finance.rs crates/zanto-desktop/src-tauri/src/apps \
  ':!crates/zanto-desktop/src-tauri/src/apps/finance/assistant.rs'

# 2a: replaced by one table of tools, `Provider` with a fixed list, and `chat/`.
forbid "this was removed; see chat/, models/ and tools/ in zanto-core" \
  'provider_of|set_project_config_base|ContextPolicy|AppDispatcher|ServerHandler|classify_op|rmcp|192\.168\.1\.66' \
  crates/zanto-core crates/zanto-cli crates/zanto-desktop/src-tauri

# The server of the e2e test lets any program on the computer drive the app.
forbid "the e2e test server must not be built by a workflow or a normal build" \
  'e2e|all-features|TAURI_WEBDRIVER' .github/workflows $tauri/tauri.conf.json crates/zanto-desktop/package.json
# Also through another default feature or another crate.
normal=$(cargo tree --locked -p zanto-desktop -e normal --target all --prefix none) || {
  echo "cargo tree failed: the e2e test server can't be checked"
  failed=1
}
grep -q 'wdio' <<<"$normal" && {
  echo "The e2e test server is part of a normal build (the e2e feature must stay off by default)"
  failed=1
}

scripts/make-testdata.py --check || failed=1

# One version everywhere, and equal to the tag when there is one.
versions=$(
  sed -n 's/^version = "\(.*\)"/\1/p' crates/zanto-{core,cli}/Cargo.toml crates/zanto-desktop/src-tauri/Cargo.toml
  sed -n 's/^ *"version": "\(.*\)",/\1/p' crates/zanto-desktop/package.json crates/zanto-desktop/src-tauri/tauri.conf.json
  [ "${GITHUB_REF_TYPE:-}" = tag ] && echo "${GITHUB_REF_NAME#v}"
)
expected=5
[ "${GITHUB_REF_TYPE:-}" = tag ] && expected=6
if [ "$(sort -u <<<"$versions" | wc -l)" -ne 1 ] || [ "$(wc -l <<<"$versions")" -ne $expected ]; then
  echo "Versions differ, or one of $expected wasn't found: $(sort <<<"$versions" | uniq -c | xargs)"
  failed=1
fi
grep -q 'ZANTO_RELEASE: "1"' .github/workflows/release.yml || {
  echo "release.yml must build with ZANTO_RELEASE, or users would see an empty app"
  failed=1
}
exit $failed
