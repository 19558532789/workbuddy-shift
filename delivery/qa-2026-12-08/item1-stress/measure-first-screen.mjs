import fs from 'fs';
const pages=(await (await fetch('http://127.0.0.1:9224/json')).json()).filter(x=>x.type==='page');const t=pages[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;const send=(m,p={})=>new Promise(r=>{const i=++id;const h=e=>{const j=JSON.parse(e.data);if(j.id===i){ws.removeEventListener('message',h);r(j)}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:i,method:m,params:p}))});await new Promise(r=>ws.addEventListener('open',r));const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true,awaitPromise:true})).result.result.value;const sleep=ms=>new Promise(r=>setTimeout(r,ms));
await send('Emulation.setDeviceMetricsOverride',{width:1280,height:800,deviceScaleFactor:1,mobile:false});
const t0=Date.now();await send('Page.reload',{ignoreCache:true});
let ms=null,cards=0;
for(let i=0;i<240;i++){await sleep(100);const s=JSON.parse(await q(`JSON.stringify({cards:document.querySelectorAll('article').length,txt:document.body.innerText.slice(0,90)})`));cards=s.cards;if(cards>=80){ms=Date.now()-t0;break;}}
console.log(JSON.stringify({reload_to_80_cards_ms:ms,cards,body:(await q(`document.body.innerText.slice(0,140)`))}));
for(let i=0;i<3;i++){const r=await q(`(async()=>{const t=performance.now();const a=await window.__TAURI_INTERNALS__.invoke('get_accounts');return JSON.stringify({ms:Math.round(performance.now()-t),n:a.accounts.length})})()`);console.log('get_accounts',r);}
for(let i=0;i<2;i++){const r=await q(`(async()=>{const t=performance.now();const a=await window.__TAURI_INTERNALS__.invoke('get_status',{variant:'cn'});return JSON.stringify({ms:Math.round(performance.now()-t),keys:Object.keys(a).length,current:a.currentAccountId||null})})()`);console.log('get_status',r);}
const s=await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:false,fromSurface:true});fs.writeFileSync('D:/workbuddy-shift/delivery/qa-2026-12-08/item1-stress/stress-accounts-1280-final.png',Buffer.from(s.result.data,'base64'));
console.log('viewport',await q(`JSON.stringify({w:innerWidth,h:innerHeight,dpr:devicePixelRatio,sw:document.querySelector('main').scrollWidth,cw:document.querySelector('main').clientWidth})`));
ws.close();
