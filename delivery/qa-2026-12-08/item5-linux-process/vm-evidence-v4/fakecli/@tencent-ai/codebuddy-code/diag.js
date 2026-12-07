// 诊断夹具（非产品代码）：作为 node 父进程拉起 CLI 子进程，子进程 stdio 直落文件，
// 父进程在子进程结束后写 result；模式: dryrun | force
const { spawn } = require('child_process');
const fs = require('fs');
const mode = process.argv[2] || 'dryrun';
const bin = process.env.SHIFT_BIN;
const target = process.env.SHIFT_TARGET || 'acc-cn-b';
const outDir = '/home/user/wb-item5/fakecli';
fs.writeFileSync(outDir + '/diag-pid.txt', String(process.pid));
fs.writeFileSync(outDir + '/diag-ppid.txt', String(process.ppid));
const args = ['switch', target, '--force'];
if (mode === 'dryrun') args.push('--dry-run');
const out = fs.openSync(outDir + '/diag-child-stdout.log', 'w');
const err = fs.openSync(outDir + '/diag-child-stderr.log', 'w');
const child = spawn(bin, args, { stdio: ['ignore', out, err], env: process.env });
fs.writeFileSync(outDir + '/diag-child-pid.txt', String(child.pid));
child.on('exit', (code, signal) => {
  fs.writeFileSync(outDir + '/diag-result.txt',
    `EXIT=${code === null ? 'null' : code} SIGNAL=${signal === null ? 'null' : signal}\n`);
});
// 30min 后自行退出
setTimeout(() => process.exit(0), 3600000);
