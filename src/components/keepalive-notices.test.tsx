import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { KeepaliveNotices } from "./keepalive-notices";

const enabled = { keepalive_days: 7, keepalive_max_idle_hours: 12 };

describe("保活与登录自启提示", () => {
  it("显式关闭时向设置页与账号页输出同一条风险提示", () => {
    const html = renderToStaticMarkup(
      <KeepaliveNotices config={{ ...enabled, keepalive_days: 0 }} />,
    );
    expect(html).toContain("已关闭后台保活，账号可能被上游回收");
  });

  it("桌面自启关闭时按到期天数提示，桌面已启用与 WebUI 不显示此提示", () => {
    // Q9：判据已从「闲置多久」改成「到期前 N 天」，提示文案里的数字必须跟着
    // `keepalive_days` 走，否则用户会拿它去和卡片徽标对照，两个数字对不上。
    expect(renderToStaticMarkup(<KeepaliveNotices config={enabled} startupEnabled={false} />))
      .toContain("未开启登录自启：关机期间不会执行后台保活，账号在到期前约 7 天内无法自动续期");
    expect(
      renderToStaticMarkup(
        <KeepaliveNotices
          config={{ ...enabled, keepalive_days: 3 }}
          startupEnabled={false}
        />,
      ),
    ).toContain("账号在到期前约 3 天内无法自动续期");
    expect(renderToStaticMarkup(<KeepaliveNotices config={enabled} startupEnabled />)).toBe("");
    expect(renderToStaticMarkup(<KeepaliveNotices config={enabled} startupEnabled={null} />)).toBe("");
  });
});
