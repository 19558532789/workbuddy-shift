// 合成 CodeBuddy CLI 进程（验证夹具，非产品代码）。
// usage: node index.js <standalone|sibling|ancestor>
//   standalone/sibling : 只作为被关闭目标存活（sibling 场景下与工具进程同为 bash 的子进程，互为兄弟）
//   ancestor            : 本进程作为父进程拉起工具子进程；预期 self-tree 拒绝（exit 5），父进程零信号存活
// 二进制路径/目标走环境变量，避免二进制名污染本进程 cmdline 触发自排除。
const { execFileSync } = require('child_process');
const fs = require('fs');
const path = require('path');

const mode = process.argv[2] || 'standalone';
const bin = process.env.SHIFT_BIN;
const target = process.env.SHIFT_TARGET || 'acc-cn-b';
const outDir = '/home/user/wb-item5/fakecli';
const stamp = () => String(Date.now());
const write = (name, data) => fs.writeFileSync(path.join(outDir, name), data);

write('pid.txt', String(process.pid));
write('ppid.txt', String(process.ppid));
write('mode.txt', mode);
write('alive-marker.txt', stamp());
// 父进程（夹具）在拉起子进程前留痕：before 文件存在 = 走到了前置步骤。
write('parent-before.txt', [
  `pid=${process.pid}`,
  `ppid=${process.ppid}`,
  `mode=${mode}`,
  `argv=${process.argv.join(' ')}`,
  `before=${stamp()}`,
].join('\n') + '\n');

const finishParent = (reason) => {
  // after 文件存在 = 父进程自己跑到了后置逻辑（未被信号打断）；与零信号判定互证。
  write('parent-after.txt', [
    `pid=${process.pid}`,
    `reason=${reason}`,
    `after=${stamp()}`,
  ].join('\n') + '\n');
};

if (mode === 'ancestor') {
  let status = 'null', signal = 'null', stdout = '', stderr = '';
  try {
    stdout = execFileSync(bin, ['switch', target, '--force'], {
      encoding: 'utf8', env: process.env, stdio: ['ignore', 'pipe', 'pipe'],
    });
    status = '0';
  } catch (e) {
    status = e.status === null ? 'null' : String(e.status);
    signal = e.signal === null ? 'null' : String(e.signal);
    stdout = e.stdout || '';
    stderr = e.stderr || '';
  }
  write('child-result.txt',
    `EXIT=${status} SIGNAL=${signal}\nSTDOUT:\n${stdout}\nSTDERR:\n${stderr}\n`);
  finishParent('child-exited');
}

// 信号硬证据：能捕获的信号落盘；SIGKILL 无法捕获，届时 after/result 缺失即为旁证。
for (const sig of ['SIGTERM', 'SIGINT', 'SIGHUP']) {
  process.on(sig, () => {
    write('parent-signal.txt', `pid=${process.pid} signal=${sig} at=${stamp()}\n`);
    process.exit(143);
  });
}

// 30 分钟后自行退出。
setTimeout(() => process.exit(0), 3600000);
