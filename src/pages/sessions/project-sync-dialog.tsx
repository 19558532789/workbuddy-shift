import { useEffect, useState } from "react";
import { toast } from "sonner";

import { ProjectSyncPreview, defaultProjectChoices, requiresRemovalConfirmation, type ProjectChoices } from "@/components/project-sync-preview";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import * as api from "@/lib/api";
import { displayName } from "@/lib/account-display";
import type { AccountMeta } from "@/lib/types";
import { accountVariant, variantLabel } from "@/lib/variant";
import type { WorkBuddyProject, WorkBuddyProjectPreview } from "@/lib/types/workbuddy-projects";
import { useAccountsStore } from "@/stores/accounts";

type ProjectsResult = { projects: WorkBuddyProject[]; error: string; loading: boolean };

function useProjects(accountId: string): ProjectsResult {
  const [result, setResult] = useState<{ accountId: string; projects: WorkBuddyProject[]; error: string } | null>(null);
  useEffect(() => {
    if (!accountId) return;
    let active = true;
    void api.listWorkBuddyProjects(accountId).then(
      (projects) => { if (active) setResult({ accountId, projects, error: "" }); },
      (error: unknown) => { if (active) setResult({ accountId, projects: [], error: api.asError(error) }); },
    );
    return () => { active = false; };
  }, [accountId]);
  if (result?.accountId === accountId) return { ...result, loading: false };
  return { projects: [], error: "", loading: Boolean(accountId) };
}

const selectClass = "w-full rounded-md border bg-background px-2 py-1.5 text-sm disabled:opacity-60";

export function ProjectSyncDialog({ onDone }: { onDone: () => void }) {
  const accounts = useAccountsStore((store) => store.accounts);
  const [open, setOpen] = useState(false);
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild><Button variant="outline" size="sm">项目同步</Button></DialogTrigger>
      {open && <ProjectSyncContent accounts={accounts} onDone={onDone} close={() => setOpen(false)} />}
    </Dialog>
  );
}

