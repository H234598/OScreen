#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

binary=$(realpath "${1:?expected Linux x86-64 OScreen binary}")
out=$(realpath "${2:?expected output directory}")
work=$(mktemp -d "$out/oscreen-package-build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd -- "$(dirname -- "$0")/../.."

header=$(readelf -h "$binary")
program=$(readelf -l "$binary")
[[ $header == *'Advanced Micro Devices X86-64'* ]]
[[ $program == *'[Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]'* ]]

root=$work/deb
install -Dm755 "$binary" "$root/usr/bin/oscreen"
install -Dm644 packaging/sway/oscreen.conf "$root/usr/share/oscreen/sway.conf"
install -Dm644 LICENSE "$root/usr/share/doc/oscreen/copyright"
install -Dm644 packaging/oscreen/control "$root/DEBIAN/control"
dpkg-deb --root-owner-group --build "$root" "$out"

top=$work/rpmbuild
install -Dm755 "$binary" "$top/SOURCES/oscreen"
install -Dm644 packaging/sway/oscreen.conf "$top/SOURCES/oscreen.conf"
install -Dm644 LICENSE "$top/SOURCES/LICENSE"
rpmbuild -bb --define "_topdir $top" packaging/oscreen/oscreen.spec
rpm=$(find "$top/RPMS" -type f -name 'oscreen-*.x86_64.rpm')
install -m644 -- "$rpm" "$out/"
