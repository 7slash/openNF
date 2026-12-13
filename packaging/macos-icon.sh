#!/bin/bash
# Compile the layered icon and use Apple's generated bundle keys for both formats.
set -euo pipefail
icon=${1:?Expected an Icon Composer project}
resources=${2:?Expected the bundle Resources directory}
plist=${3:?Expected the staged Info.plist}
work=$(mktemp -d -t opennf-icon)
trap 'rm -rf "$work"' EXIT
xcrun actool "$icon" --compile "$resources" --platform macosx --target-device mac \
    --minimum-deployment-target "${MACOSX_DEPLOYMENT_TARGET:-11.0}" \
    --app-icon "$(basename "$icon" .icon)" --output-partial-info-plist "$work/icon.plist" \
    --output-format human-readable-text
/usr/libexec/PlistBuddy -c "Merge '$work/icon.plist'" "$plist"
