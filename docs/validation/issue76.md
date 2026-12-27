# Issue #76 外部 Agent 接入验收

## 验收范围

2026-12-15 在 Windows 10 x64 和 macOS arm64 上，Claude Code、Codex 和 DeepSeek Harness 都通过本机 MCP 服务调用了 `whoami`。Windows 上已登录的 Claude Code 由真实模型发起调用。下文分别列出客户端调用和桌面应用内「测试连接」的结果。

为保留桌面上已启用的 Agent 和只显示一次的令牌，客户端补测使用 `c8d12c9` 的 Rust 服务和应用生成的配置片段。服务、登记、审计和配置片段的代码与 QA 1965 对应的 `7928c1e` 一致。每轮在 `127.0.0.1` 的临时端口启动独立实例，使用临时 SQLite 数据库和内存凭据存储。为各客户端登记独立的只读身份，只在对应进程中设置令牌环境变量。核对返回的名称、客户端、平台和 `read` 权限，确认该实例只有一条对应身份的 `whoami` 成功审计。

## macOS

[PR #105](https://github.com/Bald-M/TradeQuill/pull/105) 记录了 macOS 桌面和卖家精灵真实授权的验收。Claude Code 2.1.287 已连接，Codex 0.169.0 和 DeepSeek Harness 0.2.1-rc.5 由模型调用了 `whoami`。各客户端的登记方式见 [Agent 接入](../agent-access.md#真实客户端验收记录)。

2026-12-15 客户端补测结果如下。

| 客户端           | 版本       | 调用方式                                                                                     |
| ---------------- | ---------- | -------------------------------------------------------------------------------------------- |
| Claude Code      | 2.1.332    | 运行 CLI，本机模拟的模型响应指定调用 `mcp__tradequill__whoami`                               |
| Codex            | 0.177.4    | 建立临时只读会话，通过 `app-server` 的 `mcpServer/tool/call` 直接调用                        |
| DeepSeek Harness | 0.3.0-rc.2 | 用 Node.js 24.22.3 运行 `dsh headless`，本机模拟的模型响应指定调用 `mcp__tradequill__whoami` |

本表只记录真实客户端与 Rust 服务之间的通信，未调用云端模型。修复后桌面应用的结果单列在文末。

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

### 12 月 11 日与 14 日的客户端登记

| 客户端           | 版本                | 结果                                                                                                                                                                                                    |
| ---------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Code      | 2.1.341（npm 全局） | 隔离的 `CLAUDE_CONFIG_DIR` 下运行页面生成的 `claude mcp add` 原样命令，令牌只放在当前进程的 `TRADEQUILL_TOKEN_CLAUDE`；`claude mcp list` 显示 `✓ Connected`，写出的配置里请求头为变量引用、不含令牌明文 |
| Codex            | 0.177.1（npm 全局） | 隔离的 `CODEX_HOME` 下运行页面生成的 `codex mcp add`，写出的 `config.toml` 与页面片段逐字一致；`codex mcp list` 显示 `enabled`、`Bearer token`                                                          |
| DeepSeek Harness | —                   | 当时未安装，12 月 15 日已补测                                                                                                                                                                           |

验收后删除了临时配置目录和进程环境变量；用户自己的 Claude Code、Codex 配置未被创建或修改。

### 卖家精灵无效授权与清除

- 粘贴占位值后输入框显示为掩码；保存后显示「已保存授权」并清空输入框，凭据管理器出现 `sellersprite.com.tradequill.desktop.sources`。
- 测试连接提示「卖家精灵授权无效或已过期，请更新授权」，不回显输入值。
- 「清除授权」后状态回到「未保存授权」，凭据管理器里该条目消失。

### 2026-12-15 桌面应用复测

在同一台 Windows 验收机上核对了运行中的 QA 1965 应用。切换到浅色主题后，窗口化页面显示本机服务运行中，地址为 `http://127.0.0.1:47823/mcp`。在端口输入框按 Tab，焦点移动到「新建 Agent」并显示焦点环。打开新建弹窗后可编辑名称，按 Esc 取消，已登记列表未新增记录。

确认 `127.0.0.1:47823` 的监听进程就是 QA 1965。页面「测试连接」返回「Claude Code · Windows，只读」，耗时 39 ms。刷新后的「最近调用」新增 1 条 `whoami` 成功记录，服务端耗时 1 ms。此次调用由应用发起。

用户在 QA 1965 中保存了卖家精灵真实授权。页面显示「已保存授权」，Windows 凭据管理器中有对应条目。「测试卖家精灵连接」显示「连接成功 · 32 个工具 · 877 ms」。本次只核对工具清单，未调用卖家精灵业务工具。验收后保留已保存的授权。

### 2026-12-15 Windows 客户端补测

| 客户端           | 版本       | 调用方式                                                                                                      | 返回的客户端、平台与权限       | 服务端耗时 |
| ---------------- | ---------- | ------------------------------------------------------------------------------------------------------------- | ------------------------------ | ---------- |
| Claude Code      | 2.1.347    | 已登录的 CLI 使用临时 MCP 配置，只允许真实模型调用一次 `mcp__tradequill__whoami`                              | `claude-code / windows / read` | 1 ms       |
| Codex            | 0.177.1    | 隔离 `CODEX_HOME`，通过 `app-server` 的 `mcpServer/tool/call` 在临时只读会话中直接调用                        | `codex / windows / read`       | 1 ms       |
| DeepSeek Harness | 0.3.0-rc.2 | 隔离 `DSH_HOME`，用 Node.js 24.22.3 运行 `dsh headless`，本机模拟的模型响应指定调用 `mcp__tradequill__whoami` | `dsh / windows / read`         | 1 ms       |

Claude Code 使用登记命令中的地址和请求头模板。Codex 使用生成的 TOML 片段。DeepSeek Harness 把生成的插件条目放入 `cordis.patch.yml` 的 `- insert:` 下。Windows 上安装此版 Harness 时需保留原生可选依赖，跳过它们会在连接 MCP 前因缺少 `node-addon-require-builtin` 或 Koffi 的 Windows 绑定而退出。

三个客户端都经过真实的 Streamable HTTP 连接。只有 Claude Code 调用了在线模型。此轮未连接桌面应用的 47823 端口，未重置原有身份，也未修改用户的客户端配置。验收后已清理临时程序、依赖和配置。

## 2026-12-15 授权状态修复复测

QA 1965 上的连接结果来自修复前的版本。新版修复了保存失败后报错被刷新清除、钥匙串读取失败时误报「未保存授权」、回读期间沿用旧状态和旧连接结果迟到的问题。

使用 `b06ef13` 的前端构建产物和同一版本的 Rust 代码制作独立调试版。只调整应用名、应用标识、窗口标题、初始尺寸和钥匙串服务名。启动窗口为 900 × 600，使用独立数据目录和钥匙串条目，不接触 QA 1965 中的真实授权。

### macOS arm64

- 在原生应用中查看浅色和深色主题。本机服务显示「运行中」，Agent 和最近调用列表都有空状态提示。从端口输入框按 Tab，焦点移到「新建 Agent」。按回车打开弹窗，按 Esc 取消后列表仍为空。
- 在授权框中输入含空格的无效占位值，按回车提交。页面保留掩码输入和无效字符提示，可再次保存。切换主题后错误仍在。
- 改用格式合法的本地占位值，按回车重试。页面显示「已保存授权」，错误消失，输入框清空，连接测试可用。清除后显示「未保存授权」，连接测试恢复禁用。未用占位值请求卖家精灵。

[空列表与键盘焦点](../assets/validation/issue76/empty-light-900.jpg) · [保存失败](../assets/validation/issue76/save-error-light-900.jpg) · [深色主题下重试成功](../assets/validation/issue76/retry-dark-900.jpg)

为复现不易观察的中间状态，另用相同的前端构建产物制作临时测试版。在这个版本的 `source_status` 中，首次读取模拟返回钥匙串错误，第二次延迟 36 秒后再读取独立的空钥匙串。测试代码没有进入产品。

- 首次读取失败时，页面显示原因和「重新读取数据源设置」，不显示「未保存授权」。
- 点击重读后，页面显示「正在读取数据源设置…」。切换到深色主题时仍在加载，没有显示授权状态或连接测试按钮。实际读取完成后才显示「未保存授权」，连接测试按钮禁用。

[模拟读取失败](../assets/validation/issue76/read-error-light-900.jpg) · [模拟慢响应时的加载提示](../assets/validation/issue76/reading-dark-900.jpg)

### Windows 10 x64

用 `cargo xwin` 交叉编译独立调试版，核对压缩包和可执行文件的 SHA-256 后在同一台验收机上运行。确认 900 × 600 窗口可以启动，关闭引导后可滚动侧栏找到「Agent 与数据源」。QA 1965 仍在运行。

### 自动化回归

`pnpm exec vitest run src/components/settings/AgentAccessCard.test.tsx` 覆盖写入失败后重试并测试连接、清除失败后重试、清除成功后延迟回读和回读失败、系统钥匙串不可读，以及已清除授权的连接结果迟到。测试在 IPC 边界模拟返回值，不依赖真实密钥。回读失败时只重试读取，不重复清除。

## 未验证

- 修复后的 Windows 授权表单尚未完成手动重试。Windows 上真实授权的连接结果见上文 QA 1965 桌面应用复测。
