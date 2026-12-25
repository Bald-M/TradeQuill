# 跟进提醒的系统通知检查（#133）

## 平台依据

[锁定版 2.3.3](https://docs.rs/crate/tauri-plugin-notification/2.3.3/source/src/desktop.rs) 与[核对时最新版 2.8.1](https://docs.rs/crate/tauri-plugin-notification/2.8.1/source/src/desktop.rs) 的桌面权限接口都固定返回 Granted。2.3.3 异步执行并忽略底层 show 结果。“已提交”仅代表插件命令成功。系统授权也不能证明用户看到横幅，专注模式、勿扰和通知样式均可能影响展示。

- macOS 用 [getNotificationSettings](<https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/getnotificationsettings(completionhandler:)>) 读取当前应用的 [authorizationStatus](https://developer.apple.com/documentation/usernotifications/unnotificationsettings/authorizationstatus)。只在打包身份匹配时判断，Denied 为关闭，Authorized 为允许。未决定、临时授权、超时或身份不符时保留说明。开发态插件使用 Terminal 身份，不能据此验收 TradeQuill。
- Windows 使用与插件相同的 [CreateToastNotifierWithId](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotificationmanager.createtoastnotifier) 和 [Setting](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.toastnotifier.setting)。[应用、用户、策略或清单限制](https://learn.microsoft.com/en-us/uwp/api/windows.ui.notifications.notificationsetting)均视为不可用。正式标识为 `com.tradequill.desktop`。[MSI](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/msi/main.wxs#L205) 和 [NSIS](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi#L949-L952) 通过开始菜单快捷方式设置 AppUserModelID。[Tauri 要求安装后验证](https://v2.tauri.app/plugin/notification/)。开发态、直接运行 target/debug 或 target/release 下的程序、查询失败时均保留说明。
- 权限随启动、窗口聚焦、恢复可见和原有定时检查刷新。明确关闭时不提交新通知，已提交但未记账的仍只补记。无法确认时按原逻辑尝试提交并去重，系统静默丢弃时仍可能有记录。

## 界面检查

Chrome 模拟 IPC，虚构数据。1280 × 820 和 900 × 600 下检查 Tab 焦点、页面宽度与待办内容。截图仅验证页面表现。

[关闭（浅色）](issue133/disabled-light.png) · [未知（深色）](issue133/unknown-dark.png) · [提交成功](issue133/enabled-dark.png) · [发送异常](issue133/error-light.png) · [空状态](issue133/empty-dark.png) · [加载中](issue133/loading-light.png)

## Windows x64 安装包复测（未执行）

用全新测试账户安装对应 PR 提交的 MSI 或 NSIS，记录 Actions run、文件名、SHA、系统版本和开始菜单快捷方式标识。仅使用隔离的测试库。确认勿扰关闭，从开始菜单启动，先让应用出现在通知设置中。每项使用独立的未记账测试日或全新测试环境。

1. 09:00 后安排今日及逾期未完成任务。在“设置 → 系统 → 通知”关闭 TradeQuill，切回窗口。检查“业务管理 → 跟进日历”提示关闭、待办可见、当天没有新记录。恢复允许后切回窗口，预期收到一条摘要并写入一行。
2. 当天重复聚焦、退出重启，无重复通知。保留未完成任务到次日 09:00 后，预期一条新摘要和新日期记录。
3. 在隔离库上用临时触发器拒绝插入 reminder_deliveries。预期通知仅一次，显示记录失败。撤销触发器、切回窗口，应只补记。另用同提交的调试安装包在测试环境让插件 notify 命令首次返回错误，确认显示失败、无记录，恢复后聚焦重试一次，记录和通知各一次。系统静默抑制不能替代命令报错测试。
