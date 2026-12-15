#!/bin/sh
set -eu

crate_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$crate_dir/package-macos.sh" --output-dir /Applications "$@"
