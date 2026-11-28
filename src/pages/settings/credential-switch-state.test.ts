import { describe, expect, it } from "vitest";

import type { CredentialConfig } from "@/lib/types/credential";

import {
  NEED_READ_ONLY,
  probeButtonState,
  probeDescription,
  probeResultMessage,
  probeTextState,
  switchDisabled,
  switchTextState,
  writeSwitchDisabled,
  writeSwitchTextState,
} from "./credential-switch-state";

/** 一份「只读开、写关、未探测」的回读值（设置页最常见的初始状态）。 */
function config(overrides: Partial<CredentialConfig> = {}): CredentialConfig {
  return {
    decryptReadOnly: true,
    decryptWrite: false,
    firstPromptShown: true,
    platformProbe: "unknown",
    platformProbeVersion: "",
    ...overrides,
  };
}

describe("开关行内文案", () => {
  it("空闲时按开关位显示已开启 / 已关闭", () => {
    expect(switchTextState(true, "read", null)).toEqual({ text: "已开启", tone: "on" });
    expect(switchTextState(false, "read", null)).toEqual({ text: "已关闭", tone: "off" });
    // 写开关行的「只读关闭 → 需先开启只读」由 writeSwitchTextState 负责（见下一组）。
    expect(writeSwitchTextState(false, true, null)).toEqual({ text: "已关闭", tone: "off" });
  });

  it("保存中只显示在自己那一行", () => {
    // pending = "read"：只读行保存中，写开关仍如实显示当前状态。
    expect(switchTextState(true, "read", "read")).toEqual({ text: "保存中…", tone: "busy" });
    expect(writeSwitchTextState(false, true, "read")).toEqual({ text: "已关闭", tone: "off" });
    // 反过来同理。
    expect(switchTextState(true, "read", "write")).toEqual({ text: "已开启", tone: "on" });
    expect(writeSwitchTextState(true, true, "write")).toEqual({ text: "保存中…", tone: "busy" });
  });

  it("恢复默认同时改两个开关，两行都显示保存中", () => {
    expect(switchTextState(true, "read", "restore").text).toBe("保存中…");
    expect(writeSwitchTextState(false, true, "restore").text).toBe("保存中…");
  });

  it("探测 / 首次说明不改开关文案", () => {
    for (const pending of ["probe", "notice"] as const) {
      expect(switchTextState(true, "read", pending).text).toBe("已开启");
      expect(writeSwitchTextState(false, true, pending).text).toBe("已关闭");
    }
  });
});

describe("开关禁用条件", () => {
  it("任何写操作进行中两个开关都禁用", () => {
    expect(switchDisabled(null)).toBe(false);
    for (const pending of ["read", "write", "probe", "notice", "restore"] as const) {
      expect(switchDisabled(pending)).toBe(true);
    }
  });

  it("只读关闭时写开关的文案换成禁用原因，且保持禁用", () => {
    expect(writeSwitchTextState(false, false, null)).toEqual({ text: NEED_READ_ONLY, tone: "off" });
    expect(writeSwitchTextState(true, false, null)).toEqual({ text: NEED_READ_ONLY, tone: "off" });
    expect(NEED_READ_ONLY).toBe("需先开启只读");
    expect(writeSwitchDisabled(false, null)).toBe(true);
    // 只读开 → 回到正常文案，可操作。
    expect(writeSwitchTextState(false, true, null)).toEqual({ text: "已关闭", tone: "off" });
    expect(writeSwitchTextState(true, true, null)).toEqual({ text: "已开启", tone: "on" });
    expect(writeSwitchDisabled(true, null)).toBe(false);
  });

  it("写开关保存中优先显示保存中（含恢复默认），只读行不受影响", () => {
    expect(writeSwitchTextState(false, true, "write").text).toBe("保存中…");
    expect(writeSwitchTextState(false, false, "restore").text).toBe("保存中…");
    expect(writeSwitchTextState(false, true, "read").text).toBe("已关闭");
    expect(switchTextState(true, "read", "write").text).toBe("已开启");
    // 只读开着但正在保存 → 写开关禁用（原因由行内「保存中…」表达）。
    expect(writeSwitchDisabled(true, "read")).toBe(true);
  });
});

describe("探测结论文案", () => {
  it("探测中显示检测中…，其余按结论显示", () => {
    expect(probeTextState("ok", "probe")).toEqual({ text: "检测中…", tone: "busy" });
    expect(probeTextState("ok", null)).toEqual({ text: "可用", tone: "ok" });
    expect(probeTextState("failed", null)).toEqual({ text: "不可用", tone: "failed" });
    expect(probeTextState("unknown", null)).toEqual({ text: "尚未探测", tone: "unknown" });
  });

  it("说明文案带客户端版本，未知时不带", () => {
    expect(probeDescription(config({ platformProbe: "ok", platformProbeVersion: "5.11.3" }))).toContain(
      "5.11.3",
    );
    expect(probeDescription(config({ platformProbe: "unknown" }))).not.toContain("客户端 ");
  });

  it("检测结果提示区分可用 / 不可用", () => {
    expect(probeResultMessage(config({ platformProbe: "ok", platformProbeVersion: "5.11.3" }))).toEqual({
      ok: true,
      message: "本机客户端解密可用（客户端 5.11.3）",
    });
    expect(probeResultMessage(config({ platformProbe: "failed" })).ok).toBe(false);
  });
});

describe("「立即检测」按钮状态", () => {
  it("可点时标签是立即检测", () => {
    expect(probeButtonState({ readOnlyOn: true, pending: null, hasConfig: true })).toEqual({
      disabled: false,
      label: "立即检测",
      hint: null,
    });
  });

  it("只读关闭时禁用并说明原因", () => {
    expect(probeButtonState({ readOnlyOn: false, pending: null, hasConfig: true })).toEqual({
      disabled: true,
      label: "立即检测",
      hint: NEED_READ_ONLY,
    });
  });

  it("探测进行中显示检测中…", () => {
    expect(probeButtonState({ readOnlyOn: true, pending: "probe", hasConfig: true })).toEqual({
      disabled: true,
      label: "检测中…",
      hint: null,
    });
  });

  it("其它动作在跑时也禁用，但文案不变", () => {
    const state = probeButtonState({ readOnlyOn: true, pending: "restore", hasConfig: true });
    expect(state.disabled).toBe(true);
    expect(state.label).toBe("立即检测");
  });

  it("配置未加载时禁用", () => {
    expect(probeButtonState({ readOnlyOn: false, pending: null, hasConfig: false }).disabled).toBe(true);
  });
});
