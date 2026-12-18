#!/bin/sh
# Release build → mac/build/Summit.app (Info.plist, icon, fonts, ad-hoc signature). Never touches /Applications.
set -e
cd "$(dirname "$0")/.."
scripts/build-engine.sh
swift build -c release
BIN=$(swift build -c release --show-bin-path)/Summit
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
ICON=../src/summit/assets/icon.png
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
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>com.willlauer.summit.track-ids</string>
    <key>UTTypeDescription</key><string>Summit tracks</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
  </dict></array>
</dict></plist>
PLIST
codesign --force --deep -s - "$APP"
echo "built $PWD/$APP"
