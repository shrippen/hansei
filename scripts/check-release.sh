#!/usr/bin/env bash
# Release gate: builds what ships and fails if demo code or data got in.
#   scripts/check-release.sh [version]
# The demo exists only with the feature `demo` and `-DHANSEI_DEMO=ON`; releases use neither.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="${1:-dev}"
OUT="$(mktemp -d)"
trap 'rm -rf "${OUT}"' EXIT

has() { # PROGRAM TEXT
    # Not grep -q: it stops at the first hit, strings dies of SIGPIPE and pipefail calls that a miss.
    strings "$1" | grep -- "$2" >/dev/null
}

# Fails if PROGRAM holds a marker. Every build holds KNOWN: without it the search itself is broken.
refuse() { # PROGRAM KNOWN MARKER...
    local program="$1" known="$2" marker
    shift 2
    if ! has "${program}" "${known}"; then
        echo "check-release: the search misses '${known}' in $(basename "${program}")" >&2
        exit 1
    fi
    for marker in "$@"; do
        if has "${program}" "${marker}"; then
            echo "check-release: demo marker '${marker}' found in $(basename "${program}")" >&2
            exit 1
        fi
    done
}

cargo test --workspace --locked --quiet
HANSEI_VERSION="${VERSION}" cargo install --path crates/hansei --root "${OUT}" --locked --no-track --quiet

# The program: no demo command, no demo world, no scripted AI.
refuse "${OUT}/bin/hansei" "usage: hansei" "hansei-demo" "Studio Weber" "studio-ki" "it_docs" "DEMO_TODAY"
if "${OUT}/bin/hansei" demo prepare >/dev/null 2>&1; then
    echo "check-release: the release binary knows the demo command" >&2
    exit 1
fi

# KDE app: default options, no screenshot runner.
cmake -S kde -B "${OUT}/kde" -DCMAKE_BUILD_TYPE=Release -G Ninja >/dev/null
cmake --build "${OUT}/kde" >/dev/null
refuse "${OUT}/kde/bin/hansei-kde" "HANSEI_CONFIG" "SHOT_PLAN" "SHOT_DIR" "ShotPlan"
echo "check-release: ok (${VERSION})"
