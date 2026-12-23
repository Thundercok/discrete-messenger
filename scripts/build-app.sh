#!/bin/sh
# Builds a self-contained macOS .app bundle in dist/Budget 2027.app.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
export CARGO_NET_GIT_FETCH_WITH_CLI=true

APP_NAME="Budget 2027"
BIN_NAME="Budget2027"
BUNDLE_ID="local.budget2027.workbook"
APP_DIR="$ROOT/dist/${APP_NAME}.app"
CONTENTS="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RES_DIR="$CONTENTS/Resources"

echo "== Building connector (release)"
(cd "$ROOT/connectors/messenger" && cargo build --release)

echo "== Building TUI/bridge (release)"
(cd "$ROOT/tui" && cargo build --release)

echo "== Building web app"
(cd "$ROOT/web" && npm run build)

echo "== Packaging $APP_DIR"
rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RES_DIR/web"

# Compile native AppKit + WebKit desktop app
swiftc -O -framework AppKit -framework WebKit "$ROOT/macos/Launcher.swift" -o "$MACOS_DIR/$BIN_NAME"

# Bundle binaries and web dist
cp "$ROOT/tui/target/release/discrete-messenger-tui" "$RES_DIR/discrete-messenger-tui"
cp "$ROOT/connectors/messenger/target/release/dm-messenger-connector" "$RES_DIR/dm-messenger-connector"
chmod +x "$RES_DIR/discrete-messenger-tui" "$RES_DIR/dm-messenger-connector"
cp -R "$ROOT/web/dist/." "$RES_DIR/web/"

# Generate crisp green spreadsheet AppIcon.icns
TMP_ICON=$(mktemp -d)
ICONSET="$TMP_ICON/AppIcon.iconset"
mkdir -p "$ICONSET"

python3 - "$TMP_ICON/icon.png" <<'PY'
import struct, zlib, sys

size = 512
bg = (16, 124, 65, 255)      # #107c41
grid = (255, 255, 255, 235)
cell_hi = (255, 255, 255, 45)
transparent = (0, 0, 0, 0)

r = 96
raw = bytearray()
for y in range(size):
    raw.append(0)  # filter type 0
    for x in range(size):
        # Rounded square mask
        dx = max(r - x, 0, x - (size - 1 - r))
        dy = max(r - y, 0, y - (size - 1 - r))
        if dx * dx + dy * dy > r * r:
            raw.extend(transparent)
            continue
        # Inner spreadsheet grid (112..400)
        in_box = 112 <= x <= 400 and 128 <= y <= 384
        on_border = in_box and (
            abs(x - 112) < 8 or abs(x - 400) < 8 or abs(y - 128) < 8 or abs(y - 384) < 8
        )
        on_h = in_box and (abs(y - 208) < 6 or abs(y - 296) < 6)
        on_v = in_box and (abs(x - 216) < 6 or abs(x - 312) < 6)
        if on_border or on_h or on_v:
            raw.extend(grid)
        elif in_box and y < 208:
            # Subtle header tint
            raw.extend((46, 148, 92, 255))
        else:
            raw.extend(bg)

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")
with open(sys.argv[1], "wb") as f:
    f.write(png)
PY

for px in 16 32 128 256 512; do
  sips -z "$px" "$px" "$TMP_ICON/icon.png" --out "$ICONSET/icon_${px}x${px}.png" >/dev/null
done
cp "$ICONSET/icon_32x32.png" "$ICONSET/icon_16x16@2x.png"
sips -z 64 64 "$TMP_ICON/icon.png" --out "$ICONSET/icon_32x32@2x.png" >/dev/null
cp "$ICONSET/icon_256x256.png" "$ICONSET/icon_128x128@2x.png"
cp "$ICONSET/icon_512x512.png" "$ICONSET/icon_256x256@2x.png"
cp "$TMP_ICON/icon.png" "$ICONSET/icon_512x512@2x.png"

iconutil -c icns "$ICONSET" -o "$RES_DIR/AppIcon.icns"
rm -rf "$TMP_ICON"

cat >"$CONTENTS/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>$BIN_NAME</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>$APP_NAME</string>
  <key>CFBundleDisplayName</key>
  <string>$APP_NAME</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsLocalNetworking</key>
    <true/>
  </dict>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
EOF

# Ad-hoc sign so macOS launches it cleanly locally
codesign --force --deep --sign - "$APP_DIR" >/dev/null 2>&1 || true

echo "== Built: $APP_DIR"
