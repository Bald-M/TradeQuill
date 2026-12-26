# 跟进提醒的系统通知检查（#133）

## 平台依据

[锁定版 2.3.3](https://docs.rs/crate/tauri-plugin-notification/2.3.3/source/src/desktop.rs) 与[核对时最新版 2.8.1](https://docs.rs/crate/tauri-plugin-notification/2.8.1/source/src/desktop.rs) 的桌面权限接口都固定返回 Granted。2.3.3 异步执行并忽略底层 show 结果。“已提交”仅代表插件命令成功。系统授权也不能证明用户看到横幅，专注模式、勿扰和通知样式均可能影响展示。

- macOS 用 [getNotificationSettings](<https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/getnotificationsettings(completionhandler:)>) 读取当前应用的 [authorizationStatus](https://developer.apple.com/documentation/usernotifications/unnotificationsettings/authorizationstatus)。只在打包身份匹配时判断，Denied 为关闭，Authorized 为允许。未决定、临时授权、超时或身份不符时保留说明。开发态插件使用 Terminal 身份，不能据此验收 TradeQuill。
- Windows 使用与插件相同的 [CreateToastNotifierWithId](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationmanager.createtoastnotifier) 和 [Setting](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotifier.setting)。[应用、用户、策略或清单限制](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.notificationsetting)均视为不可用。正式标识为 `com.tradequill.desktop`。[MSI](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/msi/main.wxs#L205) 和 [NSIS](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi#L949-L952) 通过开始菜单快捷方式设置 AppUserModelID。[Tauri 要求安装后验证](https://v2.tauri.app/plugin/notification/)。开发态、直接运行 target/debug 或 target/release 下的程序、查询失败时均保留说明。
- 权限随启动、窗口聚焦、恢复可见和原有定时检查刷新。明确关闭时不提交新通知，已提交但未记账的仍只补记。无法确认时按原逻辑尝试提交并去重，系统静默丢弃时仍可能有记录。

## 桌面查询与最低系统版本

`reminder_notification_setting` 是只读 Tauri IPC，不接受前端参数。命令通过 `Result` 区分成功和失败。成功时返回字符串枚举 `enabled`（明确允许）、`disabled`（明确关闭或受限）或 `unknown`（权限未决定、临时授权、开发态或应用身份不匹配）。系统查询异常、超时或后台任务失败时，命令以 `{"code":"NOTIFICATION_SETTING_UNAVAILABLE","message":"暂时无法读取系统通知设置。"}` 拒绝调用，不暴露底层错误。前端将查询失败与未知状态都显示为待核对的系统设置指引。关闭时暂停新提交，允许后检查是否有未发送的到期提醒，补记不受影响。

[Tauri 配置](https://v2.tauri.app/reference/config/#minimumsystemversion)默认 10.13。SDK 15.2 头文件中 UNUserNotificationCenter 和 UNNotificationSettings 从 macOS 10.14 可用。现将 `bundle.macOS.minimumSystemVersion` 设为字符串 `10.14`，与框架要求一致。用 `plutil` 检查隔离包的 LSMinimumSystemVersion 为 10.14，`otool -L` 确认链接 UserNotifications，`xcrun vtool -show-build` 显示 arm64 最低 11.0，符合 [Rust 架构要求](https://doc.rust-lang.org/rustc/platform-support/apple-darwin.html)。该阶段未验证 Intel 构建和 macOS 10.14 实机。

## macOS 首轮实测（2026-12-25）

2026-12-25，macOS 15.2（24C2101）Apple Silicon。实现提交 `02265326d7d31afaeeb298564e94e39d0a15c355`。本地运行 `pnpm tauri build --debug --bundles app`，以配置覆盖生成独立标识 `com.tradequill.qa133.run1798210436` 的 TradeQuill133.app，核对 Info.plist 后从包内启动。只在临时构建副本加入页面采集脚本，进入业务管理，读取原生权限 IPC、页面状态文字与测试任务是否出现。未模拟 IPC，未访问正式数据库。

| 真实启动场景                        | 原生状态 | 页面                                         | 当日记录数 |
| ----------------------------------- | -------- | -------------------------------------------- | ---------- |
| 空库                                | unknown  | 显示设置指引                                 | 0          |
| 新增一条今日 09:00 的虚构跟进后启动 | unknown  | 有待办，macOS 指引和“已提交今日提醒”分行显示 | 1          |
| 同日再次启动                        | unknown  | 有待办和设置指引，无新的提交提示             | 1          |

首轮未改变系统开关，未验证实际横幅、用户明确拒绝后恢复、跨日或临时故障的真机行为。关闭和恢复由状态映射及前端测试覆盖。真实投递和记录失败后补记的历史证据见 [PR #102](https://github.com/Bald-M/TradeQuill/pull/102)。

## 浏览器界面检查

Chrome 模拟 IPC，虚构数据。权限未知且提交成功时，说明和结果分两行，说明只含本平台路径。按浏览器计算样式采样，次要文字对比度浅色 4.54:1、深色 6.87:1。1280 × 820 和 900 × 600 下检查 Tab 焦点、页面宽度与待办内容。截图仅验证页面表现。

[关闭（浅色）](issue133/disabled-light.png) · [未知（浅色）](issue133/unknown-light.png) · [未知（深色）](issue133/unknown-dark.png) · [提交成功](issue133/enabled-dark.png) · [发送异常](issue133/error-light.png) · [空状态](issue133/empty-dark.png) · [加载中](issue133/loading-light.png)

## macOS 补测（#186）

本节为 2026-12-27（UTC+9）在 macOS 15.2（24C2101）、Apple Silicon 上的补测。权限测试与故障测试分别使用独立的应用标识、临时用户目录和合成任务，通过原生窗口操作「业务管理 → 跟进日历」。未改动正式应用的通知偏好、密钥或业务库。

### 明确拒绝与待办

用 [#194 的提交 `123daac`](https://github.com/Bald-M/TradeQuill/commit/123daac1162bd4560498305a060dd6b4d0fc97ea) 构建 900 × 600 测试应用（升版前侧栏仍显示 0.0.1）。在系统授权对话框对临时应用选择「不允许」，随后用同一标识调用 `getNotificationSettings`，读到 `Denied`。两次启动均显示[关闭提示与系统设置路径](issue133/macos-denied.png)，提示暂停提交，可查看 1 项今日待办和 1 项逾期任务。两次的当日记录都为 0。

- 第一次使用临时前端副本，仅把页面时间设为当天 10:30，覆盖到期时段。第二次使用未改动的前端和实际本地时间（09:00 前）。权限查询、原生通知命令和 SQLite 均未替换。
- 在拒绝前，状态未确定时以同一测试时钟核对过首次提交与同日重启。两次读到的当日记录均为 1，重启后无新提交提示。macOS 历史实收证据见 [PR #102](https://github.com/Bald-M/TradeQuill/pull/102)。本轮未确认横幅是否送达。

### 发送失败与记录失败

[#195 的提交 `ec41c14`](https://github.com/Bald-M/TradeQuill/commit/ec41c14b564865d6649f5bd2991e794b8031755e) 与发布提交的 Git 树相同。基于该提交制作独立调试副本，将页面时钟设为当天 10:30。临时插件让首次 `notify` 命令返回错误，并记录每次尝试。另在临时库中用触发器拒绝插入 `reminder_deliveries`。每次将真实窗口最小化再恢复，触发应用检查。

| 阶段                     | 页面与数据库                                                  | 累计通知命令       |
| ------------------------ | ------------------------------------------------------------- | ------------------ |
| 首次命令报错             | [发送失败](issue133/macos-send-error.png)，今日待办可用，0 行 | 1 次失败           |
| 恢复窗口                 | [已提交但记录失败](issue133/macos-record-error.png)，0 行     | 1 次失败、1 次提交 |
| 删除触发器后恢复窗口     | [已补记](issue133/macos-recorded.png)，1 行                   | 无新增             |
| 再次恢复、同日退出后重启 | 仍为 1 行                                                     | 无新增             |

临时插件、测试时钟和触发器仅用于隔离验收，均未进入发布包。

## Windows x64 安装包实测（#186）

[正式版 v0.1.0](https://github.com/Bald-M/TradeQuill/releases/tag/v0.1.0) 的 [`caafe15c09c034761a3f189e89ebaa8355a944cf`](https://github.com/Bald-M/TradeQuill/commit/caafe15c09c034761a3f189e89ebaa8355a944cf) 由[构建 51971216118](https://github.com/Bald-M/TradeQuill/actions/runs/51971216118)打包。2026-12-26（UTC），从发布页下载 `TradeQuill_0.1.0_x64_en-US.msi`，核对 SHA-256 为 `38c25dadd6c7efe1fb5fcfaf809799002f47974c005736e0ad7490737104e19e`。

[实测 51978594933](https://github.com/Bald-M/TradeQuill/actions/runs/51978594933)使用 GitHub 托管的 Windows Server 2025 Datacenter（10.0.26100 x64，WebView2 158.0.4370.61）交互式桌面。每项均使用全新虚拟机、合成客户、1 项今日 09:00 待办和 1 项昨日未完成任务。仅在这些临时机器中关闭勿扰，测试后恢复。未使用实体 Windows 10/11 设备。

从安装后的开始菜单快捷方式启动，核对 AppUserModelID 为 `com.tradequill.desktop`。通过 Windows UI Automation 操作 900 × 600 应用窗口和系统设置。以 Windows 通知历史 `GetHistoryWithId` 读取的条数和摘要确认系统接收情况，另查 `reminder_deliveries` 核对当日记录。通知历史无法证明用户看到了横幅。

### 关闭、恢复与同日去重

先让应用提交一条注册用的测试通知，以便出现在系统设置中。退出后仅清理该测试标识的通知历史和隔离库的投递记录。以下步骤均在同一天 09:00 后执行。

| 操作                                           | 应用与系统状态                                                                                   | 通知历史 | 当日记录 |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------ | -------- | -------- |
| 在「设置 → 系统 → 通知」关闭 TradeQuill 后启动 | `DisabledForApplication`，[提示关闭和暂停提交](issue133/windows-disabled.png)，待办和逾期各 1 项 | 0 条     | 0 行     |
| 在同一设置页重新允许，恢复窗口焦点             | `Enabled`，[应用提示已提交](issue133/windows-recovered.png)，系统摘要含今日 1 项、逾期 1 项      | 1 条     | 1 行     |
| 再次聚焦、退出并从开始菜单重启                 | 待办仍可查看，重启后无新提交提示                                                                 | 1 条     | 1 行     |

### 跨日与 09:00 门槛

[跨日测试 52009353712](https://github.com/Bald-M/TradeQuill/actions/runs/52009353712)从发布页重新下载同一 MSI。测试在同一台 Windows 临时虚拟机上保留安装、通知历史和数据库。退出应用后切换系统时区，再从开始菜单启动。全程使用系统时间，未改动时钟、应用或任务。下表按每次启动后观察到的本地时间记录。

| 本地时间                    | 任务与提醒                                                                      | 累计通知 | 数据库投递日期                 |
| --------------------------- | ------------------------------------------------------------------------------- | -------- | ------------------------------ |
| 12 月 26 日 21:13（UTC）    | 今日 1 项、逾期 1 项。收到摘要，同日重启未重复                                  | 1 条     | 2026-12-26                     |
| 12 月 27 日 06:13（UTC+9）  | [两项均已逾期](issue133/windows-before-nine.png)，09:00 前无新提醒              | 1 条     | 2026-12-26                     |
| 12 月 27 日 11:14（UTC+14） | [新增摘要](issue133/windows-next-day.png)，今日 0 项、逾期 2 项。再次重启未重复 | 2 条     | 2026-12-26、2026-12-27 各 1 行 |

测试后将系统时区恢复为 UTC，勿扰恢复到原状态。本项验证跨本地日期后的启动检查，未覆盖应用持续运行过夜。

### 已提交但记录失败

在另一台临时机器的隔离库中加入触发器，拒绝向 `reminder_deliveries` 插入记录。启动后系统收到 1 条通知，应用显示[记录失败](issue133/windows-record-error.png)，当日记录为 0。删除触发器后最小化并恢复窗口，应用提示[已补记](issue133/windows-recorded.png)，记录增至 1 行，通知历史仍为 1 条。再次聚焦及同日重启后两项均未增加。

### Windows 临时发送失败

[调试包测试 51971224580](https://github.com/Bald-M/TradeQuill/actions/runs/51971224580) 从同一发布提交单独构建 `TradeQuill_0.1.0_x64_en-US.msi`。测试专用 MSI 的 SHA-256 为 `7c82512d890b39b8cb61d0a8db81fb171ee212d7fc1755e0b4194cd10b03ae64`，未上传到 Release。

按锁文件校验通知插件 2.3.3，在临时副本中记录命令并让每次启动的首个 `notify` 请求返回错误，后续请求走原插件。测试未改动应用源代码、系统时间或 Windows 通知历史的读取逻辑。

第一轮启动时，应用在首次失败后很快自动重试，打开跟进日历时系统已收到 1 条通知，当日记录为 1 行。退出应用并保留首轮日志后，仅清空该测试标识的通知历史和隔离库的投递记录。第二轮等页面打开后再让首个请求返回错误，以便观察失败状态。以下计数从第二轮开始。

1. [首次失败](issue133/windows-send-error.png)后，页面提示下次检查重试，今日待办可见。通知历史 0 条，当日记录 0 行。
2. 最小化并恢复窗口后，系统收到 1 条提醒，写入 1 行。再次聚焦和同日退出重启后，两项均保持为 1。
3. 从首次请求到重启结束，命令日志依次为 `received`、`rejected`、`submitted`，只有一次重试进入插件的正常提交流程。
