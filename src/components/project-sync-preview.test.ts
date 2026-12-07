import { describe, expect, it } from "vitest";

import { defaultProjectChoices, requiresRemovalConfirmation } from "./project-sync-preview";
import type { WorkBuddyProjectPreview } from "@/lib/types/workbuddy-projects";

describe("project sync preview", () => {
  it("selects only safe fields and includes a recognized unbound conversation", () => {
    const side = { account: { accountId: "a", variant: "cn" as const }, projectId: "project-a" };
    const preview: WorkBuddyProjectPreview = {
      previewToken: "preview",
      source: side,
      target: { ...side, projectId: "project-b" },
      projectName: "Project",
      changes: [
        { field: "name", state: "sourceChanged", source: "New", target: "Old", removesBindings: false },
        { field: "instructions", state: "conflict", source: "A", target: "B", removesBindings: false },
        { field: "experts", resourceKey: "experts:market/expert", state: "sourceChanged", source: [], target: [{ id: "expert", name: "Expert", provider: "market" }], removesBindings: true },
      ],
      sessions: [
        { id: "legacy", title: "Legacy", cwd: "", hasHistory: true, targetProjectBound: false, targetSessionId: "legacy-copy" },
        { id: "bound", title: "Bound", cwd: "", hasHistory: true, targetProjectBound: true, targetSessionId: "bound-copy" },
      ],
      warnings: [],
      resumable: false,
    };

    expect(defaultProjectChoices(preview)).toEqual({
      fields: ["name"],
      resourceKeys: [],
      sessionIds: ["legacy"],
      acknowledgedRemovals: false,
    });
    expect(requiresRemovalConfirmation(preview, {
      ...defaultProjectChoices(preview), resourceKeys: ["experts:market/expert"],
    })).toBe(true);
  });
});
