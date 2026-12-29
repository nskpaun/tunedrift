#!/bin/bash
set -eu
cd "$(dirname "$0")"
app="build/Tune Drift Studio.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp render.py "$app/Contents/Resources/"
icons="build/Studio.iconset"
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" Studio.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    retina=$((size * 2))
    sips -z "$retina" "$retina" Studio.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Studio.icns"
cat > "$app/Contents/Info.plist" <<'PLIST'
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.tunedrift.studio</string>
<key>CFBundleName</key><string>Tune Drift Studio</string>
<key>CFBundleExecutable</key><string>Studio</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Studio.icns</string>
<key>CFBundleVersion</key><string>2</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
</dict></plist>
PLIST
xcrun swiftc -module-cache-path build/Modules -target arm64-apple-macos14.0 -parse-as-library Studio.swift -o "$app/Contents/MacOS/Studio"
codesign --force --sign - "$app"
