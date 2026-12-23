# Images (GHCR)

| Image | Tags | Contents |
|---|---|---|
| `ghcr.io/pixelzx0/genesis-x` | `latest`, `<version>` | Control plane (`gx-server`, panel embedded) + node daemon (`gx-node`) |
| `ghcr.io/pixelzx0/genesis-x-vm` | `server` | Computer image: shell, dev tools, **Firefox on a virtual screen** (Xvfb). bash/files/browser tools. Also starts whole-node computers |
| `ghcr.io/pixelzx0/genesis-x-vm` | `desktop` | `server` + Xfce desktop, VNC, xdotool and the accessibility bus (AT-SPI), which `elements` reads controls from. The computer tool and the panel's Desktop view |
| `ghcr.io/pixelzx0/genesis-x-vm` | `kali`, `kali-desktop` | The same two on Kali Linux (rolling) instead of Debian 12, with `kali-linux-core` and `kali-tools-top10` (nmap, Metasploit, sqlmap, Hydra, John, Wireshark, …) |

Everything is built for `linux/amd64` and `linux/arm64`. A push to `main` makes `.github/workflows/images.yml` publish commit tags only (`sha-<commit>`, `server-sha-<commit>`, `desktop-sha-<commit>`, `kali-sha-<commit>`, …). `latest`, `server`, `desktop`, `kali`, `kali-desktop` and the version tags (`1.2.3`, `server-1.2.3`, `kali-1.2.3`, …) move only when a release is tagged `v*`. The VM images and their QEMU disks are rebuilt only when their inputs change (`images/vm`, the `gx-vm` and `gx-proto` crates, the Cargo manifests apart from the version, the workflow): each build is also tagged `<image>-src-<hash>`, and a run whose hash is published already points its new tags at those images. Run the workflow by hand with `rebuild_vm` to build them anyway, e.g. for a fresh Kali.
**The browser.** gx-vm drives Firefox over WebDriver BiDi, and Firefox keeps its sandbox: in a container, which lacks user namespaces, it still confines its content, network, media and utility processes with seccomp-bpf (`GX_BROWSER_NO_SANDBOX=1` in a computer's environment turns it off). Sites see what a person's browser shows them:

- `navigator.webdriver` is false; what stands in for it, and for the passkey authenticator's methods, prints as native code.
- Firefox keeps its own prefs, not those its remote agent sets for test runs: popups need a click, and Safe Browsing stays on.
- On `server` computers gx-vm gives Firefox a window on its own 1920×1080 Xvfb screen, so it has WebGL (Mesa's software renderer, which Firefox reports as `llvmpipe, or similar`) and a screen larger than its 1280×800 window. Without Xvfb it falls back to headless.
- A few notices that would cover the page for good, as nobody is there to close them, are turned off: the welcome and privacy tabs and the terms-of-use window.
- Chromium, used where Firefox is missing, starts with `--disable-blink-features=AutomationControlled`.

The time zone is the computer's: set `TZ` (for example `Asia/Seoul`) in its environment to match where its IP address is.

Choose Kali under **OS** when creating a computer (agents pass `os: "kali"` to `create_computer`).
Nodes pull the image automatically the first time they create a computer. A control plane with `GX_VERSION` set (the installer sets it) makes new computers from that release's tags (`server-1.2.3`, `desktop-1.2.3`, …), so after an update new computers get the new image. A computer keeps the image it was made from; delete and recreate it to move it to a newer one.

## Building the images yourself

```bash
docker build -f images/vm/Dockerfile --target server  -t ghcr.io/pixelzx0/genesis-x-vm:server  .
docker build -f images/vm/Dockerfile --target desktop -t ghcr.io/pixelzx0/genesis-x-vm:desktop .
# Kali: the same targets on another base
docker build -f images/vm/Dockerfile --target server -t ghcr.io/pixelzx0/genesis-x-vm:kali \
  --build-arg BASE=kalilinux/kali-rolling --build-arg DISTRO=Kali \
  --build-arg EXTRA_PACKAGES="kali-linux-core kali-tools-top10" .
```
A custom image must run `gx-vm` on `0.0.0.0:7070` (the node provides `GX_VM_TOKEN`). The easiest start is `FROM ghcr.io/pixelzx0/genesis-x-vm:server`.
