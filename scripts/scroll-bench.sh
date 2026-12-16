#!/bin/bash
# Exercise a real offscreen GPUI Metal window. All files, preferences and
# catalogs live in a disposable directory. Never open the user's library.
set -euo pipefail
if [[ $# -gt 0 && ( $# -ne 2 || $1 != --window ) ]]; then
    echo "Usage: $0 [--window OUTPUT.csv]" >&2
    exit 2
fi
if [[ $# -eq 2 ]]; then
    output=$2
    if [[ $output != /* ]]; then output="$PWD/$output"; fi
    if [[ -e $output ]]; then echo "$output already exists" >&2; exit 1; fi
fi
cd "$(dirname "$0")/.."
if [[ $(uname -s) != Darwin ]]; then
    echo "This offscreen renderer uses macOS Metal." >&2
    exit 1
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/opennf-bench.XXXXXXXX")
worker=""
cleanup() {
    if [[ -n $worker ]]; then wait "$worker" || true; fi
    rm -rf -- "$work"
}
trap cleanup EXIT
# Use the Cargo artifact path. The visual harness must be present.
cargo build --release --features visual-test --locked --bin opennf
target=$(cargo metadata --locked --no-deps --format-version 1 | plutil -extract target_directory raw -o - -)
cp "$target/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release/opennf" "$work/visual"
export OPENNF_DATA_DIR="$work/library" OPENNF_RENDER="$work/frame.png"
unset OPENNF_TEST_FOLDER OPENNF_KEYS OPENNF_QUERY OPENNF_DIALOG OPENNF_SCROLL_FRAMES OPENNF_SCROLL_PX OPENNF_WIDTH OPENNF_HEIGHT OPENNF_SCROLL_COAST
mkdir "$work/images" "$work/background"
# Write original, plain PPM fixtures. Hard links keep the source small. The
# scanner reads each path individually and writes a separate offline preview.
python3 - "$work/images" "$work/background" <<'PY'
import os, pathlib, sys
root, background = map(pathlib.Path, sys.argv[1:])
for n in range(18):
    path = root / f"Study {n:02} - 000.ppm"
    with path.open("wb") as out:
        out.write(b"P6\n800 560\n255\n")
        for y in range(560):
            out.write(bytes(((y // 3 + n * 9) % 256, (y + n * 3) % 256, 220 - y // 3)) * 800)
    for i in range(1, 100):
        os.link(path, root / f"Study {n:02} - {i:03}.ppm")
    # Give the concurrent scanner enough work to cover the last view as well.
    for i in range(160):
        os.link(path, background / f"Frame {n:02} - {i:03}.ppm")
PY
OPENNF_TEST_FOLDER="$work/images" "$work/visual"
sqlite3 "$OPENNF_DATA_DIR/catalog.sqlite3" "UPDATE items SET tags='Label '||id, favorite=id%7=0, rating=id%6 WHERE id<=1200"
if [[ $# -eq 2 ]]; then
    sqlite3 "$OPENNF_DATA_DIR/preferences.sqlite3" "INSERT OR REPLACE INTO settings VALUES('zoom','1')"
    python3 scripts/scroll-window.py "$work/probe" "$output"
    exit
fi
sqlite3 "$OPENNF_DATA_DIR/preferences.sqlite3" "INSERT OR REPLACE INTO settings VALUES('zoom','0')"
# A separate catalog builder keeps real disk and CPU work concurrent even
# though GPUI's simulated executor drains its own tasks between timed frames.
OPENNF_DATA_DIR="$work/other" OPENNF_TEST_FOLDER="$work/background" OPENNF_RENDER="$work/other.png" "$work/visual" &
worker=$!
export OPENNF_WIDTH=2560 OPENNF_HEIGHT=1440 OPENNF_SCROLL_FRAMES=180 OPENNF_SCROLL_PX=72
for mode in 1 2 3 4 5; do
    OPENNF_KEYS="cmd-$mode" "$work/visual"
    if ! kill -0 "$worker" 2>/dev/null; then
        echo "Concurrent scan finished by the end of mode $mode" >&2
    fi
done
wait "$worker"
worker=""
# Force jumps faster than Grid can upload full textures. Every fixture
# has a saved preview, so even the first paint must have image content.
for mode in 1 2 3 4 5; do
    OPENNF_KEYS="cmd-$mode" OPENNF_SCROLL_FRAMES=32 OPENNF_SCROLL_PX=360 "$work/visual"
done
# Separately measure motion between input events, starting each viewport at
# the top. These tests advance GPUI's clock, independent of the host monitor.
unset OPENNF_SCROLL_FRAMES OPENNF_SCROLL_PX
for mode in 1 2 3 4 5; do
    OPENNF_KEYS="cmd-$mode" OPENNF_SCROLL_COAST=1 "$work/visual"
done
