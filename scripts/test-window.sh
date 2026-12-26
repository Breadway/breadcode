#!/usr/bin/env bash
# Uses the window with real key events, in a hidden Sway with a home folder of
# its own, against a private OpenCode server and a fake model. Nothing of the
# live desktop or of real sessions is touched.
# Usage: scripts/test-window.sh [SCREENSHOT_DIR]
# GUARD=PATH also loads the jev-guard plugin from that folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
if [[ ${1:-} != --isolated ]]; then
export BREADCODE=${BREADCODE:-$here/../target/debug/breadcode}
# Socket paths have a length limit, so keep this short.
run=$(mktemp -d /tmp/bc.XXXX)
mkdir -m700 "$run/r"
pids=()
cleanup() {
    for ((i = ${#pids[@]} - 1; i >= 0; i--)); do
        kill "${pids[i]}" 2>/dev/null || true
    done
    wait 2>/dev/null || true
    rm -rf "$run" 2>/dev/null || { sleep 1; rm -rf "$run"; }
}
trap cleanup EXIT

export RUN=$run SHOTS=${1:-}
export MODEL_PORT=47821 SERVER_PORT=47822
export SIZE=${SIZE:-1920x1200}
export SCRIPT=${SCRIPT:-$here/window.py}
unset WAYLAND_DISPLAY DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE KNEAD_SOCKET
printf 'xwayland disable\noutput HEADLESS-1 resolution %s\ndefault_border none\nfor_window [app_id=".*"] fullscreen enable\n' "$SIZE" >"$run/sway"
XDG_RUNTIME_DIR=$run/r WLR_BACKENDS=headless WLR_RENDERER=gles2 \
    WLR_RENDER_DRM_DEVICE=${GPU:-/dev/dri/renderD128} WLR_LIBINPUT_NO_DEVICES=1 \
    sway -c "$run/sway" >"$run/sway.log" 2>&1 &
pids+=($!)

unshare -Urn -- "$0" --isolated
exit
fi
ip link set lo up
run=$RUN
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait || true' EXIT
export HOME=$run/home XDG_CONFIG_HOME=$run/config XDG_DATA_HOME=$run/data XDG_STATE_HOME=$run/state XDG_CACHE_HOME=$run/cache
cd "$run"

python3 "$here/fake-model.py" "$MODEL_PORT" &
pids+=($!)

mkdir -p "$run/home" "$run/config/opencode" "$run/data" "$run/state" "$run/cache" "$run/work"
mkdir -p "$run/config/breadcode" "$run/bin"
printf '[window]\nsidebar = false\n[appearance]\nfont = "Noto Sans"\n' >"$run/config/breadcode/config.toml"
printf 'one\ntwo\n' >"$run/work/picked.txt"
cat >"$run/bin/breadbin" <<'PYBIN'
#!/usr/bin/env python3
import json, os, sys
json.load(sys.stdin)
print(json.dumps({"uris": ["file://" + os.path.join(os.environ["RUN"], "work", "picked.txt")], "filter": None, "extras": []}))
PYBIN
chmod +x "$run/bin/breadbin"
export BREADBIN="$run/bin/breadbin"
python3 - "$run" <<'PY'
import json, os, sys
from PIL import Image
run = sys.argv[1]
config = {
    "model": "fake/fake-1",
    "providers": {"fake": {"name": "Fake", "package": "@opencode/ai/providers/openai-compatible",
        "settings": {"baseURL": f"http://127.0.0.1:{os.environ['MODEL_PORT']}/v1", "apiKey": "x"},
        "models": {"fake-1": {"name": "Fake One", "capabilities": {"tools": True, "input": ["text", "image"], "output": ["text"]}, "limit": {"context": 100000, "output": 4000}}}}},
    "permissions": [{"action": "shell", "resource": "*", "effect": "ask"}],
}
if os.environ.get("GUARD"):
    import shutil
    os.makedirs(f'{run}/config/opencode/plugins')
    shutil.copytree(os.environ["GUARD"], f"{run}/config/opencode/plugins/jev-guard", ignore=shutil.ignore_patterns('.git'))
json.dump(config, open(f"{run}/config/opencode/opencode.json", "w"))
# A small picture for the model to read.
Image.new('RGB', (64,48), '#71b6e0').save(f'{run}/work/picture.png')
PY
env -i PATH="$PATH" HOME="$run/home" XDG_CONFIG_HOME="$run/config" XDG_DATA_HOME="$run/data" \
    XDG_STATE_HOME="$run/state" XDG_CACHE_HOME="$run/cache" JEV_HOST_ENV=0 \
    OPENCODE_SERVER_PASSWORD=test OPENCODE_PASSWORD=test \
    opencode serve --hostname 127.0.0.1 --port "$SERVER_PORT" >"$run/serve.log" 2>&1 &
pids+=($!)
for _ in $(seq 200); do
    curl -sf -u opencode:test "http://127.0.0.1:$SERVER_PORT/api/info" >/dev/null && break
    sleep 0.1
done
# The server starts listening before its configured providers are ready.
for _ in $(seq 100); do
    curl -sf -u opencode:test "http://127.0.0.1:$SERVER_PORT/api/model?directory=$run/work" | grep -q 'fake-1' && break
    sleep 0.1
done

python3 -u "$SCRIPT"
