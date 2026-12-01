import type { SourceId } from './settings.js';

export interface IntegrationStatus {
  source: SourceId;
  /** `hooks`: 装 hook；`log`: 只读轮询本地日志（DSH）。 */
  kind: 'hooks' | 'log';
  status: 'installed' | 'not_installed' | 'partial' | 'error' | 'unavailable' | 'pending';
  message: string;
  locations: string[];
  automatic: boolean;
  lastEventAt?: number | null;
}
export interface Integrations {
  sources: IntegrationStatus[];
  /**
   * 采集器正忙时后端返回「上次已知状态」而不是报错；此时这份状态可能不是最新。
   * 设置页不要把它当成读取失败（否则四个来源会一起变红）。
   */
  stale?: boolean;
  /** 建议的重试间隔（毫秒），只在 `stale` 时出现。 */
  retryAfterMs?: number;
  /** 采集器 worker 当前阶段（诊断用，贴 issue 时一并带上）。 */
  worker?: WorkerStage;
}
export interface WorkerStage {
  /** 中文阶段名，例如「扫描 WorkBuddy 日志」。 */
  stage: string;
  /** 机器可读的短标识，例如 `workbuddy`；测试与 issue 检索用这个。 */
  stageKey: string;
  elapsedMs: number;
  slowSteps: number;
  lastSlow?: { stage: string; stageKey: string; elapsedMs: number } | null;
}
export interface IntegrationAction { source: SourceId; action: 'install' | 'uninstall' }
