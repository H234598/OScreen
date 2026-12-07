#!/bin/sh
set -eu

binary=$(realpath "${1:?expected FreeBSD OScreen binary}")
out=$(realpath "${2:?expected output directory}")
work=$(mktemp -d "$out/oscreen-package-test.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd -- "$(dirname -- "$0")/../.."

sh packaging/oscreen/build-freebsd.sh "$binary" "$out"
package="$out/oscreen-0.1.0.a0.pkg"
test "$(pkg query -F "$package" '%n %o')" = 'oscreen multimedia/oscreen'
test "$(pkg query -F "$package" '%dn %do')" = 'sway x11-wm/sway'
test "$(tar -tf "$package" | sort)" = '+COMPACT_MANIFEST
+MANIFEST
/usr/local/bin/oscreen
/usr/local/share/licenses/oscreen/copyright
/usr/local/share/oscreen/sway.conf'
tar -xOf "$package" /usr/local/bin/oscreen > "$work/oscreen"
tar -xOf "$package" /usr/local/share/oscreen/sway.conf > "$work/sway.conf"
tar -xOf "$package" /usr/local/share/licenses/oscreen/copyright > "$work/copyright"
cmp "$binary" "$work/oscreen"
cmp packaging/sway/oscreen.conf "$work/sway.conf"
cmp LICENSE "$work/copyright"
printf '%s\n' 'OSCREEN_FREEBSD_PACKAGE_PASS'
