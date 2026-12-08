#!/bin/sh

set -eu

crate_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
unity_dir="$crate_dir/../island-unity"
plugin_dir=${MOTU_PLUGIN_DIR:-"$crate_dir/../packages/com.motu.runtime/Runtime/Plugins/macOS"}

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
    echo "error: this script currently deploys only the macOS Apple Silicon Unity plugin" >&2
    exit 1
fi

if [ ! -f "$unity_dir/ProjectSettings/ProjectVersion.txt" ]; then
    echo "error: Unity project not found at $unity_dir" >&2
    exit 1
fi

cd "$crate_dir"
# Apple Silicon dyld rejects the stripped LINKEDIT layout on this build.
export CARGO_PROFILE_RELEASE_STRIP=${CARGO_PROFILE_RELEASE_STRIP:-none}
cargo build --release --lib --locked --no-default-features --features surface-atlas

target_dir=${CARGO_TARGET_DIR:-target}
case "$target_dir" in
    /*) ;;
    *) target_dir="$crate_dir/$target_dir" ;;
esac

library="$target_dir/release/libmotu.dylib"
destination="$plugin_dir/libmotu.dylib"

if [ ! -f "$library" ]; then
    echo "error: built library not found at $library" >&2
    exit 1
fi

mkdir -p "$plugin_dir"
temporary=$(mktemp "$plugin_dir/.libmotu.dylib.XXXXXX")
cleanup() {
    if [ -n "$temporary" ]; then
        rm -f "$temporary"
    fi
}
trap cleanup EXIT HUP INT TERM

install -m 755 "$library" "$temporary"
mv -f "$temporary" "$destination"
temporary=

if ! cmp -s "$library" "$destination"; then
    echo "error: deployed library does not match the build artifact" >&2
    exit 1
fi

python3 "$crate_dir/../scripts/write-native-manifest.py" "$destination"

checksum=$(shasum -a 256 "$destination" | awk '{print $1}')
echo "Deployed $destination"
echo "SHA-256: $checksum"
echo "Restart Unity to load the new native library."
