# Tessel host support

This branch targets the Linux host in Punktfunk 0.49.0. It detects
`tessel-wc` and uses wlr-output-management for listing, layout, modes,
scaling and exclusive display restoration. No Sway process or IPC is needed.

* **Main** mirrors the enabled physical monitor at the origin, or the first
  enabled physical monitor in layout order. The phone sees the local desktop.
  This differs from the generic Android description of Main.
* **Second** extends the desktop with a client-sized output. Auto defaults to
  this mode on Tessel.
* **Only** temporarily turns off the other monitors for the virtual session.
  The existing monitor exclusions and first-session policy still apply.
* A named monitor mirrors that connector directly.

## Build

From the repository root, with the Linux host build dependencies installed, run

```sh
cargo build --release --locked -p punktfunk-host -p punktfunk-encode-worker \
  --features punktfunk-host/nvenc,punktfunk-host/vulkan-encode
```

Run the two binaries from the same directory. Use the host binary with
`list-monitors` to check the session, then `serve` to host.

## Virtual outputs

Stock Tessel exposes create, remove and focus as compositor actions. The
optional `PUNKTFUNK_TESSEL_ACTION` environment variable names an absolute
executable path. It receives a slot (1–4) and one of `add`, `remove`,
`focus`. Physical mirroring needs no helper. The host checks that the
expected output appears or disappears before proceeding.

The sample runner uses python-evdev, existing /dev/uinput access and existing
Tessel shortcuts. It never edits desktop configuration. Reserve these keys
only if they are free. For slots 1–4 the base keys are F19, XF86Launch5
(F14), Super+F19 and Super+XF86Launch5. Add Ctrl for VirtualOutputAdd,
Alt for VirtualOutputRemove, or Ctrl+Alt for FocusOutput. The output name
is HEADLESS-PF-1 through HEADLESS-PF-4. A locked desktop, remapped keys or
held modifiers can prevent the actions. Avoid unrelated bindings on these
combinations. These outputs share the local login and its input devices.

The ignored tests `tessel_headless_restore` and `tessel_mobile_roles` require
an isolated two-head headless Tessel compositor and an empty host policy.

Build the tests with `cargo test --release --locked -p pf-vdisplay -p punktfunk-host --features punktfunk-host/nvenc,punktfunk-host/vulkan-encode --no-run`.
Pass the two executable paths printed by Cargo to
`packaging/tessel/test-headless.sh`, display library first and host second.
The script starts the installed compositor with a private home, runtime
directory and D-Bus session. It does not send keyboard shortcuts.

## Exclusive mode with tessel-displays

The desktop layout daemon restores outputs after a direct Wayland disable.
For **Only**, the host asks the daemon to disable each affected connector
while its stream output is plugged in. The rule lives in memory. The host
deletes its own rule during restoration and never requests a configuration
file write. Without the daemon it uses wlr-output-management directly.

Run `packaging/tessel/test-layout.sh` to check the rule against a private
compositor and display daemon. It requires rustc, tessel-wc, tessel-displays,
dbus-run-session, wlr-randr and Python 3.
