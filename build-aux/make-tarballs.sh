#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
# Builds, into dist/, what the RPM needs (and anyone building offline):
#   phosphor-film-<v>-src-vendored.tar.gz   the source with every crate inside
#   gst-editing-services-<v>.tar.xz         GES, checked against its published SHA-256
#   phosphor-film-<v>.tar.gz                the plain source
set -euo pipefail
cd "$(dirname "$0")/.."
v="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
ges="$(awk '/^%global ges_version/{print $3}' build-aux/rpm/phosphor-film.spec)"
mkdir -p dist
git archive --format=tar.gz --prefix="phosphor-film-$v/" -o "dist/phosphor-film-$v.tar.gz" HEAD
s="dist/phosphor-film-$v-src"
rm -rf "$s"
git archive --format=tar --prefix="phosphor-film-$v-src/" HEAD | tar -x -C dist
( cd "$s" && mkdir -p .cargo && cargo vendor --locked vendor > .cargo/config.toml )
tar -C dist -czf "dist/phosphor-film-$v-src-vendored.tar.gz" "phosphor-film-$v-src"
rm -rf "$s"
t="gst-editing-services-$ges.tar.xz"
u="https://gstreamer.freedesktop.org/src/gst-editing-services/$t"
[ -f "dist/$t" ] || curl -fL --retry 3 -o "dist/$t" "$u"
( cd dist && curl -fsL --retry 3 "$u.sha256sum" | sha256sum -c - )
echo "Ready in dist/"
