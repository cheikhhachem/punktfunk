#!/bin/bash
# Run only against a private stock Tessel compositor with two headless outputs.
set -euo pipefail
if [[ $# != 2 || ! -x $1 || ! -x $2 ]]; then
    echo "usage: $0 PF_VDISPLAY_TEST_BINARY PUNKTFUNK_HOST_TEST_BINARY" >&2
    exit 2
fi
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
mkdir -m700 "$root"/{runtime,config}
cat >"$root/run" <<'RUN'
#!/bin/bash
set -euo pipefail
trap 'tessel-wc --exit' EXIT
export XDG_CURRENT_DESKTOP=Tessel:wlroots PUNKTFUNK_COMPOSITOR=wlroots
"$DISPLAY_TEST" --exact wlroots::tessel::tessel_headless_restore --ignored --nocapture | tee "$HOME/display.log"
grep -q '1 passed' "$HOME/display.log"
"$HOST_TEST" --exact native::handshake::tessel_mobile_roles --ignored --nocapture | tee "$HOME/host.log"
grep -q '1 passed' "$HOME/host.log"
touch "$HOME/passed"
RUN
chmod +x "$root/run"
env -i HOME="$root" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$root/runtime" \
    DISPLAY_TEST="$(realpath "$1")" HOST_TEST="$(realpath "$2")" \
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2 WLR_RENDERER=pixman \
    WLR_LIBINPUT_NO_DEVICES=1 timeout 30 dbus-run-session -- \
    tessel-wc -C "$root/config" -s "$root/run"
test -f "$root/passed"