function ProjectSyncContent({
  accounts, onDone, close,
}: {
  accounts: AccountMeta[];
  onDone: () => void;
  close: () => void;
}) {
  const [sourceAccountId, setSourceAccount] = useState("");
  const [targetAccountId, setTargetAccount] = useState("");
  const [sourceProjectId, setSourceProject] = useState("");
  const [targetProjectId, setTargetProject] = useState("");
  const [preview, setPreview] = useState<WorkBuddyProjectPreview | null>(null);
  const [choices, setChoices] = useState<ProjectChoices | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const source = accounts.find((account) => account.id === sourceAccountId);
  const targets = accounts.filter((account) => account.id !== sourceAccountId && accountVariant(account) === accountVariant(source));
  const sourceProjects = useProjects(sourceAccountId);
  const targetProjects = useProjects(targetAccountId);

  function resetPreview() {
    setError("");
    setPreview(null);
    setChoices(null);
  }

  async function loadPreview() {
    if (busy || !sourceAccountId || !sourceProjectId || !targetAccountId) return;
    resetPreview();
    setBusy(true);
    try {
      const result = await api.previewWorkBuddyProject({
        sourceAccountId, sourceProjectId, targetAccountId,
        ...(targetProjectId ? { targetProjectId } : {}),
      });
      setChoices(defaultProjectChoices(result));
      setPreview(result);
    } catch (failure) {
      setError(api.asError(failure));
    } finally {
      setBusy(false);
    }
  }

  async function apply() {
    if (busy || !preview || !choices) return;
    setError("");
    setBusy(true);
    try {
      const result = await api.applyWorkBuddyProject({ previewToken: preview.previewToken, ...choices });
      toast.success(`项目「${result.projectName}」已${result.created ? "复制" : "同步"}`, {
        description: `已归入 ${result.sessionsBound} 条会话，追加同步 ${result.sessionsSynced} 条。`,
      });
      onDone();
      close();
    } catch (failure) {
      setError(api.asError(failure));
      setPreview(null);
      setChoices(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <DialogContent
      className="flex max-h-[90vh] min-w-0 flex-col sm:max-w-xl"
      showCloseButton={!busy}
      onEscapeKeyDown={(event) => { if (busy) event.preventDefault(); }}
      onInteractOutside={(event) => { if (busy) event.preventDefault(); }}
    >
      <DialogHeader>
        <DialogTitle>WorkBuddy 项目同步</DialogTitle>
        <DialogDescription>将原生项目、专家、技能和已选会话复制或同步到同档位账号。</DialogDescription>
      </DialogHeader>
      <div className="min-h-0 space-y-3 overflow-auto">
        <div className="grid gap-3 sm:grid-cols-2">
          <label className="space-y-1 text-sm">
            <span>来源账号</span>
            <select className={selectClass} value={sourceAccountId} disabled={busy} onChange={(event) => {
              setSourceAccount(event.currentTarget.value);
              setTargetAccount("");
              setSourceProject("");
              setTargetProject("");
              resetPreview();
            }}>
              <option value="">选择来源账号</option>
              {accounts.map((account) => <option key={account.id} value={account.id}>{displayName(account)} · {variantLabel(accountVariant(account))}</option>)}
            </select>
          </label>
          <label className="space-y-1 text-sm">
            <span>目标账号</span>
            <select className={selectClass} value={targetAccountId} disabled={busy || !source} onChange={(event) => {
              setTargetAccount(event.currentTarget.value);
              setTargetProject("");
              resetPreview();
            }}>
              <option value="">选择目标账号</option>
              {targets.map((account) => <option key={account.id} value={account.id}>{displayName(account)}</option>)}
            </select>
          </label>
          <label className="space-y-1 text-sm">
            <span>来源项目</span>
            <select className={selectClass} value={sourceProjectId} disabled={busy || !source || sourceProjects.loading} onChange={(event) => {
              setSourceProject(event.currentTarget.value);
              resetPreview();
            }}>
              <option value="">{sourceProjects.loading ? "正在读取项目…" : "选择来源项目"}</option>
              {sourceProjects.projects.map((project) => <option key={project.projectId} value={project.projectId}>{project.name}</option>)}
            </select>
          </label>
          <label className="space-y-1 text-sm">
            <span>目标项目</span>
            <select className={selectClass} value={targetProjectId} disabled={busy || !targetAccountId || targetProjects.loading} onChange={(event) => {
              setTargetProject(event.currentTarget.value);
              resetPreview();
            }}>
              <option value="">{targetProjects.loading ? "正在读取项目…" : "沿用关联，首次新建"}</option>
              {targetProjects.projects.filter((project) => project.projectId !== sourceProjectId).map((project) => (
                <option key={project.projectId} value={project.projectId}>{project.name}</option>
              ))}
            </select>
          </label>
        </div>
        {[...new Set([sourceProjects.error, targetProjects.error, error].filter(Boolean))].map((message) => (
          <p key={message} role="alert" className="text-sm text-danger">{message}</p>
        ))}
        {preview && choices && <ProjectSyncPreview preview={preview} choices={choices} onChange={setChoices} disabled={busy} />}
      </div>
      <DialogFooter>
        <Button variant="outline" onClick={close} disabled={busy}>关闭</Button>
        <Button variant={preview ? "outline" : "default"} disabled={busy || !sourceProjectId || !targetAccountId} onClick={() => void loadPreview()}>
          {busy ? "处理中…" : preview ? "刷新预览" : "预览项目"}
        </Button>
        {preview && choices && (
          <Button
            disabled={busy || (requiresRemovalConfirmation(preview, choices) && !choices.acknowledgedRemovals)}
            onClick={() => void apply()}
          >确认{preview.target ? "同步" : "复制"}</Button>
        )}
      </DialogFooter>
    </DialogContent>
  );
}
