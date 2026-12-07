// 合成 CodeBuddy CLI 进程（验证夹具，非产品代码）。
// usage: node index.js <ancestor|standalone>
// 二进制路径/目标走环境变量，避免二进制名污染本进程 cmdline 触发自排除。
const { execFileSync } = require('child_process');
const fs = require('fs');
const mode = process.argv[2] || 'standalone';
const bin = process.env.SHIFT_BIN;
const target = process.env.SHIFT_TARGET || 'acc-cn-b';
const outDir = '/home/user/wb-item5/fakecli';
fs.writeFileSync(outDir + '/pid.txt', String(process.pid));
fs.writeFileSync(outDir + '/ppid.txt', String(process.ppid));
fs.writeFileSync(outDir + '/mode.txt', mode);
fs.writeFileSync(outDir + '/alive-marker.txt', String(Date.now()));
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
  fs.writeFileSync(outDir + '/child-result.txt',
    `EXIT=${status} SIGNAL=${signal}\nSTDOUT:\n${stdout}\nSTDERR:\n${stderr}\n`);
}
// 子进程结束后继续存活，供「零信号 / 父进程仍在」判定；30 分钟后自行退出。
setTimeout(() => {
  fs.writeFileSync(outDir + '/standalone-exited.txt', String(Date.now()));
  process.exit(0);
}, 3600000);
