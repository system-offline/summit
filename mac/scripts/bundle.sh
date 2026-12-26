#!/bin/sh
# Release build → mac/build/Summit.app (Info.plist, icon, fonts, ad-hoc signature). Never touches /Applications.
set -e
cd "$(dirname "$0")/.."
SUMMIT_ENGINE_PROFILE=release scripts/build-engine.sh
BIN=$(swift build -c release --show-bin-path)/Summit
# SwiftPM doesn't notice a new engine library: with no Swift change it keeps the app linked with the old one.
if [ -f "$BIN" ] && [ Engine/lib/libperform_ffi.a -nt "$BIN" ]; then rm -f "$BIN"; fi
swift build -c release
if [ Engine/lib/libperform_ffi.a -nt "$BIN" ]; then echo "bundle: the app was not linked with the new engine" >&2; exit 1; fi
APP=build/Summit.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/Fonts"
cp "$BIN" "$APP/Contents/MacOS/Summit"
cp Sources/SummitUI/Fonts/*.ttf "$APP/Contents/Resources/Fonts/"
# Stems: native separator + MLX runtime (libmlx finds mlx.metallib next to itself). See perform/STEMS.md.
if [ -f Engine/lib/libsummit_htdemucs.dylib ]; then
  mkdir -p "$APP/Contents/Frameworks"
  cp Engine/lib/libsummit_htdemucs.dylib Engine/lib/libmlx.dylib Engine/lib/mlx.metallib "$APP/Contents/Frameworks/"
fi
# --- Native services agent: Garmin sync. libmtp (+ libusb) and LAME (+ mpg123) go inside the app, loaded at run time
# from Contents/Frameworks (perform/server/src/mtp.rs): Homebrew is needed only on the build Mac
# (brew install libmtp lame). Each library's Homebrew references are rewritten to @loader_path. All LGPL, linked dynamically.
scripts/bundle-libs.sh "$APP/Contents/Frameworks" || echo "warning: Garmin libraries not bundled (brew install libmtp lame); Garmin sync will say so"
# --- end Native services agent
ICON=Resources/icon.png
if [ -f "$ICON" ]; then
  SET=build/AppIcon.iconset; rm -rf "$SET"; mkdir -p "$SET"
  for s in 16 32 128 256 512; do
    sips -z $s $s "$ICON" --out "$SET/icon_${s}x${s}.png" >/dev/null
    sips -z $((s*2)) $((s*2)) "$ICON" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
  done
  iconutil -c icns "$SET" -o "$APP/Contents/Resources/AppIcon.icns"
  rm -rf "$SET"
fi
VERSION=$(cd .. && git rev-list --count HEAD 2>/dev/null || echo 0)
# [changelog] Release notes for Help › What's New, and which release this build is: the commit, and the newest
# changelog release whose commit is HEAD or an ancestor of it (so a build made at the changelog commit counts).
cp ../CHANGELOG.md "$APP/Contents/Resources/CHANGELOG.md"
# [guide] the Effects Guide (Help › Effects Guide…): data, saved-show counts, rendered strips
rm -rf "$APP/Contents/Resources/EffectsGuide" && mkdir -p "$APP/Contents/Resources/EffectsGuide"
cp ../perform/lighting/guide/effects.json ../perform/lighting/guide/tally.json "$APP/Contents/Resources/EffectsGuide/"
cp -R ../perform/lighting/guide/strips "$APP/Contents/Resources/EffectsGuide/strips"
COMMIT=$(cd .. && git rev-parse --short HEAD 2>/dev/null || echo "")
RELEASE=""
for pair in $(sed -n 's/^## Release \([0-9][0-9]*\) · .* · `*\([0-9a-f]\{7,\}\)`*[[:space:]]*$/\1:\2/p' ../CHANGELOG.md | sort -t: -k1,1nr); do
  if (cd .. && git merge-base --is-ancestor "${pair#*:}" HEAD 2>/dev/null); then RELEASE=${pair%%:*}; break; fi
done
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Summit</string>
  <key>CFBundleDisplayName</key><string>Summit</string>
  <key>CFBundleIdentifier</key><string>com.willlauer.summit.mac</string>
  <key>CFBundleExecutable</key><string>Summit</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.2.$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>SummitCommit</key><string>$COMMIT</string>
  <key>SummitRelease</key><string>$RELEASE</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>CADisableMinimumFrameDurationOnPhone</key><true/>
  <!-- Native services agent: built-in phone sync (Bonjour _summit._tcp on the Wi-Fi) and the Music app's playlists for device sync. -->
  <key>NSLocalNetworkUsageDescription</key><string>Summit lets your paired phone stream and sync your library over Wi-Fi.</string>
  <key>NSBonjourServices</key><array><string>_summit._tcp</string></array>
  <key>NSAppleMusicUsageDescription</key><string>Summit reads your Music app playlists (read only) so they can go to your phone and devices.</string>
  <!-- [downloads] Downloads page: after Music imports new downloads, add them (only them) to playlists there. -->
  <key>NSAppleEventsUsageDescription</key><string>Summit adds the tracks you just downloaded to playlists in Music. It never changes or removes anything else there.</string>
  <!-- Recording a mixer's own output comes in as an audio input; macOS asks with this text. -->
  <key>NSMicrophoneUsageDescription</key><string>Summit records your mix from the audio input you choose, for example your mixer's record output.</string>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>com.willlauer.summit.track-ids</string>
    <key>UTTypeDescription</key><string>Summit tracks</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
  </dict></array>
</dict></plist>
PLIST
# One fixed local signature when this Mac has one (~/summit-wt/.signing: a self-signed certificate in its own keychain
# file): macOS then remembers "Allow" for Music and the media library across builds. Ad-hoc otherwise (every build asks).
SIGN_DIR="${SUMMIT_SIGN_DIR:-$HOME/summit-wt/.signing}"
if [ -f "$SIGN_DIR/summit.keychain-db" ] && security unlock-keychain -p "$(cat "$SIGN_DIR/pw")" "$SIGN_DIR/summit.keychain-db" 2>/dev/null \
   && codesign --force --deep --keychain "$SIGN_DIR/summit.keychain-db" -s "Summit Local Build" "$APP"; then
  echo "signed: Summit Local Build"
else
  codesign --force --deep -s - "$APP"
fi
"$APP/Contents/MacOS/Summit" --changelog-check   # [changelog] fails the bundle if the notes are missing or don't parse
echo "built $PWD/$APP"
