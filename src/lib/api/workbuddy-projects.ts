import { call } from "./core";
import type {
  ProjectApplyRequest,
  ProjectPreviewRequest,
  WorkBuddyProject,
  WorkBuddyProjectPreview,
  WorkBuddyProjectReport,
} from "@/lib/types/workbuddy-projects";

export function listWorkBuddyProjects(accountId: string) {
  return call<WorkBuddyProject[]>("list_workbuddy_projects", { accountId });
}

export function listSwitchWorkBuddyProjects(accountId: string) {
  return call<{ sourceAccountId: string; projects: WorkBuddyProject[] }>(
    "list_switch_workbuddy_projects", { accountId },
  );
}

export function previewWorkBuddyProject(request: ProjectPreviewRequest) {
  return call<WorkBuddyProjectPreview>("preview_workbuddy_project", { request });
}

export function applyWorkBuddyProject(request: ProjectApplyRequest, switchTargetAccountId?: string) {
  return call<WorkBuddyProjectReport>("apply_workbuddy_project", {
    request,
    ...(switchTargetAccountId ? { switchTargetAccountId } : {}),
  });
}
