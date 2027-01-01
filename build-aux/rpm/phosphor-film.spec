# SPDX-License-Identifier: GPL-3.0-or-later
# RPM spec for Phosphor Film (Rocky Linux / RHEL 10 and newer). The primary
# package. Builds offline from two sources:
#
#   bash build-aux/make-tarballs.sh
#   sudo dnf builddep build-aux/rpm/phosphor-film.spec
#   rpmbuild -ba --define "_sourcedir $PWD/dist" build-aux/rpm/phosphor-film.spec
#
# Enterprise Linux has no package of GStreamer Editing Services (GES), the
# library Film's timeline is built on. This package builds the release that
# matches the system's GStreamer and keeps it to itself in
# %%{_libdir}/phosphor-film, where no other program will find it.

# The release profile strips the binary (Cargo.toml), so there is no
# separate debuginfo to package.
%global debug_package %{nil}
%global app_id io.github.the_cate_tech.PhosphorFilm
%global ges_version 1.26.7
%global privlib %{_libdir}/%{name}

# The private GES is nobody else's business, and isn't asked of the system.
%global __provides_exclude_from ^%{privlib}/.*$
%global __requires_exclude ^libges-1\\.0\\.so.*$

%global _buildhost localhost

Name:           phosphor-film
Version:        0.3.0
Release:        1%{?dist}
Summary:        Edit video from real cameras
License:        GPL-3.0-or-later AND LGPL-2.1-or-later AND MPL-2.0 AND MIT AND Apache-2.0 AND BSD-3-Clause AND Unicode-3.0
URL:            https://github.com/The-Cate-Tech/phosphor-film
Source0:        %{name}-%{version}-src-vendored.tar.gz
Source1:        https://gstreamer.freedesktop.org/src/gst-editing-services/gst-editing-services-%{ges_version}.tar.xz

ExclusiveArch:  x86_64
BuildRequires:  cargo >= 1.92
BuildRequires:  rust >= 1.92
BuildRequires:  gcc
BuildRequires:  meson
BuildRequires:  flex
BuildRequires:  bison
BuildRequires:  pkgconfig(gtk4) >= 4.14
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  pkgconfig(gstreamer-1.0) >= 1.24
BuildRequires:  pkgconfig(gstreamer-gl-1.0)
BuildRequires:  pkgconfig(gstreamer-pbutils-1.0)
BuildRequires:  pkgconfig(gstreamer-controller-1.0)
BuildRequires:  gstreamer1-plugins-good
BuildRequires:  gstreamer1-plugins-bad-free
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
# GTK 4 stops at start without libGLESv2 but does not ask for it.
Requires:       libglvnd-gles
Requires:       gstreamer1-plugins-base
Requires:       gstreamer1-plugins-good
Requires:       gstreamer1-plugins-bad-free
Requires:       pipewire-gstreamer
Requires:       xdg-desktop-portal
Requires:       hicolor-icon-theme
Recommends:     phosphor-mic
# Codecs are the user's choice and never pulled in (docs/CODECS.md).
Suggests:       gstreamer1-plugin-libav
Suggests:       gstreamer1-plugins-ugly
Suggests:       gstreamer1-plugins-bad-freeworld

%description
Phosphor Film is a video editor for people starting out, built for real camera
files (Lumix S5II and S5IIX first). Cut, trim and rearrange scenes, slow
motion, transitions, titles, captions written by a speech model on your own
computer, green screen, effects, clap sync, V-Log LUTs and precise anamorphic
desqueeze. Exports for YouTube, X, Jellyfin and Blu-ray.

It uses the codecs already on the system and bundles none. No telemetry, no
accounts, and it never goes online.

%prep
%autosetup -n %{name}-%{version}-src
tar xf %{SOURCE1}

%build
# GES first, private and matched to this system's GStreamer.
pushd gst-editing-services-%{ges_version}
sys="$(pkg-config --modversion gstreamer-1.0)"
case "$sys" in
  "$(echo %{ges_version} | cut -d. -f1-2)".*) ;;
  *) echo "GES %{ges_version} doesn't match GStreamer $sys: update ges_version" >&2; exit 1 ;;
