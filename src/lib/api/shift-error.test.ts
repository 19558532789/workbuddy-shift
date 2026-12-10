import { describe, expect, it } from "vitest";

import { ApiFailure, asError, shiftErrorOf } from "./index";
import {
  BLOCKING_CODES,
  buildDiagnostic,
  describeFailure,
  extractCode,
  findBlockingError,
  isBlockingCode,
  maskSensitive,
  parseShiftError,
} from "../types/shift-error";

describe("asError / shiftErrorOf 错误信封读取", () => {
  it("旧形状 { ok:false, error }：结构化读取文案 / code / hint，asError 既有怪癖不变", () => {
    const legacy = { ok: false, error: "缺少 accountId" };
    // 既有 asError 对对象保持 JSON.stringify 怪癖（不读 error 字段），既有契约不动；
    // 结构化字段由 shiftErrorOf 读出。
    expect(asError(legacy)).toBe(JSON.stringify(legacy));
    const parsed = shiftErrorOf(legacy);
    expect(parsed.message).toBe("缺少 accountId");
    expect(parsed.code).toBeNull();
    expect(parsed.hint).toBeNull();
  });

  it("新形状带 code/hint：额外读出稳定错误码与下一步，error 语义不变", () => {
    const envelope = {
      ok: false,
      error: "会话正文未读取，无法继续复制",
      code: "SHIFT-SESSION-COPY-NOT-READ",
      hint: "打开「设置 → 未完成的写入」查看残留操作",
    };
    expect(asError(envelope)).toBe(JSON.stringify(envelope));
    const parsed = shiftErrorOf(envelope);
    expect(parsed.message).toBe("会话正文未读取，无法继续复制");
    expect(parsed.code).toBe("SHIFT-SESSION-COPY-NOT-READ");
    expect(parsed.hint).toBe("打开「设置 → 未完成的写入」查看残留操作");
  });

  it("纯 String 内嵌 SHIFT- 前缀：用错误码前缀解析兼容，提取不到即为 null", () => {
    const prefixed = "SHIFT-CLI-PROCESS-UNKNOWN: 读不到命令行，请先手动退出客户端";
    const parsed = shiftErrorOf(prefixed);
    expect(parsed.message).toBe(prefixed);
    expect(parsed.code).toBe("SHIFT-CLI-PROCESS-UNKNOWN");
    expect(parsed.hint).toBeNull();

    const plain = shiftErrorOf("网络连接超时，请稍后重试");
    expect(plain.code).toBeNull();
    expect(plain.message).toBe("网络连接超时，请稍后重试");
  });

  it("Error 实例：取 message，错误码从文案中提取", () => {
    const failure = new Error("SHIFT-CREDENTIAL-REVOKED: 凭据已被吊销");
    const parsed = shiftErrorOf(failure);
    expect(parsed.message).toBe("SHIFT-CREDENTIAL-REVOKED: 凭据已被吊销");
    expect(parsed.code).toBe("SHIFT-CREDENTIAL-REVOKED");
  });

  it("ApiFailure 上挂的信封 code / hint 优先于「从文案提取」", () => {
    const failure = new ApiFailure({
      code: 409,
      message: "仍有其它账号的会话残留",
      failureKind: null,
      httpStatus: 409,
      shiftCode: "SHIFT-SWITCH-PROFILE-RESIDUE",
      hint: "先到客户端退出其它账号后再切号",
    });
    const parsed = shiftErrorOf(failure);
    expect(parsed.code).toBe("SHIFT-SWITCH-PROFILE-RESIDUE");
    expect(parsed.hint).toBe("先到客户端退出其它账号后再切号");
  });

  it("null / undefined / 数字：保留既有 asError 怪癖，不抛错、不造假码", () => {
    for (const value of [null, undefined, 500, ""]) {
      expect(() => parseShiftError(value)).not.toThrow();
      expect(shiftErrorOf(value).code).toBeNull();
    }
    expect(asError(null)).toBe('"未知错误"');
    expect(asError(undefined)).toBe('"未知错误"');
    expect(asError(500)).toBe("500");
  });

  it("字段缺失 / 形状异常的对象：安全降级，message 回落到 JSON 串", () => {
    const parsed = parseShiftError({ foo: "bar" });
    expect(parsed.message).toBe(JSON.stringify({ foo: "bar" }));
    expect(parsed.code).toBeNull();
    expect(parsed.hint).toBeNull();

    // code 字段不是 SHIFT 词法时，回退到从 message 提取；两处都没有则 null。
    const mismatched = parseShiftError({ error: "SHIFT-SWITCH-PROFILE-RESIDUE: 仍有残留", code: 409 });
    expect(mismatched.code).toBe("SHIFT-SWITCH-PROFILE-RESIDUE");
  });

  it("extractCode 只认 SHIFT- 词法，普通大写串不误匹配", () => {
    expect(extractCode("请检查 HTTP 500 状态")).toBeNull();
    expect(extractCode("见 SHIFT-SESSION-RECOVERY-BLOCKED 记录")).toBe(
      "SHIFT-SESSION-RECOVERY-BLOCKED",
    );
  });
});

