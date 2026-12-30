import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { useGuardedNavigation } from "@/components/ui/unsaved-changes";
import { saveOwner, type Owner, type OwnerKind } from "@/lib/product-archive";
import { ownerNames } from "./CodeFields";
import { missing, TextField, useDraftForm } from "./common";

const limits: Record<OwnerKind, number> = { store: 80, factory: 160 };

function OwnerForm({
  kind,
  owner,
  disabled,
  cancel,
  saved,
}: {
  kind: OwnerKind;
  /** 改名的对象，为空表示新增。 */
  owner?: Owner;
  disabled: boolean;
  cancel: () => void;
  saved: () => Promise<boolean>;
}) {
  const label = ownerNames[kind];
  const { ref, draft, set, busy, error, save } = useDraftForm({
    initial: { name: owner?.name ?? "" },
    check: (value) => missing(value, { name: `请填写${label}名称。` }),
    write: ({ name }) => saveOwner(kind, owner, name),
    saved,
    fallback: `保存${label}失败，请重试。`,
  });
  return (
    <form
      ref={ref}
      noValidate
      aria-label={owner ? `修改${label} ${owner.name}` : "添加" + label}
      className="grid gap-3 border-t pt-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (!disabled) void save();
      }}
    >
      <fieldset disabled={busy} className="min-w-0">
        <TextField
          label={label + "名称"}
          value={draft.name}
          change={(name) => set({ name })}
          maxLength={limits[kind]}
          error={error?.message}
        />
      </fieldset>
      <div className="flex flex-wrap justify-end gap-2">
        {owner && (
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={cancel}
          >
            取消
          </Button>
        )}
        <Button
          type="submit"
          variant={owner ? "default" : "outline"}
          disabled={disabled}
          aria-disabled={busy}
        >
          {busy ? "正在保存…" : owner ? "保存名称" : "添加" + label}
        </Button>
      </div>
    </form>
  );
}

/** 店铺或厂家的名单。编码映射按编号关联，改名不影响已有映射。 */
export function OwnerList({
  kind,
  owners,
  note,
  disabled,
  reload,
}: {
  kind: OwnerKind;
  owners: Owner[];
  note: string;
  disabled: boolean;
  reload: (message: string) => Promise<boolean>;
}) {
  const [editing, setEditing] = useState<Owner>();
  const [round, setRound] = useState(0);
  const guard = useGuardedNavigation();
  const label = ownerNames[kind];
  function edit(owner?: Owner) {
    setEditing(owner);
    setRound((n) => n + 1);
  }
  return (
    <Card className="min-w-0">
      <CardContent className="grid min-w-0 content-start gap-3">
        <h2 className="text-base font-medium">
          {label}（{owners.length}）
        </h2>
        <p className="leading-6 text-muted-foreground">{note}</p>
        {owners.length ? (
          <ul className="grid min-w-0 divide-y rounded-md border">
            {owners.map((owner) => (
              <li
                key={owner.id}
                className="flex items-center justify-between gap-3 px-3 py-2"
              >
                <span className="min-w-0 wrap-anywhere">{owner.name}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={disabled}
                  aria-label={"改名 " + owner.name}
                  onClick={() => guard(() => edit(owner))}
                >
                  改名
                </Button>
              </li>
            ))}
          </ul>
        ) : (
          <p>还没有{label}。</p>
        )}
        <OwnerForm
          key={round}
          kind={kind}
          owner={editing}
          disabled={disabled}
          cancel={() => guard(() => edit())}
          saved={() => {
            edit();
            return reload(
              editing ? `已保存${label}名称。` : `已添加${label}。`,
            );
          }}
        />
      </CardContent>
    </Card>
  );
}
