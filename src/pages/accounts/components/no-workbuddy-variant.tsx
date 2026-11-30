import { Link } from "react-router-dom";

import { Button } from "@/components/ui/button";

/**
 * 「两个 WorkBuddy 档位都没启用」时的整页空态。
 *
 * 档位切换现在跟随「设置 → 支持工具」的两个开关（`workbuddy` / `workbuddyAi`）：
 * 两个都关掉时页面没有任何可展示的账号维度，给空态 + 设置入口，而不是留一个永远为空的
 * 列表（那样用户会以为账号库空了）。与 Token 统计页的空态同一套文案与入口。
 */
export function NoWorkbuddyVariant() {
  return (
    <div className="rounded-xl border border-dashed border-border px-6 py-12 text-center">
      <p className="text-sm font-medium">未启用 WorkBuddy 档位</p>
      <p className="mt-2 text-sm text-muted-foreground">
        账号管理按档位（国内版 / 国际版）分组。在「设置 → 支持工具」里开启任一档位后，这里会显示对应账号。
      </p>
      <Button asChild variant="outline" size="sm" className="mt-4">
        <Link to="/settings">去设置</Link>
      </Button>
    </div>
  );
}
