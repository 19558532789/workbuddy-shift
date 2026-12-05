import { describe, expect, it } from "vitest";

import {
  CHECKIN_NUMBER_FIELDS,
  ROTATE_NUMBER_FIELDS,
  checkinWindowIssue,
  defaultChanges,
  isProxyDirty,
  logLabel,
  normalizeProxy,
  numberInputHint,
  resolveNumberInput,
  validateProxyUrl,
} from "./helpers";

describe("settings helpers", () => {
  it("logLabel 映射签到结果文案与色调", () => {
    expect(logLabel("success")).toEqual({ text: "签到成功", tone: "success" });
    expect(logLabel("already")).toEqual({ text: "已签到", tone: "warning" });
    expect(logLabel("error")).toEqual({ text: "失败", tone: "error" });
    expect(logLabel("unexpected")).toEqual({ text: "失败", tone: "error" });
  });

  it("checkinWindowIssue：两端都空或都合法时返回 null", () => {
    expect(checkinWindowIssue("", "")).toBeNull();
    expect(checkinWindowIssue("08:00", "09:30")).toBeNull();
    expect(checkinWindowIssue("0:05", "23:59")).toBeNull();
  });

  it("checkinWindowIssue：半填 / 非法格式 / 结束不晚于开始都给出未保存说明", () => {
    expect(checkinWindowIssue("08:00", "")).toContain("需同时选择");
    expect(checkinWindowIssue("", "09:00")).toContain("需同时选择");
    expect(checkinWindowIssue("8点", "09:00")).toContain("HH:MM");
    expect(checkinWindowIssue("24:00", "23:00")).toContain("HH:MM");
    expect(checkinWindowIssue("09:00", "09:00")).toContain("结束时间需晚于开始时间");
    expect(checkinWindowIssue("10:00", "09:00")).toContain("不支持跨午夜");
  });

  it("resolveNumberInput：空 / 非数字返回 null，数字取整收敛到边界", () => {
    const field = CHECKIN_NUMBER_FIELDS.keepalive_days;
    expect(resolveNumberInput("", field)).toBeNull();
    expect(resolveNumberInput("abc", field)).toBeNull();
    expect(resolveNumberInput("7", field)).toBe(7);
    expect(resolveNumberInput("7.6", field)).toBe(8);
    expect(resolveNumberInput("-5", field)).toBe(0);
    expect(resolveNumberInput("999", field)).toBe(90);
  });

  it("resolveNumberInput：无上限字段只收敛下界", () => {
    const field = ROTATE_NUMBER_FIELDS.min_remaining_credits;
    expect(resolveNumberInput("-1", field)).toBe(0);
    expect(resolveNumberInput("99999", field)).toBe(99999);
  });

  it("numberInputHint 按是否有上限给出不同提示", () => {
    expect(numberInputHint(CHECKIN_NUMBER_FIELDS.keepalive_days)).toContain("0–90");
    // Q2（2026-12-05）：label 从「最大闲置续期间隔」改为「续期间隔」——它是
    // 「每个账号多久续一次」的主旋钮，旧名字把实现细节写进了用户可见标题。
    expect(CHECKIN_NUMBER_FIELDS.keepalive_max_idle_hours).toEqual({
      label: "续期间隔",
      min: 1,
      max: 720,
    });
    expect(resolveNumberInput("0", CHECKIN_NUMBER_FIELDS.keepalive_max_idle_hours)).toBe(1);
    expect(resolveNumberInput("721", CHECKIN_NUMBER_FIELDS.keepalive_max_idle_hours)).toBe(720);
    expect(numberInputHint(ROTATE_NUMBER_FIELDS.min_remaining_credits)).toContain("不小于 0");
  });

  it("normalizeProxy 只修剪首尾空白", () => {
    expect(normalizeProxy("  http://127.0.0.1:7897\n")).toBe("http://127.0.0.1:7897");
    expect(normalizeProxy("")).toBe("");
    expect(normalizeProxy(null)).toBe("");
    expect(normalizeProxy(undefined)).toBe("");
    expect(normalizeProxy(" http://a b/ ")).toBe("http://a b/");
  });

  it("validateProxyUrl：空串合法，http/https 且带 host 才通过", () => {
    expect(validateProxyUrl("")).toBeNull();
    expect(validateProxyUrl("   ")).toBeNull();
    expect(validateProxyUrl("http://127.0.0.1:7897")).toBeNull();
    expect(validateProxyUrl(" HTTPS://proxy.example.com:7897 ")).toBeNull();
    expect(validateProxyUrl("http://user:pass@10.0.0.2:1080")).toBeNull();
  });

  it("validateProxyUrl：非 http(s) / 缺 host / 无法解析都拒绝", () => {
    expect(validateProxyUrl("ftp://127.0.0.1:21")).toContain("只支持 http");
    expect(validateProxyUrl("socks5://127.0.0.1:1080")).toContain("只支持 http");
    expect(validateProxyUrl("http://")).toContain("格式不正确");
    expect(validateProxyUrl("127.0.0.1:7897")).toContain("格式不正确");
    expect(validateProxyUrl("not a url")).toContain("格式不正确");
    expect(validateProxyUrl("file:///tmp/proxy")).toContain("只支持 http");
  });

  it("isProxyDirty：仅空白差异不算脏", () => {
    expect(isProxyDirty("", "")).toBe(false);
    expect(isProxyDirty("  ", "")).toBe(false);
    expect(isProxyDirty("", undefined)).toBe(false);
    expect(isProxyDirty(" http://127.0.0.1:7897 ", "http://127.0.0.1:7897")).toBe(false);
    expect(isProxyDirty("http://127.0.0.1:7897", "http://127.0.0.1:7898")).toBe(true);
    expect(isProxyDirty("http://127.0.0.1:7897", "")).toBe(true);
    expect(isProxyDirty("", "http://127.0.0.1:7897")).toBe(true);
  });
});

