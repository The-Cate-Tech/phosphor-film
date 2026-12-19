#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build GStreamer Editing Services (GES) for distributions that don't
# package it. Rocky Linux / RHEL 10 and their EPEL don't ship GES; Fedora,
# Debian, Ubuntu and Arch do (use their package instead).
#
# It builds the GES release that matches your system's GStreamer version
# exactly, from the official gstreamer.freedesktop.org tarball (checked
# against its published SHA-256), and installs it under /usr/local.
# Nothing in /usr is touched. Undo with: sudo ninja -C <builddir> uninstall
#
#   scripts/build-ges.sh            # build and install (asks for sudo once)
#   PREFIX=$HOME/.local scripts/build-ges.sh   # no sudo, per-user
set -euo pipefail

prefix="${PREFIX:-/usr/local}"
SUDO=sudo
[ "$(id -u)" = 0 ] && SUDO=
need_sudo=$SUDO
[ -w "$prefix" ] && need_sudo=

if ! command -v pkg-config >/dev/null || ! pkg-config --exists gstreamer-1.0 gstreamer-pbutils-1.0; then
  echo "Installing build dependencies…"
  if command -v dnf >/dev/null; then
    $SUDO dnf install -y dnf-plugins-core
    $SUDO dnf config-manager --set-enabled crb 2>/dev/null || true
    $SUDO dnf install -y gstreamer1-devel gstreamer1-plugins-base-devel glib2-devel \
      meson ninja-build gcc flex bison pkgconf-pkg-config xz curl
  elif command -v apt-get >/dev/null; then
    $SUDO apt-get install -y libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev meson ninja-build gcc flex bison pkg-config curl xz-utils
  fi
fi

ver="$(pkg-config --modversion gstreamer-1.0)"
case "$ver" in 1.2[4-9]*|1.[3-9]*) ;; *) echo "GStreamer $ver is too old; Phosphor Film needs 1.24 or newer." >&2; exit 1 ;; esac
name="gst-editing-services-$ver"
url="https://gstreamer.freedesktop.org/src/gst-editing-services/$name.tar.xz"
work="${TMPDIR:-/tmp}/phosphor-film-ges"
mkdir -p "$work" && cd "$work"

echo "GStreamer $ver found: building $name into $prefix"
[ -f "$name.tar.xz" ] || curl -fL --retry 3 -o "$name.tar.xz" "$url"
curl -fsL --retry 3 -o "$name.tar.xz.sha256sum" "$url.sha256sum"
sha256sum -c "$name.tar.xz.sha256sum"
rm -rf "$name" && tar xf "$name.tar.xz"
cd "$name"

libdir=lib
[ -d /usr/lib64 ] && libdir=lib64
meson setup build --prefix="$prefix" --libdir="$libdir" --buildtype=release \
  -Dtests=disabled -Dexamples=disabled -Dpython=disabled -Dvalidate=disabled \
  -Dintrospection=disabled -Ddoc=disabled -Dtools=enabled -Dbash-completion=disabled
ninja -C build
$need_sudo ninja -C build install

# Let the system find libges and its two GStreamer plugins (nle, ges).
if [ "$prefix" = /usr/local ] && [ -d /etc/ld.so.conf.d ]; then
  echo "$prefix/$libdir" | $need_sudo tee /etc/ld.so.conf.d/phosphor-film-ges.conf >/dev/null
  $need_sudo ldconfig
fi
echo
echo "Done. GES $ver is in $prefix/$libdir."
echo "Phosphor Film looks for its plugins in $prefix/$libdir/gstreamer-1.0 automatically."
[ "$prefix" != /usr/local ] && echo "Per-user install: run Film with LD_LIBRARY_PATH=$prefix/$libdir"
exit 0
