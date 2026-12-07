#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

binary=$(realpath "${1:?expected OScreen binary}")
out=$(realpath "${2:?expected output directory}")
work=$(mktemp -d "$out/oscreen-package-test.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd -- "$(dirname -- "$0")/../.."

bash packaging/oscreen/build-linux.sh "$binary" "$out"
deb=$(find "$out" -maxdepth 1 -name 'oscreen_*_amd64.deb' -type f)
rpm=$(find "$out" -maxdepth 1 -name 'oscreen-*.x86_64.rpm' -type f)
[[ -f $deb && -f $rpm ]]

mkdir -- "$work/deb" "$work/rpm"
dpkg-deb --extract "$deb" "$work/deb"
(cd -- "$work/rpm" && rpm2cpio "$rpm" | cpio --quiet -id)
[[ $(dpkg-deb -f "$deb" Package) == oscreen ]]
[[ $(dpkg-deb -f "$deb" Depends) == *'sway (>= 1.10.1)'* ]]
glibc=$(readelf --version-info "$binary" | grep -oE 'GLIBC_[0-9.]+' | cut -d_ -f2 | sort -Vu | tail -n 1)
dpkg --compare-versions "$glibc" le 2.39
[[ $(rpm -qp --qf '%{NAME}' "$rpm") == oscreen ]]
requires=$(rpm -qp --requires "$rpm")
grep -Fxq 'sway >= 1.10.1' <<<"$requires"
[[ $requires == *'libc.so.6(GLIBC_'* ]]
[[ -z $(rpm -qp --scripts "$rpm") ]]
dpkg-deb --control "$deb" "$work/control"
[[ $(find "$work/control" -type f -printf '%f\n') == control ]]

for format in deb rpm; do
    cmp -- "$binary" "$work/$format/usr/bin/oscreen"
    cmp -- packaging/sway/oscreen.conf "$work/$format/usr/share/oscreen/sway.conf"
    [[ -x $work/$format/usr/bin/oscreen ]]
    [[ $(find "$work/$format" ! -type d -printf '%P\n' | sort) == "usr/bin/oscreen
usr/share/$([[ $format == deb ]] && printf doc || printf licenses)/oscreen/copyright
usr/share/oscreen/sway.conf" ]]
done
printf '%s\n' 'Both OScreen packages preserve the executable and have no installation hooks.'
