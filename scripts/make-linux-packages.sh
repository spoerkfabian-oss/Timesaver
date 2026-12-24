#!/usr/bin/env bash
# Packs the release build of target/release into target/packages:
#   Timesaver-linux-amd64.deb       Ubuntu, Zorin, Mint, Debian
#   Timesaver-linux-x86_64.rpm      Fedora
#   Timesaver-linux-x86_64.tar.gz   a folder for every other system
# Usage: scripts/make-linux-packages.sh BUILD_NUMBER   (needs dpkg-deb and rpmbuild)
set -euo pipefail
cd "$(dirname "$0")/.."
build="${1:?the build number is missing}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1).$build"
out="$PWD/target/packages"
work="$PWD/target/linux-packages"
rm -rf "$work"
mkdir -p "$out" "$work/tree" "$work/deb" "$work/Timesaver"

# The files as they are installed, the same for both packages.
tree="$work/tree"
for program in timesaver trace-app; do
    install -Dm755 -s "target/release/$program" "$tree/opt/timesaver/$program"
    mkdir -p "$tree/usr/bin"
    ln -s "/opt/timesaver/$program" "$tree/usr/bin/$program"
done
# The Creative Hub reads the build number from here.
echo "$build" > "$tree/opt/timesaver/build.txt"
chmod 644 "$tree/opt/timesaver/build.txt"
share="$tree/usr/share"
install -Dm644 packaging/linux/timesaver.desktop "$share/applications/timesaver.desktop"
install -Dm644 packaging/linux/timesaver-mime.xml "$share/mime/packages/timesaver.xml"
install -Dm644 packaging/linux/timesaver.metainfo.xml \
    "$share/metainfo/io.github.spoerkfabian_oss.Timesaver.metainfo.xml"
install -Dm644 crates/trace-app/assets/icon.png "$share/icons/hicolor/256x256/apps/timesaver.png"
install -Dm644 -t "$share/doc/timesaver" LICENSE-MIT LICENSE-APACHE
install -Dm644 crates/trace-app/assets/fonts/OFL.txt "$share/doc/timesaver/LICENSE-Inter-font.txt"

# Tells the desktop about the new or removed program.
caches='
if command -v update-desktop-database >/dev/null; then update-desktop-database -q /usr/share/applications || true; fi
if command -v update-mime-database >/dev/null; then update-mime-database /usr/share/mime || true; fi
if command -v gtk-update-icon-cache >/dev/null; then gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true; fi
'

cp -a "$tree/." "$work/deb"
mkdir "$work/deb/DEBIAN"
cat > "$work/deb/DEBIAN/control" <<CONTROL
Package: timesaver
Version: $version
Architecture: amd64
Maintainer: The Timesaver authors <timesaver@users.noreply.github.com>
Installed-Size: $(du -sk "$tree" | cut -f1)
Section: devel
Priority: optional
Homepage: https://github.com/spoerkfabian-oss/Timesaver
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0, libwayland-egl1, libegl1, libgl1
Recommends: xdg-desktop-portal, pkexec | policykit-1
Description: profiler for code and frames
 Shows what each thread of a program did, how long it took and which frames
 stuttered. Made for real-time programs such as games and audio software.
CONTROL
for script in postinst postrm; do
    printf '#!/bin/sh\nset -e\n%s\n' "$caches" > "$work/deb/DEBIAN/$script"
    chmod 755 "$work/deb/DEBIAN/$script"
done
dpkg-deb -Zxz --root-owner-group --build "$work/deb" "$out/Timesaver-linux-amd64.deb"

cat > "$work/timesaver.spec" <<SPEC
Name:           timesaver
Version:        $version
Release:        1
Summary:        Profiler for code and frames
License:        MIT OR Apache-2.0
URL:            https://github.com/spoerkfabian-oss/Timesaver
AutoReqProv:    no
Requires:       glibc >= 2.35, libgcc, libxkbcommon, libxkbcommon-x11, libX11, libX11-xcb, libXcursor, libXi, libXrandr, libwayland-client, libwayland-egl, libglvnd-egl, libglvnd-glx
Recommends:     xdg-desktop-portal, /usr/bin/pkexec

%description
Shows what each thread of a program did, how long it took and which frames
stuttered. Made for real-time programs such as games and audio software.

%install
cp -a "$tree/." "%{buildroot}"

%post
$caches

%postun
$caches

%files
%defattr(-,root,root)
/opt/timesaver
/usr/bin/timesaver
/usr/bin/trace-app
/usr/share/applications/timesaver.desktop
/usr/share/mime/packages/timesaver.xml
/usr/share/metainfo/io.github.spoerkfabian_oss.Timesaver.metainfo.xml
/usr/share/icons/hicolor/256x256/apps/timesaver.png
%doc /usr/share/doc/timesaver
SPEC
rpmbuild --quiet -bb --target x86_64 --define "_topdir $work/rpm" --define "debug_package %{nil}" \
    --define "__strip /bin/true" --define "_build_id_links none" "$work/timesaver.spec"
cp "$work"/rpm/RPMS/x86_64/*.rpm "$out/Timesaver-linux-x86_64.rpm"

cp "$tree"/opt/timesaver/* "$share"/doc/timesaver/* "$work/Timesaver"
tar -czf "$out/Timesaver-linux-x86_64.tar.gz" --owner=0 --group=0 -C "$work" Timesaver
ls -l "$out"
