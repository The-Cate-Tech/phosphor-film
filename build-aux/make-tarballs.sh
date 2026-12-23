#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
# Builds, into dist/, what the RPM needs (and anyone building offline):
#   phosphor-film-<v>-src-vendored.tar.gz   the source with every crate inside
#   gst-editing-services-<v>.tar.xz         GES, checked against its known SHA-256
#   phosphor-film-<v>.tar.gz                the plain source
set -euo pipefail
cd "$(dirname "$0")/.."
v="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
mkdir -p dist
git archive --format=tar.gz --prefix="phosphor-film-$v/" -o "dist/phosphor-film-$v.tar.gz" HEAD
s="dist/phosphor-film-$v-src"
rm -rf "$s"
git archive --format=tar --prefix="phosphor-film-$v-src/" HEAD | tar -x -C dist
( cd "$s" && mkdir -p .cargo && cargo vendor --locked vendor > .cargo/config.toml )
tar -C dist -czf "dist/phosphor-film-$v-src-vendored.tar.gz" "phosphor-film-$v-src"
rm -rf "$s"
bash build-aux/ges.sh fetch
echo "Ready in dist/"
