#!/usr/bin/env bash
# Tries Claude Desktop's extension the way Claude Desktop runs it: unpacks it
# with Anthropic's own tool, starts the program with the extension's settings,
# and sees that it can keep its key in the Keychain. It uses a folder and a
# Keychain item of its own, and removes both. Needs Node, for npx.
#
#   scripts/make-mcpb.sh && scripts/try-mcpb.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FILE="${1:-$(ls "$ROOT"/build/Messenger-for-Claude-*.mcpb)}"
DIR="$(mktemp -d)"
trap 'rm -rf "$DIR"' EXIT
fail() { echo "error: $1" >&2; exit 1; }

mcpb() { npx --yes @anthropic-ai/mcpb@2.1.2 "$@"; }
mcpb unpack "$FILE" "$DIR/extension"
mcpb validate "$DIR/extension"
PROGRAM="$DIR/extension/server/messenger"
echo "runs on: $(lipo -archs "$PROGRAM")"

export MESSENGER_CONNECTOR_DATA="$DIR/data"
tools() {
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"try","version":"1"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' |
    MESSENGER_CONNECTOR_SERVER="$1" MESSENGER_CONNECTOR_READ_ONLY="$2" "$PROGRAM" mcp
}
all="$(tools https://qchat.qwantarc.com false)"
reading="$(tools '' true)"
[[ "$all" == *read_chat* && "$all" == *send_message* ]] || fail "it doesn't list its tools"
[[ "$reading" == *read_chat* && "$reading" != *send_message* ]] || fail "\"Only read\" still offers to send"

# Nothing answers at this address, so it gets no further than making its key
# and its database, which only that key opens again.
export MESSENGER_CONNECTOR_SERVER=http://127.0.0.1:9
in_keychain() { security find-generic-password -s "Messenger Connector" -a "$DIR/data" >/dev/null 2>&1; }
if "$PROGRAM" mcp --no-browser connect; then fail "it connected to nothing"; fi
in_keychain || fail "its key isn't in the Keychain"
"$PROGRAM" mcp status
"$PROGRAM" mcp forget
if in_keychain; then fail "it left its key in the Keychain"; fi
echo "The extension works."
