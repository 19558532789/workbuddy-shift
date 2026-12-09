import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { shiftErrorOf } from "@/lib/api";

import { FailureList } from "./failure-list";

describe("FailureList toast 失败条目", () => {
  it("多条失败默认收起并显示摘要条数；展开后逐条列出错误码、原因与下一步", () => {
    const errors = [
      shiftErrorOf({
        error: "源正文未读取",
        code: "SHIFT-SESSION-COPY-NOT-READ",
        hint: "查看「设置 → 未完成的写入」",
      }),
      shiftErrorOf("SHIFT-CLI-PROCESS-UNKNOWN: 读不到命令行，请先手动退出客户端"),
    ];

    const collapsed = renderToStaticMarkup(<FailureList errors={errors} source="sessions" />);
    expect(collapsed).toContain("展开 2 条失败");

    const expanded = renderToStaticMarkup(
      <FailureList errors={errors} source="sessions" initiallyExpanded />,
    );
    expect(expanded).toContain("SHIFT-SESSION-COPY-NOT-READ");
    expect(expanded).toContain("SHIFT-CLI-PROCESS-UNKNOWN");
    expect(expanded).toContain("查看「设置 → 未完成的写入」");
    expect(expanded).toContain("复制诊断信息");
  });

  it("单条失败直接展开，不显示展开开关", () => {
    const html = renderToStaticMarkup(<FailureList errors={[shiftErrorOf("网络抖动")]} />);
    expect(html).toContain("网络抖动");
    expect(html).not.toContain("展开 1 条失败");
  });

  it("空列表整块不渲染", () => {
    expect(renderToStaticMarkup(<FailureList errors={[]} />)).toBe("");
  });
});
