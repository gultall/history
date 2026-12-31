#!/bin/shell
# Usage: shell source-audit.sh ROOT LITERAL
cd -- "$1" || exit "$?"
grep -r -l -F -- "$2" .
