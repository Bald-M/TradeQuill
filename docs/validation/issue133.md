# 跟进提醒的系统通知检查（#133）

## 平台依据

[锁定版 2.3.3](https://docs.rs/crate/tauri-plugin-notification/2.3.3/source/src/desktop.rs) 与[核对时最新版 2.8.1](https://docs.rs/crate/tauri-plugin-notification/2.8.1/source/src/desktop.rs) 的桌面权限接口都固定返回 Granted。2.3.3 异步执行并忽略底层 show 结果。“已提交”仅代表插件命令成功。系统授权也不能证明用户看到横幅，专注模式、勿扰和通知样式均可能影响展示。

- macOS 用 [getNotificationSettings](<https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/getnotificationsettings(completionhandler:)>) 读取当前应用的 [authorizationStatus](https://developer.apple.com/documentation/usernotifications/unnotificationsettings/authorizationstatus)。只在打包身份匹配时判断，Denied 为关闭，Authorized 为允许。未决定、临时授权、超时或身份不符时保留说明。开发态插件使用 Terminal 身份，不能据此验收 TradeQuill。
- Windows 使用与插件相同的 [CreateToastNotifierWithId](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationmanager.createtoastnotifier) 和 [Setting](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotifier.setting)。[应用、用户、策略或清单限制](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.notificationsetting)均视为不可用。正式标识为 `com.tradequill.desktop`。[MSI](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/msi/main.wxs#L205) 和 [NSIS](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi#L949-L952) 通过开始菜单快捷方式设置 AppUserModelID。[Tauri 要求安装后验证](https://v2.tauri.app/plugin/notification/)。开发态、直接运行 target/debug 或 target/release 下的程序、查询失败时均保留说明。
- 权限随启动、窗口聚焦、恢复可见和原有定时检查刷新。明确关闭时不提交新通知，已提交但未记账的仍只补记。无法确认时按原逻辑尝试提交并去重，系统静默丢弃时仍可能有记录。

## 桌面查询与最低系统版本

`reminder_notification_setting` 是只读 Tauri IPC，不接受前端参数。命令通过 `Result` 区分成功和失败。成功时返回字符串枚举 `enabled`（明确允许）、`disabled`（明确关闭或受限）或 `unknown`（权限未决定、临时授权、开发态或应用身份不匹配）。系统查询异常、超时或后台任务失败时，命令以 `{"code":"NOTIFICATION_SETTING_UNAVAILABLE","message":"暂时无法读取系统通知设置。"}` 拒绝调用，不暴露底层错误。前端将查询失败与未知状态都显示为待核对的系统设置指引。关闭时暂停新提交，允许后检查是否有未发送的到期提醒，补记不受影响。

[Tauri 配置](https://v2.tauri.app/reference/config/#minimumsystemversion)默认 10.13。SDK 15.2 头文件中 UNUserNotificationCenter 和 UNNotificationSettings 从 macOS 10.14 可用。现将 `bundle.macOS.minimumSystemVersion` 设为字符串 `10.14`，与框架要求一致。用 `plutil` 检查隔离包的 LSMinimumSystemVersion 为 10.14，`otool -L` 确认链接 UserNotifications，`xcrun vtool -show-build` 显示 arm64 最低 11.0，符合 [Rust 架构要求](https://doc.rust-lang.org/rustc/platform-support/apple-darwin.html)。未验证 Intel 构建和 macOS 10.14 实机。

## macOS 本次实测

2026-12-25，macOS 15.2（24C2101）Apple Silicon。实现提交 `02265326d7d31afaeeb298564e94e39d0a15c355`。本地运行 `pnpm tauri build --debug --bundles app`，以配置覆盖生成独立标识 `com.tradequill.qa133.run1798210436` 的 TradeQuill133.app，核对 Info.plist 后从包内启动。只在临时构建副本加入页面采集脚本，进入业务管理，读取原生权限 IPC、页面状态文字与测试任务是否出现。未模拟 IPC，未访问正式数据库。

| 真实启动场景                        | 原生状态 | 页面                                         | 当日记录数 |
| ----------------------------------- | -------- | -------------------------------------------- | ---------- |
| 空库                                | unknown  | 显示设置指引                                 | 0          |
| 新增一条今日 09:00 的虚构跟进后启动 | unknown  | 有待办，macOS 指引和“已提交今日提醒”分行显示 | 1          |
| 同日再次启动                        | unknown  | 有待办和设置指引，无新的提交提示             | 1          |

本次未改变系统开关，未验证实际横幅、用户明确拒绝后恢复、跨日或临时故障的真机行为。关闭和恢复由状态映射及前端测试覆盖。真实投递和记录失败后补记的历史证据见 [PR #102](https://github.com/Bald-M/TradeQuill/pull/102)。

## 界面检查

Chrome 模拟 IPC，虚构数据。权限未知且提交成功时，说明和结果分两行，说明只含本平台路径。按浏览器计算样式采样，次要文字对比度浅色 4.54:1、深色 6.87:1。1280 × 820 和 900 × 600 下检查 Tab 焦点、页面宽度与待办内容。截图仅验证页面表现。

[关闭（浅色）](issue133/disabled-light.png) · [未知（浅色）](issue133/unknown-light.png) · [未知（深色）](issue133/unknown-dark.png) · [提交成功](issue133/enabled-dark.png) · [发送异常](issue133/error-light.png) · [空状态](issue133/empty-dark.png) · [加载中](issue133/loading-light.png)

## Windows x64 安装包复测（未执行，v0.1.0 发版时补测）

用全新测试账户安装对应 PR 提交的 MSI 或 NSIS，记录 Actions run、文件名、SHA、系统版本和开始菜单快捷方式标识。仅使用隔离的测试库。确认勿扰关闭，从开始菜单启动，先让应用出现在通知设置中。每项使用独立的未记账测试日或全新测试环境。

1. 09:00 后安排今日及逾期未完成任务。在“设置 → 系统 → 通知”关闭 TradeQuill，切回窗口。检查“业务管理 → 跟进日历”提示关闭、待办可见、当天没有新记录。恢复允许后切回窗口，预期收到一条摘要并写入一行。
2. 当天重复聚焦、退出重启，无重复通知。保留未完成任务到次日 09:00 后，预期一条新摘要和新日期记录。
3. 在隔离库上用临时触发器拒绝插入 reminder_deliveries。预期通知仅一次，显示记录失败。撤销触发器、切回窗口，应只补记。另用同提交的调试安装包在测试环境让插件 notify 命令首次返回错误，确认显示失败、无记录，恢复后聚焦重试一次，记录和通知各一次。系统静默抑制不能替代命令报错测试。
