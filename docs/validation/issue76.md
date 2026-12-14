# Issue #76 外部 Agent 接入验收

macOS 桌面与三种真实客户端（Claude Code 2.1.287、Codex 0.169.0、DeepSeek Harness 0.2.1-rc.5）、卖家精灵真实授权的验收记录在 PR #105。本文记录 Windows 实机部分。

## Windows 实机

2026-12-11 与 2026-12-14，Windows 10 x64（19044）。受测代码 `7928c1e`，只把应用名和标识改为 `TradeQuill QA 1965` / `com.tradequill.issue1965.qa`，安装在独立目录（#19 验收时安装的同一个 QA 包）。经远程桌面操作。令牌都是验收中新建的一次性令牌，未使用真实客户凭据；卖家精灵只用明显无效的占位值测试失败路径。

### 本机 MCP 服务

- 应用启动后 `127.0.0.1:47823` 处于监听，只绑定 `127.0.0.1`；页面显示「运行中」和 `http://127.0.0.1:47823/mcp`。
- 页面在 Windows 上生成 PowerShell 片段：`[Environment]::SetEnvironmentVariable('TRADEQUILL_TOKEN_CLAUDE', …, 'User')`，登记命令里的请求头用单引号，PowerShell 不会提前展开 `${…}`。

### Agent 登记与令牌

- 新建「Claude Code · Windows」（只读）：令牌只在弹窗里显示一次，按 Esc 不关闭。
- 凭据管理器里出现 `agent-<id>.com.tradequill.desktop.agents`；扫描 QA 数据目录 277 个文件（含 `agent-access.sqlite3`），都不含令牌明文。
- 用 PowerShell 按 Streamable HTTP 发 `initialize` → `notifications/initialized` → `tools/call whoami`：返回 `claude-code / Claude Code · Windows / read / windows`，40 ms。
- 不带令牌、错误令牌：401；外站 `Origin`：403。
- 停用后同一令牌立即 403；重新启用后恢复；重置令牌后旧令牌 401。
- 页面「测试连接」：whoami 返回「Claude Code · Windows，只读」，24 ms（重新启用后 17 ms）。
- 「最近调用」列出成功调用和全部拒绝，并写明原因（缺少令牌、令牌无效、来源不允许、Agent 已停用）。外部发起的调用要在页面上操作后（如测试连接）才刷新出来。
- 重启应用后 Agent 记录和审计都在。

### 真实客户端

| 客户端           | 版本                | 结果                                                                                                                                                                                                    |
| ---------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code      | 2.1.341（npm 全局） | 隔离的 `CLAUDE_CONFIG_DIR` 下运行页面生成的 `claude mcp add` 原样命令，令牌只放在当前进程的 `TRADEQUILL_TOKEN_CLAUDE`；`claude mcp list` 显示 `✓ Connected`，写出的配置里请求头为变量引用、不含令牌明文 |
| Codex            | 0.177.1（npm 全局） | 隔离的 `CODEX_HOME` 下运行页面生成的 `codex mcp add`，写出的 `config.toml` 与页面片段逐字一致；`codex mcp list` 显示 `enabled`、`Bearer token`                                                          |
| DeepSeek Harness | —                   | 这台电脑未安装，未测                                                                                                                                                                                    |

验收后删除了临时配置目录和进程环境变量；用户自己的 Claude Code、Codex 配置未被创建或修改。

### 卖家精灵

- 粘贴占位值后输入框显示为掩码；保存后显示「已保存授权」并清空输入框，凭据管理器出现 `sellersprite.com.tradequill.desktop.sources`。
- 测试连接提示「卖家精灵授权无效或已过期，请更新授权」，不回显输入值。
- 「清除授权」后状态回到「未保存授权」，凭据管理器里该条目消失。

## 未验证

- Windows 上由模型实际调用 `whoami`：两台客户端都未登录（无 `~/.claude/.credentials.json`、`~/.codex/auth.json`），只验证到登记与连接握手。
- Windows 上的 DeepSeek Harness。
- Windows 上的卖家精灵真实授权与成功的测试连接（需用户本人粘贴授权）。
- 本次 Windows 验收未覆盖浅色主题与 900 × 600 窗口（QA 包沿用深色主题、最大化窗口）。
