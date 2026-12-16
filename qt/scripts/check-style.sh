#!/usr/bin/env bash
# Style-token gate for the QML frontend (see docs/styling.md).
# Centralization is enforced here because qmllint has no rule for it:
# raw colors, type sizes, durations and icon sizes must come from
# Theme.qml tokens, not literals. Fails (exit 1) listing violations.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
UI_DIR="$ROOT/qt/src/ui"
fail=0

if ! command -v rg >/dev/null 2>&1; then
    echo "style: rg is required but not found in PATH" >&2
    exit 1
fi

# Run one scan. rg exit 1 means "no matches" (empty result, success);
# any other failure (missing dir, bad pattern, ...) aborts the gate.
scan() {
    local pattern="$1"
    local output
    local status=0
    output=$(rg -n "$pattern" "$UI_DIR" -g '*.qml' 2>/dev/null) || status=$?
    if [ "$status" -gt 1 ]; then
        echo "style: rg scan failed (exit $status) for pattern: $pattern" >&2
        exit 1
    fi
    printf '%s' "$output"
}

check() {
    local label="$1"; local pattern="$2"
    local hits
    hits=$(scan "$pattern")
    if [ -n "$hits" ]; then
        echo "style: $label -- use a Theme token (see docs/styling.md):"
        echo "$hits"
        fail=1
    fi
}

# Raw hex colors are only allowed as token definitions in Theme.qml.
hits=$(scan '"#[0-9a-fA-F]{3,8}"' | grep -v '/theme/Theme\.qml:' || true)
if [ -n "$hits" ]; then
    echo "style: raw hex color outside Theme.qml -- add a token there:"
    echo "$hits"
    fail=1
fi

check "literal font.pixelSize" 'font\.pixelSize:\s*[0-9]'
check "literal animation duration" 'duration:\s*[0-9]'
check "literal iconSize" 'iconSize:\s*[0-9]'

# QML-registered C++ classes cannot be `final`: QQmlElement<T> inherits from T,
# which MSVC rejects with error C3246 even though GCC accepts it.
qml_headers=$(rg -l 'QML_ELEMENT|QML_SINGLETON|QML_ATTACHED|QML_NAMED_ELEMENT' "$ROOT/qt/src" -g '*.h' 2>/dev/null) || {
    status=$?
    [ "$status" -le 1 ] || { echo "style: rg scan failed (exit $status) for QML headers" >&2; exit 1; }
}
if [ -n "$qml_headers" ]; then
    mapfile -t qml_header_list <<< "$qml_headers"
    final_hits=$(rg -n '^\s*(class|struct)\s+\w+\s+final\b' "${qml_header_list[@]}" 2>/dev/null) || {
        status=$?
        [ "$status" -le 1 ] || { echo "style: rg scan failed (exit $status) for final QML classes" >&2; exit 1; }
    }
    if [ -n "$final_hits" ]; then
        echo "style: QML-registered classes must not be 'final' (breaks MSVC QQmlElement<T>):"
        echo "$final_hits"
        fail=1
    fi
fi

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "style: OK"
