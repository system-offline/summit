#!/bin/sh
# Copy the Garmin sync libraries (libmtp, libusb, LAME, mpg123) from Homebrew into <dir> (an app's
# Contents/Frameworks) with every Homebrew reference rewritten to @loader_path, then ad-hoc sign them.
# perform/server/src/mtp.rs loads libmtp.9.dylib and libmp3lame.0.dylib from there. Never touches /Applications.
set -e
DIR="$1"
[ -n "$DIR" ] || { echo "usage: $0 <Frameworks dir>"; exit 2; }
BREW=$(brew --prefix 2>/dev/null || echo /opt/homebrew)
mkdir -p "$DIR"
copy() {  # copy() <dylib path>: the library, then (recursively) its Homebrew dependencies
  src="$1"; name=$(basename "$src")
  [ -f "$DIR/$name" ] && return 0
  [ -f "$src" ] || { echo "missing $src"; return 1; }
  cp -L "$src" "$DIR/$name"; chmod u+w "$DIR/$name"
  install_name_tool -id "@loader_path/$name" "$DIR/$name" 2>/dev/null
  for dep in $(otool -L "$src" | awk 'NR>1 {print $1}' | grep -E "^($BREW|/opt/homebrew|/usr/local)/"); do
    d=$(basename "$dep")
    ( copy "$dep" )  # a subshell: sh has no local variables
    install_name_tool -change "$dep" "@loader_path/$d" "$DIR/$name" 2>/dev/null
  done
}
copy "$BREW/opt/libmtp/lib/libmtp.9.dylib"
copy "$BREW/opt/lame/lib/libmp3lame.0.dylib"
for f in "$DIR"/*.dylib; do codesign --force -s - "$f" >/dev/null 2>&1 || true; done
echo "garmin libs: $(ls "$DIR" | grep -E 'mtp|usb|lame|mpg123' | tr '\n' ' ')"
