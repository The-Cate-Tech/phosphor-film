#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
# GStreamer Editing Services (GES) for building Film where the distribution
# has no package of it: Rocky and RHEL 10. Nothing is installed; it stays in
# this checkout. The RPM builds its own copy from the same file.
#
#   build-aux/ges.sh fetch   download it into dist/ and check it
#   build-aux/ges.sh build   build it into dist/ges, once
#   build-aux/ges.sh run CMD run a command that needs GES to build or to start
set -euo pipefail
cd "$(dirname "$0")/.."
v="$(awk '/^%global ges_version/{print $3}' build-aux/rpm/phosphor-film.spec)"
# From https://gstreamer.freedesktop.org/src/gst-editing-services/. Written
# down here so a changed download is noticed. Update it with ges_version.
sum=09e25ab813921a98ee18500ff39440b87ee651d1c08962052b87a1c7e2d0b217
t="gst-editing-services-$v.tar.xz"
stage="$PWD/dist/ges"

fetch() {
  mkdir -p dist
  [ -f "dist/$t" ] || curl -fL --retry 3 -o "dist/$t.part" "https://gstreamer.freedesktop.org/src/gst-editing-services/$t"
  [ ! -f "dist/$t.part" ] || mv "dist/$t.part" "dist/$t"
  ( cd dist && echo "$sum  $t" | sha256sum -c - ) || { rm -f "dist/$t"; echo "GES download refused: wrong checksum" >&2; exit 1; }
}

build() {
  # A distribution with its own GES (Fedora, Debian, Arch) uses that.
  if pkg-config --exists gst-editing-services-1.0; then return; fi
  [ ! -f "$stage/ok-$v" ] || return 0
  fetch
  rm -rf "$stage" dist/ges-build && mkdir -p dist/ges-build
  tar xf "dist/$t" -C dist/ges-build --strip-components=1
  ( cd dist/ges-build
    meson setup build --prefix="$stage" --libdir="$stage" --buildtype=release \
      -Dtests=disabled -Dexamples=disabled -Dpython=disabled -Dvalidate=disabled \
      -Dintrospection=disabled -Ddoc=disabled -Dtools=disabled -Dbash-completion=disabled
    ninja -C build install )
  rm -rf dist/ges-build
  touch "$stage/ok-$v"
}

case "${1:-}" in
  fetch) fetch ;;
  build) build ;;
  run)
    shift
    build
    if [ -f "$stage/ok-$v" ]; then
      export PKG_CONFIG_PATH="$stage/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
      export LD_LIBRARY_PATH="$stage${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
      export GST_PLUGIN_PATH="$stage/gstreamer-1.0${GST_PLUGIN_PATH:+:$GST_PLUGIN_PATH}"
      export GES_DIR="$stage"
    fi
    exec "$@" ;;
  *) sed -n '4,11p' "$0"; exit 1 ;;
esac