esac
meson setup build --prefix=%{privlib} --libdir=%{privlib} --buildtype=release \
  -Dc_link_args="-Wl,-rpath,%{privlib}" \
  -Dtests=disabled -Dexamples=disabled -Dpython=disabled -Dvalidate=disabled \
  -Dintrospection=disabled -Ddoc=disabled -Dtools=disabled -Dbash-completion=disabled
ninja -C build
DESTDIR=%{_builddir}/ges-stage ninja -C build install
popd
stage=%{_builddir}/ges-stage%{privlib}
# The staged .pc files name the final place; point the build at the stage.
sed -i "s|^prefix=.*|prefix=$stage|; s|=%{privlib}|=$stage|" $stage/pkgconfig/*.pc
export PKG_CONFIG_PATH=$stage/pkgconfig
export RUSTFLAGS="-C link-arg=-Wl,-rpath,%{privlib} -C link-arg=-Wl,-z,relro,-z,now"
cargo build --release --locked --offline

%check
stage=%{_builddir}/ges-stage%{privlib}
export PKG_CONFIG_PATH=$stage/pkgconfig
export RUSTFLAGS="-C link-arg=-Wl,-rpath,%{privlib} -C link-arg=-Wl,-z,relro,-z,now"
export LD_LIBRARY_PATH=$stage GST_PLUGIN_PATH=$stage/gstreamer-1.0
export XDG_RUNTIME_DIR=%{_builddir}/run HOME=%{_builddir}/home
mkdir -p -m 700 $XDG_RUNTIME_DIR $HOME
# End-to-end tests skip themselves where the build machine has no codecs.
cargo test --release --locked --offline -- --test-threads=2

%install
install -Dm755 target/release/%{name} %{buildroot}%{_bindir}/%{name}
stage=%{_builddir}/ges-stage%{privlib}
install -d %{buildroot}%{privlib}/gstreamer-1.0
cp -a $stage/libges-1.0.so.0* %{buildroot}%{privlib}/
install -m755 $stage/gstreamer-1.0/libgstnle.so $stage/gstreamer-1.0/libgstges.so %{buildroot}%{privlib}/gstreamer-1.0/
strip --strip-unneeded %{buildroot}%{privlib}/libges-1.0.so.0.* %{buildroot}%{privlib}/gstreamer-1.0/*.so
install -Dm644 gst-editing-services-%{ges_version}/COPYING.LIB LICENSE.gst-editing-services
install -Dm644 data/%{app_id}.desktop %{buildroot}%{_datadir}/applications/%{app_id}.desktop
install -Dm644 data/%{app_id}.metainfo.xml %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml
install -Dm644 data/%{app_id}.mime.xml %{buildroot}%{_datadir}/mime/packages/%{app_id}.xml
mkdir -p %{buildroot}%{_datadir}/icons
cp -r data/icons/hicolor %{buildroot}%{_datadir}/icons/
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml

%files
%license LICENSE LICENSE.gst-editing-services THIRD-PARTY.md TRADEMARKS.md
%doc README.md CHANGELOG.md docs/
%{_bindir}/%{name}
%{privlib}/
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/mime/packages/%{app_id}.xml
%{_datadir}/icons/hicolor/*/apps/%{app_id}.*

%changelog
* Fri Jan 01 2027 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.3.0-1
- Camera looks (V-Log, HLG, S-Log3), smooth copies of heavy files, desqueeze
  a folder, a welcome panel with recent films, scopes.

* Sun Dec 27 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.2.2-1
- One lens menu, and a tool that measures a lens's real squeeze from a clip.
- Graphics card and codecs are checked at every start.

* Wed Dec 23 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.2.1-1
- Store listing with pictures, codec help for RHEL, buildable with phosphor-release.
- Exports work on NVIDIA cards; AMD and Intel encoders are used where present.
- Ask for libglvnd-gles, which GTK needs and a lean Rocky may lack.

* Tue Dec 22 2026 Dennis Walter Godowsky <328848235+The-Cate-Tech@users.noreply.github.com> - 0.2.0-1
- First RPM. Private GStreamer Editing Services 1.26.7.
