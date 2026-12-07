import type { WbVariant } from "./account";

export interface WorkBuddyProject {
  projectId: string;
  name: string;
  role: string;
}

export interface ProjectReference {
  account: { accountId: string; variant: WbVariant };
  projectId: string;
}

export type ProjectField = "name" | "instructions" | "experts" | "skills";

export type ProjectResource = {
  id: string;
  name: string;
  provider: string;
  sourceId?: string;
  version?: string;
};

export type ProjectChange = {
  field: ProjectField;
  state: "equal" | "sourceChanged" | "targetChanged" | "conflict";
  source: string | ProjectResource[];
  target: string | ProjectResource[];
  removesBindings: boolean;
  resourceKey?: string;
};

export interface ProjectSession {
  id: string;
  title: string;
  cwd: string;
  hasHistory: boolean;
  targetProjectBound: boolean;
  targetSessionId?: string;
  blocked?: string;
  sync?: { groupId: string; state: string; availableMode: string | null };
}

export interface WorkBuddyProjectPreview {
  previewToken: string;
  source: ProjectReference;
  target: ProjectReference | null;
  projectName: string;
  changes: ProjectChange[];
  sessions: ProjectSession[];
  warnings: string[];
  resumable: boolean;
}

export interface ProjectPreviewRequest {
  sourceAccountId: string;
  sourceProjectId: string;
  targetAccountId: string;
  targetProjectId?: string;
}

export interface ProjectApplyRequest {
  previewToken: string;
  fields: ProjectField[];
  resourceKeys: string[];
  sessionIds: string[];
  acknowledgedRemovals: boolean;
}

export interface WorkBuddyProjectReport {
  targetProjectId: string;
  projectName: string;
  created: boolean;
  appliedFields: ProjectField[];
  sessionsBound: number;
  sessionsSynced: number;
}
