import { create } from "zustand";
import * as api from "@/lib/api";
import {
  classifyCreditFailure,
  creditRetryAt,
  type CreditFailureKind,
} from "@/lib/api/credit-failure";
import {
  createConcurrencyLimiter,
  creditBatchJitterDelay,
  creditBatchSleep,
  getCreditBatchConcurrency,
  getCreditBatchJitter,
} from "@/lib/credit-batch";
import { invalidateCreditStatisticsCache } from "@/lib/stats-cache";
import { DEFAULT_VARIANT, normalizeVariant } from "@/lib/variant";
import type {
  AccountMeta,
  AppStatus,
  CodeBuddyCliStatus,
  CodeBuddyCnIdeStatus,
  CreditExpiry,
  JetbrainsStatus,
  VscodeExtStatus,
  WbVariant,
} from "@/lib/types";

/** In-flight credit fetches, shared so a remount does not start a second round. */
const creditInflight = new Set<string>();
/**
 * 全局在途积分请求的**并发池**（Q20）。
 *
 * 放在模块级而不是 `loadCredits` 里现造：手动刷新、静默轮询、失败退避重试三条入口都会
 * 走到 `loadCredits`，池若每次新建，「3 并发」就变成「3 × 同时在跑的路数」——手动刷新
 * 撞上定时轮询时峰值立刻翻倍。共用一份才是真正的峰值上限。
 *
 * 名额按需读偏好（`createConcurrencyLimiter` 每次取名额都调 `getCreditBatchConcurrency`）：
 * 设置页把并发从 3 改成 1，已经在途的不打断，新排队立刻按新值走，不需要重载页面。
 */
const creditFetchLimiter = createConcurrencyLimiter(getCreditBatchConcurrency);
/**
 * 每个账号「最近一次发起」的积分取数序号。
 *
 * 手动刷新与静默轮询会重叠：两次 `force` 刷新可能**先发后回**，旧响应落地就会把
 * 后发先回的新余额/新时间戳盖掉（页面上表现为「刚刷出来的数字又跳回旧的」）。
 * 每次发起取数时把序号 +1，响应回来时只有序号仍等于最新值的才允许写 store。
 *
 * 模块级普通 Map：不持久化、不进 store，页面卸载与重挂载之间仍然连续。
 */
const creditRequestSeq = new Map<string, number>();
/** 状态查询按档位各留一个在途请求，避免切档位时复用另一档位的结果。 */
let statusInflight: { variant: WbVariant; promise: Promise<AppStatus> } | undefined;

/** 认领一次取数，返回本次请求的序号（同账号单调递增）。 */
function claimCreditRequest(id: string): number {
  const seq = (creditRequestSeq.get(id) ?? 0) + 1;
  creditRequestSeq.set(id, seq);
  return seq;
}

/** 本次响应是否仍属「最新一次发起」——乱序返回的旧请求不得写 store。 */
function isLatestCreditRequest(id: string, seq: number): boolean {
  return creditRequestSeq.get(id) === seq;
}

function fetchStatus(variant: WbVariant): Promise<AppStatus> {
  if (!statusInflight || statusInflight.variant !== variant) {
    const promise = api.getStatus(variant).finally(() => {
      if (statusInflight?.promise === promise) statusInflight = undefined;
    });
    statusInflight = { variant, promise };
  }
  return statusInflight.promise;
}

async function fetchCreditExpiry(id: string): Promise<CreditExpiry> {
  try {
    return await api.getCreditExpiry(id);
  } catch (e) {
    return { ok: false, error: api.asError(e) };
  }
}

/**
 * 一个账号「本次失败」的完整记录（Q17）。
 *
 * 与 `creditMap`（只存**最后一次成功**结果）分开：失败不再抹掉上一次的余额数字，
 * 卡片才能「数字还在、旁边多一条中文提示」。
 */
