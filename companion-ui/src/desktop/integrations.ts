import { desktopCommand, hostFetch, isDesktop } from './host.js';
import type { IntegrationAction, IntegrationStatus, Integrations } from '../types/integrations.js';
import type { SourceId } from '../types/settings.js';

const sourceIds = ['codex', 'workbuddy', 'codebuddy-ide', 'dsh'];
function isStatus(value: unknown): value is IntegrationStatus {
  if (!value || typeof value !== 'object') return false;
  const item = value as Record<string, unknown>;
  return typeof item.source === 'string' && sourceIds.includes(item.source)
    && ['hooks', 'log'].includes(String(item.kind))
    && ['installed', 'not_installed', 'partial', 'error', 'unavailable', 'pending'].includes(String(item.status))
    && typeof item.message === 'string' && typeof item.automatic === 'boolean'
    && Array.isArray(item.locations) && item.locations.every(path => typeof path === 'string')
    && (item.lastEventAt == null || (typeof item.lastEventAt === 'number' && Number.isFinite(item.lastEventAt)));
}

export async function requestIntegrations(action?: IntegrationAction): Promise<Integrations> {
  const response = await hostFetch('/api/integrations', action ? {
    method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(action),
  } : {});
  let value: unknown;
  try { value = await response.json(); } catch { throw Error('当前运行环境不支持接入管理，请更新并启动桌面应用'); }
  if (!response.ok) throw Error((value as {error?: string})?.error || '读取接入状态失败');
  if (!value || typeof value !== 'object' || !Array.isArray((value as Integrations).sources)) throw Error('接入状态响应无效');
  const result = value as Integrations;
  if (!result.sources.every(isStatus) || new Set(result.sources.map(item => item.source)).size !== result.sources.length) throw Error('接入状态响应无效');
  // 采集器忙时后端会下发「上次已知状态 + 稍后重试」：标记的形状不对就当成坏响应，
  // 免得页面把「可能过期的状态」当成最新状态渲染。
  if (result.stale !== undefined && typeof result.stale !== 'boolean') throw Error('接入状态响应无效');
  if (result.retryAfterMs !== undefined && (typeof result.retryAfterMs !== 'number' || !Number.isFinite(result.retryAfterMs))) throw Error('接入状态响应无效');
  return result;
}

export async function openIntegrationFolder(source: SourceId, location: string): Promise<void> {
  if (!isDesktop()) throw Error('仅桌面应用支持打开配置文件夹');
  await desktopCommand('open_integration_folder', {source, location});
}
