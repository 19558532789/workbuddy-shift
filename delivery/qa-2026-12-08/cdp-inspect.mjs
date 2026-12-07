const targets = await (await fetch('http://127.0.0.1:9223/json')).json();
const t = targets[0];
const ws = new WebSocket(t.webSocketDebuggerUrl);
let id = 0;
const send = (method, params={}) => new Promise((resolve) => {
  const mid = ++id;
  const onMsg = (ev) => { const m = JSON.parse(ev.data); if (m.id === mid) { ws.removeEventListener('message', onMsg); resolve(m); } };
  ws.addEventListener('message', onMsg);
  ws.send(JSON.stringify({id: mid, method, params}));
});
await new Promise(r => ws.addEventListener('open', r));
for (const expr of ['location.href','document.title','document.body.innerText','document.documentElement.outerHTML.slice(0,500)','performance.getEntriesByType("resource").map(e=>e.name).slice(-20)']) {
  const r = await send('Runtime.evaluate', {expression: expr, returnByValue: true});
  console.log('EXPR', expr, JSON.stringify(r.result?.result?.value ?? r.result));
}
ws.close();
