#!/bin/bash
# Test the actual IPC module against both parts of a private Tessel desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -m700 "$root"/{runtime,config}
cp crates/host/pf-vdisplay/src/vdisplay/linux/tessel_layout.rs "$root/"
cat >"$root/check.rs" <<'RS'
mod tessel_layout;
fn main() {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let stream = std::env::args().nth(1);
    assert!(tessel_layout::change(std::path::Path::new(&dir), "HEADLESS-1", stream.as_deref()).unwrap());
}
RS
rustc --edition 2024 "$root/check.rs" -o "$root/check"
rustc --edition 2024 --test "$root/check.rs" -o "$root/tests"
"$root/tests"
cat >"$root/run" <<'RUN'
#!/bin/bash
set -euo pipefail
tessel-displays --daemon &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || true; tessel-wc --exit' EXIT
for _ in {1..50}; do
    [[ -S $XDG_RUNTIME_DIR/tessel-displays.sock ]] && break
    sleep 0.1
done
assert_layout() {
    sleep 0.5
    wlr-randr --json | python3 -c '
import json, sys
heads = {h["name"]: h["enabled"] for h in json.load(sys.stdin)}
print(heads)
assert heads == {"HEADLESS-1": sys.argv[1] == "on", "HEADLESS-2": True}
' "$1"
}
assert_layout on
"$HOME/check" HEADLESS-2
assert_layout off
"$HOME/check"
assert_layout on
"$HOME/check" HEADLESS-3
assert_layout on
"$HOME/check"
assert_layout on
touch "$HOME/passed"
RUN
chmod +x "$root/run"
env -i HOME="$root" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$root/runtime" \
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2 WLR_RENDERER=pixman \
    WLR_LIBINPUT_NO_DEVICES=1 timeout 30 dbus-run-session -- \
    tessel-wc -C "$root/config" -s "$root/run"
test -f "$root/passed"
