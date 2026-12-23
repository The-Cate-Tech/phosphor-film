# Building, packaging, releasing

## Dependencies

| Distro | Command |
|---|---|
| Rocky / RHEL 10 | `sudo dnf install -y epel-release && sudo dnf config-manager --set-enabled crb && sudo dnf install -y gtk4-devel libadwaita-devel gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-bad-free-devel gcc pkgconf meson flex bison`, or just `build-aux/setup-build-deps.sh`. EL10 has no GES package: use `make`, which builds it inside the checkout |
| Fedora | `sudo dnf install -y gtk4-devel libadwaita-devel gstreamer1-devel gstreamer1-plugins-base-devel gstreamer1-plugins-bad-free-devel gstreamer1-editing-services-devel gcc` |
| Debian 13 / Ubuntu 24.04 | `sudo apt install libgtk-4-dev libadwaita-1-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev libges-1.0-dev gstreamer1.0-gl build-essential pkg-config` |
| Arch | `sudo pacman -S --needed gtk4 libadwaita gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-editing-services base-devel` |

Plus Rust (rustup, stable ≥ 1.92). Codecs for camera files: docs/CODECS.md.

## Build and run
On Rocky and RHEL, `make build`, `make test` and `make appimage` do the same
as below with GES taken care of. `build-aux/ges.sh run COMMAND` runs anything
else that needs it, such as `cargo run`.
```
cargo build --release
./target/release/phosphor-film --selftest
./target/release/phosphor-film
```
Install for your user:
```
install -Dm755 target/release/phosphor-film ~/.local/bin/phosphor-film
install -Dm644 data/io.github.the_cate_tech.PhosphorFilm.desktop -t ~/.local/share/applications/
cp -r data/icons/hicolor ~/.local/share/icons/
```

## Tests
```
cargo test                       # everything; suites needing an H.264 encoder skip without one
DISPLAY=:0 cargo test gpu        # GPU grade vs CPU grade (needs OpenGL)
cargo build --release && cargo test --release --no-run && scripts/test-distros.sh
```
`test-distros.sh` runs the release binary and both test suites in clean
Rocky 10, Fedora, Arch and Debian containers with each distro's own
libraries, plus a GUI start-up check (Xvfb, or Weston headless on EL10).

## RPM and AppImage, on Rocky 10
```
scripts/build-on-rocky.sh
```
Installs the build dependencies, vendors the crates, checks GES against its
published SHA-256, builds the RPM offline with every test in `%check`, then
makes the AppImage from the binary that was just tested. Files land in
`dist/`. `rpmbuild --rebuild` on the `.src.rpm` works too.

The spec pins `ges_version` to Rocky's GStreamer (1.26.7) and stops if they
drift apart.

## AppImage
```
build-aux/appimage/build-appimage.sh      # → dist/Phosphor-Film-<ver>-x86_64.AppImage
```
Built on Rocky 10 (glibc 2.39). Bundles GES only; uses the host's GTK,
libadwaita, GStreamer and codecs (docs/DECISIONS.md D14).

### Run the AppImage
The host needs GTK 4, libadwaita and GStreamer (any GNOME or KDE desktop
install has them), plus codecs for camera files.

## Flatpak
Not built or tested since 0.1.1, so the manifest is in `not-ready/`, where
`phosphor-release` leaves it alone.
```
flatpak install --user flathub org.gnome.Sdk//50 org.gnome.Platform//50 org.freedesktop.Sdk.Extension.rust-stable//25.08
flatpak-builder --user --install --force-clean flatpak-build build-aux/flatpak/not-ready/io.github.the_cate_tech.PhosphorFilm.yml
flatpak-builder --repo=repo --force-clean flatpak-build build-aux/flatpak/not-ready/io.github.the_cate_tech.PhosphorFilm.yml
flatpak build-bundle repo dist/phosphor-film.flatpak io.github.the_cate_tech.PhosphorFilm
```
Flathub later needs `cargo-sources.json` (flatpak-cargo-generator) instead of build-time network.

## Source tarball
```
git archive --format=tar.gz --prefix=phosphor-film-0.1.0/ -o dist/phosphor-film-0.1.0.tar.gz v0.1.0
```
`dist/phosphor-film-0.1.0-vendored.tar.gz` (made with `cargo vendor`) builds offline.

## Release checklist
1. `make test`, and the manual list in docs/TESTING.md on a real desktop.
2. Bump the version: `Cargo.toml`, `Cargo.lock`, the spec and its changelog, the metainfo `<release>`, `CHANGELOG.md`.
3. Push main. On Petra: `phosphor-release phosphor-film`, look at the draft, then the same with `--publish`. That also adds it to the Phosphor repository.
4. The store pictures in `docs/screenshots/` are the real window with footage drawn by `scripts/make-demo-footage.py`. Retake them when the window changes.
