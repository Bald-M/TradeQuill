import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";
import {
  getDueReminder,
  localDateTimeValue,
  localDateValue,
  markReminderSent,
} from "@/lib/business";

function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function settingsGuide() {
  if (navigator.userAgent.includes("Windows"))
    return "请打开 Windows「设置 → 系统 → 通知」，查看 TradeQuill。";
  if (navigator.userAgent.includes("Macintosh"))
    return "请打开 macOS「系统设置 → 通知」，查看 TradeQuill。";
  return "请在系统设置中查看 TradeQuill 的通知权限。";
}

export function useDailyReminder(enabled: boolean, workspaceVersion = 0) {
  const [message, setMessage] = useState("");
  const [guidance, setGuidance] = useState("");

  useEffect(() => {
    setGuidance("");
    setMessage("");
    if (!enabled) return;
    // A replacement starts a fresh reminder session. Old asynchronous checks must
    // never mark the newly loaded database as notified.
    let active = true;
    // Only a submitted and recorded reminder closes the day. Transient failures
    // leave it open so later focus, visibility or interval checks can recover.
    let completedDate = "";
    // Submitted but not yet recorded: later checks only retry the record.
    let submittedDate = "";
    // After the user declines, later checks must not prompt again this session.
    let permissionDenied = false;
    let checkingDate = "";

    const record = async (date: string, localDate = date) => {
      try {
        await markReminderSent(localDate);
        if (!active) return;
        completedDate = date;
        submittedDate = "";
      } catch (error) {
        if (!active) return;
        setMessage(
          `今日提醒已提交，但记录失败：${errorText(error)}。将在下次检查时补记，不会重复发送。`,
        );
        throw error;
      }
    };

    const check = async () => {
      const now = new Date();
      const date = localDateValue(now);
      if (!active || checkingDate === date) return;
      checkingDate = date;
      try {
        const setting = await invoke<"disabled" | "enabled" | "unknown">(
          "reminder_notification_setting",
        ).catch(() => "unknown");
        if (!active) return;
        setGuidance(
          setting === "enabled"
            ? ""
            : (setting === "disabled"
                ? "系统通知已关闭，请以应用内待办为准。"
                : "系统通知可能被关闭，请以应用内待办为准。") + settingsGuide(),
        );
        if (completedDate === date) return;
        if (submittedDate === date) {
          await record(date);
          if (active) setMessage("今日提醒已补记，不会重复发送。");
          return;
        }
        if (setting === "disabled") {
          setMessage(
            "已暂停提交。允许通知后，应用会检查是否有未发送的到期提醒。",
          );
          return;
        }
        setMessage("");
        const reminder = await getDueReminder(date, localDateTimeValue(now));
        if (!active || !reminder) return;
        let granted = await isPermissionGranted();
        if (!active) return;
        if (!granted && !permissionDenied) {
          granted = (await requestPermission()) === "granted";
          if (!active) return;
          permissionDenied = !granted;
        }
        if (!granted) {
          setMessage(
            `系统通知未获授权：今日 ${reminder.dueToday} 项、逾期 ${reminder.overdue} 项仍可在应用内查看。`,
          );
          return;
        }
        await invoke("plugin:notification|notify", {
          options: {
            title: "TradeQuill 跟进提醒",
            body: `今日 ${reminder.dueToday} 项待办，另有 ${reminder.overdue} 项逾期未完成。`,
          },
        });
        if (!active) return;
        submittedDate = date;
        await record(date, reminder.localDate);
        if (!active) return;
        setMessage(
          `已提交今日提醒：${reminder.dueToday} 项今日待办，${reminder.overdue} 项逾期。`,
        );
      } catch (error) {
        if (!active || submittedDate === date) return;
        setMessage(
          `系统提醒发送失败：${errorText(error)}。将在下次检查时重试，应用内待办仍可使用。`,
        );
      } finally {
        if (checkingDate === date) checkingDate = "";
      }
    };

    void check();
    const interval = window.setInterval(() => void check(), 15 * 60 * 1000);
    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") void check();
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    window.addEventListener("focus", check);
    return () => {
      active = false;
      window.clearInterval(interval);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      window.removeEventListener("focus", check);
    };
  }, [enabled, workspaceVersion]);

  return { guidance, message };
}
