#!/bin/sh
# Explicit opt-in: sends only the fixed #156 synthetic dialogue to the enabled model.
set -eu
cd "$(dirname "$0")/.."
if [ -z "${TRADEQUILL_DATA_DIR:-}" ]; then
    case "$(uname -s)" in
        Darwin) TRADEQUILL_DATA_DIR="$HOME/Library/Application Support/com.tradequill.desktop" ;;
        *) echo "Set TRADEQUILL_DATA_DIR to the TradeQuill settings directory." >&2; exit 1 ;;
    esac
fi
export TRADEQUILL_DATA_DIR
cargo test --manifest-path src-tauri/Cargo.toml --locked -p tradequill --lib \
    ai::generation::conversation::tests::issue156_live_conversation -- --exact --ignored --nocapture
