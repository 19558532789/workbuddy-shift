import fs from 'fs';

const target = (await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws = new WebSocket(target.webSocketDebuggerUrl);
let id = 0;
const send = (method, params = {}) => new Promise((resolve) => {
  const mid = ++id;
  const onMessage = (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id === mid) {
      ws.removeEventListener('message', onMessage);
      resolve(msg);
    }
  };
  ws.addEventListener('message', onMessage);
  ws.send(JSON.stringify({ id: mid, method, params }));
});
await new Promise((resolve) => ws.addEventListener('open', resolve));
const q = async (expression) => (await send('Runtime.evaluate', { expression, returnByValue: true })).result.result.value;

await send('Page.reload', { ignoreCache: true });
await new Promise((r) => setTimeout(r, 2600));
await q(`location.hash='#/storage'`);
await new Promise((r) => setTimeout(r, 1800));

const tab = JSON.parse(await q(`(() => { const el = Array.from(document.querySelectorAll('[role="tab"]')).find(t => t.textContent.startsWith('会话资产')); const r = el.getBoundingClientRect(); return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2}); })()`));
await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: tab.x, y: tab.y, button: 'left', clickCount: 1 });
await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: tab.x, y: tab.y, button: 'left', clickCount: 1 });
await new Promise((r) => setTimeout(r, 1200));

const shot = async (name) => {
  const result = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false, fromSurface: true });
  fs.writeFileSync(`D:/workbuddy-shift/delivery/qa-2026-12-08/item3-storage-ui/${name}.png`, Buffer.from(result.result.data, 'base64'));
};

for (const [w, h] of [[1280, 800], [1360, 768], [1920, 1080], [2560, 1440]]) {
  await send('Emulation.setDeviceMetricsOverride', { width: w, height: h, deviceScaleFactor: 1, mobile: false });
  await new Promise((r) => setTimeout(r, 600));
  await q(`document.querySelector('main').scrollTop = 760`);
  await new Promise((r) => setTimeout(r, 300));
  const info = await q(`JSON.stringify({innerWidth, innerHeight, dpr: devicePixelRatio, main: [document.querySelector('main').clientWidth, document.querySelector('main').scrollWidth], details: document.querySelectorAll('details').length, rows: document.querySelectorAll('[aria-label^="选择 "]').length})`);
  console.log(`${w}x${h}`, info);
  await shot(`sessions-${w}-cdp`);
  if (w === 1280) {
    await q(`document.querySelector('main').scrollTop = 0`);
    await new Promise((r) => setTimeout(r, 300));
    await shot('storage-1280-top-cdp');
  }
}

await send('Emulation.clearDeviceMetricsOverride');
ws.close();
