#!/usr/bin/env bash
# Rebuild every icon from icon.svg. Run it after editing the SVG and commit the
# results: build.sh only copies them, so a build needs neither ImageMagick nor
# network access nor a Mac or a Windows box.
#
#   icon.icns  macOS bundle; a header plus one PNG chunk per size
#   icon.png   Linux, for the .desktop entry
#   icon.ico   Windows, PNG entries (Vista and later)
#   ../docs/logo.svg  the README's logo
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# ImageMagick when there is one, headless Chrome otherwise (the comparison
# tools need it anyway): the SVG at each size, on a transparent ground.
chrome=${CHROME:-"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"}
for s in 16 24 32 48 64 128 256 512 1024; do
  if command -v magick > /dev/null; then
    magick -background none icon.svg -resize "${s}x${s}" "$tmp/$s.png"
  else
    printf '<style>*{margin:0}</style><img src="%s" width="%s" height="%s">' "file://$PWD/icon.svg" "$s" "$s" > "$tmp/$s.html"
    "$chrome" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
      --default-background-color=00000000 --window-size="$s,$s" --screenshot="$tmp/$s.png" "file://$tmp/$s.html" 2> /dev/null
  fi
done
cp "$tmp/512.png" icon.png
python3 - "$tmp" <<'PY'
import struct, sys
tmp = sys.argv[1]
def png(size): return open(f"{tmp}/{size}.png", "rb").read()

# type code -> pixel size
body = b""
for code, size in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)]:
    data = png(size)
    body += code + struct.pack(">I", len(data) + 8) + data
open("icon.icns", "wb").write(b"icns" + struct.pack(">I", len(body) + 8) + body)

sizes = [16, 24, 32, 48, 64, 128, 256]
head = struct.pack("<HHH", 0, 1, len(sizes))
entries, blobs, offset = b"", b"", 6 + 16 * len(sizes)
for s in sizes:
    data = png(s)
    # a width or height of 0 means 256
    entries += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset)
    blobs += data
    offset += len(data)
open("icon.ico", "wb").write(head + entries + blobs)
PY

# The README's logo: the same SVG cropped to its tile, a little room left under
# it, so the name sits close to it rather than past the icon grid's margin.
sed -e 's/width="1024" height="1024" viewBox="0 0 1024 1024"/width="824" height="900" viewBox="100 100 824 900"/' \
    -e "s/legato's app icon/legato's app icon cropped to its tile, for the README (make-icons.sh)/" \
    icon.svg > ../docs/logo.svg
