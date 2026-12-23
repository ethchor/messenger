#!/usr/bin/env bash
# Packs the connector for Claude Desktop as a desktop extension, a file that
# installs with a double click (docs/CONNECT-CLAUDE.md). It runs on Macs, with
# Apple silicon and Intel:
#
#   scripts/make-mcpb.sh           # → build/Messenger-for-Claude-<version>.mcpb
#   scripts/make-mcpb.sh --debug   # quicker, for this Mac only
#
# The program is signed to run as-is. With SIGN_AS naming a "Developer ID
# Application" identity from your Keychain, it's signed with that.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/build"
export PATH="$HOME/.cargo/bin:$PATH"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$OUT" "$STAGE/server"

if [ "${1:-}" = "--debug" ]; then
  cargo build --quiet --manifest-path "$ROOT/Cargo.toml" -p messenger-cli
  cp "$ROOT/target/debug/messenger" "$STAGE/server/messenger"
else
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --manifest-path "$ROOT/Cargo.toml" -p messenger-cli --target "$target"
  done
  lipo -create "$ROOT"/target/{aarch64,x86_64}-apple-darwin/release/messenger -output "$STAGE/server/messenger"
fi
sign=(--force --identifier com.qwantarc.messenger.connector)
[ -z "${SIGN_AS:-}" ] || sign+=(--options runtime --timestamp)
codesign "${sign[@]}" --sign "${SIGN_AS:--}" "$STAGE/server/messenger"

cp "$ROOT/crates/cli/mcpb/manifest.json" "$STAGE/"
cp "$ROOT/apple/Messenger/Assets.xcassets/AppIcon.appiconset/icon-mac-512@1x.png" "$STAGE/icon.png"
VERSION="$(plutil -extract version raw -o - "$STAGE/manifest.json")"
FILE="$OUT/Messenger-for-Claude-$VERSION.mcpb"
rm -f "$FILE"
# A plain zip keeps the program runnable. -D: Claude's unpacker takes an entry
# for a folder for a file, and gives up.
(cd "$STAGE" && zip -q -X -D -r "$FILE" manifest.json icon.png server)
echo "$FILE"
