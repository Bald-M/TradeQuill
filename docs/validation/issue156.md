# #156 沟通分析英文日期验收

[Issue 原文](https://github.com/Bald-M/TradeQuill/issues/156)的 F1 曾在 [#19 Windows 验收](issue19.md)中因数字 3 被拒。#158 已让英文月份可译为中文月份。本次从 `9407919` 复测，重点核对日期上下文与数量、价格的隔离。

## 复测方法

在 TradeQuill 设置中启用可用模型并保存凭据。仓库根目录执行以下命令。第二条会尝试向已配置的模型发起一次请求，可能产生费用，默认测试和 CI 会跳过它。

```sh
cargo test --manifest-path src-tauri/Cargo.toml --locked ai::generation::conversation
sh scripts/check-conversation-date.sh
```

脚本在 macOS 默认读取应用设置目录，其他环境通过 `TRADEQUILL_DATA_DIR` 指定设置目录。测试位于 `src-tauri/src/ai/generation/conversation/tests.rs` 的 `issue156_live_conversation`。使用桌面命令 `analyze_conversation` 同一套 Rust 流程，调用 `prepare`、`generation::plan`（系统钥匙串）、`conversation::run`（请求、解析、引用与数字校验）。不关联客户或询盘，背景为空。只使用以下合成对话。

```text
Buyer: Hi, we are looking for 500ml stainless steel vacuum flasks with our logo printed.
Me: Sure, what quantity do you need?
Buyer: 3000 pcs for the first order. We need them delivered to Hamburg before March 15.
Buyer: Our target price is USD 4.20 per piece, FOB Ningbo.
```

断言分析预览中包含「3月15日」、英文原文 March 15、3000 和 4.20（忽略空白）。测试只打印模型、时间和 token 计数。此项不覆盖桌面界面、Windows 实机或其他模型。

## 本次结果

2026-12-25，macOS 15.2 arm64。修复前新增的 Rust 回归测试失败，原文 `We may order 200 pcs. Deliver by March 15 or April 20.` 被错误地当成「5月15日」的依据。修复后测试要求月日成对匹配，拒绝「5月15日」「3月20日」和「3月15件」，也拒绝正确日期旁夹带的 3 件、USD 3、3 元、USD 3.50、50000 件或 50000.50 元。

2026-12-26，macOS 15.2 arm64。在 `7dd9194` 上复现了句末数量被当成日期、跨月范围错配、金额被当成月份及询盘换行后日月倒序被拒。修复后 `cargo test --manifest-path src-tauri/Cargo.toml --locked --lib ai::generation` 通过 34 项，真实模型用例默认跳过。新增用例还覆盖模型把原文换行改为空格的引用、缩写句点、月份与旬、取消勾选后不能引用询盘。此次未重复调用收费模型。

### 真实模型验收通过

2026-12-25 22:34:42–22:35:29（北京时间），DeepSeek `deepseek-v4-pro` 一次通过，耗时 47.52 秒，输入 493 token，输出 2278 token。原合成对话通过实际沟通分析请求及解析，预览包含「3月15日」、March 15、3000 和 4.20。此前默认模型尝试曾在钥匙串读取阶段中止，随后一次请求返回 HTTP 429，没有取得预览或用量。

本次使用临时设置目录选择 Issue 指定的 DeepSeek 和系统钥匙串中已有的该服务凭据，未改应用原设置。以下命令复现相同选择，需预先保存该服务凭据。只在确认发送时执行。

```sh
(
  set -eu
  dir=$(mktemp -d)
  trap 'rm -f "$dir/ai-settings.json"; rmdir "$dir"' EXIT
  printf '%s\n' '{"enabled":true,"provider":"deepseek","model":"deepseek-v4-pro"}' > "$dir/ai-settings.json"
  TRADEQUILL_DATA_DIR="$dir" sh scripts/check-conversation-date.sh
)
```
