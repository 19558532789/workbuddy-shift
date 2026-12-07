import fs from 'fs';
const pages=(await (await fetch('http://127.0.0.1:9230/json')).json()).filter(x=>x.type==='page');const t=pages[0];
const ws=new WebSocket(t.webSocketDebuggerUrl);let id=0;const send=(m,p={})=>new Promise(r=>{const i=++id;const h=e=>{const j=JSON.parse(e.data);if(j.id===i){ws.removeEventListener('message',h);r(j)}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:i,method:m,params:p}))});await new Promise(r=>ws.addEventListener('open',r));const q=async e=>(await send('Runtime.evaluate',{expression:e,returnByValue:true})).result.result.value;const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const shot=async name=>{const s=await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:false,fromSurface:true});fs.writeFileSync(`D:/workbuddy-shift/delivery/qa-2026-12-08/item3-storage-ui/${name}.png`,Buffer.from(s.result.data,'base64'))};
await send('Emulation.setDeviceMetricsOverride',{width:1920,height:1080,deviceScaleFactor:1,mobile:false});
await send('Page.navigate',{url:'http://127.0.0.1:4173/workbuddy-shift/#/storage'});await sleep(3000);
await q(`Array.from(document.querySelectorAll('[role="tab"]')).find(t=>t.textContent.startsWith('会话资产')).click()`);await sleep(2200);
for(const [w,h] of [[1280,800],[1360,768],[1920,1080],[2560,1440]]){
 await send('Emulation.setDeviceMetricsOverride',{width:w,height:h,deviceScaleFactor:1,mobile:false});await sleep(600);await q(`document.querySelector('main').scrollTop=480`);await sleep(500);
 const m=JSON.parse(await q(`(()=>{const s=[...document.querySelectorAll('summary')].find(x=>x.getBoundingClientRect().width>0);const row=s?s.closest('div.grid'):null;const main=document.querySelector('main');return JSON.stringify({sw:main.scrollWidth,cw:main.clientWidth,cols:row?getComputedStyle(row).gridTemplateColumns:'',title:s?s.title:''})})()`));
 console.log(w,'overflow',m.sw-m.cw,'cols',m.cols,'title',m.title);
 await shot(`sessions-${w}-final`);
}
await send('Emulation.setDeviceMetricsOverride',{width:1920,height:1080,deviceScaleFactor:1,mobile:false});await sleep(600);
const sp=JSON.parse(await q(`(()=>{const s=[...document.querySelectorAll('summary')].find(x=>x.getBoundingClientRect().width>0&&x.title&&x.title.length>=44);if(!s)return 'null';s.scrollIntoView({block:'center'});const r=s.getBoundingClientRect();return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2,title:s.title})})()`));
console.log('summary',sp);await sleep(400);
await send('Input.dispatchMouseEvent',{type:'mousePressed',x:sp.x,y:sp.y,button:'left',clickCount:1});await send('Input.dispatchMouseEvent',{type:'mouseReleased',x:sp.x,y:sp.y,button:'left',clickCount:1});await sleep(500);
console.log('mouse open',await q(`JSON.stringify({open:document.querySelectorAll('details[open]').length,sw:document.querySelector('main').scrollWidth,cw:document.querySelector('main').clientWidth})`));
await shot('path-expanded-1920-final');
await q(`document.querySelectorAll('details[open]').forEach(d=>d.open=false)`);await sleep(300);
const kb=JSON.parse(await q(`(()=>{const s=[...document.querySelectorAll('summary')].find(x=>x.getBoundingClientRect().width>0&&x.title&&x.title.length>=44);s.focus();const r=s.getBoundingClientRect();return JSON.stringify({x:r.x+r.width/2,y:r.y+r.height/2})})()`));
await send('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});await send('Input.dispatchKeyEvent',{type:'char',key:'Enter',text:'\r',unmodifiedText:'\r',windowsVirtualKeyCode:13});await send('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});await sleep(500);
console.log('keyboard open',await q(`JSON.stringify({open:document.querySelectorAll('details[open]').length,focus:document.activeElement.tagName})`));
await shot('path-expanded-keyboard-1920-final');
ws.close();
