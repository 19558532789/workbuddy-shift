import { describe, expect, it } from "vitest";

import {
  damagedLineConfirmText,
  findDamagedLine,
  parseDamagedLine,
  shouldAskToDrop,
  skippedLineNotes,
} from "./damaged-line-confirm";

/** issue #45 的真实错误外形（会话内容无法验证 + 逐行诊断，末行标记在括号里）。 */
const MID_FILE_ERROR =
  "会话内容无法验证（第 223428 行的格式无法识别（第 1 列，expected value；该行 2105 字节；不是末行），内容可能不完整），未复制";

describe("parseDamagedLine", () => {
  it("从中间坏行诊断里取出行号与字节数", () => {
    expect(parseDamagedLine(MID_FILE_ERROR)).toEqual({ line: 223428, bytes: 2105 });
  });

  it("列号不会被当成行号：取的是第一个「第 N 行」", () => {
    // 诊断里的「第 1 列」比行号短、且出现在行号之后；这里反着造一份，确保取的是「行」。
    expect(parseDamagedLine("第 12 行的格式无法识别（第 7 列，expected value；该行 30 字节；不是末行）"))
      .toEqual({ line: 12, bytes: 30 });
  });

  it("解析不出来就返回 null（宁可少一个入口，也不要误报）", () => {
    expect(parseDamagedLine("")).toBeNull();
    expect(parseDamagedLine("复制失败")).toBeNull();
    // 只有行号没有字节数：形状不完整，不敢据此弹「跳过」。
    expect(parseDamagedLine("第 12 行的格式无法识别（第 1 列，expected value）")).toBeNull();
    // 只有字节数没有行号。
    expect(parseDamagedLine("该行 30 字节无法解析")).toBeNull();
  });

  it("末行形态不误判：整行跳过帮不上忙（既有末行截断修复已处理）", () => {
    expect(
      parseDamagedLine("第 9 行的格式无法识别（第 1 列，EOF while parsing a string；该行 40 字节；文件末行），内容可能不完整"),
    ).toBeNull();
  });

  it("成功记账不是待确认的失败：「已跳过第 N 行（M 字节）」不触发弹框", () => {
    expect(parseDamagedLine("已跳过第 223428 行（2105 字节）：该行无法解析，内容可能少 1–2 条记录")).toBeNull();
  });

  it("零值不弹框（行号 1-based、空行另有文案）", () => {
    expect(parseDamagedLine("第 0 行的格式无法识别（该行 0 字节；不是末行）")).toBeNull();
  });
});

describe("findDamagedLine", () => {
  it("一批错误里取第一条坏行诊断", () => {
    const match = findDamagedLine(["复制失败：会话内容不存在", MID_FILE_ERROR]);
    expect(match?.line).toBe(223428);
    expect(match?.bytes).toBe(2105);
    expect(match?.message).toBe(MID_FILE_ERROR);
  });

  it("没有坏行诊断时返回 null：界面不弹框、不自动重试", () => {
    expect(findDamagedLine([])).toBeNull();
    expect(findDamagedLine(["会话内容不存在，未复制", "数据库中找不到源会话记录，未复制"])).toBeNull();
  });
});

describe("damagedLineConfirmText", () => {
  it("文案逐字固定，行号与字节数取实际值", () => {
    expect(damagedLineConfirmText({ line: 223428, bytes: 2105 })).toBe(
      "第 223428 行（2105 字节）无法解析。继续将跳过该行，可能导致缺失 1–2 条记录。",
    );
  });
});

describe("shouldAskToDrop", () => {
  it("中间坏行且本次没带开关：给出确认项", () => {
    expect(shouldAskToDrop([MID_FILE_ERROR], false)?.line).toBe(223428);
  });

  it("解析不出行号时返回 null：不弹框、不自动重试，保持原错误提示", () => {
    expect(shouldAskToDrop(["会话内容不存在，未复制"], false)).toBeNull();
    expect(shouldAskToDrop([], false)).toBeNull();
    // 只有行号没有字节数（形状不完整）同样不弹框。
    expect(shouldAskToDrop(["第 12 行的格式无法识别"], false)).toBeNull();
  });

  it("本次已经带了跳过开关还失败：不再重复询问（防死循环）", () => {
    expect(shouldAskToDrop([MID_FILE_ERROR], true)).toBeNull();
  });
});

describe("skippedLineNotes", () => {
  it("只取「已跳过」记账，且没有修复说明时为空", () => {
    expect(skippedLineNotes({})).toEqual([]);
    expect(skippedLineNotes({ copied: [{}, { sourceRepaired: "源会话第 3 行有 2 条记录粘连，已拆分为独立记录（内容未丢失）" }] })).toEqual([]);
    const notes = skippedLineNotes({
      copied: [
        { sourceRepaired: "已跳过第 223428 行（2105 字节）：该行无法解析，内容可能少 1–2 条记录" },
        { sourceRepaired: "源会话第 3 行有 2 条记录粘连，已拆分为独立记录（内容未丢失）" },
      ],
    });
    expect(notes).toEqual(["已跳过第 223428 行（2105 字节）：该行无法解析，内容可能少 1–2 条记录"]);
  });
});
