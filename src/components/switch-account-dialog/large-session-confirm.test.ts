import { describe, expect, it } from "vitest";

import type { NeedsConfirmItem } from "@/lib/types";

import {
  backendWarnings,
  describeLargeSession,
  formatBytes,
  isOverTwoGibibytes,
  LARGE_WARN_BYTES,
  needsConfirmOf,
  overTwoGibWarning,
} from "./large-session-confirm";

const sample: NeedsConfirmItem = {
  id: "session-1",
  sizeBytes: 1_500 * 1024 * 1024,
  estTime: "约 2 分钟",
  estMemPeakBytes: 256 * 1024 * 1024,
  diskNeededBytes: 900 * 1024 * 1024,
  interruptRisk: "中断会留下临时文件，下次写入前需清理",
  warnings: ["体积较大", "可能留下临时文件"],
};

describe("needsConfirmOf", () => {
  it("回执有待确认项时原样返回，缺字段 / 空数组回落空数组", () => {
    expect(needsConfirmOf({ needsConfirm: [sample] })).toEqual([sample]);
    expect(needsConfirmOf({ needsConfirm: [] })).toEqual([]);
    expect(needsConfirmOf(undefined)).toEqual([]);
    expect(needsConfirmOf(null)).toEqual([]);
  });
});

describe("formatBytes", () => {
  it("按量级换算并取整", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1024)).toBe("1 KB");
    expect(formatBytes(1024 * 1024)).toBe("1 MB");
    expect(formatBytes(3 * 1024 * 1024 * 1024)).toBe("3 GB");
  });
});

describe("describeLargeSession", () => {
  it("固定五行，顺序为大小 → 耗时 → 内存峰值 → 磁盘 → 中断后果", () => {
    const rows = describeLargeSession(sample);
    expect(rows.map((row) => row.label)).toEqual([
      "会话大小",
      "预计耗时",
      "预计内存峰值",
      "需要磁盘空间",
      "中断后果",
    ]);
    expect(rows[0].value).toBe("1.5 GB");
    expect(rows[1].value).toBe("约 2 分钟");
  });

  it("缺耗时 / 中断后果时回落到「未知」", () => {
    const rows = describeLargeSession({
      ...sample,
      estTime: "",
      interruptRisk: "",
    });
    expect(rows[1].value).toBe("未知");
    expect(rows[4].value).toBe("未知");
  });
});

describe("isOverTwoGibibytes", () => {
  it("以 2GiB 为阈值，超过才为 true", () => {
    expect(isOverTwoGibibytes({ ...sample, sizeBytes: LARGE_WARN_BYTES })).toBe(false);
    expect(isOverTwoGibibytes({ ...sample, sizeBytes: LARGE_WARN_BYTES + 1 })).toBe(true);
    expect(isOverTwoGibibytes({ ...sample, sizeBytes: 3 * 1024 * 1024 * 1024 })).toBe(true);
  });
});

describe("overTwoGibWarning", () => {
  it("说明分钟级耗时与 *.tmp-<uuid> 临时文件残留", () => {
    const text = overTwoGibWarning();
    expect(text).toContain("分钟级");
    expect(text).toContain("*.tmp-<uuid>");
  });
});

describe("backendWarnings", () => {
  it("过滤空值并原样回显后端条目", () => {
    expect(backendWarnings({ ...sample, warnings: ["", "  ", "临时文件"] })).toEqual(["临时文件"]);
    expect(backendWarnings({ ...sample, warnings: undefined })).toEqual([]);
  });
});
