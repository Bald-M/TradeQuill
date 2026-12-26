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
    if std::env::args().nth(1).as_deref() == Some("clear-qa-registration") {
        assert_eq!(
            std::env::var("GITHUB_REF").as_deref(),
            Ok("refs/heads/codex/186-windows-qa")
        );
        Manager::History()?.ClearWithId(&id)?;
    }
    let auth = match Manager::CreateToastNotifierWithId(&id).and_then(|n| n.Setting()) {
        Ok(Setting::Enabled) => "Enabled",
        Ok(Setting::DisabledForApplication) => "DisabledForApplication",
        Ok(Setting::DisabledForUser) => "DisabledForUser",
        Ok(Setting::DisabledByGroupPolicy) => "DisabledByGroupPolicy",
        Ok(Setting::DisabledByManifest) => "DisabledByManifest",
        Ok(_) => "Unknown",
        Err(err) => {
            eprintln!("Setting error {err:?}");
            "SettingError"
        }
    };
    let history = Manager::History().and_then(|h| h.GetHistoryWithId(&id));
    let mut messages = Vec::new();
    let history_state = match history {
        Ok(h) => {
            for i in 0..h.Size()? {
                messages.push(h.GetAt(i)?.Content()?.InnerText()?.to_string());
            }
            String::from("returned")
        }
        Err(err) => format!("0x{:08X}", err.code().0),
    };
    println!(
        "{}",
        serde_json::json!({"read":history_state,"authorization":auth, "count":messages.len(), "history":messages})
    );
    Ok(())
}
