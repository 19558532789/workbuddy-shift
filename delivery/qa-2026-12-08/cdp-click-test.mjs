const t = (await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws = new WebSocket(t.webSocketDebuggerUrl); let id=0;
const send=(method,params={})=>new Promise(res=>{const mid=++id;const h=ev=>{const m=JSON.parse(ev.data);if(m.id===mid){ws.removeEventListener('message',h);res(m);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method,params}));});
await new Promise(r=>ws.addEventListener('open',r));
async function ev(expr){const r=await send('Runtime.evaluate',{expression:expr,returnByValue:true});return r.result?.result?.value;}
const nameSel = `Array.from(document.querySelectorAll('button,a,[role="button"]')).find(e=>e.textContent.trim()==='测试 C')`;
console.log('before', await ev('location.href'));
await ev(`(()=>{const e=${nameSel}; if(!e) return 'no'; e.dispatchEvent(new MouseEvent('click',{bubbles:true,detail:1})); return 'clicked'})()`);
await new Promise(r=>setTimeout(r,800));
console.log('after plain', await ev('location.href'));
await ev(`(()=>{const e=${nameSel}; if(!e) return 'no'; e.dispatchEvent(new MouseEvent('click',{bubbles:true,ctrlKey:true,detail:1})); return 'ctrl'})()`);
await new Promise(r=>setTimeout(r,1200));
console.log('after ctrl', await ev('location.href'));
ws.close();
