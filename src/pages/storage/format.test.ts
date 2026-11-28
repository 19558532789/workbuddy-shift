import { describe, expect, it } from "vitest";

import { formatBytes, rowStatusHint, rowStatusLabel } from "./format";

describe("字节格式化", () => {
  it("116 KB 这类小体积不显示小数（与提示条同口径）", () => {
    expect(formatBytes(116 * 1024)).toBe("116 KB");
    expect(formatBytes(0)).toBe("0 B");
  });
});

describe("会话行状态文案（R9-06）", () => {
  it("客户端已删除 + 还有文件 → 有残留", () => {
    expect(rowStatusLabel("softDeleted", 3)).toBe("客户端已删除 · 有残留");
    expect(rowStatusHint("softDeleted", 3)).toContain("不改变客户端的删除状态");
  });

  it("客户端已删除 + 只剩数据库行 → 仅数据库行", () => {
    expect(rowStatusLabel("softDeleted", 0)).toBe("客户端已删除 · 仅数据库行");
    expect(rowStatusHint("softDeleted", 0)).toContain("没有可释放空间");
  });

  it("没有数据库行 → 不是「已删除」，而是客户端已无此会话", () => {
    expect(rowStatusLabel("none", 2)).toBe("客户端已无此会话 · 仅残留文件");
    expect(rowStatusHint("none", 2)).toContain("只有残留文件");
  });

  it("存活行文案不变", () => {
    expect(rowStatusLabel("live", 5)).toBe("存活");
    expect(rowStatusHint("live", 5)).toContain("未删除");
  });
});
