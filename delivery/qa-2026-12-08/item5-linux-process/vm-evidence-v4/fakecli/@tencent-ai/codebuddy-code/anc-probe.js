// 探针（非产品代码）：node 父进程拉起一个常驻 sleep 子进程，落 pid/ppid 供 /proc 链核对。
const { spawn } = require('child_process');
const fs = require('fs');
const outDir = '/home/user/wb-item5/fakecli';
fs.writeFileSync(outDir + '/probe-pid.txt', String(process.pid));
fs.writeFileSync(outDir + '/probe-ppid.txt', String(process.ppid));
const child = spawn('/bin/sleep', ['60'], { stdio: 'ignore' });
fs.writeFileSync(outDir + '/probe-child-pid.txt', String(child.pid));
setTimeout(() => process.exit(0), 3600000);
