#!/bin/bash
# Convert the project's vector artwork to a full macOS iconset without opening a GUI.
set -euo pipefail
source_svg=${1:?Expected a source SVG}
output=${2:?Expected an output .icns file}
work=$(mktemp -d -t opennf-icon)
trap 'rm -rf "$work"' EXIT
iconset="$work/openNF.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=
        if [[ $scale == 2 ]]; then suffix=@2x; fi
        pixels=$((size * scale))
        sips --setProperty format png --resampleHeightWidth "$pixels" "$pixels" "$source_svg" \
            --out "$iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil --convert icns --output "$output" "$iconset"
