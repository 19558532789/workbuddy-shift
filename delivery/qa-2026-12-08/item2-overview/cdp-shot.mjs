import fs from 'fs';
const t=(await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;
const send=(m,p={})=>new Promise(res=>{const mid=++id;const h=e=>{const x=JSON.parse(e.data);if(x.id===mid){ws.removeEventListener('message',h);res(x);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method:m,params:p}));});
await new Promise(r=>ws.addEventListener('open',r));
const r=await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:false,fromSurface:true});
fs.writeFileSync('D:/workbuddy-shift/delivery/qa-2026-12-08/item2-overview/focus-highlight-cdp.png',Buffer.from(r.result.data,'base64'));
console.log('ok');ws.close();
