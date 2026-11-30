import { useState } from "react";
import { Check, Copy, FolderSearch } from "lucide-react";
import { toast } from "sonner";

import { DemoAction } from "@/components/demo-action";
import { Button } from "@/components/ui/button";
import * as api from "@/lib/api";
import type { SessionContentDiagnostic } from "@/lib/types";
import { cn } from "@/lib/utils";

interface Props {
  diagnostic: SessionContentDiagnostic;
  className?: string;
}

/**
 * 「正文文件」诊断块：告诉用户文件在哪、坏在哪一行，并给出两条自助出路。
 *
 * 为什么要一个独立展示件：会话组详情、会话卡与同步预览都要显示同一份诊断（issue #45
 * 的报错里没有路径，用户只能来找作者）。三处共用同一个组件与同一段文案，才不会出现
 * 「列表说无法确认、详情说第 3 行坏了」这种自相矛盾的提示。
 *
 * 为什么复制的是「脱敏后的固定文案」而不是原始错误：`excerpt` 已由后端转义控制字符，
 * 直接进日志 / 截图不会带出裸 NUL、不会把一行日志截断，也不会把整段对话内容带出去。
 */
export function SessionContentDiagnosticBlock({ diagnostic, className }: Props) {
  const [copied, setCopied] = useState(false);
  const desktop = api.isDesktop();

  /** 定位正文文件：桌面走 opener，WebUI 走 `storage_reveal`（只读、scope=cwd）。 */
  async function reveal() {
    try {
      if (desktop) {
        await api.revealPathInFileManager(diagnostic.path);
      } else {
        await api.storageReveal(diagnostic.path, "select", "cwd");
      }
    } catch (error) {
      // 定位失败必须可见：静默吞掉会让用户以为「点了没反应」是工具坏了。
      toast.error(api.asError(error));
    }
  }

  /** 复制诊断：失败如实提示（浏览器可能没给剪贴板权限）。 */
  async function copy() {
    try {
      await navigator.clipboard.writeText(diagnosticText(diagnostic));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
      toast.success("诊断信息已复制");
    } catch {
      toast.error("复制失败", { description: "浏览器未授予剪贴板权限，可手动选中路径复制。" });
    }
  }

  return (
    <div
      className={cn("min-w-0 space-y-1.5 rounded-md border border-warning/40 bg-warning-soft/50 p-2", className)}
      data-content-diagnostic
    >
      <p className="text-[11px] font-medium text-warning-foreground">正文文件</p>
      <p className="break-all font-mono text-[11px] leading-4 text-muted-foreground" title={diagnostic.path}>
        {diagnostic.path}
      </p>
      <p className="text-[11px] leading-4 text-muted-foreground">
        {`第 ${diagnostic.line} 行（${diagnostic.bytes} 字节，第 ${diagnostic.column} 列）${diagnostic.isLast ? " · 文件末行" : ""}`}
      </p>
      {diagnostic.excerpt && (
        <p className="break-all rounded bg-background/70 px-1.5 py-1 font-mono text-[11px] leading-4 text-foreground">
          {diagnostic.excerpt}
        </p>
      )}
      <div className="flex flex-wrap gap-1.5">
        {/* 桌面端能定位到文件管理器；WebUI 只能给路径文本，所以那一条退化成「复制路径」。 */}
        <DemoAction>
          <Button
            variant="outline"
            size="sm"
            className="h-7 gap-1 px-2 text-[11px]"
            onClick={() => void (desktop ? reveal() : copy())}
          >
            {desktop ? <FolderSearch className="size-3.5" /> : copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            {desktop ? "在文件夹中显示" : copied ? "已复制路径" : "复制文件路径"}
          </Button>
        </DemoAction>
        <DemoAction>
          <Button variant="outline" size="sm" className="h-7 gap-1 px-2 text-[11px]" onClick={() => void copy()}>
            {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
            复制诊断
          </Button>
        </DemoAction>
      </div>
    </div>
  );
}

/**
 * 诊断的纯文本形态（复制到剪贴板 / 反馈里）。
 *
 * 只包含位置与脱敏后的行摘要，**不含**整篇正文：用户贴到 issue 里不该顺带泄露整段对话。
 */
export function diagnosticText(diagnostic: SessionContentDiagnostic): string {
  return [
    "WorkBuddy Shift 会话正文诊断",
    `路径：${diagnostic.path}`,
    `位置：第 ${diagnostic.line} 行，第 ${diagnostic.column} 列，${diagnostic.bytes} 字节`,
    `末行：${diagnostic.isLast ? "是" : "否"}`,
    `原因：${diagnostic.reason}`,
    `行摘要：${diagnostic.excerpt}`,
  ].join("\n");
}
