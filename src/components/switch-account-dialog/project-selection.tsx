import { useEffect, useState } from "react";
import { ProjectSyncPreview, defaultProjectChoices, requiresRemovalConfirmation, type ProjectChoices } from "@/components/project-sync-preview";
import { Button } from "@/components/ui/button";
import * as api from "@/lib/api";
import type { ProjectApplyRequest, WorkBuddyProject, WorkBuddyProjectPreview } from "@/lib/types/workbuddy-projects";

export type SwitchProjectList = { sourceAccountId: string; projects: WorkBuddyProject[] };

export interface SwitchProjectPlan {
  request: ProjectApplyRequest;
  projectName: string;
  syncGroupIds: Set<string>;
}

export function useSwitchProject(sourceAccountId: string | undefined, enabled: boolean, refreshKey: number) {
  const [result, setResult] = useState<{
    sourceAccountId: string;
    refreshKey: number;
    data: SwitchProjectList | null;
    error: string;
  } | null>(null);
  useEffect(() => {
    if (!sourceAccountId || !enabled) return;
    let active = true;
    void api.listSwitchWorkBuddyProjects(sourceAccountId).then(
      (data) => { if (active) setResult({ sourceAccountId, refreshKey, data, error: "" }); },
      (failure: unknown) => {
        if (active) setResult({ sourceAccountId, refreshKey, data: null, error: api.asError(failure) });
      },
    );
    return () => { active = false; };
  }, [enabled, refreshKey, sourceAccountId]);
  const current = result
    && result.sourceAccountId === sourceAccountId
    && result.refreshKey === refreshKey
    ? result
    : null;
  return {
    data: current?.data ?? null,
    error: current?.error ?? "",
    loading: Boolean(enabled && sourceAccountId && !current),
  };
}

export function SwitchProjectSelection({
  target, data, busy, onChange,
}: {
  target: string;
  data: SwitchProjectList;
  busy: boolean;
  onChange: (plan: SwitchProjectPlan | null, required: boolean) => void;
}) {
  const [project, setProject] = useState("");
  const [preview, setPreview] = useState<WorkBuddyProjectPreview | null>(null);
  const [choices, setChoices] = useState<ProjectChoices | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");

  function changeChoices(result: WorkBuddyProjectPreview, selected: ProjectChoices) {
    setChoices(selected);
    const ready = !requiresRemovalConfirmation(result, selected) || selected.acknowledgedRemovals;
    const syncGroupIds = new Set(result.sessions.flatMap(({ id, sync }) =>
      sync?.availableMode === "fastForward" && selected.sessionIds.includes(id) ? [sync.groupId] : [],
    ));
    onChange(ready ? {
      request: { previewToken: result.previewToken, ...selected },
      projectName: result.projectName,
      syncGroupIds,
    } : null, true);
  }

  async function showPreview() {
    if (!project) return;
    setLoading(true);
    setError("");
    setPreview(null);
    onChange(null, true);
    try {
      const result = await api.previewWorkBuddyProject({
        sourceAccountId: data.sourceAccountId,
        sourceProjectId: project,
        targetAccountId: target,
      });
      setPreview(result);
      changeChoices(result, defaultProjectChoices(result));
    } catch (failure) {
      setError(api.asError(failure));
    } finally {
      setLoading(false);
    }
  }

  return <section className="space-y-2 rounded-md border p-2.5 text-sm">
    <label className="block space-y-1">
      <span className="font-medium">同时复制或同步项目</span>
      <select
        className="w-full rounded-md border bg-background p-1.5"
        value={project}
        disabled={busy || loading}
        onChange={(event) => {
          const id = event.currentTarget.value;
          setProject(id);
          setPreview(null);
          setError("");
          onChange(null, Boolean(id));
        }}
      >
        <option value="">选择原生项目</option>
        {data.projects.map((item) => <option key={item.projectId} value={item.projectId}>{item.name}</option>)}
      </select>
    </label>
    {project && (
      <Button type="button" variant="outline" size="sm" disabled={busy || loading} onClick={() => void showPreview()}>
        {loading ? "读取项目中…" : preview ? "刷新项目预览" : "预览项目"}
      </Button>
    )}
    {error && <p role="alert" className="text-xs text-danger">{error}</p>}
    {preview && choices && <ProjectSyncPreview preview={preview} choices={choices} disabled={busy || loading} onChange={(selected) => changeChoices(preview, selected)} />}
  </section>;
}
