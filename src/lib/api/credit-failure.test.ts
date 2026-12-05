import { describe, expect, it } from "vitest";

import {
  classifyCreditFailure,
  creditRetryAt,
  creditRetryDelayMs,
  creditRetryJitterMs,
  CREDIT_RETRY_DELAYS_MS,
  CREDIT_RETRY_JITTER_RATIO,
  CREDIT_RETRY_MAX_DELAY_MS,
} from "./credit-failure";
import { ApiFailure } from "./failure";

/**
 * Q17：积分查询失败的分级与退避节奏。
 *
 * 这两组都是纯函数，用例直接钉住清单里拍板的口径：
 * - 网络 / 超时 / TLS / DNS → 「网络连接失败，正在自动重试」；
 * - 401 / 403 → 「登录状态异常，需要重新登录」，且**不再自动重试**；
 * - 429 → 「请求过于频繁，稍后重试」；5xx → 「服务暂时不可用，稍后重试」；
 * - 其余 → 「暂时无法获取积分」；原始英文串只进 `detail`，不上屏；
 * - 退避序列 30s / 1m / 2m / 5m / 30m 封顶。
 */

/** 桌面端 `Err(String)` 压平后的真实形状（见问题清单现场证据）。 */
const RAW_REQWEST = "error sending request for url (https://www.codebuddy.cn/v1/user/usage)";

describe("classifyCreditFailure：网络 / 超时", () => {
  const networkCases: ReadonlyArray<{ label: string; cause: unknown }> = [
    { label: "reqwest 的 error sending request", cause: RAW_REQWEST },
    { label: "超时", cause: "operation timed out" },
    { label: "TLS 握手失败", cause: "tls handshake eof" },
    { label: "DNS 解析失败", cause: "dns error: failed to lookup address information" },
    { label: "浏览器 fetch 失败", cause: new TypeError("Failed to fetch") },
    { label: "本机服务未启动（WebUI 通道）", cause: new Error("无法连接 workbuddy-shift 服务，请先运行 `workbuddy-shift`") },
  ];

  it.each(networkCases)("$label → network，且可自动重试", ({ cause }) => {
    const info = classifyCreditFailure(cause);
    expect(info.kind).toBe("network");
    expect(info.message).toBe("网络连接失败，正在自动重试");
    expect(info.retryable).toBe(true);
  });

  it("原始英文串完整保留在 detail 里，但不等于上屏文案", () => {
    const info = classifyCreditFailure(RAW_REQWEST);
    expect(info.detail).toBe(RAW_REQWEST);
    expect(info.message).not.toContain("error sending request");
    expect(info.message).not.toContain("http");
  });
});

describe("classifyCreditFailure：按 HTTP 状态码判档", () => {
  function failure(httpStatus: number, code = httpStatus): ApiFailure {
    return new ApiFailure({ code, message: `请求失败 (${httpStatus})`, failureKind: null, httpStatus });
  }

  it("401 → 登录状态异常，且不自动重试", () => {
    const info = classifyCreditFailure(failure(401));
    expect(info.kind).toBe("unauthorized");
    expect(info.message).toBe("登录状态异常，需要重新登录");
    expect(info.retryable).toBe(false);
  });

  it("403 → 同样是凭据 / 权限问题", () => {
    expect(classifyCreditFailure(failure(403)).kind).toBe("unauthorized");
  });

  it("429 → 请求过于频繁", () => {
    const info = classifyCreditFailure(failure(429));
    expect(info.kind).toBe("rate_limited");
    expect(info.message).toBe("请求过于频繁，稍后重试");
  });

  it.each([500, 502, 503, 504])("%i → 服务暂时不可用", (status) => {
    const info = classifyCreditFailure(failure(status));
    expect(info.kind).toBe("server");
    expect(info.message).toBe("服务暂时不可用，稍后重试");
  });

  it("结构化档位优先：login_expired 按 401 处理，即使没有状态码", () => {
    const info = classifyCreditFailure(
      new ApiFailure({ code: 12153, message: "refresh token revoked", failureKind: "login_expired", httpStatus: null }),
    );
    expect(info.kind).toBe("unauthorized");
    expect(info.retryable).toBe(false);
  });

  it("business code（12153）不当成 HTTP 状态码", () => {
    const info = classifyCreditFailure(
      new ApiFailure({ code: 12153, message: "未知失败", failureKind: null, httpStatus: null }),
    );
    expect(info.kind).toBe("unknown");
  });

  it("只有文本时从「请求失败 (502)」里认出状态码", () => {
    expect(classifyCreditFailure("请求失败 (502)").kind).toBe("server");
  });
});

