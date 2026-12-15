#!/usr/bin/env bash
# Style-token gate for the QML frontend (see docs/styling.md).
# Centralization is enforced here because qmllint has no rule for it:
# raw colors, type sizes, durations and icon sizes must come from
# Theme.qml tokens, not literals. Fails (exit 1) listing violations.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
UI_DIR="$ROOT/qt/src/ui"
fail=0

check() {
    local label="$1"; local pattern="$2"; local extra="${3:-}"
    local hits
    hits=$(rg -n "$pattern" "$UI_DIR" -g '*.qml' $extra 2>/dev/null || true)
    if [ -n "$hits" ]; then
        echo "style: $label -- use a Theme token (see docs/styling.md):"
        echo "$hits"
        fail=1
    fi
}

# Raw hex colors are only allowed as token definitions in Theme.qml.
hits=$(rg -n '"#[0-9a-fA-F]{3,8}"' "$UI_DIR" -g '*.qml' 2>/dev/null | grep -v '/theme/Theme\.qml:' || true)
if [ -n "$hits" ]; then
    echo "style: raw hex color outside Theme.qml -- add a token there:"
    echo "$hits"
    fail=1
fi

check "literal font.pixelSize" 'font\.pixelSize:\s*[0-9]'
check "literal animation duration" 'duration:\s*[0-9]'
check "literal iconSize" 'iconSize:\s*[0-9]'

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "style: OK"
