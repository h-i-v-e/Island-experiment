#!/bin/sh
set -eu

crate_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_dir=$(dirname -- "$crate_dir")
target_dir=${CARGO_TARGET_DIR:-"$repo_dir/target"}
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
if [ "$(uname -s)" != Darwin ]; then
    echo "Sailor Studio.app requires macOS." >&2
    exit 1
fi

CARGO_TARGET_DIR="$target_dir" cargo build --locked --release --manifest-path "$crate_dir/Cargo.toml" --features studio --bin sailor-studio

bundle="$crate_dir/dist/Sailor Studio.app"
mkdir -p "$bundle/Contents/MacOS"
install -m 755 "$target_dir/release/sailor-studio" "$bundle/Contents/MacOS/sailor-studio"
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Sailor Studio</string>
  <key>CFBundleExecutable</key><string>sailor-studio</string>
  <key>CFBundleIdentifier</key><string>nz.co.motu.sailor-studio</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$bundle"
codesign --verify --deep --strict "$bundle"
echo "$bundle"
