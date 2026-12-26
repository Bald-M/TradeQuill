use windows::{
    core::HSTRING,
    UI::Notifications::{NotificationSetting as Setting, ToastNotificationManager as Manager},
};

fn main() -> windows::core::Result<()> {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let id = HSTRING::from("com.tradequill.desktop");
    let auth = match Manager::CreateToastNotifierWithId(&id)?.Setting()? {
        Setting::Enabled => "Enabled",
        Setting::DisabledForApplication => "DisabledForApplication",
        Setting::DisabledForUser => "DisabledForUser",
        Setting::DisabledByGroupPolicy => "DisabledByGroupPolicy",
        Setting::DisabledByManifest => "DisabledByManifest",
        _ => "Unknown",
    };
    let history = Manager::History()?.GetHistoryWithId(&id)?;
    let mut messages = Vec::new();
    for i in 0..history.Size()? {
        messages.push(history.GetAt(i)?.Content()?.InnerText()?.to_string());
    }
    println!(
        "{}",
        serde_json::json!({"authorization":auth, "count":messages.len(), "history":messages})
    );
    Ok(())
}
