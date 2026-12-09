import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { BannerContent, type UncleanExitPayload } from "./unclean-exit-banner";

const copyRecord: UncleanExitPayload = {
  operation: "复制会话",
  startedAt: 1_700_000_000_000,
  suggestion: "retryOperation",
};

const noop = () => {};

describe("异常退出启动横幅（ISS-06）", () => {
  it("有记录时显示操作名与「查看日志」「重新尝试」两个动作", () => {
    const html = renderToStaticMarkup(
      <BannerContent
        record={copyRecord}
        dismissed={false}
        insetForTitleBar={false}
        onViewLogs={noop}
        onRetry={noop}
        onDismiss={noop}
      />,
    );
    expect(html).toContain("上次的复制会话没有正常结束");
    expect(html).toContain("查看日志");
    expect(html).toContain("重新尝试");
  });

  it("无记录时整块不渲染", () => {
    const html = renderToStaticMarkup(
      <BannerContent
        record={null}
        dismissed={false}
        insetForTitleBar={false}
        onViewLogs={noop}
        onRetry={noop}
        onDismiss={noop}
      />,
    );
    expect(html).toBe("");
  });

  it("关闭后不再出现", () => {
    const html = renderToStaticMarkup(
      <BannerContent
        record={copyRecord}
        dismissed={true}
        insetForTitleBar={false}
        onViewLogs={noop}
        onRetry={noop}
        onDismiss={noop}
      />,
    );
    expect(html).toBe("");
  });

  it("切换账号类操作与复制 / 同步操作的文案都能渲染", () => {
    const switchRecord: UncleanExitPayload = {
      operation: "切换账号",
      startedAt: 1_700_000_000_000,
      suggestion: "viewLogs",
    };
    const html = renderToStaticMarkup(
      <BannerContent
        record={switchRecord}
        dismissed={false}
        insetForTitleBar={false}
        onViewLogs={noop}
        onRetry={noop}
        onDismiss={noop}
      />,
    );
    expect(html).toContain("上次的切换账号没有正常结束");
  });
});
