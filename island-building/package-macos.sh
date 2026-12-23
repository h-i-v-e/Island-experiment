#!/bin/sh
set -eu

crate_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repository_dir=$(dirname -- "$crate_dir")
dist_dir="$crate_dir/dist"
bundle_name="Building Studio.app"
bundle_id="nz.co.motu.building-studio"
profile=release
build=true

usage() {
    echo "Usage: $0 [--debug] [--no-build] [--output-dir DIRECTORY]"
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --debug) profile=debug ;;
        --no-build) build=false ;;
        --output-dir)
            if [ -z "${2:-}" ]; then usage >&2; exit 2; fi
            dist_dir=$2
            shift
            ;;
        --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
    shift
done

if [ "$(uname -s)" != "Darwin" ]; then
    echo "package-macos.sh requires macOS" >&2
    exit 1
fi
case "$dist_dir" in
    /*) ;;
    *) dist_dir="$PWD/$dist_dir" ;;
esac
bundle_path="$dist_dir/$bundle_name"
# Keep the Studio cache apart from Unity builds that also emit libmotu.rlib.
task_target_dir=${CARGO_TARGET_DIR:-"$crate_dir/target"}
case "$task_target_dir" in
    /*) ;;
    *) task_target_dir="$PWD/$task_target_dir" ;;
esac

if [ "$build" = true ]; then
    set -- --locked --manifest-path "$crate_dir/Cargo.toml" --features studio --bin building-studio
    if [ "$profile" = release ]; then set -- "$@" --release; fi
    CARGO_TARGET_DIR="$task_target_dir" cargo build "$@"
fi
binary="$task_target_dir/$profile/building-studio"
if [ ! -x "$binary" ]; then
    echo "Missing executable: $binary" >&2
    exit 1
fi

mkdir -p "$dist_dir"
stage_dir=$(mktemp -d "$dist_dir/.building-package.XXXXXX")
stage_bundle="$stage_dir/$bundle_name"
previous_bundle="$stage_dir/previous.app"
cleanup() {
    if [ -d "$previous_bundle" ]; then
        echo "Previous app saved at $previous_bundle" >&2
    else
        rm -rf -- "$stage_dir"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

mkdir -p "$stage_bundle/Contents/MacOS" "$stage_bundle/Contents/Resources/recipes" "$stage_bundle/Contents/Resources/material-recipes"
install -m 755 "$binary" "$stage_bundle/Contents/MacOS/building-studio"
cp "$crate_dir/README.md" "$stage_bundle/Contents/Resources/README.md"
cp "$crate_dir"/recipes/*.json "$stage_bundle/Contents/Resources/recipes/"
cp "$crate_dir"/material-recipes/*.json "$stage_bundle/Contents/Resources/material-recipes/"
cp "$repository_dir/island-rs/texture-recipes/rough-stone.json" "$repository_dir/island-rs/texture-recipes/stone-slab.json" "$repository_dir/island-rs/texture-recipes/wattle-daub.json" "$stage_bundle/Contents/Resources/material-recipes/"
cp "$repository_dir/island-rs/texture-recipes/wooden-floorboards.json" "$repository_dir/island-rs/texture-recipes/wooden-planks.json" "$repository_dir/island-rs/texture-recipes/slate-roof.json" "$repository_dir/island-rs/texture-recipes/thatch-roof.json" "$stage_bundle/Contents/Resources/material-recipes/"

cp "$crate_dir/assets/BuildingStudio.icns" "$stage_bundle/Contents/Resources/BuildingStudio.icns"

plist="$stage_bundle/Contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleDisplayName -string "Building Studio" "$plist"
plutil -insert CFBundleExecutable -string "building-studio" "$plist"
plutil -insert CFBundleIdentifier -string "$bundle_id" "$plist"
plutil -insert CFBundleIconFile -string "BuildingStudio.icns" "$plist"
plutil -insert CFBundleInfoDictionaryVersion -string "6.0" "$plist"
plutil -insert CFBundleName -string "Building Studio" "$plist"
plutil -insert CFBundlePackageType -string "APPL" "$plist"
plutil -insert CFBundleShortVersionString -string "0.1.0" "$plist"
plutil -insert CFBundleVersion -string "65" "$plist"
plutil -insert CFBundleDevelopmentRegion -string "en" "$plist"
plutil -insert LSApplicationCategoryType -string "public.app-category.graphics-design" "$plist"
plutil -insert NSHighResolutionCapable -bool true "$plist"
plutil -insert NSSupportsAutomaticGraphicsSwitching -bool true "$plist"

codesign --force --sign - "$stage_bundle"
codesign --verify --deep --strict "$stage_bundle"

publish_bundle() (
    lockf -t 30 9
    restore_previous() {
        if [ -d "$previous_bundle" ] && [ ! -e "$bundle_path" ] && [ ! -L "$bundle_path" ]; then
            mv -h "$previous_bundle" "$bundle_path"
        fi
    }
    trap restore_previous EXIT
    trap 'exit 1' HUP INT TERM

    if [ -e "$bundle_path" ] || [ -L "$bundle_path" ]; then
        if [ -L "$bundle_path" ] || [ "$(plutil -extract CFBundleIdentifier raw "$bundle_path/Contents/Info.plist" 2>/dev/null || :)" != "$bundle_id" ]; then
            echo "A different item already exists at $bundle_path" >&2
            exit 1
        fi
        mv -h "$bundle_path" "$previous_bundle"
    fi
    mv -h "$stage_bundle" "$bundle_path"
    rm -rf -- "$previous_bundle"
)

publish_bundle 9>> "$dist_dir/.building-studio.lock"
echo "Packaged $bundle_path ($profile)"
