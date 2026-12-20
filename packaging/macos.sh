#!/bin/sh
# Packs both Mac builds as one app in dist/Dayboard-mac.dmg. Needs a Mac.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/disk/Dayboard.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" "$work/dayboard.iconset" dist

lipo -create -output "$app/MacOS/dayboard" \
    target/aarch64-apple-darwin/release/dayboard \
    target/x86_64-apple-darwin/release/dayboard
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z $size $size assets/dayboard.png --out "$work/dayboard.iconset/icon_${size}x${size}.png" > /dev/null
    sips -z $double $double assets/dayboard.png --out "$work/dayboard.iconset/icon_${size}x${size}@2x.png" > /dev/null
done
iconutil -c icns -o "$app/Resources/dayboard.icns" "$work/dayboard.iconset"
cp assets/fonts/LICENCE.txt "$app/Resources/ubuntu-font-licence.txt"
cat > "$app/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Dayboard</string>
<key>CFBundleIdentifier</key><string>io.github.rohitrao8355.dayboard</string>
<key>CFBundleExecutable</key><string>dayboard</string>
<key>CFBundleIconFile</key><string>dayboard</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
END
plutil -lint "$app/Info.plist"
# Apple silicon runs only signed programs; this signature names no developer.
codesign --force --sign - "$work/disk/Dayboard.app"
codesign --verify --strict "$work/disk/Dayboard.app"
ln -s /Applications "$work/disk/Applications"
hdiutil create -volname Dayboard -srcfolder "$work/disk" -format UDZO -ov dist/Dayboard-mac.dmg
