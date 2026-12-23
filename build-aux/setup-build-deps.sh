#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
# Installs what building the RPM needs on Rocky, AlmaLinux, RHEL or Fedora.
# Does nothing when it's all there. dnf asks before it installs.
set -euo pipefail
cd "$(dirname "$0")/.."
spec=build-aux/rpm/phosphor-film.spec
command -v dnf >/dev/null || { echo "Not a dnf system: see docs/BUILDING.md"; exit 0; }
sudo=sudo; [ "$(id -u)" != 0 ] || sudo=
missing() {
  command -v rpmspec >/dev/null || { echo rpm-build; return; }
  rpmspec -q --buildrequires "$spec" | while read -r r; do
    # Names only: rpm -q can't compare versions. rpmbuild checks those.
    rpm -q --whatprovides "${r%% *}" >/dev/null 2>&1 || echo "$r"
  done
}
m="$(missing)"
[ -n "$m" ] || { echo "Everything needed to build is installed."; exit 0; }
echo "Still needed:"; echo "$m" | sed 's/^/  /'
$sudo dnf install dnf-plugins-core rpm-build
# A few -devel packages are in the CRB repository, which is off by default.
. /etc/os-release
case "$ID" in
  fedora) ;;
  rhel) $sudo subscription-manager repos --enable "codeready-builder-for-rhel-${VERSION_ID%%.*}-$(arch)-rpms" ;;
  *) $sudo dnf config-manager --set-enabled crb ;;
esac
$sudo dnf builddep "$spec"
