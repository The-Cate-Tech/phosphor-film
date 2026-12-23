# SPDX-License-Identifier: GPL-3.0-or-later
# What phosphor-release calls. By hand: docs/BUILDING.md.
.PHONY: build test check tarballs appimage rpm

build:
	bash build-aux/ges.sh run cargo build --release --locked

test:
	bash build-aux/ges.sh run cargo test --release --locked -- --test-threads=2

tarballs:
	bash build-aux/make-tarballs.sh

appimage:
	bash build-aux/ges.sh run bash build-aux/appimage/build-appimage.sh

rpm:
	bash scripts/build-on-rocky.sh

check: test
