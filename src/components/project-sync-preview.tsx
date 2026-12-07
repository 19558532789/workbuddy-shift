import { Checkbox } from "@/components/ui/checkbox";
import type {
  ProjectChange,
  ProjectField,
  WorkBuddyProjectPreview,
} from "@/lib/types/workbuddy-projects";

const fieldLabels: Record<ProjectField, string> = {
  name: "项目名称",
  instructions: "项目指令",
  experts: "专家",
  skills: "技能",
};

const changeLabels: Record<ProjectChange["state"], string> = {
  equal: "一致",
  sourceChanged: "来源有更新",
  targetChanged: "目标有更新",
  conflict: "需确认",
};

function formatValue(value: ProjectChange["source"]): string {
  if (typeof value === "string") return value || "空";
  return value.map((item) => item.version ? `${item.name}（${item.version}）` : item.name).join("、") || "无";
}

export interface ProjectChoices {
  fields: ProjectField[];
  resourceKeys: string[];
  sessionIds: string[];
  acknowledgedRemovals: boolean;
}

export function defaultProjectChoices(preview: WorkBuddyProjectPreview): ProjectChoices {
  const initial = preview.changes.filter((change) => change.state === "sourceChanged" && !change.removesBindings);
  return {
    fields: initial.filter((change) => !change.resourceKey).map((change) => change.field),
    resourceKeys: initial.flatMap((change) => change.resourceKey ? [change.resourceKey] : []),
    sessionIds: preview.sessions.filter((session) => !session.blocked && (
      !session.targetProjectBound || session.sync?.availableMode
    )).map((session) => session.id),
    acknowledgedRemovals: false,
  };
}

export function requiresRemovalConfirmation(preview: WorkBuddyProjectPreview, choices: ProjectChoices) {
  return preview.changes.some((change) => change.removesBindings && isSelected(change, choices));
}

function isSelected(change: ProjectChange, choices: ProjectChoices): boolean {
  return change.resourceKey ? choices.resourceKeys.includes(change.resourceKey) : choices.fields.includes(change.field);
}

function toggleChange(change: ProjectChange, choices: ProjectChoices, checked: boolean): ProjectChoices {
  const updated = { ...choices, acknowledgedRemovals: false };
  if (change.resourceKey) {
    updated.resourceKeys = checked
      ? [...choices.resourceKeys, change.resourceKey]
      : choices.resourceKeys.filter((key) => key !== change.resourceKey);
  } else {
    updated.fields = checked
      ? [...choices.fields, change.field]
      : choices.fields.filter((field) => field !== change.field);
  }
  return updated;
}

export function ProjectSyncPreview({
  preview, choices, onChange, disabled,
}: {
  preview: WorkBuddyProjectPreview;
  choices: ProjectChoices;
  onChange: (choices: ProjectChoices) => void;
  disabled: boolean;
}) {
  const confirmRemoval = requiresRemovalConfirmation(preview, choices);
  return (
    <div className="space-y-3 text-sm">
      <p className="font-medium">{preview.target ? "同步到已有原生项目" : "创建目标原生项目"}</p>
      {preview.warnings.map((warning) => <p key={warning} className="text-muted-foreground">{warning}</p>)}
      <div className="divide-y rounded-md border">
        {preview.changes.map((change) => {
          const required = !preview.target && change.state !== "equal";
          const resource = Array.isArray(change.source) && Array.isArray(change.target)
            ? change.source[0] ?? change.target[0] : undefined;
          return (
            <div key={change.resourceKey ?? change.field} className="space-y-1.5 p-2.5">
              <label className="flex items-center gap-2">
                <Checkbox
                  disabled={disabled || required || change.state === "equal"}
                  checked={isSelected(change, choices)}
                  onCheckedChange={(checked) => onChange(toggleChange(change, choices, checked === true))}
                />
                <span className="min-w-0 break-words font-medium">{fieldLabels[change.field]}{resource && " · " + resource.name}</span>
                <span className="ml-auto text-xs text-muted-foreground">{changeLabels[change.state]}</span>
              </label>
              {change.state !== "equal" && (
                <dl className="grid grid-cols-[auto_1fr] gap-x-2 gap-y-1 pl-6 text-xs">
                  <dt className="text-muted-foreground">来源</dt>
                  <dd className="whitespace-pre-wrap break-words">{formatValue(change.source)}</dd>
                  <dt className="text-muted-foreground">目标</dt>
                  <dd className="whitespace-pre-wrap break-words">{formatValue(change.target)}</dd>
                </dl>
              )}
            </div>
          );
        })}
      </div>
      {confirmRemoval && (
        <label className="flex items-center gap-2">
          <Checkbox
            disabled={disabled}
            checked={choices.acknowledgedRemovals}
            onCheckedChange={(checked) => onChange({ ...choices, acknowledgedRemovals: checked === true })}
          />
          确认解除预览中目标侧多出的专家或技能绑定
        </label>
      )}
      <div className="space-y-2">
        <p className="font-medium">项目会话</p>
        {preview.sessions.length === 0 && <p className="text-muted-foreground">此项目没有可列出的本机会话。</p>}
        {preview.sessions.map((session) => (
          <label key={session.id} className="flex items-start gap-2">
            <Checkbox
              disabled={disabled || Boolean(session.blocked)}
              checked={choices.sessionIds.includes(session.id)}
              onCheckedChange={(checked) => onChange({
                ...choices,
                sessionIds: checked ? [...choices.sessionIds, session.id] : choices.sessionIds.filter((id) => id !== session.id),
              })}
            />
            <span className="min-w-0">
              <span className="block break-words">{session.title}</span>
              <span className="block break-all text-xs text-muted-foreground">
                {session.blocked || (session.sync?.availableMode ? "可追加同步" : session.sync?.state === "diverge" ? "正文有分歧，请在关联会话中核对" : session.targetSessionId ? "复用已有副本" : "创建副本")}
                {session.cwd ? ` · ${session.cwd}` : ""}
              </span>
            </span>
          </label>
        ))}
      </div>
    </div>
  );
}
