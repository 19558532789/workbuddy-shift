const t = (await (await fetch('http://127.0.0.1:9223/json')).json())[0];
const ws = new WebSocket(t.webSocketDebuggerUrl); let id=0;
const send=(method,params={})=>new Promise(res=>{const mid=++id;const h=ev=>{const m=JSON.parse(ev.data);if(m.id===mid){ws.removeEventListener('message',h);res(m);}};ws.addEventListener('message',h);ws.send(JSON.stringify({id:mid,method,params}));});
await new Promise(r=>ws.addEventListener('open',r));
await send('Runtime.evaluate',{expression:`Array.from(document.querySelectorAll('a')).find(a=>a.textContent.includes('账号总览'))?.click()`});
await new Promise(r=>setTimeout(r,1500));
const r=await send('Runtime.evaluate',{expression:`JSON.stringify({url:location.href,title:document.title,text:document.body.innerText.slice(0,300)})`,returnByValue:true});
console.log(r.result.result.value); ws.close();
