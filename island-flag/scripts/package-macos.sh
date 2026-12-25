#!/bin/sh
# Build a portable studio, CLI, dynamic library and sample designs on this Mac.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-"$root/target"}
arch=$(uname -m)
if [ "$(uname -s)" != Darwin ] || [ "$#" -gt 1 ]; then
    echo "Usage on macOS: $0 [new-package-directory]" >&2
    exit 2
fi
dest=${1:-"$target/Flag-Studio-macOS-$arch"}
case "$dest" in /*) ;; *) dest="$PWD/$dest" ;; esac
if [ -e "$dest" ] || [ -e "$dest.zip" ]; then
    echo "Choose a new package path. Existing packages are preserved." >&2
    exit 1
fi

build_flags() {
    cargo build --manifest-path "$root/Cargo.toml" --target-dir "$target" --locked --release "$@"
}
build_flags --bins --features studio
build_flags --lib --no-default-features

mkdir -p "$(dirname "$dest")"
mkdir "$dest" "$dest/include" "$dest/examples"
for file in flag flag-studio libmotu_flag.dylib; do
    cp "$target/release/$file" "$dest/"
    lipo -verify_arch "$arch" "$dest/$file"
    codesign --verify "$dest/$file"
done
cp "$root/include/motu_flag.h" "$dest/include/"
cp "$root/README.md" "$dest/"
cp "$root/examples/harbour-guard.json" "$root/../flag-examples/"player-*.svg "$dest/examples/"
"$root/scripts/test-native.sh" "$dest/libmotu_flag.dylib"

cat > "$dest/Open-Flag-Studio.command" <<'LAUNCH'
#!/bin/sh
cd -- "$(dirname -- "$0")" || exit 1
echo "Leave this window open while designing flags. Press Control-C here to stop."
exec ./flag-studio "$@"
LAUNCH
chmod +x "$dest/Open-Flag-Studio.command"
(
    cd "$dest"
    ./flag catalogue > catalogue.json
    ./flag components --out components
    ./flag world --world-seed 174208 --countries 'Orra,Nine Havens,Vesper Isles' --out examples/fleet
    ./flag export --design examples/harbour-guard.json --out examples/guard
    ./flag import examples/player-flag.svg --as flag --out examples/starfall
    ./flag import examples/player-moth.svg --as emblem --trim --name 'Night Watch' --out examples/night-watch
    shasum -a 256 flag flag-studio libmotu_flag.dylib include/motu_flag.h catalogue.json > SHA256SUMS
)
ditto -c -k --norsrc --keepParent "$dest" "$dest.zip"
unzip -tq "$dest.zip"
printf 'Studio package ready at %s.zip\n' "$dest"