describe("classifyCreditFailure：其余情况", () => {
  it("结构化档位 gateway_html 归到 server（代理 / 网关那侧不可用，重试有意义）", () => {
    const info = classifyCreditFailure(
      new ApiFailure({
        code: null,
        message: "服务端返回了网页而不是数据，可能是代理或网关拦截",
        failureKind: "gateway_html",
        httpStatus: null,
      }),
    );
    expect(info.kind).toBe("server");
    expect(info.retryable).toBe(true);
  });

  it("没有可识别特征 → unknown，文案仍是中文", () => {
    const info = classifyCreditFailure("boom");
    expect(info.kind).toBe("unknown");
    expect(info.message).toBe("暂时无法获取积分");
    expect(info.retryable).toBe(true);
  });

  it("未知抛出值也能给出人话（不会抛异常）", () => {
    expect(classifyCreditFailure(undefined).kind).toBe("unknown");
    expect(classifyCreditFailure({ weird: true }).kind).toBe("unknown");
  });
});

describe("creditRetryDelayMs：30s / 1m / 2m / 5m / 30m 封顶", () => {
  it("序列本身与清单一致", () => {
    expect(CREDIT_RETRY_DELAYS_MS).toEqual([30_000, 60_000, 120_000, 300_000, 1_800_000]);
    expect(CREDIT_RETRY_MAX_DELAY_MS).toBe(1_800_000);
  });

  it.each([
    [1, 30_000],
    [2, 60_000],
    [3, 120_000],
    [4, 300_000],
    [5, 1_800_000],
    [6, 1_800_000],
    [99, 1_800_000],
  ])("第 %i 次失败后等 %i 毫秒", (attempts, expected) => {
    expect(creditRetryDelayMs(attempts)).toBe(expected);
  });

  it("越界输入按第一档处理（调用方不必自己夹取）", () => {
    expect(creditRetryDelayMs(0)).toBe(30_000);
    expect(creditRetryDelayMs(-3)).toBe(30_000);
    expect(creditRetryDelayMs(Number.NaN)).toBe(30_000);
  });
});

describe("creditRetryJitterMs：多账号错峰", () => {
  it("抖动落在 [0, 15%] 之内", () => {
    for (const attempts of [1, 2, 3, 4, 5, 8]) {
      const delay = creditRetryDelayMs(attempts);
      const jitter = creditRetryJitterMs("acc-1", attempts);
      expect(jitter).toBeGreaterThanOrEqual(0);
      expect(jitter).toBeLessThanOrEqual(Math.round(delay * CREDIT_RETRY_JITTER_RATIO));
    }
  });

  it("同一账号同一次失败永远得到同一个偏移（可测、不会每次渲染都变）", () => {
    const first = creditRetryJitterMs("acc-alpha", 2);
    const second = creditRetryJitterMs("acc-alpha", 2);
    expect(first).toBe(second);
  });

  it("不同账号的偏移不全相同（否则同时恢复时会集中打接口）", () => {
    const values = ["acc-a", "acc-b", "acc-c", "acc-d", "acc-e"].map((id) => creditRetryJitterMs(id, 1));
    expect(new Set(values).size).toBeGreaterThan(1);
  });
});

describe("creditRetryAt：下次重试时刻", () => {
  it("= now + 退避间隔 + 抖动", () => {
    const now = 1_700_000_000_000;
    const at = creditRetryAt(now, 1, "acc-1");
    expect(at).toBe(now + 30_000 + creditRetryJitterMs("acc-1", 1));
    // 抖动不会把「第一档 30s」推过 40s，恢复网络后仍能在 1 分钟内自动恢复。
    expect(at - now).toBeGreaterThanOrEqual(30_000);
    expect(at - now).toBeLessThanOrEqual(30_000 + Math.round(30_000 * CREDIT_RETRY_JITTER_RATIO));
  });
});
