// This setting describes authorization, never delivery or Focus/Do Not Disturb.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Setting {
    Enabled,
    Disabled,
    Unknown,
}

#[tauri::command]
pub(crate) async fn reminder_notification_setting(app: tauri::AppHandle) -> Setting {
    // In development the plugin may post as Terminal or PowerShell.
    if tauri::is_dev() {
        return Setting::Unknown;
    }
    let identifier = app.config().identifier.clone();
    tauri::async_runtime::spawn_blocking(move || read_setting(&identifier))
        .await
        .ok()
        .flatten()
        .unwrap_or(Setting::Unknown)
}

#[cfg(target_os = "macos")]
fn classify(status: objc2_user_notifications::UNAuthorizationStatus) -> Setting {
    use objc2_user_notifications::UNAuthorizationStatus as Status;
    match status {
        Status::Denied => Setting::Disabled,
        Status::Authorized => Setting::Enabled,
        _ => Setting::Unknown,
    }
}

#[cfg(target_os = "macos")]
fn read_setting(identifier: &str) -> Option<Setting> {
    use objc2_foundation::NSBundle;
    use objc2_user_notifications::{UNNotificationSettings, UNUserNotificationCenter};
    use std::{ptr::NonNull, sync::mpsc, time::Duration};

    // Calling currentNotificationCenter outside an application bundle can raise.
    if NSBundle::mainBundle().bundleIdentifier()?.to_string() != identifier {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let callback = block2::RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
        // SAFETY: Apple supplies a valid settings object for the callback duration.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        let _ = tx.send(classify(status));
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .getNotificationSettingsWithCompletionHandler(&callback);
    rx.recv_timeout(Duration::from_secs(2)).ok()
}

#[cfg(windows)]
fn classify(status: windows::UI::Notifications::NotificationSetting) -> Setting {
    use windows::UI::Notifications::NotificationSetting as Status;
    match status {
        Status::Enabled => Setting::Enabled,
        Status::DisabledForApplication
        | Status::DisabledForUser
        | Status::DisabledByGroupPolicy
        | Status::DisabledByManifest => Setting::Disabled,
        _ => Setting::Unknown,
    }
}

#[cfg(windows)]
fn read_setting(identifier: &str) -> Option<Setting> {
    use windows::{core::HSTRING, UI::Notifications::ToastNotificationManager};
    // Mirror tauri-plugin-notification 2.3.3's installed-app AUMID selection.
    let exe = tauri::utils::platform::current_exe().ok()?;
    let dir = exe.parent()?;
    if dir.ends_with(r"target\debug") || dir.ends_with(r"target\release") {
        return None;
    }
    let notifier =
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(identifier)).ok()?;
    Some(classify(notifier.Setting().ok()?))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn read_setting(_: &str) -> Option<Setting> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use objc2_user_notifications::UNAuthorizationStatus as Status;

    #[test]
    fn only_explicit_denial_blocks_submission() {
        assert_eq!(classify(Status::Denied), Setting::Disabled);
        assert_eq!(classify(Status::Authorized), Setting::Enabled);
        assert_eq!(classify(Status::NotDetermined), Setting::Unknown);
        assert_eq!(classify(Status::Provisional), Setting::Unknown);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows::UI::Notifications::NotificationSetting as Status;

    #[test]
    fn app_and_system_restrictions_block_submission() {
        for status in [
            Status::DisabledForApplication,
            Status::DisabledForUser,
            Status::DisabledByGroupPolicy,
            Status::DisabledByManifest,
        ] {
            assert_eq!(classify(status), Setting::Disabled);
        }
        assert_eq!(classify(Status::Enabled), Setting::Enabled);
        assert_eq!(classify(Status(99)), Setting::Unknown);
    }
}
