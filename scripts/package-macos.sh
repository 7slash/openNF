#!/bin/bash
# Build a local, ad hoc signed bundle without launching or installing it.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $(uname -s) != Darwin ]]; then
    echo "Packaging requires macOS and the Xcode command line tools." >&2
    exit 1
fi
case ${1:-release} in
    debug|--debug) profile=dev; directory=debug ;;
    release|--release) profile=release; directory=release ;;
    *) echo "Usage: $0 [debug|release]" >&2; exit 2 ;;
esac

target=${CARGO_BUILD_TARGET:-$(rustc --print host-tuple)}
if [[ $target != *-apple-darwin ]]; then
    echo "Expected a macOS Rust target, got $target." >&2
    exit 1
fi
cargo build --locked --bin opennf --profile "$profile"
metadata=$(cargo metadata --locked --format-version 1 --no-deps)
version=$(plutil -extract packages.0.version raw -o - - <<<"$metadata")
target_dir=$(plutil -extract target_directory raw -o - - <<<"$metadata")
binary="$target_dir/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}$directory/opennf"

mkdir -p dist
output="$PWD/dist/openNF.app"
stage=$(mktemp -d "$PWD/dist/.opennf.XXXXXXXX")
cleanup_package() {
    if [[ -d "$stage/previous.app" && ! -e "$output" ]]; then
        mv "$stage/previous.app" "$output" || return 1
    fi
    rm -rf "$stage"
}
trap cleanup_package EXIT

app="$stage/openNF.app"
resources="$app/Contents/Resources"
plist="$app/Contents/Info.plist"
mkdir -p "$resources" "$app/Contents/MacOS"
cp -X "$binary" "$app/Contents/MacOS/opennf"
cp -X packaging/Info.plist "$plist"
# Apple version keys accept numeric components only.
plutil -insert CFBundleShortVersionString -string "${version%%[-+]*}" "$plist"
plutil -insert CFBundleVersion -string "${version%%[-+]*}" "$plist"
plutil -lint "$plist"
packaging/macos-icon.sh assets/icon.svg "$resources/openNF.icns"

if [[ -f THIRD_PARTY.md ]]; then
    cp -X THIRD_PARTY.md "$resources/"
fi
if [[ -f scripts/notices.py ]]; then
    python3 scripts/notices.py --target "$target" > "$resources/THIRD-PARTY.txt"
fi

codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose=2 "$app"

# Replace only a prior openNF build, after the replacement has passed validation.
if [[ -e "$output" || -L "$output" ]]; then
    if [[ -L "$output" || $(plutil -extract CFBundleIdentifier raw -o - "$output/Contents/Info.plist") != local.opennf.desktop ]]; then
        echo "Refusing to replace an unrelated item at $output." >&2
        exit 1
    fi
    mv "$output" "$stage/previous.app"
fi
mv "$app" "$output"
printf 'Built openNF %s (%s) at %s\n' "$version" "$directory" "$output"
