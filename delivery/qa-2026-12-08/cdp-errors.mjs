const targets = await (await fetch('http://127.0.0.1:9223/json')).json();
const t = targets[0];
const ws = new WebSocket(t.webSocketDebuggerUrl);
let id = 0; const events = [];
const send = (method, params={}) => new Promise((resolve) => {
  const mid = ++id;
  const onMsg = (ev) => { const m = JSON.parse(ev.data); if (m.id === mid) { ws.removeEventListener('message', onMsg); resolve(m); } };
  ws.addEventListener('message', onMsg); ws.send(JSON.stringify({id: mid, method, params}));
});
ws.addEventListener('message', ev => { const m = JSON.parse(ev.data); if (m.method) events.push(m); });
await new Promise(r => ws.addEventListener('open', r));
await send('Runtime.enable'); await send('Log.enable'); await send('Page.enable');
await send('Page.reload', {ignoreCache:true});
await new Promise(r => setTimeout(r, 4000));
for (const e of events) {
  if (/exception|console|logEntry/.test(e.method)) console.log(e.method, JSON.stringify(e.params).slice(0,2000));
}
const r = await send('Runtime.evaluate', {expression:'document.body.innerText.slice(0,500)', returnByValue:true});
console.log('BODY', JSON.stringify(r.result?.result?.value));
ws.close();
