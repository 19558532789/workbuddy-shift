// 429 stub（验证夹具）：本地回环返回 429。产品代码无账号 base-url 覆盖入口，
// 此 stub 仅用于证明「轮换未启用时不会向任何端点发轮换请求」；不接入真实账号库。
const http = require('http');
const server = http.createServer((req, res) => {
  res.writeHead(429, { 'content-type': 'application/json' });
  res.end(JSON.stringify({ code: 429, message: 'fixture rate limit' }));
});
server.listen(48099, '127.0.0.1', () => console.log('429 stub on 127.0.0.1:48099'));
