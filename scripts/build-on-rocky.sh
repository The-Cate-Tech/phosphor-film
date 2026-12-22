#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
# Build the RPM and the AppImage on Rocky Linux 10, with every test.
# Run it on Petra (or in a Rocky container) from a clean checkout:
#
#   scripts/build-on-rocky.sh
#
# It asks for sudo once, to install build dependencies. Files land in dist/.
set -euo pipefail
cd "$(dirname "$0")/.."
. /etc/os-release
case " $ID $ID_LIKE " in *" rhel "*|*" fedora "*) ;; *) echo "This is for Rocky, RHEL and Fedora" >&2; exit 1 ;; esac
sudo=sudo; [ "$(id -u)" = 0 ] && sudo=
v="$(grep -m1 ^version Cargo.toml | cut -d\" -f2)"
bash build-aux/make-tarballs.sh
if [ -z "${SKIP_DEPS:-}" ]; then
  $sudo dnf install -y epel-release dnf-plugins-core rpm-build || true
  $sudo dnf config-manager --set-enabled crb || true
  $sudo dnf builddep -y build-aux/rpm/phosphor-film.spec
fi
top="$PWD/dist/rpmbuild"
rpmbuild -ba --define "_topdir $top" --define "_sourcedir $PWD/dist" build-aux/rpm/phosphor-film.spec
cp "$top"/RPMS/x86_64/phosphor-film-"$v"*.rpm "$top"/SRPMS/phosphor-film-"$v"*.rpm dist/
# The AppImage uses the very binary and GES inside that RPM (rpmbuild has
# already tidied its build folder away).
x="$top/unpacked"; rm -rf "$x"; mkdir -p "$x"
rpm2cpio "$top"/RPMS/x86_64/phosphor-film-"$v"-*.rpm | ( cd "$x" && cpio -idm --quiet )
GES_DIR="$x/usr/lib64/phosphor-film" FILM_BIN="$x/usr/bin/phosphor-film" \
  bash build-aux/appimage/build-appimage.sh
( cd dist && sha256sum phosphor-film-"$v"*.rpm Phosphor-Film-"$v"-*.AppImage phosphor-film-"$v"*.tar.gz gst-editing-services-*.tar.xz > SHA256SUMS )
ls -la dist
