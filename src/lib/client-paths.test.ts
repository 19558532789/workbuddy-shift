import { describe, expect, it } from "vitest";

import {
  CLIENT_PATH_ROWS,
  CLIENT_PATHS_SECTION_ID,
  clientPathRowId,
  clientPathSettingsHref,
  clientPathSlotFor,
  installerPathFromDirectory,
} from "./client-paths";

/**
 * 「客户端路径」的四行、锚点与「打开失败 → 哪一行」映射（issue #74 / T12、T13）。
 *
 * 这些是**纯函数**：设置页卡片与账号页错误提示共用它们，改一处两边同时生效；
 * 因此这里锁的是「两处不会各自漂移」，而不是某个组件的渲染细节。
 */
describe("客户端路径：行表与锚点", () => {
  it("四行的 slot 与后端 ClientSlot 键名一一对应，且顺序稳定", () => {
    expect(CLIENT_PATH_ROWS.map((row) => row.slot)).toEqual([
      "workbuddyCn",
      "workbuddyAi",
      "codebuddyIde",
      "codebuddyIdeCn",
    ]);
    // 行标题必须唯一：重复会让设置页搜索与「索引 = 渲染」门禁失去区分度。
    const labels = CLIENT_PATH_ROWS.map((row) => row.label);
    expect(new Set(labels).size).toBe(labels.length);
    // 每行都要有主程序名（「选择文件夹」用它拼路径）。
    for (const row of CLIENT_PATH_ROWS) expect(row.expectedName.endsWith(".exe")).toBe(true);
  });

  it("行锚点与整卡锚点各不相同，深链能落到具体一行", () => {
    const ids = CLIENT_PATH_ROWS.map((row) => clientPathRowId(row.slot));
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids).toContain("client-paths-workbuddyCn");
    for (const id of ids) expect(id).not.toBe(CLIENT_PATHS_SECTION_ID);

    expect(clientPathSettingsHref("codebuddyIdeCn")).toBe("/settings#client-paths-codebuddyIdeCn");
    // 没有 slot（CLI）时落到整张卡，不编一个不存在的行为落点。
    expect(clientPathSettingsHref(null)).toBe(`/settings#${CLIENT_PATHS_SECTION_ID}`);
  });
});

describe("打开失败 → 应定位到哪一行", () => {
  it("WorkBuddy 两档位分别落到国内版 / 国际版那一行", () => {
    expect(clientPathSlotFor("workbuddy", "cn")).toBe("workbuddyCn");
    expect(clientPathSlotFor("workbuddy", "ai")).toBe("workbuddyAi");
  });

  it("CodeBuddy IDE 两档位分别落到国际版 / 国内版那一行", () => {
    expect(clientPathSlotFor("codebuddy-ide", "ai")).toBe("codebuddyIde");
    expect(clientPathSlotFor("codebuddy-ide", "cn")).toBe("codebuddyIdeCn");
  });

  it("CLI 没有可指定的安装位置，返回 null（落到整张卡）", () => {
    expect(clientPathSlotFor("codebuddy-cli", "cn")).toBeNull();
    expect(clientPathSlotFor("codebuddy-cli", "ai")).toBeNull();
  });
});

describe("「选择文件夹」→ 程序路径", () => {
  it("普通目录拼上该客户端的程序名（两种分隔符都支持）", () => {
    expect(installerPathFromDirectory("D:\\Tools\\WorkBuddy", "WorkBuddy.exe", "\\")).toBe(
      "D:\\Tools\\WorkBuddy\\WorkBuddy.exe",
    );
    expect(installerPathFromDirectory("/opt/workbuddy", "WorkBuddy.exe", "/")).toBe(
      "/opt/workbuddy/WorkBuddy.exe",
    );
  });

  it("目录带尾分隔符 / 前后空白都不重复分隔符", () => {
    expect(installerPathFromDirectory("  D:\\Tools\\WorkBuddy\\  ", "WorkBuddy.exe", "\\")).toBe(
      "D:\\Tools\\WorkBuddy\\WorkBuddy.exe",
    );
    expect(installerPathFromDirectory("D:/Tools/WorkBuddy/", "WorkBuddy.exe", "\\")).toBe(
      "D:/Tools/WorkBuddy/WorkBuddy.exe",
    );
  });

  it("已经指到程序文件本身时不重复拼接（大小写不敏感）", () => {
    expect(installerPathFromDirectory("D:\\Tools\\workbuddy.exe", "WorkBuddy.exe", "\\")).toBe(
      "D:\\Tools\\workbuddy.exe",
    );
  });

  it("macOS 选中的 .app 包原样使用", () => {
    expect(
      installerPathFromDirectory("/Applications/WorkBuddy.app", "WorkBuddy.exe", "/"),
    ).toBe("/Applications/WorkBuddy.app");
  });

  it("空目录 / 空程序名不造出半截路径", () => {
    expect(installerPathFromDirectory("   ", "WorkBuddy.exe", "\\")).toBe("");
    expect(installerPathFromDirectory("D:\\Tools", "  ", "\\")).toBe("D:\\Tools");
  });
});
