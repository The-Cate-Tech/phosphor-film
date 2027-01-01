#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run Phosphor Film's release binary and test suites inside clean Rocky 10,
# Fedora, Arch and Debian containers, using each distribution's own
# GTK 4, libadwaita and GStreamer (the same way the AppImage runs).
#
#   cargo build --release && cargo test --release --no-run
#   scripts/test-distros.sh            # all four
#   scripts/test-distros.sh rocky      # one
# Needs docker or podman. Results land in dist/distro-tests/<name>.log
set -uo pipefail
cd "$(dirname "$0")/.."
eng="$(command -v podman || command -v docker)"
out=dist/distro-tests; mkdir -p "$out"
bin=target/release/phosphor-film
# cargo says where the test programs are; the folder has changed between versions of cargo
test_program() {
  cargo test --release --locked --no-run --message-format=json 2>/dev/null | python3 -c '
import json, os, sys
for line in sys.stdin:
    try: m = json.loads(line)
    except ValueError: continue
    if m.get("executable") and m["profile"]["test"] and m["target"]["name"] == sys.argv[1] and sys.argv[2] in m["target"]["kind"]:
        print(os.path.relpath(m["executable"])); break' "$1" "$2"
}
libtest=$(test_program phosphor_film lib)
enginetest=$(test_program engine test)
capturetest=$(test_program capture test)
[ -x "$bin" ] && [ -n "$libtest" ] && [ -n "$enginetest" ] || { echo "build first: cargo build --release && cargo test --release --no-run"; exit 1; }

# Optional proxy CA (for sandboxed build machines); harmless elsewhere.
ca_args=(); proxy_env=()
if [ -n "${CA_BUNDLE:-}" ]; then ca_args=(-v "$CA_BUNDLE:/ca.crt:ro"); fi
for v in HTTPS_PROXY https_proxy; do [ -n "${!v:-}" ] && proxy_env+=(-e "$v=${!v}"); done

common='
set -e
if [ -f /ca.crt ]; then
  cp /ca.crt /etc/pki/ca-trust/source/anchors/ 2>/dev/null && update-ca-trust 2>/dev/null || true
  cp /ca.crt /usr/local/share/ca-certificates/proxy.crt 2>/dev/null && update-ca-certificates >/dev/null 2>&1 || true
  cp /ca.crt /etc/ca-certificates/trust-source/anchors/ 2>/dev/null && trust extract-compat 2>/dev/null || true
fi
'
run_tests='
set +e
export XDG_RUNTIME_DIR=/tmp/xdg HOME=/tmp/home; mkdir -p -m 700 $XDG_RUNTIME_DIR $HOME
echo "== $(. /etc/os-release; echo $PRETTY_NAME)"
echo "== GStreamer $(gst-launch-1.0 --version | sed -n 2p)"
/w/phosphor-film --version
/w/phosphor-film --selftest
echo "== gst-inspect avdec_h264: $(gst-inspect-1.0 avdec_h264 2>&1 | grep -m1 -E "Long-name|No such|not found|blacklist" )"
gst-inspect-1.0 -b 2>/dev/null | head -5
/w/phosphor-film --check-codecs | head -40
/w/libtest --test-threads=1 -q 2>&1 | tail -3
/w/enginetest --test-threads=1 2>&1 | grep -E "^test |test result|SKIPPED|panicked" -A1
/w/capturetest --test-threads=1 2>&1 | grep -E "^test |test result|SKIPPED|panicked" -A1
echo "== GUI smoke test (Xvfb): window must stay up 8 s"
if command -v Xvfb >/dev/null; then
  Xvfb :77 -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 2; export DISPLAY=:77
else
  # EL10 has no Xorg server: use a headless Wayland compositor instead.
  weston --backend=headless --socket=wl-test --width=1600 --height=1000 >/tmp/weston.log 2>&1 & sleep 3
  export WAYLAND_DISPLAY=wl-test GDK_BACKEND=wayland
