#!/usr/bin/env bash
# Build the app from this checkout and install it in /Applications, replacing the one there.
#
#   npm run install:mac
#
# The old app is deleted, not kept. Needs Xcode Command Line Tools, rustup, Node and CMake
# (docs/macos.md#building-from-source).
set -euo pipefail

cd "$(dirname "$0")/.."

# rustup puts cargo in ~/.cargo/bin, which a shell started before the install may not have.
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null; then
	echo "cargo not found. Install Rust from https://rustup.rs, then run this again." >&2
	exit 1
fi

NAME="Live Translation.app"
BUILT="src-tauri/target/release/bundle/macos/$NAME"
TARGET="/Applications/$NAME"

if [[ "$(uname -s)" != "Darwin" ]]; then
	echo "This installs a Mac app: run it on a Mac." >&2
	exit 1
fi

if pgrep -f "$TARGET/Contents/MacOS/" >/dev/null; then
	echo "Live Translation is running. Quit it, then run this again." >&2
	exit 1
fi

# The Cohere helper first, then the app that bundles it. CI=true skips the disk image's Finder
# layout, which waits for an answer in a script.
node scripts/build-transcribe-helper.mjs aarch64-apple-darwin
CI=true npm run tauri build -- --bundles app --config src-tauri/tauri.cohere.conf.json

if [[ ! -d "$BUILT" ]]; then
	echo "The build did not make $BUILT" >&2
	exit 1
fi

rm -rf "$TARGET"
ditto "$BUILT" "$TARGET"
# Built here, not downloaded, but clear the flag in case a copy ever picked it up.
xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null || true

echo "Installed: $TARGET"
