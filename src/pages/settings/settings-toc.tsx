import { useEffect, useMemo, useRef, useState } from "react";

import { cn } from "@/lib/utils";
import type { SettingsGrouped } from "./sections";
import { armLandingCorrection, SCROLL_KEYS } from "./settings-toc-landing";

// 落点校正的常量与纯函数从 `./settings-toc-landing` 透出：调用方与单测都还能从这里取，
// 不必知道实现被拆到了哪个文件。
export { landingDelta, LANDING_TOLERANCE, TOC_LANDING_TOP } from "./settings-toc-landing";

interface Props {
  /** 已按搜索过滤、且已按当前环境过滤的分组节。 */
  groups: SettingsGrouped[];
  /** 宽屏下的固定宽度栏：由页面用 grid 定义列，这里只负责 sticky 与内容。 */
  className?: string;
}

/**
 * 判定线：视口顶部往下多少像素算「这一节的标题已经越过」。
 *
 * 与节标题上的 `scroll-mt-24`（96px，见 `rows.tsx` 的 `SettingsGroup`）对齐并留一点余量：
 * 跳转落地后标题停在 96px，`96 <= 120` 才判定为「就是这一节」。若判定线比 96 还小，
 * 刚滚过去的这一节会被判成「还没到」，active 会掉回上一节。
 */
export const TOC_ACTIVE_OFFSET = 120;

/** 一节标题在视口里的位置（只需要 `id` 与 `top`；`top` 由 `getBoundingClientRect()` 给出）。 */
export interface TocSectionBox {
  id: string;
  top: number;
}

/**
 * 按**节标题相对视口顶部的位置**选当前节（纯函数，便于单测）。
 *
 * 规则，按优先级：
 * 1. 已经滚到底（`atBottom`）→ 最后一节。最后一节的卡片通常不够高，标题可能永远
 *    越不过判定线，若不做这一条，「滚到底」时高亮会停在倒数第二节；
 * 2. 取**最后一个** `top <= viewportTop + offset` 的节——即使它是张很短的卡，
 *    只要标题已经越线就归它，不会被紧接着的下一节抢走（旧实现按「最大交叉比」选，
 *    短卡在视口里占比小，正中这个坑）；
 * 3. 一个都没越线（还在顶部）→ 第一节。
 */
export function pickActiveSection(
  sections: readonly TocSectionBox[],
  viewportTop: number,
  viewportHeight: number,
  offset: number = TOC_ACTIVE_OFFSET,
  atBottom = false,
): string {
  if (sections.length === 0) return "";
  if (atBottom) return sections[sections.length - 1].id;

  // 判定线不能越过视口下沿（窗口被压得很矮时 offset 会失真）。
  const line = viewportTop + Math.min(offset, viewportHeight);
  let active = sections[0].id;
  for (const section of sections) {
    if (section.top > line) break;
    active = section.id;
  }
  return active;
}

/**
 * 锚点 id → 目录里应该高亮的那一项的映射。
 *
 * 两个 id 空间要分开看：
 * - **顶层节 id**（`settings-logs`）：目录项本身，映射到自己；
 * - **段 id**（`settings-error-log`）：合并卡内部的锚点，目录里**没有**这一项，
 *   映射到它所属的顶层节（`settings-logs`）。
 *
 * 为什么需要这层投影：PR #51 把 20 张卡合并成 13 张后，旧深链
 * （`/settings#settings-error-log`）落点仍是段锚点，而目录只有 13 项。若直接拿段 id
 * 去和 `section.id` 比，一项都匹配不上——定位是对的、目录却整列无高亮，看起来像
 * 「跳到了某个未知位置」。投影之后，段 id 一律点亮它所在的那张卡。
 */
export function sectionOwnerIndex(groups: readonly SettingsGrouped[]): Map<string, string> {
  const index = new Map<string, string>();
  for (const entry of groups) {
    for (const section of entry.sections) {
      index.set(section.id, section.id);
      for (const segment of section.segments ?? []) {
        // 段 id 与顶层节 id 有唯一性约束（`sections.test.ts` 的锚点唯一性用例），
        // 真撞上也以「顶层节映射自己」为准，不让一个段改掉别的节的落点。
        if (!index.has(segment.id)) index.set(segment.id, section.id);
      }
    }
  }
  return index;
}

