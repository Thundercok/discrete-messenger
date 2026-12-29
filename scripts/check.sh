#!/bin/sh
# Runs every test suite and lint in the repository. Exits non-zero on the first failure.
# With arguments, only those parts: connector, tui, launcher, web (CI runs them as jobs).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export CARGO_NET_GIT_FETCH_WITH_CLI=true

step() { printf '\n== %s\n' "$*"; }
PARTS=" ${*:-connector tui launcher web} "
for p in $PARTS; do
  case $p in connector | tui | launcher | web) ;; *) echo "unknown part: $p" >&2; exit 64 ;; esac
done
want() { case $PARTS in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

if want connector; then
step "connector (connectors/messenger, Rust 1.100 via rust-toolchain.toml)"
(cd "$ROOT/connectors/messenger" && cargo fmt --check && cargo test && cargo clippy --all-targets -- -D warnings)
fi

if want tui; then
step "TUI (tui)"
(cd "$ROOT/tui" && cargo fmt --check && cargo test && cargo clippy --all-targets -- -D warnings)
fi

if want launcher; then
step "launcher syntax"
if command -v zsh >/dev/null 2>&1; then
  L="$ROOT/discreet-messenger"
  # Never the real HOME: the launcher moves settings folders. Cargo and rustup keep theirs.
  export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
  unset XDG_CONFIG_HOME XDG_STATE_HOME XDG_DATA_HOME DM_MESSENGER_SESSION AIO_MESSENGER_SESSION \
    DM_CONNECTOR_LOG AIO_CONNECTOR_LOG DM_MODE AIO_MODE
  HOME=$(mktemp -d); export HOME
  zsh -n "$L"
  zsh -n "$ROOT/aio-messenger"
  # --help works on a fresh machine: no setup, no build.
  HOME=$(mktemp -d) zsh "$L" --help | grep -q '^usage:'
  HOME=$(mktemp -d) zsh "$L" --help | grep -q -- " -s \[CHAT\]"
  HOME=$(mktemp -d) zsh "$L" --help | grep -q -- "setup-e2ee"
  # Linked onto PATH, it finds its folder and its hints name the link.
  linkdir=$(mktemp -d); ln -s "$L" "$linkdir/dm"
  (cd / && HOME=$(mktemp -d) PATH="$linkdir:$PATH" dm --help | grep -q '^usage: dm ')
  (cd / && HOME=$(mktemp -d) PATH="$linkdir:$PATH" dm --version | grep -q '^discreet-messenger ')
  HOME=$(mktemp -d) zsh "$L" --version | grep -q '^discreet-messenger '
  # doctor reaches its verdict with no session and an empty log (builds the release connector).
  tmp=$(mktemp -d)
  : >"$tmp/connector.log"
  DM_MESSENGER_SESSION="$tmp/session.json" DM_CONNECTOR_LOG="$tmp/connector.log" \
    zsh "$L" doctor 2>/dev/null | grep -q '^result:    not signed in yet'
  # doctor names the browser login would open.
  mkdir "$tmp/bin" && printf '#!/bin/sh\n' >"$tmp/bin/chromium" && chmod +x "$tmp/bin/chromium"
  PATH="$tmp/bin:$PATH" DM_MESSENGER_SESSION="$tmp/session.json" DM_CONNECTOR_LOG="$tmp/connector.log" \
    zsh "$L" doctor 2>/dev/null | grep -q "^browser:   $tmp/bin/chromium (for login)"
  # A build that fails still ends in a verdict: doctor is what a failed build needs.
  printf '#!/bin/sh\necho "error: fake build failure" >&2\nexit 101\n' >"$tmp/bin/cargo" && chmod +x "$tmp/bin/cargo"
  out=$(PATH="$tmp/bin:$PATH" DM_MESSENGER_SESSION="$tmp/session.json" DM_CONNECTOR_LOG="$tmp/connector.log" \
    zsh "$L" doctor 2>&1) || { echo "doctor failed after a failed build: $out"; exit 1; }
  printf '%s\n' "$out" | grep -q 'fake build failure'
  printf '%s\n' "$out" | grep -q '^result:    the connector did not build from this checkout'
  rm "$tmp/bin/cargo"
  # Once built, starting prints nothing of cargo's (it would sit above the docked TUI).
  out=$(DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" path 2>&1)
  [ "$out" = "$tmp/session.json" ] || { echo "launcher printed: $out"; exit 1; }
  # Same with cargo told to colour its output (CI runners and some shells set this).
  out=$(CARGO_TERM_COLOR=always DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" path 2>&1)
  [ "$out" = "$tmp/session.json" ] || { echo "launcher printed with CARGO_TERM_COLOR=always: $out"; exit 1; }
  # The old AIO_ names still work.
  out=$(AIO_MESSENGER_SESSION="$tmp/s.json" HOME="$tmp" zsh "$L" path 2>&1)
  [ "$out" = "$tmp/s.json" ] || { echo "AIO_MESSENGER_SESSION fallback printed: $out"; exit 1; }
  echo '[]' >"$tmp/session.json"
  # The Matrix setup is gone: its flags and mode say so and exit 64.
  for args in "--matrix" "--stop"; do
    rc=0; err=$(HOME=$(mktemp -d) zsh "$L" $args 2>&1 >/dev/null) || rc=$?
    [ "$rc" = 64 ] || { echo "launcher $args exited $rc, not 64"; exit 1; }
    echo "$err" | grep -q 'the Matrix setup was removed' || { echo "launcher $args said: $err"; exit 1; }
  done
  rc=0; err=$(AIO_MODE=matrix DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" path 2>&1 >/dev/null) || rc=$?
  [ "$rc" = 64 ] || { echo "AIO_MODE=matrix exited $rc, not 64"; exit 1; }
  echo "$err" | grep -q 'the Matrix setup was removed' || { echo "AIO_MODE=matrix said: $err"; exit 1; }
  # --direct is an old habit: accepted and ignored.
  out=$(DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" --direct path 2>&1)
  [ "$out" = "$tmp/session.json" ] || { echo "launcher --direct path printed: $out"; exit 1; }
  # A platform word: messenger works, one still to come says so and exits 64.
  out=$(DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" path messenger 2>&1)
  [ "$out" = "$tmp/session.json" ] || { echo "launcher path messenger printed: $out"; exit 1; }
  for args in "login discord" "doctor discord" "web discord" "--only discord"; do
    rc=0; err=$(DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" $args 2>&1 >/dev/null) || rc=$?
    [ "$rc" = 64 ] || { echo "launcher $args exited $rc, not 64"; exit 1; }
    echo "$err" | grep -q 'discord is not available yet' || { echo "launcher $args said: $err"; exit 1; }
  done
  # The launcher passes one --connector per signed-in platform; the TUI names a wrong one.
  rc=0; err=$(DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" --connector foo=/x 2>&1 >/dev/null) || rc=$?
  [ "$rc" = 2 ] || { echo "--connector foo=/x exited $rc, not 2"; exit 1; }
  echo "$err" | grep -q 'unknown platform foo' || { echo "--connector foo=/x said: $err"; exit 1; }
  # `-- --help` reaches the TUI's own help.
  DM_MESSENGER_SESSION="$tmp/session.json" zsh "$L" -- --help | grep -q -- '--connector'
  rm -rf "$tmp"

  # Upgrading moves ~/.config/aio and ~/.local/state/aio once, keeping the session's mode.
  h=$(mktemp -d)
  mkdir -p "$h/.config/aio/messenger" "$h/.local/state/aio"
  echo '{"old":1}' >"$h/.config/aio/messenger/session.json"
  chmod 600 "$h/.config/aio/messenger/session.json"
  echo '[]' >"$h/.config/aio/pins.json"
  new="$h/.config/discreet-messenger/messenger/session.json"
  out=$(HOME="$h" zsh "$L" path 2>"$h/err")
  [ "$out" = "$new" ] || { echo "after migration path printed: $out"; exit 1; }
  [ -f "$new" ] && [ -f "$h/.config/discreet-messenger/pins.json" ] || { echo "migration lost files"; exit 1; }
  mode=$(stat -c %a "$new" 2>/dev/null || stat -f %Lp "$new")
  [ "$mode" = 600 ] || { echo "migrated session has mode $mode"; exit 1; }
  [ ! -e "$h/.config/aio" ] && [ ! -e "$h/.local/state/aio" ] || { echo "old dirs left behind"; exit 1; }
  grep -q 'moved your settings' "$h/err" || { echo "migration said: $(cat "$h/err")"; exit 1; }
  # Run again: nothing to move, nothing said.
  HOME="$h" zsh "$L" path >/dev/null 2>"$h/err"
  [ ! -s "$h/err" ] || { echo "second run said: $(cat "$h/err")"; exit 1; }
  # Both dirs present: the new one is kept as is and the old one is named.
  mkdir -p "$h/.config/aio/messenger"
  echo '{"stale":1}' >"$h/.config/aio/messenger/session.json"
  HOME="$h" zsh "$L" path >/dev/null 2>"$h/err"
  grep -q '{"old":1}' "$new" || { echo "migration overwrote the new session"; exit 1; }
  grep -q "still holds files.*rm -r $h/.config/aio" "$h/err" || { echo "both dirs said: $(cat "$h/err")"; exit 1; }
  # Both present, the new one without a session: the session moves, nothing is overwritten.
  h2=$(mktemp -d)
  mkdir -p "$h2/.config/aio/messenger" "$h2/.config/discreet-messenger"
  echo '{"old":1}' >"$h2/.config/aio/messenger/session.json"
  echo '["1"]' >"$h2/.config/aio/pins.json"
  echo '["messenger:2"]' >"$h2/.config/discreet-messenger/pins.json"
  out=$(HOME="$h2" zsh "$L" path 2>"$h2/err")
  grep -q '{"old":1}' "$h2/.config/discreet-messenger/messenger/session.json" 2>/dev/null \
    || { echo "session not moved when both dirs exist: $(cat "$h2/err")"; exit 1; }
  grep -q 'messenger:2' "$h2/.config/discreet-messenger/pins.json" || { echo "new pins overwritten"; exit 1; }
  grep -q 'still holds files' "$h2/err" || { echo "leftover pins not named: $(cat "$h2/err")"; exit 1; }
  # A setting that points into the old folder: that folder stays where it is.
  rm -rf "$h2"; h2=$(mktemp -d)
  mkdir -p "$h2/.config/aio/messenger"
  echo '{"old":1}' >"$h2/.config/aio/messenger/session.json"
  out=$(HOME="$h2" AIO_MESSENGER_SESSION="$h2/.config/aio/messenger/session.json" zsh "$L" path 2>"$h2/err")
  [ -f "$h2/.config/aio/messenger/session.json" ] || { echo "moved a folder a setting points into"; exit 1; }
  grep -q 'points into' "$h2/err" || { echo "setting into old dir said: $(cat "$h2/err")"; exit 1; }
  rm -rf "$h2"
  # The previous spelling (discrete-messenger) also migrates once cleanly.
  h3=$(mktemp -d)
  mkdir -p "$h3/.config/discrete-messenger/messenger"
  echo '{"prev":1}' >"$h3/.config/discrete-messenger/messenger/session.json"
  chmod 600 "$h3/.config/discrete-messenger/messenger/session.json"
  out=$(HOME="$h3" zsh "$L" path 2>"$h3/err")
  [ "$out" = "$h3/.config/discreet-messenger/messenger/session.json" ] || { echo "discrete migration printed: $out"; exit 1; }
  [ -f "$h3/.config/discreet-messenger/messenger/session.json" ] && [ ! -e "$h3/.config/discrete-messenger" ] || { echo "discrete migration failed"; exit 1; }
  rm -rf "$h3"
  # The old name still starts it, and says the new one.
  out=$(HOME="$h" zsh "$ROOT/aio-messenger" --direct path 2>"$h/err")
  [ "$out" = "$new" ] || { echo "aio-messenger path printed: $out"; exit 1; }
  grep -q 'is now discreet-messenger' "$h/err" || { echo "shim said: $(cat "$h/err")"; exit 1; }
  rm -rf "$h"
elif [ -n "${CI:-}" ]; then
  echo "zsh not found: CI must check the launcher" >&2
  exit 1
else
  echo "skipped: zsh not found"
fi
fi

if want web; then
step "web (web)"
if command -v node >/dev/null 2>&1; then
  (cd "$ROOT/web" && npm ci && npm run lint && npm test && npm run build)
else
  echo "web: skipped (no node)"
fi
fi

printf '\nall checks passed\n'