export interface CreditFailureState {
  kind: CreditFailureKind;
  /** 归类后的中文文案（直接上屏）。 */
  message: string;
  /** 原始错误串，只进 `title` / 诊断详情。 */
  detail: string;
  /** 最近一次失败时刻。 */
  at: number;
  /** 连续失败次数；成功或手动刷新后清零。 */
  attempts: number;
  /** 下一次自动重试的最早时刻；`0` 表示不再自动重试（如凭据失效）。 */
  nextRetryAt: number;
}

/**
 * 一次取数完成后的失败态（纯函数，供 store 与单测共用）。
 *
 * - 成功 → `undefined`（把失败记录清掉）；
 * - 失败 → 累加 `attempts` 并按退避序列算出 `nextRetryAt`；
 * - `resetBackoff`（用户手动刷新）先清零再计一次，等于「这次失败算第一次」。
 */
export function nextCreditFailure(
  previous: CreditFailureState | undefined,
  result: CreditExpiry,
  now: number,
  resetBackoff: boolean,
  accountId: string,
): CreditFailureState | undefined {
  if (result.ok) return undefined;
  const info = classifyCreditFailure(result.error ?? "积分查询失败");
  const attempts = (resetBackoff ? 0 : previous?.attempts ?? 0) + 1;
  return {
    kind: info.kind,
    message: info.message,
    detail: info.detail,
    at: now,
    attempts,
    nextRetryAt: info.retryable ? creditRetryAt(now, attempts, accountId) : 0,
  };
}

/** 删掉一个键；键不存在时返回原对象，避免每次都产生新引用触发重渲染。 */
function omitFailure(
  map: Record<string, CreditFailureState>,
  id: string,
): Record<string, CreditFailureState> {
  if (!(id in map)) return map;
  const next = { ...map };
  delete next[id];
  return next;
}

/** 各客户端最近一次读到的状态（账号页顶栏徽标与卡片入口共用）。 */
export interface ClientStatusSnapshot {
  codebuddyCli: CodeBuddyCliStatus | null;
  codebuddyCnIde: CodeBuddyCnIdeStatus | null;
  vscodeExt: VscodeExtStatus | null;
  jetbrains: JetbrainsStatus | null;
}

const EMPTY_CLIENT_STATUS: ClientStatusSnapshot = {
  codebuddyCli: null,
  codebuddyCnIde: null,
  vscodeExt: null,
  jetbrains: null,
};

interface AccountsState {
  accounts: AccountMeta[];
  /**
   * 全局当前档位：状态、本机导入、轮询都以它为准。
   * 缺省国内版，因此在未引入档位切换时行为与改造前一致。
   */
  variant: WbVariant;
  status: AppStatus | null;
  /**
   * 各客户端状态留在 store 而不是页面局部 state：账号页每次进入都会重挂载，
   * 局部 state 会被重置为 `null`，界面先按「未接入」渲染、等状态探测回来才改口
   * （issue #84 的「回切账号管理页状态显示延迟」）。放这里则先按上次结果渲染，
   * 后台刷新回来后自然覆盖。
   */
  clientStatus: ClientStatusSnapshot;
  loading: boolean;
  error: string | null;
  /**
   * 账号 id → **最后一次成功**的积分结果（Q17 起失败不再写这里）。
   *
   * 以前失败结果 `{ok:false,error}` 直接覆盖成功结果，一次网络抖动就把卡片整块数字
   * 换成红色英文错误。现在失败只记在 `creditFailureMap`，旧数字继续可读。
   */
  creditMap: Record<string, CreditExpiry>;
  creditLoadingMap: Record<string, boolean>;
  /** 账号 id → 最近一次积分查询**成功**时间 */
  creditUpdatedAtMap: Record<string, number>;
  /** 账号 id → 最近一次失败的归类结果与退避时刻（Q17）。 */
  creditFailureMap: Record<string, CreditFailureState>;
  refreshingCredits: boolean;
  lastCreditRefreshAt: number;
  setVariant: (variant: WbVariant) => void;
  /** 合并式更新各客户端状态：只覆盖传入的键，并发刷新不会互相清空。 */
  setClientStatus: (patch: Partial<ClientStatusSnapshot>) => void;
  fetchAll: () => Promise<void>;
  refreshStatus: (signal?: AbortSignal) => Promise<void>;
  deleteAccount: (id: string) => Promise<void>;
  /**
   * 丢掉一个账号的积分失败记录（Q27）。
   *
   * 用途唯一：重新登录成功后调用。`creditFailureMap[id]` 记的是**上一代凭据**的结论
   * （401 / `login_expired` → 「登录状态异常，需要重新登录」，且 `nextRetryAt = 0` 表示
   * 不再自动重试）。凭据已经换了，这条记录描述的对象不存在了——留着它，卡片会继续显示
   * 那条红字，而清理它只有「用户手动点刷新并强制取数」一条路。
   */
  forgetCreditFailure: (id: string) => void;
  /** Fetch credits only for ids not already cached. */
  ensureCredits: (accountIds: string[]) => Promise<void>;
  /** Force-refresh credits. `silent` skips toolbar/card loading flicker (timer). */
  refreshCredits: (accountIds: string[], opts?: { silent?: boolean }) => Promise<void>;
  /**
   * 只重试「已到退避时刻」的失败账号（Q17）。
   *
   * 由账号页的短周期检查调用：窗口隐藏时检查本身不会跑，因此隐藏期间不重试。
   * `now` 可注入，便于单测钉住退避边界。
   */
  retryFailedCredits: (now?: number) => Promise<void>;
  importLocal: () => Promise<AccountMeta>;
  reconcileAccounts: () => Promise<void>;
}

