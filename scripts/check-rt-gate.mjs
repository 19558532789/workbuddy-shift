#!/usr/bin/env node
// WorkBuddy Shift: refresh token 闸门静态契约（CONTRACT-V2-FROZEN 第 5 节）。
//
// 三条硬规则，任何一条被绕过都意味着「某个入口可以在未经所有权/代次判定时发出
// POST /auth/token/refresh」：
//
// 1. 生产 Rust 代码里出现 "auth/token/refresh" 只允许在
//    crates/wb-shift-core/src/modules/refresh.rs（refresh_url 与它的单测）。
// 2. 指向 refresh URL 的 HTTP 调用点在 refresh.rs 里只允许 1 处，且它所在的函数
//    必须同时调用 gate_rt_request 与 begin_inflight_attempt（先判所有权/代次、
//    再写单次消费日志，然后才允许构造请求）。
// 3. 不允许任何 "trigger != / == RefreshTrigger::Manual" 形式的放行特例：Manual
//    与自动触发必须走完全相同的闸门。
//
// 用法：node scripts/check-rt-gate.mjs
// 退出码：0 通过；1 命中。

import fs from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const ROOTS = ["crates", "src-tauri/src"];
const REFRESH_FILE = "crates/wb-shift-core/src/modules/refresh.rs";
const REFRESH_URL_MARK = "auth/token/refresh";

const problems = [];

function rustFilesUnder(rel) {
  const abs = path.join(root, rel);
  if (!fs.existsSync(abs)) return [];
  const stat = fs.statSync(abs);
  if (stat.isFile()) return rel.endsWith(".rs") ? [rel] : [];
  const out = [];
  for (const entry of fs.readdirSync(abs, { withFileTypes: true })) {
    const child = path.join(rel, entry.name);
    if (entry.isDirectory()) out.push(...rustFilesUnder(child));
    else if (entry.name.endsWith(".rs")) out.push(child);
  }
  return out;
}

