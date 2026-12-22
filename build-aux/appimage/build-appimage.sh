#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build Phosphor-Film-<version>-x86_64.AppImage.
#
# What's inside, and why (docs/DECISIONS.md D14):
#   * the phosphor-film binary, icon, desktop file
#   * GStreamer Editing Services (libges + its nle/ges plugins), used only
#     when the host has no GES of its own (Rocky/RHEL 10)
# What's NOT inside: GTK, libadwaita and GStreamer itself, and above all no
# codecs. Those come from the host, so H.264/HEVC/ProRes support is whatever
# the user chose to install (docs/CODECS.md), and the NVIDIA driver's GL and
# NVDEC/NVENC libraries are always the host's own, matching versions.
#
# Run from the repo root on the oldest distro you support: Rocky 10 (glibc
# 2.39), through scripts/build-on-rocky.sh, so it also runs on Fedora 42+,
# Debian 13 and Arch. Needs: cargo, libges-1.0 (dev package) and curl.
set -euo pipefail
cd "$(dirname "$0")/../.."
ver=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
id=io.github.the_cate_tech.PhosphorFilm
work=build-aux/appimage/work
app=$work/AppDir
out="dist/Phosphor-Film-$ver-x86_64.AppImage"
rm -rf "$app" && mkdir -p "$app/usr/bin" "$app/usr/lib/phosphor-film/ges/gstreamer-1.0" dist

# scripts/build-on-rocky.sh passes the binary and GES that the RPM build has
# just tested; on its own this script builds and uses the system's.
if [ -z "${FILM_BIN:-}" ]; then
  cargo build --release --locked
  FILM_BIN=target/release/phosphor-film
fi
install -m755 "$FILM_BIN" "$app/usr/bin/phosphor-film"

# GES (only used when the host has none).
if [ -n "${GES_DIR:-}" ]; then
  libges="$GES_DIR/libges-1.0.so.0"
  plugdir="$GES_DIR/gstreamer-1.0"
  gesver=$(awk '/^%global ges_version/{print $3}' build-aux/rpm/phosphor-film.spec)
else
  libges=$(ldconfig -p | awk '/libges-1.0.so.0 /{print $NF; exit}')
  plugdir=$(pkg-config --variable=pluginsdir gstreamer-1.0)
  gesver=$(pkg-config --modversion gst-editing-services-1.0)
fi
cp -L "$libges" "$app/usr/lib/phosphor-film/ges/"
cp -L "$plugdir/libgstnle.so" "$plugdir/libgstges.so" "$app/usr/lib/phosphor-film/ges/gstreamer-1.0/"
echo "GES $gesver (LGPL-2.1-or-later) from https://gstreamer.freedesktop.org/src/gst-editing-services/" \
  > "$app/usr/lib/phosphor-film/ges/SOURCE.txt"

install -Dm644 data/$id.desktop "$app/usr/share/applications/$id.desktop"
install -Dm644 data/$id.metainfo.xml "$app/usr/share/metainfo/$id.appdata.xml"
for z in 16 32 48 64 128 256 512; do
  install -Dm644 data/icons/hicolor/${z}x${z}/apps/$id.png "$app/usr/share/icons/hicolor/${z}x${z}/apps/$id.png"
done
install -Dm644 data/icons/hicolor/scalable/apps/$id.svg "$app/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -Dm644 LICENSE THIRD-PARTY.md TRADEMARKS.md -t "$app/usr/share/licenses/phosphor-film/"
cp data/$id.desktop "$app/$id.desktop"
cp data/icons/hicolor/256x256/apps/$id.png "$app/$id.png"
cp data/icons/hicolor/256x256/apps/$id.png "$app/.DirIcon"

cat > "$app/AppRun" <<'RUN'
#!/bin/sh
# Phosphor Film AppImage launcher: host GTK and GStreamer; our GES only if
# the host lacks one.
here="$(dirname "$(readlink -f "$0")")"
if ! ldconfig -p 2>/dev/null | grep -q 'libges-1.0.so.0 ' \
   && [ ! -e /usr/local/lib64/libges-1.0.so.0 ] && [ ! -e /usr/local/lib/libges-1.0.so.0 ]; then
  export LD_LIBRARY_PATH="$here/usr/lib/phosphor-film/ges${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export GST_PLUGIN_PATH="$here/usr/lib/phosphor-film/ges/gstreamer-1.0${GST_PLUGIN_PATH:+:$GST_PLUGIN_PATH}"
fi
missing=""
for l in libgtk-4.so.1 libadwaita-1.so.0 libgstreamer-1.0.so.0 libgstgl-1.0.so.0; do
  ldconfig -p 2>/dev/null | grep -q "$l" || missing="$missing $l"
done
if [ -n "$missing" ]; then
  echo "Phosphor Film needs these system libraries:$missing" >&2
  echo "See https://github.com/The-Cate-Tech/phosphor-film/blob/main/docs/BUILDING.md#run-the-appimage" >&2
fi
exec "$here/usr/bin/phosphor-film" "$@"
RUN
chmod +x "$app/AppRun"

tool=$work/appimagetool-x86_64.AppImage
if [ ! -x "$tool" ]; then
  curl -fL --retry 3 -o "$tool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
  chmod +x "$tool"
fi
ARCH=x86_64 "$tool" --appimage-extract-and-run --no-appstream "$app" "$out"
sha256sum "$out" | tee "$out.sha256"
