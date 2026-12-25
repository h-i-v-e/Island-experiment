#!/bin/sh
# Build a standalone cdylib or check an existing one supplied on the command line.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
case "$(uname -s)" in
    Darwin) suffix=dylib ;;
    Linux) suffix=so ;;
    *) echo "This test uses the macOS or Linux dynamic loader." >&2; exit 1 ;;
esac

if [ "$#" -eq 0 ]; then
    target=${CARGO_TARGET_DIR:-"$root/target"}
    cargo build --manifest-path "$root/Cargo.toml" --lib --no-default-features \
        --locked --release --target-dir "$target"
    library="$target/release/libmotu_flag.$suffix"
elif [ "$#" -eq 1 ]; then
    library=$1
else
    echo "Usage: $0 [path-to-library]" >&2
    exit 2
fi

case "$library" in /*) ;; *) library="$PWD/$library" ;; esac
work=$(mktemp -d "${TMPDIR:-/tmp}/motu-flag.XXXXXXXX")
trap 'rm -f "$work/check"; rmdir "$work"' EXIT
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I "$root/include" \
    "$root/tests/native_smoke.c" -o "$work/check" -pthread -ldl
(cd "$work" && ./check "$library")