/**
 * Q22 字段级 / 卡片级恢复默认的纯逻辑：`active_guard_minutes` 的字段定义与差异比对。
 *
 * 差异比对是确认框里「将被改写：检查间隔 15 → 5」那段文字的唯一来源，所以这里钉住
 * 三件事：只列真正会变的字段、后端没下发默认值的键不列、旧的卡片级恢复（整份回填）
 * 不会因为新增字段而多写一个 `undefined`。
 */
describe("恢复默认的差异清单（defaultChanges）", () => {
  const FIELDS = [
    { key: "enabled", label: "启用自动轮换" },
    { key: "check_interval_minutes", label: "检查间隔" },
    { key: "active_guard_minutes", label: "客户端活跃守卫" },
  ] as const;

  it("Q21 的轮换守卫：范围 1–1440，label 与卡片渲染文字一致", () => {
    expect(ROTATE_NUMBER_FIELDS.active_guard_minutes).toEqual({
      label: "客户端活跃守卫",
      min: 1,
      max: 1440,
    });
    // 越界收敛与其它数字参数同一条路径（后端不做范围校验，前端必须先收敛）。
    expect(resolveNumberInput("0", ROTATE_NUMBER_FIELDS.active_guard_minutes)).toBe(1);
    expect(resolveNumberInput("1441", ROTATE_NUMBER_FIELDS.active_guard_minutes)).toBe(1440);
    expect(resolveNumberInput("30", ROTATE_NUMBER_FIELDS.active_guard_minutes)).toBe(30);
  });

  it("只列出真正会变的字段，顺序与入参一致，布尔按「开启 / 关闭」展示", () => {
    const changes = defaultChanges(
      FIELDS,
      { enabled: false, check_interval_minutes: 15, active_guard_minutes: 30 },
      { enabled: true, check_interval_minutes: 5, active_guard_minutes: 30 },
    );
    expect(changes).toEqual([
      { label: "启用自动轮换", from: "关闭", to: "开启" },
      { label: "检查间隔", from: "15", to: "5" },
    ]);
  });

  it("后端没下发默认值（旧后端）时返回空清单，不列出任何字段", () => {
    expect(defaultChanges(FIELDS, { check_interval_minutes: 15 }, undefined)).toEqual([]);
    expect(defaultChanges(FIELDS, undefined, { check_interval_minutes: 5 })).toEqual([]);
    // 某个键缺失：只跳过那一个键，其余照常比对。
    expect(
      defaultChanges(FIELDS, { check_interval_minutes: 15 }, { check_interval_minutes: 5 }),
    ).toEqual([{ label: "检查间隔", from: "15", to: "5" }]);
  });

  it("当前值缺失（配置还没加载完）时不列出该字段", () => {
    expect(defaultChanges(FIELDS, { enabled: false }, { enabled: true, check_interval_minutes: 5 })).toEqual([
      { label: "启用自动轮换", from: "关闭", to: "开启" },
    ]);
  });

  it("自定义 format 生效（时间段 / 名单这类非数字字段）", () => {
    const fields = [
      { key: "checkin_start", label: "签到时间段", format: (value: unknown) => `${String(value)} 起` },
      { key: "excluded_account_ids", label: "参与自动签到的账号" },
    ];
    expect(
      defaultChanges(fields, { checkin_start: "09:00", excluded_account_ids: ["a"] }, {
        checkin_start: "08:00",
        excluded_account_ids: [] as string[],
      }),
    ).toEqual([
      { label: "签到时间段", from: "09:00 起", to: "08:00 起" },
      { label: "参与自动签到的账号", from: "1 项", to: "0 项" },
    ]);
  });
});