export const useAccountsStore = create<AccountsState>((set, get) => ({
  accounts: [],
  variant: DEFAULT_VARIANT,
  status: null,
  clientStatus: EMPTY_CLIENT_STATUS,
  loading: false,
  error: null,
  creditMap: {},
  creditLoadingMap: {},
  creditUpdatedAtMap: {},
  creditFailureMap: {},
  refreshingCredits: false,
  lastCreditRefreshAt: 0,

  setVariant(variant) {
    const next = normalizeVariant(variant);
    if (get().variant === next) return;
    set({ variant: next });
    // 状态卡（运行中 / 当前账号 / 应用路径）随档位整体换一份。
    void get().fetchAll();
  },

  setClientStatus(patch) {
    set((state) => ({ clientStatus: { ...state.clientStatus, ...patch } }));
  },

  async fetchAll() {
    const variant = get().variant;
    set({ loading: true, error: null });
    // 账号库与客户端状态互不依赖：状态探测在 Windows 上会起 tasklist，偶尔要十几秒；
    // 绑在同一个 Promise.all 里会让卡片一直空着（issue #80）。先让账号库落地，
    // 状态晚到只更新页头，不阻塞列表。
    const statusRun = fetchStatus(variant);
    try {
      const { accounts } = await api.getAccounts();
      // 迟到结果不得覆盖已切换档位的状态。
      if (get().variant === variant) set({ accounts, loading: false });
    } catch (e) {
      if (get().variant === variant) set({ error: api.asError(e), loading: false });
    }
    await statusRun
      .then((status) => {
        if (get().variant === variant) set({ status });
      })
      .catch(() => {
        // 状态探测失败保留上一份页头状态，账号列表已经展示出来，不把整页拖进错误态。
      });
  },

  async refreshStatus(signal) {
    const variant = get().variant;
    try {
      const status = await fetchStatus(variant);
      if (!signal?.aborted && get().variant === variant) set({ status });
    } catch {
      // 后台探测失败时保留最后一次成功状态，下一轮轮询继续尝试。
    }
  },

  async deleteAccount(id) {
    await api.deleteAccount(id);
    creditInflight.delete(id);
    // 让该账号的在途响应失效：账号都删了，迟到的响应不该再往 store 里写余额/时间戳。
    creditRequestSeq.delete(id);
    const { creditMap, creditLoadingMap, creditUpdatedAtMap, creditFailureMap } = get();
    const nextCredits = { ...creditMap };
    const nextLoading = { ...creditLoadingMap };
    const nextUpdatedAt = { ...creditUpdatedAtMap };
    const nextFailure = { ...creditFailureMap };
    delete nextCredits[id];
    delete nextLoading[id];
    delete nextUpdatedAt[id];
    delete nextFailure[id];
    set({
      accounts: get().accounts.filter((a) => a.id !== id),
      creditMap: nextCredits,
      creditLoadingMap: nextLoading,
      creditUpdatedAtMap: nextUpdatedAt,
      creditFailureMap: nextFailure,
    });
  },

  async ensureCredits(accountIds) {
    await loadCredits(accountIds, { force: false, silent: false });
  },

  forgetCreditFailure(id) {
    const { creditFailureMap } = get();
    // 键不存在时不产生新对象：调用方（登录成功回调）每次都会调，不能白白触发一次重渲染。
    if (!(id in creditFailureMap)) return;
    set({ creditFailureMap: omitFailure(creditFailureMap, id) });
  },

  async refreshCredits(accountIds, opts) {
    const silent = opts?.silent === true;
    // 用户主动刷新（非静默）重置退避：点了就要立刻重试，不能被上次的 30s/30m 挡住。
    await loadCredits(accountIds, { force: true, silent, resetBackoff: !silent });
  },

  async retryFailedCredits(now = Date.now()) {
    const { creditFailureMap } = get();
    const due = Object.entries(creditFailureMap)
      .filter(([id, failure]) => failure.nextRetryAt > 0 && failure.nextRetryAt <= now && !creditInflight.has(id))
      .map(([id]) => id);
    if (due.length === 0) return;
    // 自动重试是静默的：不亮「刷新中」，也不清统计缓存，还不推进 `lastCreditRefreshAt`
    // （否则会把「30 分钟一次的全量刷新」无限往后推）。
    await loadCredits(due, { force: true, silent: true, touchLastRefresh: false });
  },

  async importLocal() {
    // 本机导入按当前档位读取对应登录态文件。
    const res = await api.importLocal(get().variant);
    await get().reconcileAccounts();
    return res.account;
  },

  async reconcileAccounts() {
    const { accounts } = await api.getAccounts();
    set({ accounts });
  },
}));

