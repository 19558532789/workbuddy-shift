import { describe, expect, it } from "vitest";

import { ApiFailure } from "@/lib/api";
import { failureDescription } from "./failure-notice";

function failure(overrides: Partial<{ shiftCode: string; hint: string }> = {}) {
  return new ApiFailure({
    code: 400,
    message: "复制后的内容无法校验（内容为空），未复制",
    failureKind: null,
    httpStatus: 400,
    shiftCode: overrides.shiftCode ?? null,
    hint: overrides.hint ?? null,
  });
}

describe("failureDescription", () => {
  it("把原因、下一步与错误码拼成一条可执行的提示", () => {
    const text = failureDescription(
      failure({
        shiftCode: "SHIFT-SESSION-COPY-NOT-READ",
        hint: "到「设置 → 未完成的写入」结束这条记录后重试",
      }),
    );
    expect(text).toBe(
      "复制后的内容无法校验（内容为空），未复制；下一步：到「设置 → 未完成的写入」结束这条记录后重试；错误码：SHIFT-SESSION-COPY-NOT-READ",
    );
  });

  it("缺 hint / code 时只回原因，不补猜测文案", () => {
    expect(failureDescription(failure())).toBe("复制后的内容无法校验（内容为空），未复制");
    expect(failureDescription("普通字符串错误")).toBe("普通字符串错误");
  });

  it("非结构化抛出值不抛错（与 asError 同口径）", () => {
    expect(() => failureDescription(null)).not.toThrow();
    expect(failureDescription(500)).toBe("500");
  });
});