fi
GSK_RENDERER=cairo timeout 8 /w/phosphor-film >/tmp/gui.log 2>&1; rc=$?
if [ $rc -eq 124 ]; then echo "GUI: OK (still running after 8 s)"; else echo "GUI: FAILED rc=$rc"; tail -20 /tmp/gui.log; fi
'

declare -A image setup
image[rocky]=rockylinux/rockylinux:10
setup[rocky]='set +e; dnf -y -q install epel-release dnf-plugins-core >/dev/null; dnf config-manager --set-enabled crb;
dnf -y -q --setopt=strict=0 install gtk4 libadwaita gstreamer1 gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free \
  weston mesa-dri-drivers which findutils >/dev/null
# Patented-format codecs the way docs/CODECS.md tells users to add them:
dnf -y install https://mirrors.rpmfusion.org/free/el/rpmfusion-free-release-10.noarch.rpm >/tmp/rpmfusion.log 2>&1 || tail -3 /tmp/rpmfusion.log
dnf -y install --allowerasing ffmpeg-libs >/tmp/codecs.log 2>&1
dnf -y install gstreamer1-plugin-libav gstreamer1-plugins-ugly >>/tmp/codecs.log 2>&1 && echo "Codecs: RPM Fusion ffmpeg-libs + EPEL libav + ugly installed"
dnf -y install gstreamer1-plugins-bad-freeworld >>/tmp/codecs.log 2>&1 && echo "Codecs: bad-freeworld installed" || echo "Codecs: bad-freeworld FAILED to install"
GES_TEST=1 bash /w/build-ges.sh >/tmp/ges.log 2>&1 && echo "GES built from source: OK" || { echo "GES build FAILED"; tail -30 /tmp/ges.log; }'
image[fedora]=fedora:43
setup[fedora]='dnf -y -q install --skip-unavailable gtk4 libadwaita gstreamer1 gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free \
  gst-editing-services libglvnd-gles xorg-x11-server-Xvfb mesa-dri-drivers which findutils >/dev/null
# Codecs the way docs/CODECS.md says (Fedora ships a non-working openh264 stub in containers):
dnf -y install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm >/tmp/codecs.log 2>&1
dnf -y swap ffmpeg-free ffmpeg --allowerasing >>/tmp/codecs.log 2>&1
dnf -y install gstreamer1-plugin-libav gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly >>/tmp/codecs.log 2>&1 && echo "Codecs: RPM Fusion installed" || { echo "Codecs: RPM Fusion FAILED"; tail -3 /tmp/codecs.log; }'
image[arch]=archlinux:latest
setup[arch]='pacman -Syu --noconfirm --needed gtk4 libadwaita gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-plugins-ugly gst-libav gst-editing-services xorg-server-xvfb mesa which >/dev/null'
image[debian]=debian:trixie
setup[debian]='apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq libgtk-4-1 libadwaita-1-0 gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-gl gstreamer1.0-libav gstreamer1.0-plugins-ugly gstreamer1.0-tools libges-1.0-0 gstreamer1.0-nice xvfb libgl1-mesa-dri >/dev/null'

targets=("$@"); [ ${#targets[@]} -eq 0 ] && targets=(rocky fedora arch debian)
for t in "${targets[@]}"; do
  echo "### $t"
  "$eng" run --rm --network host "${ca_args[@]}" "${proxy_env[@]}" \
    -v "$PWD/$bin:/w/phosphor-film:ro" -v "$PWD/$libtest:/w/libtest:ro" -v "$PWD/$enginetest:/w/enginetest:ro" -v "$PWD/$capturetest:/w/capturetest:ro" \
    -v "$PWD/scripts/build-ges.sh:/w/build-ges.sh:ro" \
    "${image[$t]}" bash -c "$common ${setup[$t]}; $run_tests" > "$out/$t.log" 2>&1
  grep -E "^Codecs|^==|Blacklisted|libav|result|SKIPPED|GUI:|GES|FAILED|works|not available|^test " "$out/$t.log"
done
