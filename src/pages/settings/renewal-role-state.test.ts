import { describe, expect, it } from "vitest";

import type {
  RenewalAccountOwnership,
  RenewalOwnershipSnapshot,
  RenewalPolicy,
} from "@/lib/types";

import {
  canSaveRole,
  defaultRole,
  migrationHint,
  READONLY_COVERAGE_NOTE,
  RENEWAL_BOUNDARY_NOTES,
  RENEWAL_ROLE_OPTIONS,
  roleDirty,
  roleLabel,
  roleSaveHint,
  roleSourceNotice,
  saveButtonLabel,
  savedRoleMessage,
} from "./renewal-role-state";

const DEFAULTS: RenewalPolicy["defaults"] = {
  role: "primary",
  readonlyBlocksRefresh: true,
  readonlyBlocksCredentialWrites: true,
  unknownOwnerBlocksRefresh: true,
  manualBypass: false,
};

function policy(overrides: Partial<RenewalPolicy> = {}): RenewalPolicy {
  return { schemaVersion: 1, role: "primary", updatedAt: 1_700_000_000_000, roleSource: "file", defaults: DEFAULTS, ...overrides };
}

function ownership(owner: RenewalAccountOwnership["owner"], allowed: boolean): RenewalAccountOwnership {
  return {
    accountId: "a",
    owner,
    generation: 1,
    allowed,
    reason: allowed ? null : "owner_unknown",
    recovery: allowed ? null : "请重新登录",
    updatedAt: null,
    updatedBy: null,
    rtJtiPrefix: null,
  };
}

function snapshot(accounts: RenewalAccountOwnership[], role: RenewalPolicy["role"] = "primary"): RenewalOwnershipSnapshot {
  return { role, roleSource: "file", accounts, inflightCount: 0, defaults: { ...DEFAULTS, role } };
}

describe("续期主机与只读：角色文案与脏检查", () => {
  it("角色显示名含唯一主机语义，两个选项顺序固定（先主机后只读）", () => {
    expect(roleLabel("primary")).toContain("唯一主机");
    expect(roleLabel("readonly")).toContain("只读");
    expect(RENEWAL_ROLE_OPTIONS.map((option) => option.value)).toEqual(["primary", "readonly"]);
    // 只读选项必须写明「所有续期入口不发出刷新令牌请求」这个承诺口径。
    expect(RENEWAL_ROLE_OPTIONS[1].description).toContain("刷新令牌");
  });

  it("脏检查：未加载不算脏、选回已保存值不算脏、改了才算脏", () => {
    expect(roleDirty(null, "readonly")).toBe(false);
    expect(roleDirty(policy(), "primary")).toBe(false);
    expect(roleDirty(policy({ role: "readonly" }), "primary")).toBe(true);
  });

  it("保存按钮：未加载 / 未改 / 保存中不可点；改了才可点", () => {
    expect(canSaveRole(null, "readonly", false)).toBe(false);
    expect(canSaveRole(policy(), "primary", false)).toBe(false);
    expect(canSaveRole(policy(), "readonly", true)).toBe(false);
    expect(canSaveRole(policy(), "readonly", false)).toBe(true);
    expect(saveButtonLabel(false)).toBe("保存并回读");
    expect(saveButtonLabel(true)).toBe("保存中…");
  });

  it("保存成功提示必须使用**回读值**，不能用本地选择冒充", () => {
    expect(savedRoleMessage(policy({ role: "readonly" }))).toContain("只读副机");
    expect(roleSaveHint(policy({ role: "readonly" }))).toContain("只读阻断");
    expect(roleSaveHint(policy({ role: "primary" }))).toContain("唯一主机");
  });
});

describe("续期主机与只读：来源提示与迁移提示", () => {
  it("只对 missing/invalid-defaulted 给提示，正常 file 不给噪音", () => {
    expect(roleSourceNotice(null)).toBeNull();
    expect(roleSourceNotice(policy({ roleSource: "file" }))).toBeNull();
    expect(roleSourceNotice(policy({ roleSource: "invalid-defaulted" }))).toContain("无效");
    expect(roleSourceNotice(policy({ roleSource: "missing-defaulted" }))).toContain("默认值");
  });

  it("出厂默认值只来自后端下发；没下发时不渲染恢复入口", () => {
    expect(defaultRole(policy())).toBe("primary");
    expect(defaultRole(null)).toBeNull();
  });

  it("迁移提示按后端 allowed=false 计数，不按 owner 猜测", () => {
    expect(migrationHint(null)).toBeNull();
    // 全部放行 → 不显示空提示。
    expect(migrationHint(snapshot([ownership("shift", true)]))).toBeNull();
    const hint = migrationHint(
      snapshot([ownership("unknown", false), ownership("shift", true), ownership("revoked", false)]),
    );
    expect(hint).toContain("2 个账号");
    // 只读设备用另一句：不是迁移，而是本机主动只读。
    const readonly = migrationHint(snapshot([ownership("shift", false)], "readonly"));
    expect(readonly).toContain("只读副机");
    expect(readonly).toContain("1 个账号");
  });

  it("只读覆盖说明包含全部入口清单 + 普通资源请求边界", () => {
    for (const entry of ["保活", "立即续期", "401", "签到", "积分", "旅行", "每日活跃", "轮换", "复核", "CLI", "WebUI", "启动任务"]) {
      expect(READONLY_COVERAGE_NOTE, `只读说明缺少入口：${entry}`).toContain(entry);
    }
    expect(READONLY_COVERAGE_NOTE).toContain("请求数都是 0");
    expect(READONLY_COVERAGE_NOTE).toContain("普通资源请求");
  });

  it("边界说明必须覆盖官方客户端 / 另一台机器 / 上游撤销 / 不承诺绝不 401", () => {
    const text = RENEWAL_BOUNDARY_NOTES.join("\n");
    for (const word of ["官方", "另一台", "上游", "401", "fencing"]) {
      expect(text, `边界说明缺少：${word}`).toContain(word);
    }
  });
});
