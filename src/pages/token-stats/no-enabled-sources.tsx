import { Info } from "lucide-react";
import { Link } from "react-router-dom";

import { Button } from "@/components/ui/button";

/**
 * Token 统计页的空态：所有客户端都被用户**显式关闭**时整页只有这一段。
 *
 * 不展示任何数字（既没有「0 token」的误导，也不留一个空标签栏），出路写清楚
 * （去设置里开启），避免被当成后端扫描失败或数据丢失。
 *
 * 页面主体在空态下**不挂载**：一挂载就会全量扫盘（大库要几十秒），而这些客户端
 * 都被用户关掉了，没必要为一个看不见的统计付这份代价。
 */
export function NoEnabledSources() {
  return (
    <div className="mx-auto w-full max-w-[1180px] min-w-0 px-4 py-6 sm:px-8 sm:py-9">
      <header className="mb-6">
        <h1 className="text-[28px] font-semibold tracking-tight">Token 统计</h1>
        <p className="mt-2 max-w-2xl text-sm leading-6 text-muted-foreground">
          按客户端汇总本地日志里的 Token 用量。
        </p>
      </header>
      <div className="flex min-h-56 flex-col items-center justify-center rounded-xl border border-dashed p-6 text-center">
        <Info className="size-7 text-muted-foreground" aria-hidden="true" />
        <h2 className="mt-3 text-sm font-medium">未启用任何客户端</h2>
        <p className="mt-2 max-w-sm text-sm text-muted-foreground">
          在「设置 → 支持工具」里开启客户端后，这里会显示它对应的 Token 统计。
        </p>
        <Button asChild variant="outline" size="sm" className="mt-4">
          <Link to="/settings">去设置</Link>
        </Button>
      </div>
    </div>
  );
}
