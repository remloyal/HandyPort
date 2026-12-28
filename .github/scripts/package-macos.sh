#!/usr/bin/env bash
# 将两个架构的 release 二进制合并为 universal .app，生成 .icns、ad-hoc 签名并打包 zip + sha256。
set -euo pipefail

tag="${1:?release tag is required}"
version="${tag#v}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

app="dist/HandyPort.app"
iconset="dist/AppIcon.iconset"
name="HandyPort-${tag}-macos-universal"
stage="dist/${name}"

rm -rf "$app" "$stage" "$iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist

lipo -create \
  target/aarch64-apple-darwin/release/handyport \
  target/x86_64-apple-darwin/release/handyport \
  -output "$app/Contents/MacOS/handyport"
chmod +x "$app/Contents/MacOS/handyport"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>HandyPort</string>
  <key>CFBundleExecutable</key><string>handyport</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIdentifier</key><string>com.remloyal.HandyPort</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>HandyPort</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright (c) 2026 remloyal</string>
</dict>
</plist>
PLIST

# 从 assets/icon.png 生成 macOS .icns
mkdir -p "$iconset"
for spec in \
  "16 icon_16x16.png" \
  "32 icon_16x16@2x.png" \
  "32 icon_32x32.png" \
  "64 icon_32x32@2x.png" \
  "128 icon_128x128.png" \
  "256 icon_128x128@2x.png" \
  "256 icon_256x256.png" \
  "512 icon_256x256@2x.png" \
  "512 icon_512x512.png" \
  "1024 icon_512x512@2x.png"; do
  set -- $spec
  sips -z "$1" "$1" assets/icon.png --out "$iconset/$2" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$iconset"

# 未做开发者公证，使用 ad-hoc 签名让本地校验通过
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

mkdir -p "$stage"
cp -R "$app" "$stage/"
cp README.md README.en.md LICENSE "$stage/"
(cd dist && ditto -c -k --keepParent "$name" "$name.zip")
(cd dist && shasum -a 256 "$name.zip" > "$name.zip.sha256")

rm -rf "$stage" "$app"
ls -lh dist
