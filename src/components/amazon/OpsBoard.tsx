import { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  useGuardedNavigation,
  useNavigationSaving,
} from "@/components/ui/unsaved-changes";
import type { SettingsPage } from "./AgentJobDialog";
import { TaskBoard, type OnAsk } from "./TaskBoard";
import { WorkflowPanel } from "./WorkflowPanel";

const sections = [
  ["selection", "选品任务"],
  ["workflow", "流程任务"],
] as const;

/** 任务看板页：人建的选品任务和事件生成的流程任务分开看，只有选品任务能打开报告、附带到对话。 */
export function OpsBoard({
  onOpenReport,
  onAsk,
  onLeaveSelection,
  onOpenSettings,
}: {
  onOpenReport?: (taskId: string) => void;
  onAsk?: OnAsk;
  onLeaveSelection?: () => void;
  onOpenSettings: (page: SettingsPage) => void;
}) {
  const [section, setSection] =
    useState<(typeof sections)[number][0]>("selection");
  const guard = useGuardedNavigation();
  const saving = useNavigationSaving();
  return (
    <div className="space-y-5">
      <nav aria-label="任务类型" className="flex flex-wrap gap-2">
        {sections.map(([id, label]) => (
          <Button
            key={id}
            variant={section === id ? "default" : "outline"}
            aria-current={section === id ? "page" : undefined}
            disabled={saving}
            onClick={() => {
              if (section !== id)
                guard(() => {
                  if (section === "selection") onLeaveSelection?.();
                  setSection(id);
                });
            }}
          >
            {label}
          </Button>
        ))}
      </nav>
      {section === "selection" ? (
        <TaskBoard
          onOpenReport={onOpenReport}
          onAsk={onAsk}
          onOpenSettings={onOpenSettings}
        />
      ) : (
        <WorkflowPanel />
      )}
    </div>
  );
}