/** `loadCredits` 的调用口径（集中成对象，避免再往位置参数上挂第 4、5 个布尔）。 */
interface LoadCreditOptions {
  /** `true` = 无条件重取；`false` = 只补「既没有成功数据、也没有失败记录」的账号。 */
  force: boolean;
  /** `true` = 不点亮卡片/toolbar 的加载态（定时轮询与自动重试）。 */
  silent: boolean;
  /** 用户主动刷新：把该账号的退避次数清零后重新计。 */
  resetBackoff?: boolean;
  /** 是否推进 `lastCreditRefreshAt`（自动重试不该推进）。 */
  touchLastRefresh?: boolean;
}

async function loadCredits(accountIds: string[], options: LoadCreditOptions) {
  const { force, silent } = options;
  const ids = [...new Set(accountIds.filter(Boolean))];
  if (ids.length === 0) return;

  const state = useAccountsStore.getState();
  const toFetch = force
    ? ids
    : ids.filter(
        (id) =>
          state.creditMap[id] === undefined &&
          // 已有失败记录的账号交给退避重试，不在每次挂载时再补一发（避免与重试撞成双请求）。
          state.creditFailureMap[id] === undefined &&
          !creditInflight.has(id),
      );
  if (toFetch.length === 0) return;

  for (const id of toFetch) creditInflight.add(id);
  if (!silent) {
    useAccountsStore.setState((s) => {
      const creditLoadingMap = { ...s.creditLoadingMap };
      for (const id of toFetch) creditLoadingMap[id] = true;
      return {
        creditLoadingMap,
        refreshingCredits: force ? true : s.refreshingCredits,
      };
    });
  }

  await Promise.all(
    toFetch.map(async (id) => {
      // 序号在**认领入池**时就发放（与改造前一致：按调用顺序，而不是按实际落网顺序）。
      // 因此并发池与抖动都不会改变「更晚发起优先」的语义——旧响应仍然照旧被丢弃。
      const seq = claimCreditRequest(id);
      // 抖动在**每个请求发出前**单独采样、单独等待：只在批次开头等一次的话，批内那 3 个
      // 仍然是同一瞬间齐发，峰值没被压下来（Q20 实测的正是这一点）。
      // `0-0`（背靠背）时 `delayMs` 为 0，下面**不进 await**——请求在本拍就发出，
      // 与改造前的 `Promise.all` 完全一致。
      //
      // 等待刻意放在**入池之前**：纯等待不占并发名额，否则「3 并发 × 每请求 400ms 抖动」
      // 会把 50 个账号拖成 17 波 × 500ms ≈ 9s，抖动就从「打散落点」变成了「吞吐杀手」。
      // 峰值仍由池兜住（同一瞬间真正在途的请求不超过偏好值）。
      const delayMs = creditBatchJitterDelay(getCreditBatchJitter());
      if (delayMs > 0) await creditBatchSleep(delayMs);
      return creditFetchLimiter.run(async () => {
        const result = await fetchCreditExpiry(id);
        creditInflight.delete(id);
        // 乱序保护：更晚发起的那次刷新已经认领了序号，本次响应已过期——连 `creditMap`
        // 都不能覆盖（数据整体换了一份），直接丢弃。
        if (!isLatestCreditRequest(id, seq)) return;
        const finishedAt = Date.now();
        useAccountsStore.setState((s) => {
          const failure = nextCreditFailure(
            s.creditFailureMap[id],
            result,
            finishedAt,
            options.resetBackoff === true,
            id,
          );
          return {
            // 失败**不写** `creditMap`：那里只存最后一次成功结果，卡片才能继续显示旧数字。
            creditMap: result.ok ? { ...s.creditMap, [id]: result } : s.creditMap,
            // 只有**成功**才推进「最近一次采集时间」：`creditUpdatedAtMap` 是积分页头部
            // 「当前数据更新于」的候选来源，失败也写会把「上次失败尝试的时刻」冒充成数据
            // 更新时间，而且一次失败会覆盖掉前一次成功的时间。
            // 失败时**保留**上一次成功时间（不清空）：历史成功时间仍然可读。
            creditUpdatedAtMap: result.ok
              ? { ...s.creditUpdatedAtMap, [id]: finishedAt }
              : s.creditUpdatedAtMap,
            // 失败态单独一张表：归类文案 + 连续次数 + 下次重试时刻（Q17）。
            creditFailureMap: failure
              ? { ...s.creditFailureMap, [id]: failure }
              : omitFailure(s.creditFailureMap, id),
            creditLoadingMap: silent ? s.creditLoadingMap : { ...s.creditLoadingMap, [id]: false },
          };
        });
      });
    }),
  );

  useAccountsStore.setState((s) => ({
    lastCreditRefreshAt: options.touchLastRefresh === false ? s.lastCreditRefreshAt : Date.now(),
    refreshingCredits: silent ? s.refreshingCredits : force ? false : s.refreshingCredits,
  }));
  // 账号页刷新过的积分必须让积分统计页认账（`force` 即用户主动刷新，静默轮询不算
  // ——静默轮询也清缓存的话，积分页每次轮询后都要做一次没必要的全量重算）：
  // 统计接口会把账号积分折算进本地快照与「账号」维度，缓存不清的话，切到积分页仍读到
  // 刷新前的旧数字——这正是「两边刷新不能互认」的直接来源。只清缓存值、不触发请求：
  // 积分页下次挂载 / 轮询自然会真正回读后端，不在账号页后台偷偷拉统计。
  if (force && !silent) invalidateCreditStatisticsCache();
}