/** 去掉行注释与块注释，避免注释里的示例文本误命中。 */
function stripComments(text) {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (ch === "/" && next === "/") {
      i = text.indexOf("\n", i);
      if (i < 0) break;
      continue;
    }
    if (ch === "/" && next === "*") {
      const end = text.indexOf("*/", i + 2);
      i = end < 0 ? text.length : end + 2;
      continue;
    }
    if (ch === '"') {
      out += ch;
      i += 1;
      while (i < text.length) {
        const inner = text[i];
        out += inner;
        i += 1;
        if (inner === "\\") {
          if (i < text.length) {
            out += text[i];
            i += 1;
          }
          continue;
        }
        if (inner === '"') break;
      }
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

const files = ROOTS.flatMap((rel) => rustFilesUnder(rel));

/** 单测/夹具文件：规则只约束生产代码。 */
function isTestOnly(file) {
  const normalized = file.replaceAll("\\", "/");
  return normalized.includes("/tests/") || normalized.endsWith("/tests.rs");
}

const productionFiles = files.filter((file) => !isTestOnly(file));

// ── 规则 1：refresh URL 只允许出现在 refresh.rs ──────────────────────────────
for (const file of productionFiles) {
  const text = stripComments(fs.readFileSync(path.join(root, file), "utf8"));
  if (!text.includes(REFRESH_URL_MARK)) continue;
  if (file.replaceAll("\\", "/") !== REFRESH_FILE) {
    problems.push(
      "refresh URL 出现在不允许的文件（只允许 " + REFRESH_FILE + "）：" + file,
    );
  }
}

// ── 规则 2：refresh.rs 里的 refresh HTTP 调用点唯一，且同函数有 gate + inflight ──
const refreshAbs = path.join(root, REFRESH_FILE);
const lines = fs.readFileSync(refreshAbs, "utf8").split(/\r?\n/);
const callLines = [];
for (let index = 0; index < lines.length; index += 1) {
  const line = lines[index];
  if (!/http_request_with_(status|status_classified)\s*\(/.test(line)) continue;
  const window = lines.slice(Math.max(0, index - 40), index + 1).join("\n");
  if (!window.includes("refresh_url(")) continue;
  callLines.push(index);
}
if (callLines.length !== 1) {
  problems.push(
    "refresh.rs 里指向 refresh URL 的 HTTP 调用点必须恰好 1 处，实际 " +
      callLines.length +
      " 处",
  );
} else {
  const callIndex = callLines[0];
  let fnStart = -1;
  for (let index = callIndex; index >= 0; index -= 1) {
    if (/^\s*(pub(\([^)]*\))?\s+)?(async\s+)?fn\s+/.test(lines[index])) {
      fnStart = index;
      break;
    }
  }
  if (fnStart < 0) {
    problems.push("找不到 refresh 调用点所在函数");
  } else {
    let depth = 0;
    let seenBrace = false;
    let fnEnd = lines.length - 1;
    for (let index = fnStart; index < lines.length; index += 1) {
      for (const ch of lines[index]) {
        if (ch === "{") {
          depth += 1;
          seenBrace = true;
        } else if (ch === "}") {
          depth -= 1;
        }
      }
      if (seenBrace && depth === 0) {
        fnEnd = index;
        break;
      }
    }
    const body = stripComments(lines.slice(fnStart, fnEnd + 1).join("\n"));
    if (!body.includes("gate_rt_request")) {
      problems.push("refresh 请求所在函数没有调用 gate_rt_request");
    }
    if (!body.includes("begin_inflight_attempt")) {
      problems.push("refresh 请求所在函数没有调用 begin_inflight_attempt");
    }
  }
}

// ── 规则 2b：其它 HTTP 收口点不得被用来打 refresh URL ─────────────────────────
// 允许的 refresh 调用只有上面那 1 处 http_request_with_status(_classified)；
// 若有人用 http_request / http_request_with_proxy / http_request_raw 传 refresh_url，
// 就绕过了 gate + inflight 的唯一入口。
for (const file of productionFiles) {
  if (file.replaceAll("\\", "/") !== REFRESH_FILE) continue;
  const text = stripComments(fs.readFileSync(path.join(root, file), "utf8"));
  const rawLines = text.split(/\r?\n/);
  for (let index = 0; index < rawLines.length; index += 1) {
    const line = rawLines[index];
    if (!/\bhttp_request(_with_proxy|_raw)?\s*\(/.test(line)) continue;
    if (/http_request_with_status/.test(line)) continue;
    const window = rawLines.slice(Math.max(0, index - 40), index + 1).join("\n");
    if (window.includes("refresh_url(")) {
      problems.push("refresh URL 走了非唯一入口（必须用 http_request_with_status_classified）：" + file + ":" + (index + 1));
    }
  }
}

// ── 规则 3：Manual 放行特例零容忍 ─────────────────────────────────────────────
const manualPatterns = [
  { regex: /trigger\s*!=\s*RefreshTrigger::Manual/, label: "trigger != RefreshTrigger::Manual" },
  { regex: /trigger\s*==\s*RefreshTrigger::Manual/, label: "trigger == RefreshTrigger::Manual" },
  {
    regex: /RefreshTrigger::Manual\s*!=\s*trigger/,
    label: "RefreshTrigger::Manual != trigger",
  },
  {
    regex: /RefreshTrigger::Manual\s*==\s*trigger/,
    label: "RefreshTrigger::Manual == trigger",
  },
  {
    regex: /matches!\(\s*trigger\s*,\s*RefreshTrigger::Manual/,
    label: "matches!(trigger, RefreshTrigger::Manual)",
  },
];
for (const file of productionFiles) {
  const normalized = file.replaceAll("\\", "/");
  const text = stripComments(fs.readFileSync(path.join(root, file), "utf8"));
  const gateFile =
    normalized.includes("/credential_owner/") ||
    normalized.includes("/modules/refresh/") ||
    normalized.endsWith("/refresh.rs");
  if (!gateFile) continue;
  for (const pattern of manualPatterns) {
    if (pattern.regex.test(text)) {
      problems.push("发现 Manual 放行特例（" + pattern.label + "）：" + file);
    }
  }
  // 闸门实现文件里 Manual 连出现都不允许（白名单只有 refresh.rs 公开 wrapper 的
  // 默认 trigger 与 refresh_audit 的 as_str 映射）。
  if (normalized.includes("/credential_owner/")) {
    // 只允许 trigger_code 的枚举映射（等价 refresh_audit::as_str 白名单），
    // 其它位置出现 Manual 即为放行特例。
    const withoutTriggerMap = text.replace(/fn trigger_code[\s\S]*?\n}/, "");
    if (withoutTriggerMap.includes("RefreshTrigger::Manual")) {
      problems.push("闸门实现文件出现 RefreshTrigger::Manual：" + file);
    }
  }
}

if (problems.length > 0) {
  console.error("[rt-gate] 失败：");
  for (const problem of problems) console.error("  - " + problem);
  process.exit(1);
}
console.log(
  "[rt-gate] 通过：refresh URL 唯一入口、" +
    callLines.length +
    " 处带 gate/inflight 的 refresh 调用点、无 Manual 放行特例",
);
