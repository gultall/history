#!/bin/shell
# Usage: shell stage-manifest.sh ROOT INPUT1 INPUT2
cd -- "$1" || exit "$?"
sha256sum -- "$2" "$3"
