#!/bin/bash
# 本机运行桌面验收：src-tauri/src/qa/run.sh [场景,场景…]，不带参数跑全部。
# QA_CARGO 可换成包装脚本，例如 QA_CARGO="cg <target 目录>"；TQ_QA_EVIDENCE 是证据目录。
set -euo pipefail
cd "$(dirname "$0")/../../.."

for script in src-tauri/src/qa/lib.js src-tauri/src/qa/scenarios/*.js; do
  node --check "$script"
done
# 界面在编译时嵌进应用；没有 dist 或源码更新过就重新构建，避免测到旧界面。
if [ ! -f dist/index.html ] || [ -n "$(find src public index.html package.json vite.config.ts \
  -newer dist/index.html -type f -print 2>/dev/null | head -1)" ]; then
  pnpm build
fi

# 用户的真实数据目录：只看修改时间，不打开。
stamp() {
  stat -f '%m %c' "$HOME/Library/Application Support/com.tradequill.desktop" 2>/dev/null || echo 无
}
before=$(stamp)
status=0
TAURI_CONFIG="$(cat src-tauri/src/qa/tauri.json)" TQ_QA_ONLY="${1:-}" \
  caffeinate -dimsu ${QA_CARGO:-cargo} test --manifest-path src-tauri/Cargo.toml --locked \
  -p tradequill --test sprint4 -- --nocapture || status=$?
if [ "$(stamp)" != "$before" ]; then
  echo "用户数据目录的修改时间变了，立即停下检查。" >&2
  status=1
fi
exit "$status"