/** 把任意锚点 id（顶层节或段）投影成目录项 id；未登记的 id 返回 `""`（不高亮任何项）。 */
export function highlightedSectionId(id: string, groups: readonly SettingsGrouped[]): string {
  if (!id) return "";
  return sectionOwnerIndex(groups).get(id) ?? "";
}

/** 深链 hash 里的锚点 id（`#settings-startup` → `settings-startup`）；HashRouter 的路由 hash 不算。 */
function hashAnchor(): string {
  if (typeof window === "undefined") return "";
  const hash = window.location.hash.replace(/^#/, "");
  return hash.startsWith("/") ? "" : hash;
}

/**
 * 首帧的 activeId：深链命中**已知锚点**（顶层节或段）就直接采用，不等 effect。
 *
 * 放 `useState` 初始化里而不是只靠挂载后的 effect，是为避免「首帧整列无高亮、一帧后
 * 才亮起来」的闪动。注意这里**原样保留**段 id：投影成顶层节是渲染期的事
 * （`highlightedId`），所以「activeId 是段 id」是这条链上的正常状态，不是异常。
 * effect 仍会读一次 hash（它还要负责 `scrollIntoView` 与钉住）。
 */
function initialActiveId(groups: readonly SettingsGrouped[]): string {
  const fallback = groups[0]?.sections[0]?.id ?? "";
  const anchor = hashAnchor();
  if (!anchor) return fallback;
  return sectionOwnerIndex(groups).has(anchor) ? anchor : fallback;
}

/**
 * 设置页目录（宽屏专用，`xl` 以上显示）。
 *
 * 三件事：
 * 1. **跳转**：点条目滚动到对应节。用 `scrollIntoView` 而不是 `<a href="#id">`，
 *    避免默认跳转把锚点顶到视口最上方（被 sticky 顶栏盖住）；URL 用 `replaceState`
 *    同步，不产生历史记录，也不会触发 HashRouter 的 hashchange（演示站点用的是 HashRouter，
 *    那里的 hash 是路由本身：`#/settings`，改成 `#settings-startup` 会把页面甩回首页）。
 *    跳转后钉住目标节，等平滑滚动停稳再量一次落点、必要时非平滑校正一次
 *    （见 `armLandingCorrection`：上方卡片跳转期间长高会把标题推离落点，T05 K1）。
 * 2. **高亮跟随**：只有一个事实来源——滚动时用 rAF 节流重算一次「标题越线的最后一节」
 *    （`pickActiveSection`）。不用 IntersectionObserver：观察者按「回调批次里可见的条目」
 *    回写 active，平滑滚动结束时最后一批往往只有下一节，于是高亮漂到下一节（T05 缺陷 A1）。
 *    位置判定与「交叉比大小」无关，短卡不会被抢。
 * 3. **深链**：挂载时读一次 hash（`/settings#settings-startup`），命中已知节就滚过去，
 *    并把 active 钉在该节上，直到用户真的用手滚（wheel / touchmove / 滚动翻页键）——
 *    卡片里的数据加载完成后行高会变，标题可能从 96px 漂到 130px 之外，若立刻重算，
 *    高亮会掉到上一节。用户一动手就解除钉住，回到正常跟随。深链的内容是异步加载的，
 *    钉住本身就是正确策略，不做落点校正。hash 可能指向**段**锚点（合并卡内部，
 *    目录里没有这一项）：经 `sectionOwnerIndex` 投影后点亮它所属的顶层节。
 */
export function SettingsToc({ groups, className }: Props) {
  /**
   * 真正会进目录的分组：**空标题的节不进目录**。
   *
   * 目录项就是一行可点文字（`<button>{section.title}</button>`）；标题为空时它退化成
   * 一个没有文字、没有可访问名称的空白按钮——读屏软件念不出它，视力正常的用户也只能
   * 看到一片空白，点了却会滚动到某个位置。这种项既不可读也不可解释，所以直接不渲染。
   *
   * 为什么要在这里设防而不是靠数据：`sections.ts` 的合并卡刻意把 `segments[].title`
   * 留空（段标题只靠卡内分隔线区分，见 `rows.tsx` 的 `SectionHeading`）。一旦有人把
   * segments 铺进目录，或新增顶层节时漏填 `title`，这里就是唯一防线。整组都被过滤空时
   * 连组标题一起不渲染——否则会留下一个只有组名、下面没有条目的空分区。
   */
  const listedGroups = useMemo(
    () =>
      groups
        .map((entry) => ({
          group: entry.group,
          sections: entry.sections.filter((section) => section.title.trim() !== ""),
        }))
        .filter((entry) => entry.sections.length > 0),
    [groups],
  );

  const [activeId, setActiveId] = useState<string>(() => initialActiveId(listedGroups));
  /** 跳转/深链钉住的节 id；非 null 时重算不回写 active（见上方注释 2、3）。 */
  const pinnedRef = useRef<string | null>(null);
  /** 待执行/进行中的落点校正的取消函数（见 `armLandingCorrection`）。 */
  const landingCancelRef = useRef<(() => void) | null>(null);

  // 目录项的 id 串：用它当 effect 依赖。groups 每次渲染都是新数组，
  // 直接当依赖会让监听器每帧重建（滚动时反复 add/remove 事件）。
  // 只取**已进目录**的节：目录里没有的节不该参与高亮跟随（选中了也没有对应项可亮）。
  const idsKey = listedGroups.flatMap((group) => group.sections.map((section) => section.id)).join(",");

  /**
   * 目录里**真正**要高亮的那一项。
   *
   * `activeId` 可能是段锚点（深链 `/settings#settings-error-log`），而目录项只有顶层节；
   * 直接拿 `activeId === section.id` 比会一项都不匹配（整列无高亮的那个回归）。
   * 这里统一投影一次，滚动监听、跳转、深链三条路径都复用同一份判定。
   */
  const highlightedId = useMemo(
    () => highlightedSectionId(activeId, listedGroups),
    [activeId, listedGroups],
  );

  useEffect(() => {
    if (typeof window === "undefined") return;
    const ids = idsKey ? idsKey.split(",") : [];
    const targets = ids
      .map((id) => document.getElementById(id))
      .filter((element): element is HTMLElement => element !== null);
    if (targets.length === 0) return;

    // 滚动发生在 `<main class="overflow-y-auto">` 里，不是文档本身：
    // 判定要拿滚动容器的视口顶（`rect.top + clientTop`）与 `atBottom`。
    const scroller = findScrollContainer(targets[0]);
    const isDocument = scroller === document.scrollingElement || scroller === document.documentElement;

    const recompute = () => {
      if (pinnedRef.current) return;
      const viewportTop = isDocument ? 0 : scroller.getBoundingClientRect().top + scroller.clientTop;
      const viewportHeight = isDocument ? window.innerHeight : scroller.clientHeight;
      // 内容比容器还短时 `scrollHeight === clientHeight`，那不是「滚到底」而是「没得滚」。
      const atBottom =
        scroller.scrollHeight > scroller.clientHeight + 2 &&
        scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 2;
      const boxes: TocSectionBox[] = targets.map((element) => ({
        id: element.id,
        top: element.getBoundingClientRect().top,
      }));
      const next = pickActiveSection(boxes, viewportTop, viewportHeight, TOC_ACTIVE_OFFSET, atBottom);
      if (next) setActiveId(next);
    };

    let frame = 0;
    const schedule = () => {
      if (frame) return;
      frame = window.requestAnimationFrame(() => {
        frame = 0;
        recompute();
      });
    };

    // 折叠面板展开/收起会改行高但不产生 scroll 事件，用尺寸变化兜底重算。
    const observer =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => schedule());
    const contentBox = targets[0].parentElement?.parentElement;
    if (observer && contentBox) observer.observe(contentBox);

    scroller.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", schedule);
    schedule();

    return () => {
      if (frame) window.cancelAnimationFrame(frame);
      observer?.disconnect();
      scroller.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", schedule);
    };
  }, [idsKey]);

  // 深链只在挂载时读一次：之后用户点目录不再改地址语义，避免与滚动高亮互相打架。
  useEffect(() => {
    if (typeof window === "undefined") return;
    const hash = window.location.hash.replace(/^#/, "");
    if (!hash || hash.startsWith("/")) return;
    const frame = window.requestAnimationFrame(() => {
      const element = document.getElementById(hash);
      if (!element) return;
      pinnedRef.current = hash;
      setActiveId(hash);
      element.scrollIntoView({ block: "start" });
    });

    // 用户真的动手滚了才解除钉住：程序滚动（上面的 scrollIntoView）与数据加载后的
    // 行高变化都不该解除，否则深链的 active 会被重算覆盖成上一节。
    const listeners: Array<[string, EventListener]> = [];
    const unpin = () => {
      pinnedRef.current = null;
      for (const [type, listener] of listeners) window.removeEventListener(type, listener);
    };
    const onKeyDown: EventListener = (event) => {
      if (SCROLL_KEYS.has((event as KeyboardEvent).key)) unpin();
    };
    listeners.push(["wheel", unpin], ["touchmove", unpin], ["keydown", onKeyDown]);
    for (const [type, listener] of listeners) {
      window.addEventListener(type, listener, { passive: true });
    }

    return () => {
      window.cancelAnimationFrame(frame);
      for (const [type, listener] of listeners) window.removeEventListener(type, listener);
    };
  }, []);

  function jump(id: string) {
    const element = document.getElementById(id);
    if (!element) return;
    const scroller = findScrollContainer(element);
    // 上一次跳转的落点校正还没走完就再点：只保留最后一次（连点两个目录项时不互相拉扯）。
    landingCancelRef.current?.();
    landingCancelRef.current = null;
    // 平滑滚动期间钉住目标节：上方卡片加载/状态切换改行高时，重算不许把 active 写回上一节。
    pinnedRef.current = id;
    setActiveId(id);
    element.scrollIntoView({ block: "start", behavior: "smooth" });
    if (typeof window !== "undefined" && !window.location.hash.startsWith("#/")) {
      window.history.replaceState(null, "", `#${id}`);
    }
    landingCancelRef.current = armLandingCorrection({
      scroller,
      target: element,
      id,
      pinnedRef,
      setActiveId,
    });
  }

  // 卸载时取消还在等 `scrollend`/定时器的落点校正，避免对已卸载的组件写 state。
  useEffect(
    () => () => {
      landingCancelRef.current?.();
      landingCancelRef.current = null;
    },
    [],
  );

  // `top-10`（40px）而不是贴顶：macOS 桌面壳在窗口顶部固定了一条 32px 高的
  // `data-tauri-drag-region`（`src/App.tsx` 的 hasUnifiedTitleBar），贴顶的目录
  // 最上面几行会落进那条拖拽带里点不动。
  return (
    <nav aria-label="设置目录" className={cn("sticky top-10 self-start", className)}>
      <div className="space-y-5">
        {listedGroups.map((group) => (
          <div key={group.group.id}>
            <div className="px-2 text-[11px] font-medium uppercase tracking-wide text-muted-foreground/70">
              {group.group.title}
            </div>
            <ul className="mt-1.5 space-y-0.5">
              {group.sections.map((section) => {
                const active = section.id === highlightedId;
                return (
                  <li key={section.id}>
                    <button
                      type="button"
                      onClick={() => jump(section.id)}
                      aria-current={active ? "true" : undefined}
                      className={cn(
                        "w-full cursor-pointer truncate rounded-md px-2 py-1.5 text-left text-[13px] leading-5 outline-none transition-colors",
                        "focus-visible:ring-2 focus-visible:ring-ring/50",
                        active
                          ? "bg-foreground/[0.06] font-medium text-foreground"
                          : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
                      )}
                    >
                      {section.title}
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>
    </nav>
  );
}

/**
 * 找最近的可滚动祖先；都没有就退回文档。
 *
 * 设置页的 `main` 是 `overflow-y-auto`，判定要用它的视口顶与 scrollTop/scrollHeight，
 * 用 `window` 的滚动量会永远是 0（文档不滚，见 T05 报告第 1 节）。
 */
function findScrollContainer(element: HTMLElement): HTMLElement {
  let node = element.parentElement;
  while (node && node !== document.documentElement) {
    const overflowY = window.getComputedStyle(node).overflowY;
    if (overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay") return node;
    node = node.parentElement;
  }
  return (document.scrollingElement as HTMLElement | null) ?? document.documentElement;
}
