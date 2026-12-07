#!/bin/sh
set -eu
export LC_ALL=C

binary=$(realpath "${1:?expected FreeBSD amd64 OScreen binary}")
out=$(realpath "${2:?expected output directory}")
test "$(uname -sm)" = 'FreeBSD amd64'
work=$(mktemp -d "$out/oscreen-package-build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd -- "$(dirname -- "$0")/../.."

header=$(readelf -h "$binary")
program=$(readelf -l "$binary")
case "$header" in
    *'OS/ABI:'*FreeBSD*'Machine:'*[Xx]86-64*) ;;
    *) printf '%s\n' 'Expected a FreeBSD amd64 ELF binary.' >&2; exit 1 ;;
esac
case "$program" in
    *'[Requesting program interpreter: /libexec/ld-elf.so.1]'*) ;;
    *) printf '%s\n' 'Expected the FreeBSD ELF interpreter.' >&2; exit 1 ;;
esac

stage=$work/root
install -d "$stage/usr/local/bin" "$stage/usr/local/share/oscreen" \
    "$stage/usr/local/share/licenses/oscreen"
install -m 755 "$binary" "$stage/usr/local/bin/oscreen"
install -m 644 packaging/sway/oscreen.conf "$stage/usr/local/share/oscreen/sway.conf"
install -m 644 LICENSE "$stage/usr/local/share/licenses/oscreen/copyright"
pkg create -M packaging/oscreen/freebsd.manifest -p packaging/oscreen/freebsd.plist \
    -r "$stage" -o "$out"