describe("阻断类判定与对话框选择", () => {
  it("五个锁定阻断码均判为阻断，其余错误码 / null 不猜", () => {
    for (const code of BLOCKING_CODES) {
      expect(isBlockingCode(code)).toBe(true);
    }
    expect(isBlockingCode("SHIFT-SESSION-LINK-DUPLICATE")).toBe(false);
    expect(isBlockingCode(null)).toBe(false);
    expect(isBlockingCode(undefined)).toBe(false);
  });

  it("findBlockingError 返回第一条阻断类；全是非阻断类时返回 null", () => {
    const mixed = [
      shiftErrorOf("签到超时，可重试"),
      shiftErrorOf("SHIFT-SESSION-RECOVERY-BLOCKED: 恢复被阻断"),
      shiftErrorOf("SHIFT-CLI-PROCESS-UNKNOWN: 读不到命令行"),
    ];
    expect(findBlockingError(mixed)?.code).toBe("SHIFT-SESSION-RECOVERY-BLOCKED");

    const skipped = [shiftErrorOf("账号已关闭自动签到"), shiftErrorOf("网关返回网页")];
    expect(findBlockingError(skipped)).toBeNull();
  });
});

describe("四段式 helper", () => {
  it("含 hint：下一步取 hint，原因行脱敏，是否改动数据缺省为不确定", () => {
    const info = shiftErrorOf({
      error: "客户端进程残留 linxphy@example.com",
      code: "SHIFT-SWITCH-PROFILE-RESIDUE",
      hint: "清理残留会话后重试",
    });
    const segment = describeFailure(info);
    expect(segment.whatHappened).toContain("***@example.com");
    expect(segment.nextStep).toBe("清理残留会话后重试");
    expect(segment.changedData).toBe("unknown");
  });

  it("缺 hint 且无入口提示：回落到通用下一步，含诊断包入口", () => {
    const segment = describeFailure(shiftErrorOf("网络抖动"));
    expect(segment.nextStep).toContain("设置 → 诊断包");
  });

  it("changedData 由调用方传入并原样保留", () => {
    const changed = describeFailure(shiftErrorOf("已写入备份"), { changedData: "changed" });
    expect(changed.changedData).toBe("changed");
    const unchanged = describeFailure(shiftErrorOf("只读校验"), { changedData: "unchanged" });
    expect(unchanged.changedData).toBe("unchanged");
  });
});

describe("诊断文本组装与脱敏", () => {
  const errors = [
    shiftErrorOf({
      error: "令牌 ghp_0123456789abcdefghijklmnopqrstuvwxyzABCD 已失效",
      code: "SHIFT-CREDENTIAL-REVOKED",
      hint: "重新走一次登录授权",
    }),
    shiftErrorOf("SHIFT-SESSION-COPY-NOT-READ: 源正文未读取（user@example.org）"),
  ];

  it("含错误码 / 下一步 / 来源 / 日志入口提示", () => {
    const text = buildDiagnostic(errors, { source: "session-copy-tab" });
    expect(text).toContain("SHIFT-CREDENTIAL-REVOKED");
    expect(text).toContain("SHIFT-SESSION-COPY-NOT-READ");
    expect(text).toContain("重新走一次登录授权");
    expect(text).toContain("来源: session-copy-tab");
    expect(text).toContain("设置 → 诊断包");
  });

  it("不含 token 与完整邮箱；长串 id 打码，错误码保留", () => {
    const text = buildDiagnostic(errors);
    expect(text).not.toContain("ghp_0123456789abcdefghijklmnopqrstuvwxyzABCD");
    expect(text).not.toContain("user@example.org");
    expect(text).toContain("***@example.org");
    expect(text).toContain("SHIFT-CREDENTIAL-REVOKED");
  });

  it("maskSensitive：邮箱留域名、长令牌打码、SHIFT 码不被误伤", () => {
    expect(maskSensitive("联系 linxphy@example.com")).toBe("联系 ***@example.com");
    expect(maskSensitive("id=0123456789abcdef0123456789abcdef")).toBe("id=***");
    expect(maskSensitive("码: SHIFT-CLI-PROCESS-UNKNOWN")).toBe("码: SHIFT-CLI-PROCESS-UNKNOWN");
  });
});
