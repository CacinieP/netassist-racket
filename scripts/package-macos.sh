#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "package-macos.sh only builds a macOS .app bundle." >&2
  exit 1
fi
for file in build/netassist-racket build/netassist-cli build/netassist-sidecar; do
  if [[ ! -x "$file" ]]; then
    echo "Missing $file; run ./scripts/build.sh first." >&2
    exit 1
  fi
done

app="$root/dist/NetAssist.app"
expected_app="$(cd "$root" && pwd -P)/dist/NetAssist.app"
if [[ "$app" != "$expected_app" || "$app" != */dist/NetAssist.app ]]; then
  echo "Refusing to clean unexpected app path: $app" >&2
  exit 1
fi
rm -rf -- "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

cp build/netassist-racket build/netassist-cli build/netassist-sidecar "$app/Contents/MacOS/"
cp -R lib gui "$app/Contents/Resources/"
cp README.md LICENSE "$app/Contents/Resources/"

cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_CN</string>
  <key>CFBundleDisplayName</key><string>NetAssist</string>
  <key>CFBundleExecutable</key><string>netassist-racket</string>
  <key>CFBundleIdentifier</key><string>com.caciniep.netassist-racket</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>NetAssist</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST

chmod +x "$app/Contents/MacOS/netassist-racket" \
         "$app/Contents/MacOS/netassist-cli" \
         "$app/Contents/MacOS/netassist-sidecar"
# Ad-hoc signing makes the bundle structurally valid on this machine. It does
# not provide Developer ID signing or notarization for public distribution.
codesign --force --deep --sign "${CODESIGN_IDENTITY:--}" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

arch="$(uname -m)"
mkdir -p dist
archive="dist/NetAssist-macOS-$arch.zip"
ditto -c -k --sequesterRsrc --keepParent "$app" "$archive"
echo "Built $archive"
