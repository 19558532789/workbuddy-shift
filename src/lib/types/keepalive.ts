import type { WbVariant } from "./account";

export type KeepaliveAccountConclusion = {
  account: number;
  accountId: string | null;
} & (
  | { status: "processed"; outcome: "refreshed" | "adopted" }
  | { status: "skipped"; reason: string }
);

export interface KeepaliveNowSummary {
  /**
   * 本轮作用范围（Q19）。
   *
   * - `null` / 缺省 = 全量账号库（旧后端与后台轮次都是这个口径，客户端按全量展示）；
   * - `cn` / `ai` = 只续了该档位。
   *
   * **可选**：0.8.2 及更早的后端不回这个字段，缺省必须按「全量」处理 —— 否则面板会把
   * 一次全量续期标注成某个档位，用户会以为另一档位没续。
   */
  variant?: WbVariant | null;
  checked: number;
  successful: number;
  needsRelogin: number;
  failed: number;
  skippedTotal: number;
  skipped: Record<string, number>;
  elapsedMs: number;
  accounts: KeepaliveAccountConclusion[];
}
