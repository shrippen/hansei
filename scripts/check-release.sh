#!/usr/bin/env bash
# Release gate: builds what ships and fails if demo code or data got in.
#   scripts/check-release.sh [version]
# The demo exists only with the feature `demo` and `-DHANSEI_DEMO=ON`; releases use neither.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="${1:-dev}"
OUT="$(mktemp -d)"
trap 'rm -rf "${OUT}"' EXIT

cargo test --workspace --locked --quiet
HANSEI_VERSION="${VERSION}" cargo install --path crates/hansei --root "${OUT}" --locked --no-track --quiet

# The program: no demo command, no demo world, no scripted AI.
for marker in "hansei-demo" "Studio Weber" "studio-ki" "it_docs" "demo --lang"; do
    if strings "${OUT}/bin/hansei" | grep -q -- "${marker}"; then
        echo "check-release: demo marker '${marker}' found in hansei" >&2
        exit 1
    fi
done
if "${OUT}/bin/hansei" demo prepare >/dev/null 2>&1; then
    echo "check-release: the release binary knows the demo command" >&2
    exit 1
fi

# KDE app: default options, no screenshot runner.
cmake -S kde -B "${OUT}/kde" -DCMAKE_BUILD_TYPE=Release -G Ninja >/dev/null
cmake --build "${OUT}/kde" >/dev/null
for marker in "ScreenshotRunner" "SHOT_PLAN" "ShotPlan"; do
    if strings "${OUT}/kde/bin/hansei-kde" | grep -q -- "${marker}"; then
        echo "check-release: demo marker '${marker}' found in hansei-kde" >&2
        exit 1
    fi
done
echo "check-release: ok (${VERSION})"
