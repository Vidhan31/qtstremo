#!/usr/bin/env python3
"""Conservatively decide which CodeQL languages must run for a change set.

Fails open (runs both Rust and C++) on schedule, workflow_dispatch, missing
diff ranges, git errors, empty diffs, or any path not proven irrelevant to a
given language.
"""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import PurePosixPath

NON_RUST_EXACT = {
    ".editorconfig",
    ".pre-commit-config.yaml",
    ".yamllint.yml",
    "qt/.clang-format",
    "qt/.clang-tidy",
    "qt/.qmlformat.ini",
    "qt/.qmllint.ini",
}

NON_RUST_PREFIXES = (
    "docs/",
    "packaging/",
    "qt/assets/",
    "qt/src/",
    "qt/tests/",
)

NON_CPP_EXACT = {
    ".config/nextest.toml",
    ".editorconfig",
    ".pre-commit-config.yaml",
    ".yamllint.yml",
    "clippy.toml",
    "deny.toml",
    "rustfmt.toml",
}

# Pure Rust crates that do not emit C++ headers consumed by stremio_qt_ui.
# qt-bridge is intentionally excluded here because CXX generates C++ headers
# from qt-bridge/src/lib.rs.
NON_CPP_PREFIXES = (
    "bindings/",
    "client-core/",
    "core-env/",
    "credential-store/",
    "docs/",
    "enginefs/",
    "packaging/",
    "server-connector/",
    "server/",
    "stream-ranking/",
)

ZERO_SHA = "0" * 40


def normalize(path: str) -> str:
    return PurePosixPath(path.strip()).as_posix().lstrip("./")


def is_markdown(path: str) -> bool:
    return path.lower().endswith(".md")


def is_non_rust(path: str) -> bool:
    return (
        is_markdown(path)
        or path in NON_RUST_EXACT
        or path.startswith(NON_RUST_PREFIXES)
    )


def is_non_cpp(path: str) -> bool:
    return (
        is_markdown(path)
        or path in NON_CPP_EXACT
        or path.startswith(NON_CPP_PREFIXES)
    )


def classify(paths: list[str]) -> tuple[bool, bool]:
    cleaned = [normalize(p) for p in paths if p.strip()]
    if not cleaned:
        return True, True
    rust = any(not is_non_rust(p) for p in cleaned)
    cpp = any(not is_non_cpp(p) for p in cleaned)
    return rust, cpp


def git_changed_files(base: str, head: str) -> list[str] | None:
    if not base or not head or base == ZERO_SHA or head == ZERO_SHA:
        return None
    try:
        proc = subprocess.run(
            ["git", "diff", "--name-only", f"{base}...{head}"],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.CalledProcessError) as exc:
        print(f"codeql-changes: git diff failed ({exc}); failing open.", file=sys.stderr)
        return None
    return proc.stdout.splitlines()


def write_outputs(rust: bool, cpp: bool, reason: str) -> None:
    rust_str = "true" if rust else "false"
    cpp_str = "true" if cpp else "false"
    print(f"codeql-changes: rust={rust_str} cpp={cpp_str} ({reason})")
    out_path = os.environ.get("GITHUB_OUTPUT")
    if out_path:
        with open(out_path, "a", encoding="utf-8") as handle:
            handle.write(f"rust={rust_str}\ncpp={cpp_str}\n")


def main(argv: list[str]) -> int:
    if len(argv) > 1 and argv[1] == "--paths":
        paths = argv[2:]
        rust, cpp = classify(paths)
        write_outputs(rust, cpp, f"{len(paths)} explicit paths")
        return 0

    event = os.environ.get("GITHUB_EVENT_NAME", "")
    if event not in {"pull_request", "push"}:
        write_outputs(True, True, f"event={event or 'unknown'}")
        return 0

    base = os.environ.get("DIFF_BASE", "")
    head = os.environ.get("DIFF_HEAD", "")
    paths = git_changed_files(base, head)
    if paths is None or not paths:
        write_outputs(True, True, "missing or empty diff")
        return 0

    rust, cpp = classify(paths)
    write_outputs(rust, cpp, f"{len(paths)} changed files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
