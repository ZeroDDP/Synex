#!/usr/bin/env bash
# Run inside xvfb-run and a private D-Bus session.
set -euo pipefail

app="$(realpath "${1:?path to packaged Synex required}")"
data="$(mktemp -d)"
export XDG_DATA_HOME="$data/data"
export XDG_CACHE_HOME="$data/cache"
export XDG_CONFIG_HOME="$data/config"
export XDG_RUNTIME_DIR="$data/runtime"
export BROWSER=false
export PORT=18767
export KEYSTORE_MASTER_KEY=Zm9yLXNtb2tlLXRlc3Qtb25seS0wMTIzNDU2Nzg5YWI=
mkdir -m 700 "$XDG_RUNTIME_DIR"

app_pid=
openbox >"$data/openbox.log" 2>&1 &
wm_pid=$!
cleanup() {
  local status=$?
  if [ "$status" -ne 0 ]; then cat "$data/app.log" "$data/openbox.log" || true; fi
  if [ -n "$app_pid" ]; then
    kill "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
  fi
  kill "$wm_pid" 2>/dev/null || true
  wait "$wm_pid" 2>/dev/null || true
  rm -rf -- "$data"
}
trap cleanup EXIT

"$app" >"$data/app.log" 2>&1 &
app_pid=$!
for ((i=0; i<60; i++)); do
  kill -0 "$app_pid"
  window="$(xdotool search --onlyvisible --pid "$app_pid" --name '^Synex ' 2>/dev/null | head -n 1 || true)"
  if [ -n "$window" ] && grep -Fq '"WebSocket /ws" [accepted]' "$data/app.log"; then
    break
  fi
  sleep 1
done
if [ -z "$window" ] || ! grep -Fq '"WebSocket /ws" [accepted]' "$data/app.log"; then
  echo "The packaged Synex window did not load the UI" >&2
  exit 1
fi

xdotool windowactivate --sync "$window" key alt+F4
for ((i=0; i<25; i++)); do
  if ! kill -0 "$app_pid" 2>/dev/null; then
    wait "$app_pid"
    app_pid=
    grep -Fq 'Rust worker manager stopped' "$data/app.log"
    echo "Linux desktop: native window, UI WebSocket and clean shutdown"
    exit 0
  fi
  sleep 1
done
echo "Synex did not exit after closing its window" >&2
exit 1
